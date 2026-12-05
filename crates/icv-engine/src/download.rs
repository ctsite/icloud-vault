//! The download pipeline of one account in one run.
//!
//! The coordinator claims due files from the catalog (website renditions
//! first), finds fresh download URLs for them (from the records the run
//! just listed, else with `records/lookup`), and runs them with bounded
//! concurrency. Each download:
//!
//! 1. streams into `<root>/.icloud-vault/partial/<file id>.part` (the same
//!    file system as its destination), resuming an earlier partial file
//!    with a `Range` request; every few MiB or seconds the file is flushed
//!    and its length recorded, which also renews the claim;
//! 2. is checked: size, iCloud's `fileChecksum` where its type is known
//!    (an unknown type is "not verifiable", not a failure), the file's
//!    signature against its type; SHA-256 is recorded;
//! 3. is moved into place with a link or rename that never replaces
//!    another file (a collision gets the item's short id in its name), the
//!    folder is flushed, and only then the catalog records it.
//!
//! A kill at any point leaves either a partial file (resumed later) or a
//! finished file the catalog may not know yet: before downloading, the
//! file's place is checked and a file there that matches iCloud's
//! checksum is adopted instead of downloaded again, so no duplicate is
//! made.

use std::collections::{HashMap, HashSet, VecDeque};
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use icv_catalog::{
    Account, Destination, DownloadTask, Downloaded, FileId, FileKind, LibraryKind, MediaKind,
    SyncRunId,
};
use icv_icloud::photos::{ByteRange, ChecksumVerifier, FileChecksum, PhotosError, ZoneId};
use icv_media::{FileType, sniff};
use serde::Serialize;
use sha2::{Digest, Sha256};
use tokio::sync::{Notify, watch};
use tokio::task::JoinSet;

use crate::Inner;
use crate::api::Api;
use crate::config::{AccountSettings, Filters};
use crate::error::{EngineError, Result};
use crate::fsx::{self, Placed, WORK_DIR};
use crate::hooks::{HookPoint, reach};
use crate::layout::{FileFacts, cache_rendition_path, collision_name, fold};
use crate::mapping::urls_of;

/// What the pipeline did.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct DownloadReport {
    pub files: u64,
    pub bytes: u64,
    pub resumed: u64,
    pub adopted: u64,
    pub failed: u64,
    pub skipped_by_filter: u64,
    pub url_lookups: u64,
    pub checksum_verified: u64,
    pub checksum_unknown: u64,
    /// The files that failed in this run and why (the first few).
    pub errors: Vec<DownloadError>,
}

/// Why a file failed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DownloadError {
    pub file: i64,
    pub kind: String,
    /// The step it failed in: `url`, `prepare`, `request`, `receive`,
    /// `check`, `place`, `record`.
    pub step: String,
    pub error: String,
}

/// How many failures a report lists.
const REPORTED_ERRORS: usize = 20;

#[derive(Default)]
struct Stats {
    files: AtomicU64,
    bytes: AtomicU64,
    resumed: AtomicU64,
    adopted: AtomicU64,
    failed: AtomicU64,
    skipped: AtomicU64,
    lookups: AtomicU64,
    verified: AtomicU64,
    unknown: AtomicU64,
    errors: Mutex<Vec<DownloadError>>,
}

/// Fresh download URLs by (record, file kind).
/// A URL and when it stops working (seconds since the epoch).
type CachedUrl = (String, Option<i64>);

#[derive(Default)]
pub(crate) struct UrlCache {
    map: Mutex<HashMap<(String, FileKind), CachedUrl>>,
}

/// More than this many URLs are not kept (a first listing of a large
/// library would otherwise hold them all).
const URL_CACHE_LIMIT: usize = 50_000;

/// A shared album's files keep the names Apple gives them (cleaned like
/// the library's), in the album's folder.
static FILE_NAME_ONLY: std::sync::LazyLock<crate::layout::Template> =
    std::sync::LazyLock::new(|| {
        crate::layout::Template::parse("{filename}").expect("a valid template")
    });

impl UrlCache {
    pub fn add_record(&self, record: &icv_icloud::photos::Record) {
        let urls = urls_of(record);
        if urls.is_empty() {
            return;
        }
        if let Ok(mut m) = self.map.lock() {
            if m.len() >= URL_CACHE_LIMIT {
                let now = unix_now();
                m.retain(|_, (_, e)| e.is_none_or(|e| e > now));
                if m.len() >= URL_CACHE_LIMIT {
                    return;
                }
            }
            for (kind, url, expires) in urls {
                m.insert((record.record_name.clone(), kind), (url, expires));
            }
        }
    }

    fn get(&self, record: &str, kind: FileKind, min_validity: Duration) -> Option<String> {
        let m = self.map.lock().ok()?;
        let (url, expires) = m.get(&(record.to_owned(), kind))?;
        let left = expires.map_or(i64::MAX, |e| e - unix_now());
        (left > i64::try_from(min_validity.as_secs()).unwrap_or(60)).then(|| url.clone())
    }

    fn forget(&self, record: &str, kind: FileKind) {
        if let Ok(mut m) = self.map.lock() {
            m.remove(&(record.to_owned(), kind));
        }
    }
}

fn unix_now() -> i64 {
    icv_catalog::time::now_ms() / 1000
}

/// How a single try ended badly.
enum Fail {
    /// Network trouble: try again soon.
    Transient(String),
    /// The URL no longer works: find a new one.
    UrlExpired,
    Throttled(Option<u64>),
    /// The file was not what iCloud described (size, checksum, type).
    Bad(String),
    /// Writing here failed.
    Local(String),
    /// Stops the whole run.
    Fatal(EngineError),
    Cancelled,
}

impl From<EngineError> for Fail {
    fn from(e: EngineError) -> Self {
        match e {
            EngineError::Cancelled => Self::Cancelled,
            EngineError::Io { .. } => Self::Local(e.to_string()),
            other => Self::Fatal(other),
        }
    }
}

