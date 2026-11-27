//! Downloading the files of an account's drive into its files folder.
//!
//! The URL comes from the file's `documentContent` record (CloudKit,
//! valid about 15 minutes): from the pages the run read, else looked up
//! again in batches. A download goes to `.icloud-vault/partial/` under the
//! files folder, resumes with `Range` after a break (also in a later run,
//! from the length recorded), and is checked against the record's size and
//! `fileChecksum` (salted SHA-1, type `0x01`) before it is put in place;
//! its SHA-256 is recorded. An empty file is made here (its URL answers
//! HTTP 400). When the content changed in iCloud, the one before moves to
//! `.icloud-vault/versions/` and is kept for 30 days.

use std::collections::HashMap;
use std::fs::{File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use icv_catalog::{AccountId, DriveDownloadTask, DriveDownloaded, DriveZoneId, SyncRunId};
use icv_icloud::drive::{DriveError, RecordKind};
use icv_icloud::photos::{ByteRange, Database, FileChecksum, ZoneId};
use sha2::{Digest, Sha256};

use super::inference;
use crate::Inner;
use crate::api::Api;
use crate::error::{EngineError, Result};
use crate::fsx::{self, WORK_DIR};

/// Files taken from the queue at a time.
const QUEUE_BATCH: usize = 2_000;

/// How long earlier contents are kept after a change in iCloud.
pub const KEEP_DAYS: i64 = 30;

/// Fresh download URLs of the run, by zone and document: the content's and
/// its preview's, each with when it stops working (Unix seconds).
#[derive(Default)]
pub(crate) struct DriveUrls {
    map: Mutex<HashMap<(DriveZoneId, String), Urls>>,
}

#[derive(Default, Clone)]
struct Urls {
    content: Option<(String, Option<i64>)>,
    thumb: Option<(String, Option<i64>)>,
}

/// More than this many are not kept.
const URL_LIMIT: usize = 50_000;

impl DriveUrls {
    pub fn add(&self, zone: DriveZoneId, record: &icv_icloud::photos::Record) {
        let Some(r) = icv_icloud::drive::DriveRecord::parse(record) else {
            return;
        };
        if r.kind != RecordKind::Content || r.deleted {
            return;
        }
        let pick = |a: &Option<icv_icloud::drive::Asset>| {
            a.as_ref()
                .and_then(|a| a.url.clone())
                .map(|u| (inference::url_expiry(&u), u))
                .map(|(e, u)| (u, e))
        };
        let urls = Urls {
            content: pick(&r.content),
            thumb: pick(&r.thumbnail),
        };
        if let Ok(mut m) = self.map.lock()
            && (m.len() < URL_LIMIT || m.contains_key(&(zone, r.doc.clone())))
        {
            m.insert((zone, r.doc), urls);
        }
    }

    fn get(&self, zone: DriveZoneId, doc: &str, thumb: bool) -> Option<String> {
        let m = self.map.lock().ok()?;
        let u = m.get(&(zone, doc.to_owned()))?;
        let (url, expires) = if thumb {
            u.thumb.as_ref()?
        } else {
            u.content.as_ref()?
        };
        let left = expires.map_or(i64::MAX, |e| e - icv_catalog::time::now_ms() / 1000);
        (left > 30).then(|| url.clone())
    }

    fn forget(&self, zone: DriveZoneId, doc: &str) {
        if let Ok(mut m) = self.map.lock() {
            m.remove(&(zone, doc.to_owned()));
        }
    }
}

/// What the downloads of a run did.
#[derive(Debug, Default, Clone, Copy, serde::Serialize)]
pub struct FetchReport {
    pub downloaded: u64,
    pub bytes: u64,
    pub failed: u64,
    pub resumed: u64,
    pub updated: u64,
}

/// Why a download did not finish.
enum Fail {
    /// Try again later (in this run or the next).
    Transient(String),
    /// The URL expired: look it up again.
    UrlExpired,
    /// The bytes are wrong; start over next time.
    Bad(String),
    /// Stops the run.
    Fatal(EngineError),
}

pub(crate) struct Fetcher<'a> {
    pub inner: &'a Arc<Inner>,
    pub api: &'a Arc<Api>,
    pub account: AccountId,
    pub run: SyncRunId,
    pub root: PathBuf,
    pub urls: &'a DriveUrls,
    pub zones: &'a HashMap<DriveZoneId, ZoneId>,
}