/// The filter of an account, prepared once per run.
pub(crate) struct FilterState {
    from: Option<i64>,
    to: Option<i64>,
    media: Vec<String>,
    albums: Vec<String>,
    /// Keep only the most recent N items.
    recent: Option<u64>,
    /// Local capture time from which on items are among the most recent N;
    /// known once the listing is complete.
    recent_from: std::sync::OnceLock<Option<i64>>,
}

fn day_ms(text: &str, end: bool) -> Result<i64> {
    let bad = || EngineError::Config(format!("filter date {text:?} is not YYYY-MM-DD"));
    let mut parts = text.split('-');
    let y: i32 = parts.next().and_then(|v| v.parse().ok()).ok_or_else(bad)?;
    let m: u32 = parts.next().and_then(|v| v.parse().ok()).ok_or_else(bad)?;
    let d: u32 = parts.next().and_then(|v| v.parse().ok()).ok_or_else(bad)?;
    if !(1..=12).contains(&m) || !(1..=31).contains(&d) {
        return Err(bad());
    }
    let start = icv_catalog::time::days_from_civil(y, m, d) * 86_400_000;
    Ok(if end { start + 86_400_000 - 1 } else { start })
}

impl FilterState {
    pub fn new(f: &Filters) -> Result<Option<Self>> {
        if f.is_empty() {
            return Ok(None);
        }
        Ok(Some(Self {
            from: f.from.as_deref().map(|t| day_ms(t, false)).transpose()?,
            to: f.to.as_deref().map(|t| day_ms(t, true)).transpose()?,
            media: f.media.iter().map(|m| m.to_ascii_lowercase()).collect(),
            albums: f.albums.clone(),
            recent: f.recent.filter(|n| *n > 0),
            recent_from: std::sync::OnceLock::new(),
        }))
    }

    fn needs_albums(&self) -> bool {
        !self.albums.is_empty()
    }

    fn admits(&self, t: &DownloadTask, albums: &[String]) -> bool {
        // A file without a known date is not judged by dates: skipped, it
        // would stay so when its item's date comes.
        if let Some(local) = t.local_ms {
            if self.from.is_some_and(|f| local < f) || self.to.is_some_and(|to| local > to) {
                return false;
            }
            if let Some(Some(r)) = self.recent_from.get()
                && local < *r
            {
                return false;
            }
        }
        if !self.media.is_empty() {
            let word = match t.media_kind {
                MediaKind::Video => "video",
                _ => "photo",
            };
            if !self
                .media
                .iter()
                .any(|m| m == word || (m == "live" && word == "photo"))
            {
                return false;
            }
        }
        if !self.albums.is_empty() && !albums.iter().any(|a| self.albums.contains(a)) {
            return false;
        }
        true
    }
}

/// The pipeline of one account.
pub(crate) struct Downloader {
    pub inner: Arc<Inner>,
    pub api: Arc<Api>,
    pub account: Account,
    pub settings: AccountSettings,
    pub run: Option<SyncRunId>,
    pub urls: Arc<UrlCache>,
    pub filter: Option<FilterState>,
    /// The full zone ids of the account's libraries (a zone of the shared
    /// database belongs to another user and needs its owner).
    pub zones: HashMap<(icv_catalog::CkDatabase, String), ZoneId>,
    reserved: Mutex<HashSet<String>>,
    held: Mutex<HashSet<FileId>>,
    /// Files that failed in this run: not tried again before the run ends,
    /// whatever their retry time says.
    failed_here: Mutex<HashSet<FileId>>,
    failures_in_row: AtomicU32,
    stats: Stats,
    /// Wakes the coordinator when the listing added work.
    pub wake: Arc<Notify>,
}

impl Downloader {
    pub fn new(
        inner: Arc<Inner>,
        api: Arc<Api>,
        account: Account,
        settings: AccountSettings,
        run: Option<SyncRunId>,
        urls: Arc<UrlCache>,
        filter: Option<FilterState>,
    ) -> Self {
        Self {
            inner,
            api,
            account,
            settings,
            run,
            urls,
            filter,
            zones: HashMap::new(),
            reserved: Mutex::new(HashSet::new()),
            held: Mutex::new(HashSet::new()),
            failed_here: Mutex::new(HashSet::new()),
            failures_in_row: AtomicU32::new(0),
            stats: Stats::default(),
            wake: Arc::new(Notify::new()),
        }
    }

    pub fn report(&self) -> DownloadReport {
        let s = &self.stats;
        DownloadReport {
            files: s.files.load(Ordering::Relaxed),
            bytes: s.bytes.load(Ordering::Relaxed),
            resumed: s.resumed.load(Ordering::Relaxed),
            adopted: s.adopted.load(Ordering::Relaxed),
            failed: s.failed.load(Ordering::Relaxed),
            skipped_by_filter: s.skipped.load(Ordering::Relaxed),
            url_lookups: s.lookups.load(Ordering::Relaxed),
            checksum_verified: s.verified.load(Ordering::Relaxed),
            checksum_unknown: s.unknown.load(Ordering::Relaxed),
            errors: s.errors.lock().map(|e| e.clone()).unwrap_or_default(),
        }
    }

    /// The folder a destination's paths are relative to. The shared
    /// albums' files are claimed only while the account has its account
    /// folder (the catalog sees to it); without one there is none.
    fn root(&self, dest: Destination) -> Option<PathBuf> {
        self.inner.library_root(&self.account, dest)
    }

    /// Where the partial files of a destination are written: the shared
    /// albums' next to the photos' (the same account folder), so that the
    /// shared-albums folder holds nothing but albums.
    fn work_root(&self, dest: Destination) -> Option<PathBuf> {
        match dest {
            Destination::SharedAlbums => self.root(Destination::Backup),
            other => self.root(other),
        }
    }

    fn concurrency(&self) -> usize {
        let own = self
            .settings
            .options
            .concurrency
            .unwrap_or(self.inner.config.account_concurrency);
        own.clamp(1, self.inner.config.account_concurrency.max(1))
    }

    /// Runs until the listing is done (`listing_done`) and nothing is due.
    pub async fn run(self: Arc<Self>, mut listing_done: watch::Receiver<bool>) -> Result<()> {
        // "The most recent N" is known only once everything is listed.
        if let Some(f) = &self.filter
            && let Some(n) = f.recent
        {
            while !*listing_done.borrow() {
                tokio::select! {
                    r = listing_done.changed() => { if r.is_err() { break; } }
                    () = self.api.cancel.cancelled() => return Err(EngineError::Cancelled),
                }
            }
            let account = self.account.id;
            let cutoff = self
                .inner
                .db(move |c| c.writer()?.recent_cutoff(account, n))
                .await?;
            let _ = f.recent_from.set(cutoff);
        }
        let mut queue: VecDeque<DownloadTask> = VecDeque::new();
        let mut running: JoinSet<Result<()>> = JoinSet::new();
        let slots = self.concurrency();
        let mut idle_checks = 0u32;
        loop {
            if self.api.cancel.is_cancelled() {
                break;
            }
            if queue.len() < slots {
                // While the listing runs, an original whose item has not
                // come yet waits: its folder depends on the item's date.
                let hold_undated = !*listing_done.borrow();
                let claimed = match self.claim(slots * 4, hold_undated).await {
                    Ok(c) => c,
                    Err(e) => {
                        self.api.cancel.cancel();
                        drain(&mut running).await;
                        self.release_all(queue).await;
                        return Err(e);
                    }
                };
                if !claimed.is_empty() {
                    idle_checks = 0;
                    // No URLs (Apple refused, the session ended): what was
                    // claimed goes back to the queue at once, not when its
                    // lease runs out.
                    if let Err(e) = self.prefetch_urls(&claimed).await {
                        self.api.cancel.cancel();
                        drain(&mut running).await;
                        queue.extend(claimed);
                        self.release_all(queue).await;
                        return Err(e);
                    }
                    queue.extend(claimed);
                }
            }
            while running.len() < slots {
                let Some(task) = queue.pop_front() else {
                    break;
                };
                let me = self.clone();
                running.spawn(async move { me.one(task).await });
            }
            if running.is_empty() && queue.is_empty() {
                if *listing_done.borrow() {
                    // One more look: files may have become due meanwhile.
                    idle_checks += 1;
                    if idle_checks > 1 {
                        break;
                    }
                    continue;
                }
                tokio::select! {
                    () = self.wake.notified() => {}
                    r = listing_done.changed() => { if r.is_err() { break; } }
                    () = tokio::time::sleep(Duration::from_secs(2)) => {}
                    () = self.api.cancel.cancelled() => break,
                }
                continue;
            }
            if running.is_empty() {
                continue;
            }
            tokio::select! {
                done = running.join_next() => {
                    if let Some(r) = done
                        && let Err(e) = r?
                    {
                        self.api.cancel.cancel();
                        drain(&mut running).await;
                        self.release_all(queue).await;
                        return Err(e);
                    }
                }
                () = self.wake.notified(), if queue.len() < slots => {}
            }
        }
        drain(&mut running).await;
        self.release_all(queue).await;
        if self.api.cancel.is_cancelled() {
            return Err(EngineError::Cancelled);
        }
        Ok(())
    }

    async fn release_all(&self, queue: VecDeque<DownloadTask>) {
        let now = icv_catalog::time::now_ms();
        for t in queue {
            let file = t.file;
            self.unhold(file);
            let _ = self
                .inner
                .db(move |c| c.writer()?.release_download(file, None, now))
                .await;
        }
    }

    async fn claim(&self, limit: usize, hold_undated: bool) -> Result<Vec<DownloadTask>> {
        let account = self.account.id;
        let lease = i64::try_from(self.inner.config.lease.as_millis()).unwrap_or(300_000);
        let now = icv_catalog::time::now_ms();
        let tasks = self
            .inner
            .db(move |c| {
                c.writer()?
                    .claim_downloads_dated(account, limit, lease, now, hold_undated)
            })
            .await?;
        let mut out = Vec::new();
        let mut again = Vec::new();
        {
            let mut held = self
                .held
                .lock()
                .map_err(|_| EngineError::Task("poisoned".into()))?;
            let failed = self
                .failed_here
                .lock()
                .map_err(|_| EngineError::Task("poisoned".into()))?;
            for t in tasks {
                if failed.contains(&t.file) {
                    again.push(t);
                } else if held.insert(t.file) {
                    out.push(t);
                }
            }
        }
        for t in again {
            // Back to its retry time, for a later run.
            let due = now
                + self
                    .inner
                    .config
                    .retry
                    .delay((t.attempt - 1).max(1))
                    .max(1000);
            let file = t.file;
            self.inner
                .db(move |c| c.writer()?.release_download(file, Some(due), now))
                .await?;
        }
        // The filter decides what is downloaded; the rest is skipped.
        let Some(filter) = &self.filter else {
            return Ok(out);
        };
        let mut admitted = Vec::new();
        for t in out {
            let albums = match t.asset {
                Some(a) if filter.needs_albums() => {
                    self.inner
                        .db(move |c| c.writer()?.asset_album_names(a))
                        .await?
                }
                _ => Vec::new(),
            };
            if filter.admits(&t, &albums) {
                admitted.push(t);
            } else {
                self.stats.skipped.fetch_add(1, Ordering::Relaxed);
                let file = t.file;
                let now = icv_catalog::time::now_ms();
                self.inner
                    .db(move |c| c.writer()?.skip_download(file, now))
                    .await?;
                self.unhold(file);
            }
        }
        Ok(admitted)
    }

    fn unhold(&self, file: FileId) {
        if let Ok(mut h) = self.held.lock() {
            h.remove(&file);
        }
    }