impl Fetcher<'_> {
    /// Downloads what the catalog says is missing, `concurrency` at a time.
    pub async fn run(
        &self,
        concurrency: usize,
        progress: &(dyn Fn(u64, u64, Option<u64>, Option<u64>) + Sync),
    ) -> Result<FetchReport> {
        let inner = self.inner;
        let account = self.account;
        let mut report = FetchReport::default();
        let mut seen = std::collections::HashSet::new();
        let mut total = 0u64;
        let mut total_bytes = 0u64;
        loop {
            let now = icv_catalog::time::now_ms();
            let tasks: Vec<DriveDownloadTask> = inner
                .db(move |c| {
                    c.writer()?.keep_same_drive_contents(account)?;
                    c.reader()?.drive_download_queue(account, now, QUEUE_BATCH)
                })
                .await?
                .into_iter()
                .filter(|t| seen.insert(t.item))
                .collect();
            if tasks.is_empty() {
                break;
            }
            total += tasks.len() as u64;
            total_bytes += tasks
                .iter()
                .map(|t| u64::try_from(t.size.unwrap_or(0)).unwrap_or(0))
                .sum::<u64>();
            progress(
                report.downloaded,
                report.bytes,
                Some(total),
                Some(total_bytes),
            );
            self.lookup_missing(&tasks).await?;
            let mut consecutive = 0u32;
            for chunk in tasks.chunks(concurrency.max(1)) {
                if self.api.cancel.is_cancelled() {
                    return Err(EngineError::Cancelled);
                }
                let results =
                    futures_join(chunk.iter().map(|t| self.one(t)).collect::<Vec<_>>()).await;
                for (task, r) in chunk.iter().zip(results) {
                    match r {
                        Ok((bytes, resumed)) => {
                            consecutive = 0;
                            report.downloaded += 1;
                            report.bytes += bytes;
                            if resumed {
                                report.resumed += 1;
                            }
                            if task.current.is_some() {
                                report.updated += 1;
                            }
                        }
                        Err(EngineError::Cancelled) => return Err(EngineError::Cancelled),
                        Err(
                            e @ (EngineError::NeedsReauth
                            | EngineError::SessionRejected
                            | EngineError::Throttled { .. }),
                        ) => return Err(e),
                        Err(e) => {
                            consecutive += 1;
                            report.failed += 1;
                            tracing::warn!(account = account.get(), error = %e, "a file of iCloud Drive was not downloaded");
                            if consecutive >= inner.config.max_consecutive_failures {
                                return Err(EngineError::Paused(consecutive));
                            }
                        }
                    }
                    progress(
                        report.downloaded,
                        report.bytes,
                        Some(total),
                        Some(total_bytes),
                    );
                }
            }
        }
        Ok(report)
    }

    /// Looks up fresh URLs for tasks the run's pages did not bring.
    async fn lookup_missing(&self, tasks: &[DriveDownloadTask]) -> Result<()> {
        let mut by_zone: HashMap<DriveZoneId, Vec<String>> = HashMap::new();
        for t in tasks {
            if t.size.unwrap_or(0) > 0 && self.urls.get(t.zone, &t.doc, false).is_none() {
                by_zone
                    .entry(t.zone)
                    .or_default()
                    .push(RecordKind::Content.record_name(&t.doc));
            }
        }
        let batch = self.inner.config.lookup_batch.max(1);
        for (zone, names) in by_zone {
            let Some(zid) = self.zones.get(&zone) else {
                continue;
            };
            for chunk in names.chunks(batch) {
                let records = self
                    .api
                    .call_records(|c| {
                        let zid = zid.clone();
                        let names: Vec<String> = chunk.to_vec();
                        Box::pin(async move {
                            let refs: Vec<&str> = names.iter().map(String::as_str).collect();
                            c.lookup(Database::Private, &zid, &refs).await
                        })
                    })
                    .await?;
                for r in &records {
                    self.urls.add(zone, r);
                }
            }
        }
        Ok(())
    }

    /// One file: downloaded (or made, when empty), checked, put in place
    /// and recorded. Returns its bytes and whether it resumed.
    async fn one(&self, task: &DriveDownloadTask) -> Result<(u64, bool)> {
        let attempts = self.inner.config.attempts_per_run.max(1);
        let mut resume = task.partial.clone();
        let mut last = String::new();
        let mut looked_up = false;
        for attempt in 0..attempts {
            if self.api.cancel.is_cancelled() {
                return Err(EngineError::Cancelled);
            }
            match self.try_once(task, &mut resume).await {
                Ok(done) => return Ok(done),
                Err(Fail::Fatal(e)) => return Err(e),
                Err(Fail::UrlExpired) if !looked_up => {
                    looked_up = true;
                    self.urls.forget(task.zone, &task.doc);
                    self.lookup_missing(std::slice::from_ref(task)).await?;
                    last = "the download URL had expired".into();
                }
                Err(Fail::UrlExpired) => {
                    last = "no download URL".into();
                    break;
                }
                Err(Fail::Bad(why)) => {
                    resume = None;
                    last = why;
                    break;
                }
                Err(Fail::Transient(why)) => {
                    last = why;
                    if attempt + 1 < attempts {
                        tokio::time::sleep(Duration::from_millis(200 << attempt.min(4))).await;
                    }
                }
            }
        }
        // Not this run: recorded for a later one.
        let t = task.clone();
        let msg = last.clone();
        let partial = resume.clone();
        let policy = self.inner.config.retry;
        let account = self.account;
        let run = self.run;
        let now = icv_catalog::time::now_ms();
        self.inner
            .db(move |c| {
                let mut w = c.writer()?;
                w.record_drive_failure(
                    &t,
                    &msg,
                    true,
                    partial.as_ref().map(|(p, b)| (p.as_str(), *b)),
                    &policy,
                    now,
                )?;
                w.record_sync_failure_named(Some(run), account, "files", &t.name, &msg, true, now)
            })
            .await?;
        Err(EngineError::Invalid(format!("{}: {last}", task.name)))
    }

    async fn try_once(
        &self,
        task: &DriveDownloadTask,
        resume: &mut Option<(String, i64)>,
    ) -> std::result::Result<(u64, bool), Fail> {
        let root = &self.root;
        let size = u64::try_from(task.size.unwrap_or(0)).unwrap_or(0);
        let checksum = task.checksum.as_deref().and_then(FileChecksum::parse);
        let work = fsx::ensure_dir(root, Path::new(WORK_DIR).join("partial").as_path())
            .map_err(|e| Fail::Transient(format!("cannot create the work folder: {e}")))?;
        let partial_rel = format!("{WORK_DIR}/partial/drive-{}.part", task.item.get());
        let partial = work.join(format!("drive-{}.part", task.item.get()));
        let mut sha = Sha256::new();
        let mut verifier = checksum.as_ref().and_then(FileChecksum::verifier);
        let mut resumed = false;
        let mut out = OpenOptions::new()
            .create(true)
            .read(true)
            .write(true)
            .truncate(false)
            .open(&partial)
            .map_err(|e| Fail::Transient(format!("cannot open the partial file: {e}")))?;
        let mut written = 0u64;
        if size > 0 {
            // Resume what was recorded (and is really there).
            if let Some((p, bytes)) = resume.clone()
                && p == partial_rel
                && let Ok(bytes) = u64::try_from(bytes)
                && bytes > 0
                && bytes <= size
                && out.metadata().map(|m| m.len()).unwrap_or(0) >= bytes
            {
                out.set_len(bytes).map_err(io)?;
                out.seek(SeekFrom::Start(0)).map_err(io)?;
                let mut buf = vec![0u8; 256 * 1024];
                let mut left = bytes;
                while left > 0 {
                    let want = usize::try_from(left.min(buf.len() as u64)).unwrap_or(buf.len());
                    let n = out.read(&mut buf[..want]).map_err(io)?;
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
                    written = bytes;
                } else {
                    sha = Sha256::new();
                    verifier = checksum.as_ref().and_then(FileChecksum::verifier);
                }
            }
            if written == 0 {
                out.set_len(0).map_err(io)?;
            }
            out.seek(SeekFrom::Start(written)).map_err(io)?;
            if written < size {
                let url = match self.urls.get(task.zone, &task.doc, false) {
                    Some(u) => u,
                    None => return Err(Fail::UrlExpired),
                };
                // Downloads at a time over all accounts, photos and files.
                let _global = tokio::select! {
                    p = self.inner.global_downloads.clone().acquire_owned() => {
                        p.map_err(|_| Fail::Fatal(EngineError::Cancelled))?
                    }
                    () = self.api.cancel.cancelled() => {
                        return Err(Fail::Fatal(EngineError::Cancelled));
                    }
                };
                let permit = self.api.permit().await.map_err(Fail::Fatal)?;
                let range = (written > 0).then(|| ByteRange::from(written));
                let records = self
                    .api
                    .drive_records
                    .as_ref()
                    .ok_or(Fail::Fatal(EngineError::Drive(DriveError::NoService)))?;
                let mut dl = match records.download(&url, range).await {
                    Ok(d) => d,
                    Err(e) => return Err(self.classify(e, resume)),
                };
                if written > 0 && dl.offset == 0 {
                    // The whole file came back: start over.
                    written = 0;
                    sha = Sha256::new();
                    verifier = checksum.as_ref().and_then(FileChecksum::verifier);
                    out.set_len(0).map_err(io)?;
                    out.seek(SeekFrom::Start(0)).map_err(io)?;
                } else if written > 0 {
                    resumed = true;
                }
                if let Some(t) = dl.total_size
                    && t != size
                {
                    return Err(Fail::Bad(format!(
                        "iCloud serves {t} bytes but the record says {size}"
                    )));
                }
                let mut since = 0u64;
                loop {
                    if self.api.cancel.is_cancelled() {
                        drop(permit);
                        self.keep_partial(&out, &partial_rel, written, resume).await;
                        return Err(Fail::Fatal(EngineError::Cancelled));
                    }
                    let chunk = match dl.chunk().await {
                        Ok(Some(c)) => c,
                        Ok(None) => break,
                        Err(e) => {
                            drop(permit);
                            self.keep_partial(&out, &partial_rel, written, resume).await;
                            return Err(Fail::Transient(format!("the transfer broke off: {e}")));
                        }
                    };
                    out.write_all(&chunk).map_err(io)?;
                    sha.update(&chunk);
                    if let Some(v) = verifier.as_mut() {
                        v.update(&chunk);
                    }
                    written += chunk.len() as u64;
                    since += chunk.len() as u64;
                    self.api
                        .counter
                        .bytes
                        .fetch_add(chunk.len() as u64, std::sync::atomic::Ordering::Relaxed);
                    if written > size {
                        drop(permit);
                        let _ = fsx::remove_if_exists(&partial);
                        *resume = None;
                        return Err(Fail::Bad("more bytes than the file has".into()));
                    }
                    if since >= self.inner.config.checkpoint_bytes {
                        since = 0;
                        self.keep_partial(&out, &partial_rel, written, resume).await;
                    }
                }
                drop(permit);
                if written < size {
                    self.keep_partial(&out, &partial_rel, written, resume).await;
                    return Err(Fail::Transient(format!("got {written} of {size} bytes")));
                }
            }
        }
        if self.inner.config.fsync {
            out.sync_all().map_err(io)?;
        }
        drop(out);
        let checksum_ok = verifier.map(icv_icloud::photos::ChecksumVerifier::finish);
        if checksum_ok == Some(false) {
            let _ = fsx::remove_if_exists(&partial);
            *resume = None;
            return Err(Fail::Bad(
                "the file does not match iCloud's checksum".into(),
            ));
        }
        let digest = sha.finalize().to_vec();
        if let Some(m) = task.mtime_ms
            && let Ok(f) = File::options().write(true).open(&partial)
        {
            let t =
                std::time::UNIX_EPOCH + Duration::from_millis(u64::try_from(m.max(0)).unwrap_or(0));
            let _ = f.set_modified(t);
        }
        let (local, previous) = self.place(task, &partial, &digest)?;
        *resume = None;
        let account = self.account;
        let run = self.run;
        let t = task.clone();
        let now = icv_catalog::time::now_ms();
        self.inner
            .db(move |c| {
                c.writer()?.record_drive_download(
                    account,
                    &DriveDownloaded {
                        item: t.item,
                        content_tag: t.content_tag.as_deref(),
                        size: i64::try_from(written).unwrap_or(i64::MAX),
                        checksum: t.checksum.as_deref(),
                        mtime_ms: t.mtime_ms,
                        local_path: &local,
                        sha256: &digest,
                        checksum_ok: checksum_ok.or((written == 0).then_some(true)),
                        previous_path: previous.as_deref(),
                        keep_days: KEEP_DAYS,
                    },
                    Some(run),
                    now,
                )?;
                c.writer()?
                    .resolve_sync_failures_named(account, "files", &t.name, now)
            })
            .await
            .map_err(Fail::Fatal)?;
        self.apple_thumb(task).await;
        Ok((written, resumed))
    }

    /// Apple's preview image of a downloaded file, into the cache (once per
    /// preview; failures only leave it out).
    async fn apple_thumb(&self, task: &DriveDownloadTask) {
        let Some(checksum) = &task.thumb_checksum else {
            return;
        };
        let rel = super::apple_thumb_path(self.account, task.item, checksum);
        let cache = self.inner.config.cache_dir.clone();
        if cache.join(&rel).is_file() {
            return;
        }
        let Some(url) = self.urls.get(task.zone, &task.doc, true) else {
            return;
        };
        let Some(records) = self.api.drive_records.as_ref() else {
            return;
        };
        let Ok(permit) = self.api.permit().await else {
            return;
        };
        let mut bytes = Vec::new();
        let ok = match records.download(&url, None).await {
            Ok(mut dl) => loop {
                match dl.chunk().await {
                    Ok(Some(c)) => {
                        bytes.extend_from_slice(&c);
                        if bytes.len() > 16 << 20 {
                            break false;
                        }
                    }
                    Ok(None) => break true,
                    Err(_) => break false,
                }
            },
            Err(_) => false,
        };
        drop(permit);
        if !ok || bytes.is_empty() {
            return;
        }
        let parent = Path::new(&rel).parent().unwrap_or(Path::new(""));
        let Ok(dir) = fsx::ensure_dir(&cache, parent) else {
            return;
        };
        let tmp = dir.join(format!(".{}.tmp", task.item.get()));
        if std::fs::write(&tmp, &bytes).is_ok() {
            let _ = std::fs::rename(&tmp, cache.join(&rel));
        }
    }

    /// Records how far a download got, to resume it later.
    async fn keep_partial(
        &self,
        out: &File,
        partial_rel: &str,
        written: u64,
        resume: &mut Option<(String, i64)>,
    ) {
        if written == 0 {
            return;
        }
        if self.inner.config.fsync {
            let _ = out.sync_data();
        }
        *resume = Some((partial_rel.to_owned(), i64::try_from(written).unwrap_or(0)));
    }

    fn classify(&self, e: DriveError, resume: &mut Option<(String, i64)>) -> Fail {
        match e {
            DriveError::UrlExpired
            | DriveError::Server {
                status: 400 | 403 | 404 | 410,
                ..
            } => Fail::UrlExpired,
            DriveError::Server { status: 416, .. } => {
                *resume = None;
                Fail::Transient("the server refused to resume; starting over".into())
            }
            DriveError::Throttled { retry_after, .. } => match self.api.on_throttle(retry_after) {
                Ok(()) => Fail::Transient("throttled".into()),
                Err(e) => Fail::Fatal(e),
            },
            DriveError::Server { status, .. } if status >= 500 => {
                Fail::Transient(format!("the download host answered {status}"))
            }
            other => Fail::Transient(other.to_string()),
        }
    }

    /// Puts a finished download at the item's path. The content on the NAS
    /// before (an earlier version) moves to `.icloud-vault/versions/`.
    /// Something else at the path keeps its place: the file then gets a
    /// name of its own. Returns the path used and where the earlier content
    /// went.
    fn place(
        &self,
        task: &DriveDownloadTask,
        partial: &Path,
        digest: &[u8],
    ) -> std::result::Result<(String, Option<String>), Fail> {
        let root = &self.root;
        let mut rel = task.local_path.clone();
        if let Some(parent) = Path::new(&rel).parent()
            && !parent.as_os_str().is_empty()
        {
            fsx::ensure_dir(root, parent).map_err(|e| Fail::Transient(e.to_string()))?;
        }
        let mut previous = None;
        if let Some((_, current)) = &task.current
            && let Ok(old) = fsx::check_no_links(root, current)
            && fsx::exists(&old).unwrap_or(false)
        {
            let stamp = icv_catalog::time::now_ms();
            let name = current.rsplit('/').next().unwrap_or("file");
            let vrel = format!("{WORK_DIR}/versions/{}/{stamp}-{name}", task.item.get());
            let vdir = fsx::ensure_dir(
                root,
                Path::new(WORK_DIR)
                    .join("versions")
                    .join(task.item.get().to_string())
                    .as_path(),
            )
            .map_err(|e| Fail::Transient(e.to_string()))?;
            std::fs::rename(&old, vdir.join(format!("{stamp}-{name}")))
                .map_err(|e| Fail::Transient(format!("cannot keep the earlier version: {e}")))?;
            previous = Some(vrel);
        }
        for n in 0..50u32 {
            let target = fsx::join_relative(root, &rel).map_err(|e| Fail::Bad(e.to_string()))?;
            match fsx::place(partial, &target, false) {
                Ok(fsx::Placed::Done) => {
                    if self.inner.config.fsync
                        && let Some(dir) = target.parent()
                    {
                        let _ = fsx::sync_dir(dir);
                    }
                    return Ok((rel, previous));
                }
                Ok(fsx::Placed::Exists) => {
                    // The same content already there (a run killed after
                    // placing it): take it.
                    if let Ok((_, sha, _)) = crate::download::hash_file(&target, None)
                        && sha == digest
                    {
                        let _ = fsx::remove_if_exists(partial);
                        return Ok((rel, previous));
                    }
                    rel = crate::layout::collision_name(
                        &task.local_path,
                        &format!("{}/{}", task.zone_name, task.doc),
                        n,
                    );
                }
                Err(e) => {
                    return Err(Fail::Transient(format!(
                        "cannot put the file in place: {e}"
                    )));
                }
            }
        }
        Err(Fail::Bad("no free name for the file".into()))
    }
}

/// Runs futures together and returns their results in order.
async fn futures_join<F: std::future::Future>(futs: Vec<F>) -> Vec<F::Output> {
    let mut out = Vec::with_capacity(futs.len());
    let mut pinned: Vec<std::pin::Pin<Box<F>>> = futs.into_iter().map(Box::pin).collect();
    let mut done: Vec<Option<F::Output>> = (0..pinned.len()).map(|_| None).collect();
    std::future::poll_fn(|cx| {
        let mut pending = false;
        for (i, f) in pinned.iter_mut().enumerate() {
            if done[i].is_none() {
                match f.as_mut().poll(cx) {
                    std::task::Poll::Ready(v) => done[i] = Some(v),
                    std::task::Poll::Pending => pending = true,
                }
            }
        }
        if pending {
            std::task::Poll::Pending
        } else {
            std::task::Poll::Ready(())
        }
    })
    .await;
    for d in done {
        out.extend(d);
    }
    out
}

fn io(e: std::io::Error) -> Fail {
    Fail::Transient(format!("the file system: {e}"))
}