    /// Looks up fresh URLs for the claimed files that have none, a batch
    /// of records per request.
    async fn prefetch_urls(&self, tasks: &[DownloadTask]) -> Result<()> {
        let min = self.inner.config.url_min_validity;
        let mut need: HashMap<(icv_catalog::CkDatabase, String), Vec<String>> = HashMap::new();
        for t in tasks {
            // The older kind of shared albums: links come only with a
            // listing of the album.
            if t.library_kind == LibraryKind::SharedStream {
                continue;
            }
            if self.urls.get(&t.record_name, t.kind, min).is_none() {
                let names = need.entry((t.database, t.zone_name.clone())).or_default();
                if !names.contains(&t.record_name) {
                    names.push(t.record_name.clone());
                }
            }
        }
        for ((db, zone), names) in need {
            for chunk in names.chunks(self.inner.config.lookup_batch.max(1)) {
                self.lookup(db, &zone, chunk).await?;
            }
        }
        Ok(())
    }

    async fn lookup(
        &self,
        db: icv_catalog::CkDatabase,
        zone: &str,
        names: &[String],
    ) -> Result<()> {
        let database = match db {
            icv_catalog::CkDatabase::Private => icv_icloud::photos::Database::Private,
            icv_catalog::CkDatabase::Shared => icv_icloud::photos::Database::Shared,
        };
        let zone = self
            .zones
            .get(&(db, zone.to_owned()))
            .cloned()
            .unwrap_or_else(|| ZoneId::named(zone));
        let names: Vec<String> = names.to_vec();
        self.stats.lookups.fetch_add(1, Ordering::Relaxed);
        let records = self
            .api
            .call(|c| {
                let names = names.clone();
                let zone = zone.clone();
                Box::pin(async move {
                    let refs: Vec<&str> = names.iter().map(String::as_str).collect();
                    c.lookup(database, &zone, &refs, None).await
                })
            })
            .await?;
        for r in &records {
            self.urls.add_record(r);
        }
        Ok(())
    }

    async fn one(self: Arc<Self>, task: DownloadTask) -> Result<()> {
        let file = task.file;
        let result = self.one_inner(&task).await;
        self.unhold(file);
        result
    }

    async fn one_inner(&self, task: &DownloadTask) -> Result<()> {
        let _global = self
            .inner
            .global_downloads
            .clone()
            .acquire_owned()
            .await
            .map_err(|_| EngineError::Cancelled)?;
        let cfg = &self.inner.config;
        let max_tries = cfg.attempts_per_run.max(1);
        let mut tries = 0;
        let mut url_refreshes = 0;
        let mut partial = task.partial.clone();
        let mut step: &'static str;
        let last_error: String = loop {
            step = "url";
            match self.try_once(task, &mut partial, &mut step).await {
                Ok(()) => {
                    self.failures_in_row.store(0, Ordering::SeqCst);
                    return Ok(());
                }
                // The older kind of shared albums: its links come only
                // with a listing; the file waits for the next one.
                Err(Fail::UrlExpired) if task.library_kind == LibraryKind::SharedStream => {
                    self.urls.forget(&task.record_name, task.kind);
                    let library = task.library;
                    self.inner
                        .db(move |c| c.writer()?.set_shared_urls(library, None))
                        .await?;
                    return self.give_back(task, None).await;
                }
                Err(Fail::UrlExpired) if url_refreshes < 2 => {
                    url_refreshes += 1;
                    self.urls.forget(&task.record_name, task.kind);
                    let db = task.database;
                    let zone = task.zone_name.clone();
                    if let Err(e) = self
                        .lookup(db, &zone, std::slice::from_ref(&task.record_name))
                        .await
                    {
                        return self.stop(task, e).await;
                    }
                }
                Err(Fail::UrlExpired) => break "the download URL kept expiring".to_owned(),
                Err(Fail::Transient(e)) => {
                    tries += 1;
                    if tries >= max_tries {
                        break e;
                    }
                    tokio::select! {
                        () = tokio::time::sleep(jittered(Duration::from_millis(500) * (1 << tries.min(6)))) => {}
                        () = self.api.cancel.cancelled() => return self.give_back(task, None).await,
                    }
                }
                Err(Fail::Throttled(retry_after)) => {
                    if let Err(e) = self.api.on_throttle(retry_after) {
                        return self.stop(task, e).await;
                    }
                    return self.give_back(task, None).await;
                }
                Err(Fail::Bad(e)) | Err(Fail::Local(e)) => break e,
                Err(Fail::Fatal(e)) => return self.stop(task, e).await,
                Err(Fail::Cancelled) => return self.give_back(task, None).await,
            }
        };
        // Out of tries for this run: the catalog schedules the next.
        if let Ok(mut f) = self.failed_here.lock() {
            f.insert(task.file);
        }
        let last_error = format!("{step}: {last_error}");
        tracing::warn!(file = task.file.get(), kind = task.kind.as_str(), error = %last_error, "download failed");
        if let Ok(mut e) = self.stats.errors.lock()
            && e.len() < REPORTED_ERRORS
        {
            e.push(DownloadError {
                file: task.file.get(),
                kind: task.kind.as_str().to_owned(),
                step: step.to_owned(),
                error: last_error.clone(),
            });
        }
        self.stats.failed.fetch_add(1, Ordering::Relaxed);
        let file = task.file;
        let retry = cfg.retry;
        let run = self.run;
        let now = icv_catalog::time::now_ms();
        self.inner
            .db(move |c| {
                c.writer()?
                    .fail_download(file, &last_error, true, &retry, run, now)
            })
            .await?;
        let in_row = self.failures_in_row.fetch_add(1, Ordering::SeqCst) + 1;
        if in_row >= cfg.max_consecutive_failures {
            return Err(EngineError::Paused(in_row));
        }
        Ok(())
    }

    async fn give_back(&self, task: &DownloadTask, due: Option<i64>) -> Result<()> {
        let file = task.file;
        let now = icv_catalog::time::now_ms();
        self.inner
            .db(move |c| c.writer()?.release_download(file, due, now))
            .await
    }

    async fn stop(&self, task: &DownloadTask, e: EngineError) -> Result<()> {
        let _ = self.give_back(task, None).await;
        Err(e)
    }

    /// Where a file goes: its root and its path below it. `None` when
    /// it has no place now (a shared album's while the account has no
    /// account folder).
    fn target(&self, task: &DownloadTask) -> Option<(PathBuf, String)> {
        let root = self.root(task.destination)?;
        let item = task.asset_record.as_deref().unwrap_or(&task.record_name);
        let facts = FileFacts {
            local_ms: task.local_ms,
            filename: task.filename.as_deref(),
            kind: task.kind,
            uti: task.uti.as_deref(),
            album: task.album.as_deref(),
            account: &self.account.display_name,
            media: task.media_kind,
            live: task.live,
            item,
        };
        let rel = match task.destination {
            Destination::Cache => cache_rendition_path(
                self.account.id.get(),
                task.file.get(),
                task.kind,
                task.uti.as_deref(),
            ),
            Destination::Backup => self.settings.template.render(&facts),
            // The album's folder and the name Apple gives the file.
            Destination::SharedAlbums => format!(
                "{}/{}",
                task.shared_folder.as_deref()?,
                FILE_NAME_ONLY.render(&facts)
            ),
        };
        Some((root, rel))
    }

    async fn try_once(
        &self,
        task: &DownloadTask,
        resume: &mut Option<(String, i64)>,
        step: &mut &'static str,
    ) -> Result<(), Fail> {
        let cfg = &self.inner.config;
        let Some((root, rel)) = self.target(task) else {
            return Err(Fail::Local("the file has no folder now".into()));
        };
        let Some(work_root) = self.work_root(task.destination) else {
            return Err(Fail::Local("the file has no folder now".into()));
        };
        let item = task
            .asset_record
            .clone()
            .unwrap_or_else(|| task.record_name.clone());

        // A finished file from an attempt that was killed before it was
        // recorded: adopt it when it matches iCloud's checksum.
        if task.previous_path.is_none()
            && let Some(done) = self.adopt_existing(task, &root, &rel, &item).await?
        {
            self.record(task, &done).await?;
            self.stats.adopted.fetch_add(1, Ordering::Relaxed);
            return Ok(());
        }

        // Any URL that still works for a few seconds will do now; the
        // longer validity only decides when to look URLs up ahead.
        let url = match self
            .urls
            .get(&task.record_name, task.kind, Duration::from_secs(5))
        {
            Some(u) => u,
            None => return Err(Fail::UrlExpired),
        };
        *step = "prepare";
        let work = fsx::ensure_dir(&work_root, Path::new(WORK_DIR).join("partial").as_path())
            .map_err(|e| Fail::Local(format!("cannot create the work folder: {e}")))?;
        let partial_rel = format!("{WORK_DIR}/partial/{}.part", task.file.get());
        let partial = work.join(format!("{}.part", task.file.get()));

        let mut sha = Sha256::new();
        let checksum = task.checksum.as_deref().and_then(FileChecksum::parse);
        let mut verifier: Option<ChecksumVerifier> =
            checksum.as_ref().and_then(FileChecksum::verifier);
        let mut out = OpenOptions::new()
            .create(true)
            .read(true)
            .write(true)
            .truncate(false)
            .open(&partial)
            .map_err(|e| Fail::Local(format!("cannot open the partial file: {e}")))?;
        // Resume what an earlier try recorded (only the recorded length:
        // bytes after it may not have reached the disk).
        let mut offset: u64 = 0;
        if let Some((p, bytes)) = resume.clone()
            && let Ok(bytes) = u64::try_from(bytes)
            && p == partial_rel
            && out.metadata().map(|m| m.len()).unwrap_or(0) >= bytes
            && bytes > 0
        {
            out.set_len(bytes).map_err(|e| Fail::Local(e.to_string()))?;
            out.seek(SeekFrom::Start(0))
                .map_err(|e| Fail::Local(e.to_string()))?;
            let mut buf = vec![0u8; 256 * 1024];
            let mut left = bytes;
            while left > 0 {
                let n = out
                    .read(&mut buf[..usize::try_from(left.min(256 * 1024)).unwrap_or(256 * 1024)])
                    .map_err(|e| Fail::Local(e.to_string()))?;
                if n == 0 {
                    break;
                }
                sha.update(&buf[..n]);
                if let Some(v) = verifier.as_mut() {
                    v.update(&buf[..n]);
                }
                left -= n as u64;
            }
            if left == 0 {
                offset = bytes;
            }
        }
        if offset == 0 {
            sha = Sha256::new();
            verifier = checksum.as_ref().and_then(FileChecksum::verifier);
            out.set_len(0).map_err(|e| Fail::Local(e.to_string()))?;
        }
        out.seek(SeekFrom::Start(offset))
            .map_err(|e| Fail::Local(e.to_string()))?;

        let record_size = task
            .expected_size
            .and_then(|s| u64::try_from(s).ok())
            .filter(|s| *s > 0);
        // Everything had arrived when the transfer broke off: nothing to ask.
        let complete = offset > 0 && record_size == Some(offset);
        let mut written = offset;
        let mut expected = record_size;
        if !complete {
            *step = "request";
            let permit = self.api.permit().await?;
            let range = (offset > 0).then(|| ByteRange::from(offset));
            let mut dl = match self.api.client.download(&url, range).await {
                Ok(d) => d,
                Err(PhotosError::Server { status: 416, .. }) => {
                    // The recorded part does not fit the file any more.
                    *resume = None;
                    return Err(Fail::Transient(
                        "the server refused to resume; starting over".into(),
                    ));
                }
                Err(e) => return Err(classify_download_error(e)),
            };
            if offset > 0 && dl.offset == 0 {
                // The whole file came back: start over.
                offset = 0;
                sha = Sha256::new();
                verifier = checksum.as_ref().and_then(FileChecksum::verifier);
                out.set_len(0).map_err(|e| Fail::Local(e.to_string()))?;
                out.seek(SeekFrom::Start(0))
                    .map_err(|e| Fail::Local(e.to_string()))?;
            } else if offset > 0 {
                self.stats.resumed.fetch_add(1, Ordering::Relaxed);
            }
            expected = expected.or(dl.total_size);
            if let (Some(e), Some(t)) = (task.expected_size.filter(|s| *s > 0), dl.total_size)
                && u64::try_from(e).ok() != Some(t)
            {
                return Err(Fail::Bad(format!(
                    "iCloud serves {t} bytes but the record says {e}"
                )));
            }
            *step = "receive";
            let mut since_checkpoint = 0u64;
            let mut last_checkpoint = Instant::now();
            let stream_result: Result<(), Fail> = loop {
                if self.api.cancel.is_cancelled() {
                    break Err(Fail::Cancelled);
                }
                let chunk = match dl.chunk().await {
                    Ok(Some(c)) => c,
                    Ok(None) => break Ok(()),
                    Err(e) => break Err(Fail::Transient(format!("the transfer broke off: {e}"))),
                };
                if let Err(e) = out.write_all(&chunk) {
                    break Err(Fail::Local(format!("cannot write: {e}")));
                }
                sha.update(&chunk);
                if let Some(v) = verifier.as_mut() {
                    v.update(&chunk);
                }
                written += chunk.len() as u64;
                since_checkpoint += chunk.len() as u64;
                self.api
                    .counter
                    .bytes
                    .fetch_add(chunk.len() as u64, Ordering::Relaxed);
                if expected.is_some_and(|e| written > e) {
                    break Err(Fail::Bad("more bytes than the file has".into()));
                }
                if since_checkpoint >= cfg.checkpoint_bytes
                    || last_checkpoint.elapsed() >= cfg.checkpoint_interval
                {
                    self.checkpoint(task, &out, &partial_rel, written).await?;
                    *resume = Some((partial_rel.clone(), i64::try_from(written).unwrap_or(0)));
                    since_checkpoint = 0;
                    last_checkpoint = Instant::now();
                    reach(
                        &cfg.hooks,
                        HookPoint::Checkpointed {
                            file: task.file.get(),
                            bytes: written,
                        },
                    )
                    .await;
                }
            };
            drop(permit);
            if let Err(f) = stream_result {
                // Keep what arrived for a resume, unless it is wrong.
                if !matches!(f, Fail::Bad(_))
                    && written > offset
                    && self
                        .checkpoint(task, &out, &partial_rel, written)
                        .await
                        .is_ok()
                {
                    *resume = Some((partial_rel.clone(), i64::try_from(written).unwrap_or(0)));
                }
                if matches!(f, Fail::Bad(_)) {
                    *resume = None;
                }
                if matches!(f, Fail::Bad(_)) {
                    drop(out);
                    let _ = fsx::remove_if_exists(&partial);
                }
                return Err(f);
            }
        }
        if cfg.fsync {
            out.sync_all().map_err(|e| Fail::Local(e.to_string()))?;
        }
        drop(out);

        // Checks.
        *step = "check";
        if let Some(e) = expected
            && written != e
        {
            // Short: resume from what arrived; long: start over.
            if written < e {
                let f = File::open(&partial).map_err(|e| Fail::Local(e.to_string()))?;
                if self
                    .checkpoint(task, &f, &partial_rel, written)
                    .await
                    .is_ok()
                {
                    *resume = Some((partial_rel.clone(), i64::try_from(written).unwrap_or(0)));
                }
                return Err(Fail::Transient(format!("got {written} of {e} bytes")));
            }
            let _ = fsx::remove_if_exists(&partial);
            return Err(Fail::Bad(format!("got {written} bytes, expected {e}")));
        }
        let checksum_ok = verifier.map(ChecksumVerifier::finish);
        match checksum_ok {
            Some(false) => {
                let _ = fsx::remove_if_exists(&partial);
                return Err(Fail::Bad(
                    "the file does not match iCloud's checksum".into(),
                ));
            }
            Some(true) => {
                self.stats.verified.fetch_add(1, Ordering::Relaxed);
            }
            None => {
                self.stats.unknown.fetch_add(1, Ordering::Relaxed);
            }
        }
        if let Err(why) = check_signature(&partial, task.uti.as_deref(), task.filename.as_deref()) {
            let _ = fsx::remove_if_exists(&partial);
            return Err(Fail::Bad(why));
        }
        let digest: Vec<u8> = sha.finalize().to_vec();
        reach(
            &cfg.hooks,
            HookPoint::Verified {
                file: task.file.get(),
            },
        )
        .await;

        *step = "place";
        let local = self
            .place(task, &root, &rel, &item, &partial, written, &digest)
            .await?;
        reach(
            &cfg.hooks,
            HookPoint::Placed {
                file: task.file.get(),
            },
        )
        .await;
        *step = "record";
        let done = Done {
            path: local,
            size: written,
            sha256: digest,
            checksum_ok,
        };
        self.record(task, &done).await?;
        self.stats.files.fetch_add(1, Ordering::Relaxed);
        self.stats.bytes.fetch_add(written, Ordering::Relaxed);
        Ok(())
    }

    async fn checkpoint(
        &self,
        task: &DownloadTask,
        out: &File,
        partial_rel: &str,
        bytes: u64,
    ) -> Result<(), Fail> {
        if self.inner.config.fsync {
            out.sync_data().map_err(|e| Fail::Local(e.to_string()))?;
        }
        let file = task.file;
        let rel = partial_rel.to_owned();
        let now = icv_catalog::time::now_ms();
        let lease = now + i64::try_from(self.inner.config.lease.as_millis()).unwrap_or(300_000);
        let bytes = i64::try_from(bytes).unwrap_or(i64::MAX);
        self.inner
            .db(move |c| {
                c.writer()?
                    .checkpoint_download(file, &rel, bytes, lease, now)
            })
            .await
            .map_err(Fail::from)
    }

    /// Looks for a finished copy of this file at its place (or its first
    /// collision name) that a killed attempt left unrecorded.
    async fn adopt_existing(
        &self,
        task: &DownloadTask,
        root: &Path,
        rel: &str,
        item: &str,
    ) -> Result<Option<Done>, Fail> {
        let Some(checksum) = task.checksum.as_deref().and_then(FileChecksum::parse) else {
            return Ok(None);
        };
        if checksum.verifier().is_none() {
            return Ok(None);
        }
        for candidate in [rel.to_owned(), collision_name(rel, item, 0)] {
            let Ok(full) = fsx::check_no_links(root, &candidate) else {
                continue;
            };
            let Ok(meta) = fs::metadata(&full) else {
                continue;
            };
            if !meta.is_file()
                || task
                    .expected_size
                    .is_some_and(|s| s > 0 && u64::try_from(s).ok() != Some(meta.len()))
            {
                continue;
            }
            let (account, dest, file) = (self.account.id, task.destination, task.file);
            let c2 = candidate.clone();
            if self
                .inner
                .db(move |c| c.writer()?.path_in_use(account, dest, &c2, file))
                .await?
            {
                continue;
            }
            let check = checksum.clone();
            let path = full.clone();
            let hashed = tokio::task::spawn_blocking(move || hash_file(&path, Some(&check)))
                .await
                .map_err(|e| Fail::Local(e.to_string()))?;
            if let Ok((size, digest, Some(true))) = hashed {
                return Ok(Some(Done {
                    path: candidate,
                    size,
                    sha256: digest,
                    checksum_ok: Some(true),
                }));
            }
        }
        Ok(None)
    }

    /// Moves the verified partial file to its place.
    #[allow(clippy::too_many_arguments)]
    async fn place(
        &self,
        task: &DownloadTask,
        root: &Path,
        rel: &str,
        item: &str,
        partial: &Path,
        size: u64,
        digest: &[u8],
    ) -> Result<String, Fail> {
        for n in 0..50u32 {
            let candidate = if n == 0 {
                rel.to_owned()
            } else {
                collision_name(rel, item, n - 1)
            };
            let key = format!("{}:{}", task.destination.as_str(), fold(&candidate));
            {
                let mut r = self
                    .reserved
                    .lock()
                    .map_err(|_| Fail::Local("poisoned".into()))?;
                if r.contains(&key) {
                    continue;
                }
                r.insert(key.clone());
            }
            let release = |me: &Self| {
                if let Ok(mut r) = me.reserved.lock() {
                    r.remove(&key);
                }
            };
            let (account, dest, file) = (self.account.id, task.destination, task.file);
            let c2 = candidate.clone();
            let used = self
                .inner
                .db(move |c| c.writer()?.path_in_use(account, dest, &c2, file))
                .await;
            match used {
                Ok(false) => {}
                Ok(true) => {
                    release(self);
                    continue;
                }
                Err(e) => {
                    release(self);
                    return Err(e.into());
                }
            }
            let full = match fsx::join_relative(root, &candidate) {
                Ok(f) => f,
                Err(e) => {
                    release(self);
                    return Err(Fail::Local(e.to_string()));
                }
            };
            let parent_rel = Path::new(&candidate)
                .parent()
                .map(Path::to_path_buf)
                .unwrap_or_default();
            let dir = match fsx::ensure_dir(root, &parent_rel) {
                Ok(d) => d,
                Err(e) => {
                    release(self);
                    return Err(Fail::Local(format!("cannot create the folder: {e}")));
                }
            };
            let replace = task.previous_path.as_deref() == Some(candidate.as_str());
            match fsx::place(partial, &full, replace) {
                Ok(Placed::Done) => {}
                Ok(Placed::Exists) => {
                    // The same content already there (a copy an earlier,
                    // killed attempt placed): use it.
                    let same = hash_file(&full, None)
                        .map(|(s, d, _)| s == size && d == digest)
                        .unwrap_or(false);
                    if !same {
                        release(self);
                        continue;
                    }
                    let _ = fsx::remove_if_exists(partial);
                }
                Err(e) => {
                    release(self);
                    return Err(Fail::Local(format!("cannot move the file into place: {e}")));
                }
            }
            if self.inner.config.fsync
                && let Err(e) = fsx::sync_dir(&dir)
            {
                // The file is in place and verified; only its folder entry
                // may not be on disk yet.
                tracing::warn!(dir = %dir.display(), error = %e, "cannot flush a folder");
            }
            return Ok(candidate);
        }
        Err(Fail::Local("no free name for the file".into()))
    }

    async fn record(&self, task: &DownloadTask, done: &Done) -> Result<(), Fail> {
        let file = task.file;
        let run = self.run;
        let now = icv_catalog::time::now_ms();
        let path = done.path.clone();
        let size = i64::try_from(done.size).unwrap_or(i64::MAX);
        let digest = done.sha256.clone();
        let checksum_ok = done.checksum_ok;
        let result = self
            .inner
            .db(move |c| {
                c.writer()?.complete_download(
                    file,
                    &Downloaded {
                        local_path: &path,
                        size,
                        sha256: &digest,
                        checksum_ok,
                        verified: true,
                    },
                    run,
                    now,
                )
            })
            .await;
        if let Ok(mut r) = self.reserved.lock() {
            r.remove(&format!(
                "{}:{}",
                task.destination.as_str(),
                fold(&done.path)
            ));
        }
        result?;
        reach(
            &self.inner.config.hooks,
            HookPoint::Recorded {
                file: task.file.get(),
            },
        )
        .await;
        // An older copy of a file that changed in iCloud.
        if let Some(old) = &task.previous_path
            && *old != done.path
        {
            let (account, dest) = (self.account.id, task.destination);
            let o2 = old.clone();
            let used = self
                .inner
                .db(move |c| c.writer()?.path_in_use(account, dest, &o2, file))
                .await
                .unwrap_or(true);
            if !used
                && let Some(root) = self.root(task.destination)
                && let Ok(full) = fsx::check_no_links(&root, old)
            {
                let _ = fsx::remove_if_exists(&full);
                if let Some(dir) = full.parent() {
                    fsx::prune_empty_dirs(&root, dir);
                }
            }
        }
        Ok(())
    }

    /// Removes partial files no download is waiting for (after the run's
    /// downloads ended).
    pub async fn sweep_partials(&self) -> Result<usize> {
        let mut removed = 0;
        for dest in [Destination::Backup, Destination::Cache] {
            let Some(root) = self.work_root(dest) else {
                continue;
            };
            let dir = root.join(WORK_DIR).join("partial");
            let Ok(entries) = fs::read_dir(&dir) else {
                continue;
            };
            for e in entries.flatten() {
                let name = e.file_name().to_string_lossy().into_owned();
                let Some(id) = name
                    .strip_suffix(".part")
                    .and_then(|s| s.parse::<i64>().ok())
                else {
                    continue;
                };
                let file = FileId::new(id);
                let account = self.account.id;
                // The cache is shared by every account: another account's
                // download may be under way right now.
                let (owner, keep) = self
                    .inner
                    .db(move |c| {
                        let mut w = c.writer()?;
                        Ok((w.file_account(file)?, w.partial_of(account, file)?))
                    })
                    .await?;
                if owner.is_some_and(|o| o != account) {
                    continue;
                }
                if keep.is_none() {
                    let _ = fsx::remove_if_exists(&e.path());
                    removed += 1;
                }
            }
        }
        Ok(removed)
    }
}

/// A file ready to be recorded.
struct Done {
    path: String,
    size: u64,
    sha256: Vec<u8>,
    checksum_ok: Option<bool>,
}

async fn drain(set: &mut JoinSet<Result<()>>) {
    while set.join_next().await.is_some() {}
}

fn jittered(d: Duration) -> Duration {
    let mut b = [0u8; 2];
    let _ = getrandom::fill(&mut b);
    let f = 0.5 + f64::from(u16::from_le_bytes(b)) / f64::from(u16::MAX);
    d.mul_f64(f)
}

fn classify_download_error(e: PhotosError) -> Fail {
    match e {
        PhotosError::UrlExpired => Fail::UrlExpired,
        PhotosError::Throttled { retry_after, .. } => Fail::Throttled(retry_after),
        // A made-up or expired URL answers 400; 403 and 404 likewise mean
        // the URL is not good any more.
        PhotosError::Server {
            status: 400 | 403 | 404,
            ..
        } => Fail::UrlExpired,
        PhotosError::Server { status, .. } if status >= 500 => {
            Fail::Transient(format!("the download host answered {status}"))
        }
        PhotosError::Http(e) => Fail::Transient(format!("request failed: {e}")),
        e if e.is_session_problem() => Fail::Fatal(EngineError::SessionRejected),
        other => Fail::Transient(other.to_string()),
    }
}

/// SHA-256 and size of a file, and whether it matches `checksum`.
pub(crate) fn hash_file(
    path: &Path,
    checksum: Option<&FileChecksum>,
) -> std::io::Result<(u64, Vec<u8>, Option<bool>)> {
    let mut f = File::open(path)?;
    let mut sha = Sha256::new();
    let mut verifier = checksum.and_then(FileChecksum::verifier);
    let mut buf = vec![0u8; 256 * 1024];
    let mut size = 0u64;
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        sha.update(&buf[..n]);
        if let Some(v) = verifier.as_mut() {
            v.update(&buf[..n]);
        }
        size += n as u64;
    }
    Ok((
        size,
        sha.finalize().to_vec(),
        verifier.map(ChecksumVerifier::finish),
    ))
}

/// Checks a file's first bytes against its type: a file of a known type
/// must look like one (an HTML error page or a truncated start does not).
/// TIFF-based camera RAW formats cannot be told from TIFF by content, so
/// the item's file name helps, and a TIFF is accepted for any RAW type.
pub(crate) fn check_signature(
    path: &Path,
    uti: Option<&str>,
    name: Option<&str>,
) -> std::result::Result<(), String> {
    let Some(expected) = uti.and_then(FileType::from_uti) else {
        return Ok(());
    };
    let mut head = Vec::with_capacity(4096);
    File::open(path)
        .and_then(|f| f.take(64 * 1024).read_to_end(&mut head))
        .map_err(|e| format!("cannot read the file back: {e}"))?;
    let ext = name
        .and_then(|n| n.rsplit_once('.').map(|(_, e)| e))
        .or(match expected {
            FileType::Dng => Some("dng"),
            _ => None,
        });
    let found = sniff(&head, ext);
    if found == FileType::Tiff && expected.class() == icv_media::MediaClass::Raw {
        return Ok(());
    }
    if found == FileType::Unknown {
        return Err(format!(
            "the content does not look like {} ({} bytes read)",
            expected.as_str(),
            head.len()
        ));
    }
    if found.class() != expected.class() {
        return Err(format!(
            "the content is {}, not {}",
            found.as_str(),
            expected.as_str()
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn signatures() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("f");
        // A little-endian TIFF header: what NEF, ARW, PEF and DNG start with.
        std::fs::write(&p, b"II*\0\x08\0\0\0rest of a raw file").unwrap();
        for uti in [
            "com.nikon.raw-image",
            "com.sony.arw-raw-image",
            "com.adobe.raw-image",
        ] {
            assert!(check_signature(&p, Some(uti), None).is_ok(), "{uti}");
            assert!(
                check_signature(&p, Some(uti), Some("DSC_0001.NEF")).is_ok(),
                "{uti}"
            );
        }
        assert!(check_signature(&p, Some("public.tiff"), None).is_ok());
        // Only the broad kind is compared (still, RAW, video).
        assert!(check_signature(&p, Some("com.apple.quicktime-movie"), None).is_err());
        std::fs::write(&p, b"<html><body>Not found</body></html>").unwrap();
        let e = check_signature(&p, Some("public.heic"), None).unwrap_err();
        assert!(e.contains("does not look like"), "{e}");
        assert!(
            check_signature(&p, None, None).is_ok(),
            "unknown types pass"
        );
        std::fs::write(&p, b"\xFF\xD8\xFF\xE0\0\x10JFIF").unwrap();
        assert!(check_signature(&p, Some("public.jpeg"), Some("IMG_1.JPG")).is_ok());
        let e = check_signature(&p, Some("com.apple.quicktime-movie"), None).unwrap_err();
        assert!(e.contains("not"), "{e}");
    }
}
