//! A sync run of one account: check the session, find the libraries, take
//! in their changes (or list them in full), download, then decide about
//! the deletions it found.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::{Duration, Instant};

use icv_catalog::{
    Account, AccountId, ApplyStats, ChangeBatch, CkDatabase, Destination, EnumerationCoverage,
    Library, LibraryId, LibraryKind, RecordChange, RunCause, RunKind, RunStatus, SyncRunId,
    ZoneInput,
};
use icv_icloud::photos::{Database, PhotosError, ZoneCursor, ZoneId, ZoneKind};
use icv_icloud::{AuthClient, AuthError, SessionState};
use serde::Serialize;
use tokio::sync::watch;

use crate::api::{Api, ApiLimits, RequestCounter, RequestCounts};
use crate::config::AccountSettings;
use crate::deletions::{self, DeletionReport};
use crate::download::{DownloadReport, Downloader, FilterState, UrlCache};
use crate::error::{EngineError, Result};
use crate::hooks::{HookPoint, reach};
use crate::layout::FileFacts;
use crate::mapping::{EXTRACT_VERSION, Mapped, map_record};
use crate::progress::{Cancel, Counters, EngineEvent, Phase};
pub use crate::shared::SharedAlbumsReport;
use crate::{Engine, Inner};

/// The code of a run that stopped because the session ended (the account
/// needs someone to sign in to Apple again).
pub const SESSION_EXPIRED: &str = "account.session_expired";

/// What kind of run is asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SyncMode {
    /// Changes since the last run; a full listing where none was made yet,
    /// where the change token was refused, or when the periodic one is due.
    Auto,
    /// A full listing of every library, compared with the catalog.
    Full,
    /// Lists what a sync would do without writing anything.
    DryRun,
}

/// A request for a sync.
#[derive(Debug, Clone)]
pub struct SyncRequest {
    pub cause: RunCause,
    pub mode: SyncMode,
    /// Download files (otherwise only the catalog is brought up to date).
    pub download: bool,
    pub cancel: Option<Cancel>,
    /// Who asked for it (a manual run from the website).
    pub started_by: Option<icv_catalog::UserId>,
}

impl SyncRequest {
    pub fn new(mode: SyncMode) -> Self {
        Self {
            cause: RunCause::Manual,
            mode,
            download: true,
            cancel: None,
            started_by: None,
        }
    }
}

/// How one library was read.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum WalkKind {
    Incremental,
    Full,
    /// A full listing that an earlier run left unfinished, continued.
    Resumed,
    /// The database said the zone did not change.
    Unchanged,
    DryRun,
}

/// One library's part of a run.
#[derive(Debug, Clone, Serialize)]
pub struct LibraryReport {
    pub library: LibraryId,
    pub kind: LibraryKind,
    pub database: CkDatabase,
    pub walk: WalkKind,
    /// The change token was refused and the library was listed in full.
    pub token_rejected: bool,
    pub pages: u64,
    pub records: u64,
    /// Records of types the copy does not keep.
    pub ignored: u64,
    pub apply: ApplyStats,
    /// Album relations iCloud dropped that were removed at the end of the
    /// run (their photo is still in iCloud), and albums deleted in iCloud
    /// that no longer hold any photo living only here.
    pub relations_removed: usize,
    pub albums_removed: usize,
}

/// What a dry run would do.
#[derive(Debug, Clone, Default, Serialize)]
pub struct DryRunPlan {
    pub records: u64,
    pub assets_new: u64,
    pub assets_changed: u64,
    pub assets_unchanged: u64,
    /// New items that arrive already in Recently Deleted or deleted (those
    /// deleted for good are not taken in).
    pub new_in_deleted_states: u64,
    /// Items here that would leave iCloud (they stay here).
    pub leaving_icloud: u64,
    pub files_to_download: u64,
    pub bytes_to_download: u64,
    /// Files already waiting in the queue.
    pub already_pending: i64,
    /// Where a few new originals would go (relative paths).
    pub sample_paths: Vec<String>,
}

/// What a run did.
#[derive(Debug, Clone, Serialize)]
pub struct SyncReport {
    pub account: AccountId,
    pub run: Option<SyncRunId>,
    pub status: RunStatus,
    pub error: Option<String>,
    pub libraries: Vec<LibraryReport>,
    pub downloads: DownloadReport,
    pub deletions: DeletionReport,
    pub requests: RequestCounts,
    pub dry_run: Option<DryRunPlan>,
    /// The media work planned after the sync (when the engine has media
    /// processing); the jobs run separately.
    pub media: Option<crate::media::MediaReport>,
    /// Planning the media work failed (recorded with the run's failures;
    /// the sync itself succeeded and the next run plans again).
    pub media_error: Option<String>,
    /// The backup of iCloud Drive (when the account has it on).
    pub files: Option<crate::drive::FilesReport>,
    /// The shared albums (when the account syncs them). Not in the run's
    /// saved counts: those reach integrations, shared albums never do.
    pub shared_albums: Option<SharedAlbumsReport>,
    /// The files phase failed (recorded with the run's failures; the
    /// photos' part succeeded).
    pub files_error: Option<String>,
    pub elapsed_ms: u64,
}

impl SyncReport {
    pub fn totals(&self) -> ApplyStats {
        let mut t = ApplyStats::default();
        for l in &self.libraries {
            let a = &l.apply;
            t.assets_new += a.assets_new;
            t.assets_changed += a.assets_changed;
            t.assets_unchanged += a.assets_unchanged;
            t.assets_trashed += a.assets_trashed;
            t.assets_restored += a.assets_restored;
            t.assets_gone += a.assets_gone;
            t.masters += a.masters;
            t.albums += a.albums;
            t.memberships += a.memberships;
            t.people += a.people;
            t.face_crops += a.face_crops;
            t.gone_unknown += a.gone_unknown;
            t.assets_skipped_gone += a.assets_skipped_gone;
            t.purged_skipped += a.purged_skipped;
            t.events += a.events;
        }
        t
    }
}

pub(crate) fn add_stats(t: &mut ApplyStats, a: &ApplyStats) {
    t.assets_new += a.assets_new;
    t.assets_changed += a.assets_changed;
    t.assets_unchanged += a.assets_unchanged;
    t.assets_trashed += a.assets_trashed;
    t.assets_restored += a.assets_restored;
    t.assets_gone += a.assets_gone;
    t.masters += a.masters;
    t.albums += a.albums;
    t.memberships += a.memberships;
    t.people += a.people;
    t.face_crops += a.face_crops;
    t.gone_unknown += a.gone_unknown;
    t.assets_skipped_gone += a.assets_skipped_gone;
    t.purged_skipped += a.purged_skipped;
    t.events += a.events;
}

fn database_of(db: CkDatabase) -> Database {
    match db {
        CkDatabase::Private => Database::Private,
        CkDatabase::Shared => Database::Shared,
    }
}

fn ck_of(db: Database) -> CkDatabase {
    match db {
        Database::Private => CkDatabase::Private,
        Database::Shared => CkDatabase::Shared,
    }
}

/// What [`Engine::discover`] found.
struct Discovered {
    libraries: Vec<(Library, ZoneId)>,
    /// Shared albums of the newer kind.
    collections: Vec<(Library, ZoneId)>,
    /// The databases whose zones were listed.
    listed: HashSet<CkDatabase>,
}

/// Whether a run takes in the account's shared albums: they are on and the
/// account has its account folder (their files go to its
/// `shared-albums/`).
pub(crate) fn shares_albums(acct: &Account) -> bool {
    acct.shared_albums && acct.base_dir.is_some()
}

struct Body {
    libraries: Vec<LibraryReport>,
    shared_albums: Option<SharedAlbumsReport>,
    downloads: DownloadReport,
    deletions: DeletionReport,
    dry_run: Option<DryRunPlan>,
    media: Option<crate::media::MediaReport>,
    media_error: Option<String>,
    files: Option<crate::drive::FilesReport>,
    files_error: Option<String>,
}

pub(crate) enum Walk {
    Incremental(Option<String>),
    Full,
    Resume {
        generation: i64,
        token: Option<String>,
    },
    Unchanged,
    DryRun(Option<String>),
}

impl Engine {
    /// Runs one sync of an account. Only one runs per account at a time
    /// (in this process, and across processes through the catalog).
    pub async fn sync_account(&self, account: AccountId, req: SyncRequest) -> Result<SyncReport> {
        // The run's own token: the caller's request reaches it, but a run
        // that stops itself (an error in its downloads) stops only itself,
        // not the other runs sharing the caller's token.
        let cancel = Cancel::new();
        let _forward = req.cancel.clone().map(|outer| {
            let inner = cancel.clone();
            AbortOnDrop(tokio::spawn(async move {
                outer.cancelled().await;
                inner.cancel();
            }))
        });
        let active = self.activate(account, cancel.clone())?;
        let paused = active.paused.clone();
        let requests = active.requests.clone();
        let started = Instant::now();
        let inner = self.inner.clone();
        let acct = inner
            .db(move |c| c.reader()?.account(account))
            .await?
            .ok_or_else(|| EngineError::Invalid("no such account".into()))?;
        let settings = AccountSettings::of(&acct)?;
        // Its folders may be changing: it waits for the move.
        if inner
            .db(|c| c.reader()?.accounts_moving_folders())
            .await?
            .contains(&account)
        {
            return Err(EngineError::FolderMoving);
        }
        inner
            .config
            .check_backup_dir(std::path::Path::new(&acct.backup_dir))?;
        if !acct.enabled && req.cause == RunCause::Schedule {
            return Err(EngineError::Invalid("the account is disabled".into()));
        }
        let libraries = inner.db(move |c| c.reader()?.libraries(account)).await?;
        let kind = match req.mode {
            SyncMode::DryRun => RunKind::DryRun,
            SyncMode::Full => RunKind::Full,
            SyncMode::Auto
                if libraries.is_empty()
                    || libraries.iter().any(|l| {
                        l.removed_at.is_none()
                            && (l.sync_token.is_none() || self.reconcile_due(l, &acct, &settings))
                    }) =>
            {
                RunKind::Full
            }
            SyncMode::Auto => RunKind::Incremental,
        };
        let cause = req.cause;
        let started_by = req.started_by;
        let now = icv_catalog::time::now_ms();
        let run = match inner
            .db(move |c| {
                c.writer()?
                    .start_sync_run_by(account, kind, cause, started_by, now)
            })
            .await
        {
            Ok(r) => r,
            Err(EngineError::Catalog(icv_catalog::Error::Conflict(_))) => {
                return Err(EngineError::Busy);
            }
            Err(e) => return Err(e),
        };
        self.emit(EngineEvent::SyncStarted { account, run });
        tracing::info!(
            account = account.get(),
            run = run.get(),
            kind = kind.as_str(),
            "sync started"
        );

        let counter = Arc::new(RequestCounter::default());
        // The store may read files or the catalog: off the runtime.
        let loaded = {
            let sessions = inner.sessions.clone();
            tokio::task::spawn_blocking(move || sessions.load(account))
                .await
                .map_err(|e| EngineError::Task(e.to_string()))
                .and_then(|r| r)
        };
        let (body, state) = match loaded {
            Ok(Some(state)) => {
                self.run_account(
                    &acct,
                    &settings,
                    run,
                    &req,
                    (cancel, paused, requests),
                    state,
                    counter.clone(),
                )
                .await
            }
            Ok(None) => (Err(EngineError::NoSession), None),
            Err(e) => (Err(e), None),
        };
        // The session is saved whatever happened: Apple renews cookies.
        if let Some(state) = state {
            let sessions = inner.sessions.clone();
            let saved = tokio::task::spawn_blocking(move || sessions.save(account, &state))
                .await
                .map_err(|e| EngineError::Task(e.to_string()))
                .and_then(|r| r);
            if let Err(e) = saved {
                tracing::error!(error = %e, "cannot save the session");
            }
        }
        let requests = counter.snapshot();
        let elapsed_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
        let needs_reauth = matches!(body, Err(EngineError::NeedsReauth | EngineError::NoSession));
        let (status, error, code, body) = match body {
            Ok(b) => (RunStatus::Succeeded, None, None, Some(b)),
            Err(EngineError::Cancelled) => (
                RunStatus::Cancelled,
                Some("cancelled".to_owned()),
                None,
                None,
            ),
            Err(e) => {
                tracing::warn!(error = %e, "sync failed");
                let code = e.code();
                (RunStatus::Failed, Some(e.to_string()), Some(code), None)
            }
        };
        let mut report = SyncReport {
            account,
            run: Some(run),
            status,
            error: error.clone(),
            libraries: Vec::new(),
            downloads: DownloadReport::default(),
            deletions: DeletionReport::default(),
            requests,
            dry_run: None,
            media: None,
            media_error: None,
            files: None,
            files_error: None,
            shared_albums: None,
            elapsed_ms,
        };
        if let Some(b) = body {
            report.libraries = b.libraries;
            report.downloads = b.downloads;
            report.deletions = b.deletions;
            report.dry_run = b.dry_run;
            report.media = b.media;
            report.media_error = b.media_error;
            report.files = b.files;
            report.files_error = b.files_error;
            report.shared_albums = b.shared_albums;
        }
        if needs_reauth {
            let now = icv_catalog::time::now_ms();
            let detail = error.clone();
            inner
                .db(move |c| {
                    c.writer()?.set_account_state(
                        account,
                        icv_catalog::AccountStatus::NeedsReauth,
                        Some(SESSION_EXPIRED),
                        &serde_json::json!({ "expiredAt": now }),
                        detail.as_deref(),
                        now,
                    )
                })
                .await?;
            self.emit(EngineEvent::NeedsReauth { account });
        }
        let counts = serde_json::json!({
            "apply": report.totals(),
            "downloads": report.downloads,
            "deletions": report.deletions,
            "requests": report.requests.total,
            "bytes": report.requests.bytes_downloaded,
            "dry_run": report.dry_run,
            "files": report.files.as_ref().map(|f| serde_json::json!({
                "added": f.apply.added,
                "updated": f.downloads.updated,
                "left_icloud": f.apply.left_icloud,
                "failed": f.downloads.failed,
                "downloaded": f.downloads.downloaded,
                "unavailable": f.unavailable,
            })),
        });
        let now = icv_catalog::time::now_ms();
        let e2 = error.clone();
        inner
            .db(move |c| {
                let failure = match (&e2, &code) {
                    (Some(detail), Some((code, args))) => Some(icv_catalog::RunError {
                        code,
                        args: args.clone(),
                        detail,
                    }),
                    _ => None,
                };
                let plain = if failure.is_none() {
                    e2.as_deref()
                } else {
                    None
                };
                let mut w = c.writer()?;
                match &failure {
                    Some(f) => w.finish_sync_run_coded(run, status, &counts, Some(f), now),
                    None => w.finish_sync_run(run, status, &counts, plain, now),
                }
            })
            .await?;
        self.emit(EngineEvent::SyncFinished {
            account,
            run,
            ok: status == RunStatus::Succeeded,
            error,
        });
        tracing::info!(
            account = account.get(),
            run = run.get(),
            status = status.as_str(),
            requests = report.requests.total,
            elapsed_ms,
            "sync finished"
        );
        Ok(report)
    }

    pub(crate) fn reconcile_due(&self, lib: &Library, acct: &Account, s: &AccountSettings) -> bool {
        let now = icv_catalog::time::now_ms();
        let interval = s
            .options
            .reconcile_days
            .map(|d| i64::from(d) * 86_400_000)
            .unwrap_or_else(|| {
                i64::try_from(self.inner.config.reconcile_interval.as_millis()).unwrap_or(i64::MAX)
            });
        let stale = i64::try_from(self.inner.config.stale_after.as_millis()).unwrap_or(i64::MAX);
        lib.full_sync_at.is_none_or(|t| now - t >= interval)
            || acct.last_success_at.is_some_and(|t| now - t >= stale)
    }

    #[allow(clippy::too_many_arguments)]
    async fn run_account(
        &self,
        acct: &Account,
        settings: &AccountSettings,
        run: SyncRunId,
        req: &SyncRequest,
        (cancel, paused, requests): (
            Cancel,
            watch::Receiver<bool>,
            Arc<std::sync::atomic::AtomicUsize>,
        ),
        state: SessionState,
        counter: Arc<RequestCounter>,
    ) -> (Result<Body>, Option<SessionState>) {
        let inner = &self.inner;
        let realm = inner.config.realm(acct);
        let mut auth = match AuthClient::new(realm, state) {
            Ok(a) => a.with_observer(counter.observer()),
            Err(e) => return (Err(e.into()), None),
        };
        self.progress(acct.id, run, Phase::Connecting, Counters::default());
        let login = match auth.validate().await {
            Ok(Some(l)) if l.is_trusted() => l,
            Ok(_) => return (Err(EngineError::NeedsReauth), Some(auth.state())),
            Err(AuthError::Throttled { retry_after }) => {
                return (
                    Err(EngineError::Throttled { retry_after }),
                    Some(auth.state()),
                );
            }
            Err(e) => return (Err(e.into()), Some(auth.state())),
        };
        let client = match auth.photos_client(&login) {
            Ok(c) => c.with_observer(counter.observer()),
            Err(e) => return (Err(e.into()), Some(auth.state())),
        };
        // iCloud Drive, when the account backs up its files and the login
        // offers it (an account without it is marked so by the phase).
        let account = acct.id;
        let files_on = inner
            .db(move |c| c.reader()?.files_config(account))
            .await
            .ok()
            .flatten()
            .is_some_and(|f| f.enabled);
        let drive = if files_on && req.mode != SyncMode::DryRun {
            match (auth.drive_client(&login), auth.drive_records_client(&login)) {
                (Ok(d), Ok(r)) => Some((
                    d.with_observer(counter.observer()),
                    r.with_observer(counter.observer()),
                )),
                _ => None,
            }
        } else {
            None
        };
        // The older kind of shared albums, when the account syncs them (it
        // needs its account folder for their files).
        let shared = if shares_albums(acct) && req.mode != SyncMode::DryRun {
            auth.shared_albums_client(&login)
                .ok()
                .map(|c| c.with_observer(counter.observer()))
        } else {
            None
        };
        let concurrency = settings
            .options
            .concurrency
            .unwrap_or(inner.config.account_concurrency)
            .clamp(1, inner.config.account_concurrency.max(1));
        let api = Arc::new(
            Api::new(
                client,
                auth,
                ApiLimits {
                    concurrency,
                    stop_on_throttle: inner.config.stop_on_throttle,
                    max_throttle_waits: inner.config.max_throttle_waits,
                    max_throttle_wait: inner.config.max_throttle_wait,
                },
                counter,
                cancel,
                paused,
            )
            .counting(requests)
            .with_drive(drive)
            .with_shared_albums(shared)
            .on_wait({
                let engine = self.clone();
                let account = acct.id;
                move |until| {
                    engine.emit(EngineEvent::Waiting {
                        account,
                        run,
                        until,
                    });
                }
            }),
        );
        let body = self.run_with_api(acct, settings, run, req, &api).await;
        let state = api.session_state().await;
        (body, Some(state))
    }

    async fn run_with_api(
        &self,
        acct: &Account,
        settings: &AccountSettings,
        run: SyncRunId,
        req: &SyncRequest,
        api: &Arc<Api>,
    ) -> Result<Body> {
        let inner = &self.inner;
        let account = acct.id;
        let dry = req.mode == SyncMode::DryRun;
        // Originals placed before their item's date was known (by an
        // earlier run, or by versions before 0.1.2) go to their dated
        // folders first.
        if !dry {
            let lock = self.planning_lock(account);
            let _planning = lock.lock().await;
            self.date_undated_quietly(acct, settings).await?;
        }
        self.progress(account, run, Phase::Listing, Counters::default());
        let found = self
            .discover(api, account, shares_albums(acct) && !dry)
            .await?;
        let libraries = found.libraries;

        // Which zones changed, per database.
        let mut changed: HashMap<CkDatabase, Option<HashSet<String>>> = HashMap::new();
        let mut db_tokens: Vec<(CkDatabase, Option<String>)> = Vec::new();
        let dbs: HashSet<CkDatabase> = libraries
            .iter()
            .chain(&found.collections)
            .map(|(l, _)| l.database)
            .collect();
        for db in dbs {
            let stored = inner
                .db(move |c| c.reader()?.database_token(account, db))
                .await?
                .filter(|t| !t.is_empty());
            let token = stored.clone().map(icv_icloud::photos::SyncToken::new);
            let database = database_of(db);
            let r = api
                .call(|c| {
                    let t = token.clone();
                    Box::pin(async move { c.database_changes(database, t.as_ref()).await })
                })
                .await;
            match r {
                Ok(ch) => {
                    let names: HashSet<String> = ch
                        .zones
                        .iter()
                        .map(|z| z.zone_id.zone_name.clone())
                        .collect();
                    changed.insert(db, (stored.is_some() && !ch.more_coming).then_some(names));
                    db_tokens.push((db, ch.sync_token.map(|t| t.as_str().to_owned())));
                }
                Err(EngineError::Photos(PhotosError::InvalidSyncToken { .. })) => {
                    // Refused: every zone counts as changed, and a fresh
                    // token is taken for the next run.
                    changed.insert(db, None);
                    let fresh = api
                        .call(|c| Box::pin(async move { c.database_changes(database, None).await }))
                        .await?;
                    db_tokens.push((db, fresh.sync_token.map(|t| t.as_str().to_owned())));
                }
                Err(e) => return Err(e),
            }
        }

        let urls = Arc::new(UrlCache::default());
        let (done_tx, done_rx) = watch::channel(false);
        let downloader = if !dry && req.download {
            let filter = FilterState::new(&settings.filters)?;
            let mut d = Downloader::new(
                inner.clone(),
                api.clone(),
                acct.clone(),
                settings.clone(),
                Some(run),
                urls.clone(),
                filter,
            );
            d.zones = libraries
                .iter()
                .chain(&found.collections)
                .map(|(l, z)| ((l.database, l.zone_name.clone()), z.clone()))
                .collect();
            Some(Arc::new(d))
        } else {
            None
        };
        let handle = downloader
            .as_ref()
            .map(|d| tokio::spawn(d.clone().run(done_rx)));
        let ticker = self.spawn_ticker(account, run, downloader.clone());
        // The media work of what lands is planned as the downloads go, so
        // that the website shows Apple's renditions without waiting for the
        // end of a sync that may take days.
        let planner =
            (downloader.is_some() && inner.media.is_some()).then(|| self.spawn_planner(account));

        let mut reports = Vec::new();
        let mut plan = dry.then(DryRunPlan::default);
        let mut walk_error = None;
        for (lib, zone) in &libraries {
            let walk = self.choose_walk(lib, acct, settings, req.mode, &changed);
            let r = self
                .walk_library(
                    api,
                    acct,
                    settings,
                    lib,
                    zone,
                    walk,
                    run,
                    &urls,
                    downloader.as_ref(),
                    plan.as_mut(),
                )
                .await;
            match r {
                Ok(rep) => reports.push(rep),
                Err(e) => {
                    walk_error = Some(e);
                    break;
                }
            }
        }
        // The shared albums, after the libraries: a problem with one album
        // is recorded with it; only a stop (session, throttling,
        // cancelling) stops the run.
        let mut shared_albums = None;
        if walk_error.is_none() && !dry && shares_albums(acct) {
            let mut rep = SharedAlbumsReport::default();
            match self
                .sync_shared_albums(
                    api,
                    acct,
                    settings,
                    run,
                    req.mode,
                    &urls,
                    downloader.as_ref(),
                    &changed,
                    &found.collections,
                    &found.listed,
                    &mut rep,
                )
                .await
            {
                Ok(()) => shared_albums = Some(rep),
                Err(e) => walk_error = Some(e),
            }
        } else if !dry && acct.shared_albums && acct.base_dir.is_none() {
            shared_albums = Some(SharedAlbumsReport {
                blocked: Some(crate::shared::NEEDS_ACCOUNT_FOLDER.to_owned()),
                ..SharedAlbumsReport::default()
            });
        }
        // A listing that failed stops the downloads first: the end of the
        // listing lets the originals of items not listed yet go, undated.
        if walk_error.is_some() {
            api.cancel.cancel();
        }
        let _ = done_tx.send(true);
        let dl_result = match handle {
            Some(h) => h.await.map_err(EngineError::from).and_then(|r| r),
            None => Ok(()),
        };
        ticker.abort();
        // No media planning from here on until the run's own at its end:
        // what follows moves and removes files.
        if let Some(p) = planner {
            p.finish().await;
        }
        let planning_lock = self.planning_lock(account);
        let planning = planning_lock.lock().await;
        if let Some(e) = walk_error {
            return Err(e);
        }
        dl_result?;
        if let Some(d) = &downloader {
            d.sweep_partials().await?;
        }
        // Items whose date came with this listing.
        if !dry {
            self.date_undated_quietly(acct, settings).await?;
        }

        if let Some(p) = plan.as_mut() {
            p.already_pending = inner
                .db(move |c| c.reader()?.download_counts(account))
                .await?
                .pending;
        }
        let mut deletions = DeletionReport::default();
        if !dry {
            // The listing is complete: the zones' database tokens can move on.
            for (db, token) in db_tokens {
                let now = icv_catalog::time::now_ms();
                inner
                    .db(move |c| {
                        c.writer()?
                            .set_database_token(account, db, token.as_deref(), now)
                    })
                    .await?;
            }
            // Every library was listed to the end: album relations iCloud
            // dropped can be judged now (kept while their photo is no longer
            // in iCloud; the NAS is the vault).
            for r in &mut reports {
                let library = r.library;
                let now = icv_catalog::time::now_ms();
                let (relations, albums) = inner
                    .db(move |c| c.writer()?.settle_relations(library, now))
                    .await?;
                r.relations_removed = relations;
                r.albums_removed = albums;
            }
            self.progress(account, run, Phase::Deletions, Counters::default());
            deletions = deletions::after_sync(self, acct, settings, Some(run)).await?;
            // Some of what the vault holds, confirmed again. A problem here
            // queues the file again and does not fail the sync.
            let cfg = &inner.config;
            let before = icv_catalog::time::now_ms()
                - i64::try_from(cfg.recheck_after.as_millis()).unwrap_or(i64::MAX);
            match self
                .recheck_stale(account, before, cfg.recheck_files, cfg.recheck_bytes)
                .await
            {
                Ok(r) if r.checked > 0 => tracing::info!(
                    account = account.get(),
                    checked = r.checked,
                    ok = r.ok,
                    requeued = r.requeued,
                    "files checked again"
                ),
                Ok(_) => {}
                Err(EngineError::Cancelled) => return Err(EngineError::Cancelled),
                Err(e) => {
                    tracing::warn!(account = account.get(), error = %e, "checking files again failed")
                }
            }
            // The avatars of named people. A problem here leaves them for
            // the next run and does not fail the sync; a stop stops it.
            match crate::faces::fetch_crops(inner, api, acct, &libraries).await {
                Ok(n) if n > 0 => {
                    tracing::info!(account = account.get(), crops = n, "face crops fetched");
                }
                Ok(_) => {}
                Err(
                    e @ (EngineError::Cancelled
                    | EngineError::NeedsReauth
                    | EngineError::SessionRejected
                    | EngineError::Throttled { .. }),
                ) => return Err(e),
                Err(e) => {
                    tracing::warn!(account = account.get(), error = %e, "fetching face crops failed");
                }
            }
        }
        // The backup of files, after the photos. A failure of its own is
        // recorded and does not fail the photos' part; a stop (session,
        // throttling, cancelling) stops the run as usual.
        let mut files = None;
        let mut files_error = None;
        if !dry {
            self.progress(account, run, Phase::Files, Counters::default());
            match self
                .sync_files(api, acct, run, req.mode == SyncMode::Full)
                .await
            {
                Ok(f) => {
                    let now = icv_catalog::time::now_ms();
                    inner
                        .db(move |c| {
                            c.writer()?
                                .resolve_sync_failures(account, "files_phase", now)
                        })
                        .await?;
                    files = f;
                }
                Err(
                    e @ (EngineError::Cancelled
                    | EngineError::NeedsReauth
                    | EngineError::SessionRejected
                    | EngineError::Throttled { .. }),
                ) => return Err(e),
                Err(e) => {
                    tracing::warn!(account = account.get(), error = %e, "backing up files failed");
                    let msg = e.to_string();
                    let m = msg.clone();
                    let now = icv_catalog::time::now_ms();
                    inner
                        .db(move |c| {
                            c.writer()?.record_sync_failure(
                                Some(run),
                                account,
                                "files_phase",
                                &m,
                                true,
                                now,
                            )
                        })
                        .await?;
                    files_error = Some(msg);
                }
            }
        }
        drop(planning);
        let downloads = downloader.map(|d| d.report()).unwrap_or_default();
        // Plan the media work of what landed; the jobs run on their own. A
        // failure here is recorded and does not fail the sync: the next run
        // plans again.
        let mut media_error = None;
        let media = if !dry && inner.media.is_some() {
            self.progress(account, run, Phase::Media, Counters::default());
            match self.plan_media(account).await {
                Ok(m) => {
                    let now = icv_catalog::time::now_ms();
                    inner
                        .db(move |c| c.writer()?.resolve_sync_failures(account, "media", now))
                        .await?;
                    Some(m)
                }
                Err(e) if matches!(e, EngineError::Cancelled) => return Err(e),
                Err(e) => {
                    tracing::warn!(account = account.get(), error = %e, "planning media work failed");
                    let msg = e.to_string();
                    let now = icv_catalog::time::now_ms();
                    let m = msg.clone();
                    inner
                        .db(move |c| {
                            c.writer()?.record_sync_failure(
                                Some(run),
                                account,
                                "media",
                                &m,
                                true,
                                now,
                            )
                        })
                        .await?;
                    media_error = Some(msg);
                    None
                }
            }
        } else {
            None
        };
        Ok(Body {
            libraries: reports,
            shared_albums,
            downloads,
            deletions,
            dry_run: plan,
            media,
            media_error,
            files,
            files_error,
        })
    }

    /// [`Engine::date_undated_files`], called with the account's planning
    /// lock held (media jobs name their input by its path). A failure is
    /// logged and leaves the files for the next run.
    async fn date_undated_quietly(&self, acct: &Account, settings: &AccountSettings) -> Result<()> {
        match self.date_undated_files(acct, settings).await {
            Ok(_) => Ok(()),
            Err(EngineError::Cancelled) => Err(EngineError::Cancelled),
            Err(e) => {
                tracing::warn!(account = acct.id.get(), error = %e, "cannot move files placed without a date");
                Ok(())
            }
        }
    }

    /// Lists the account's zones and records its photo libraries, and
    /// (with `shared`) its shared albums of the newer kind.
    async fn discover(&self, api: &Api, account: AccountId, shared: bool) -> Result<Discovered> {
        let inner = &self.inner;
        let mut out = Vec::new();
        let mut collections = Vec::new();
        let mut listed = HashSet::new();
        let mut seen: HashSet<(CkDatabase, String)> = HashSet::new();
        for database in [Database::Private, Database::Shared] {
            let zones = match api
                .call(|c| Box::pin(async move { c.list_zones(database).await }))
                .await
            {
                Ok(z) => z,
                // A database without zones may answer with an error rather
                // than an empty list; the private one must work.
                Err(EngineError::Photos(e))
                    if database == Database::Shared
                        && !e.is_session_problem()
                        && !e.is_throttling() =>
                {
                    tracing::warn!(error = %e, "cannot list the shared database");
                    continue;
                }
                Err(e) => return Err(e),
            };
            listed.insert(ck_of(database));
            for z in zones {
                let kind = match z.zone_id.kind() {
                    ZoneKind::PrimaryLibrary => LibraryKind::Primary,
                    ZoneKind::SharedLibrary => LibraryKind::Shared,
                    // A shared album of the newer kind: not a photo library
                    // (library queries fail in it), walked as an album.
                    ZoneKind::SharedCollection => {
                        if shared && !z.deleted {
                            let lib = self
                                .record_collection(account, ck_of(database), &z.zone_id)
                                .await?;
                            collections.push((lib, z.zone_id.clone()));
                        }
                        continue;
                    }
                    ZoneKind::Other => continue,
                };
                if z.deleted {
                    continue;
                }
                let db = ck_of(database);
                let zid = z.zone_id.clone();
                let name = zid.zone_name.clone();
                let owner = zid.owner_record_name.clone();
                let ztype = zid.zone_type.clone();
                let now = icv_catalog::time::now_ms();
                let id = inner
                    .db(move |c| {
                        c.writer()?.upsert_library(
                            account,
                            &ZoneInput {
                                database: db,
                                zone_name: &name,
                                zone_owner: owner.as_deref(),
                                zone_type: ztype.as_deref(),
                                kind,
                            },
                            now,
                        )
                    })
                    .await?;
                let lib = inner
                    .db(move |c| c.reader()?.library(id))
                    .await?
                    .ok_or_else(|| EngineError::Invalid("library vanished".into()))?;
                seen.insert((db, zid.zone_name.clone()));
                out.push((lib, zid));
            }
        }
        // Libraries no longer listed keep their photos. (Shared albums
        // that are not shared any more are marked by their own sync.)
        let known = inner.db(move |c| c.reader()?.libraries(account)).await?;
        for l in known {
            if l.removed_at.is_none()
                && !l.kind.is_shared_album()
                && !seen.contains(&(l.database, l.zone_name.clone()))
            {
                let (id, now) = (l.id, icv_catalog::time::now_ms());
                inner
                    .db(move |c| c.writer()?.mark_library_removed(id, now))
                    .await?;
            }
        }
        Ok(Discovered {
            libraries: out,
            collections,
            listed,
        })
    }

    pub(crate) fn choose_walk(
        &self,
        lib: &Library,
        acct: &Account,
        settings: &AccountSettings,
        mode: SyncMode,
        changed: &HashMap<CkDatabase, Option<HashSet<String>>>,
    ) -> Walk {
        let token = lib.sync_token.clone().filter(|t| !t.is_empty());
        match mode {
            SyncMode::DryRun => Walk::DryRun(token),
            SyncMode::Full => Walk::Full,
            SyncMode::Auto => {
                if lib.enumerating {
                    Walk::Resume {
                        generation: lib.enumeration,
                        token,
                    }
                } else if token.is_none() || self.reconcile_due(lib, acct, settings) {
                    Walk::Full
                } else if changed
                    .get(&lib.database)
                    .and_then(|c| c.as_ref())
                    .is_some_and(|names| !names.contains(&lib.zone_name))
                {
                    Walk::Unchanged
                } else {
                    Walk::Incremental(token)
                }
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) async fn walk_library(
        &self,
        api: &Api,
        acct: &Account,
        settings: &AccountSettings,
        lib: &Library,
        zone: &ZoneId,
        walk: Walk,
        run: SyncRunId,
        urls: &UrlCache,
        downloader: Option<&Arc<Downloader>>,
        plan: Option<&mut DryRunPlan>,
    ) -> Result<LibraryReport> {
        let inner = &self.inner;
        let library = lib.id;
        let mut report = LibraryReport {
            library,
            kind: lib.kind,
            database: lib.database,
            walk: WalkKind::Unchanged,
            token_rejected: false,
            pages: 0,
            records: 0,
            ignored: 0,
            apply: ApplyStats::default(),
            relations_removed: 0,
            albums_removed: 0,
        };
        let now = icv_catalog::time::now_ms();
        let (mut token, mut generation, kind) = match walk {
            Walk::Unchanged => return Ok(report),
            Walk::Incremental(t) => (t, None, WalkKind::Incremental),
            Walk::DryRun(t) => (t, None, WalkKind::DryRun),
            Walk::Resume { generation, token } => (token, Some(generation), WalkKind::Resumed),
            Walk::Full => {
                let g = inner
                    .db(move |c| c.writer()?.begin_enumeration(library, now))
                    .await?;
                (None, Some(g), WalkKind::Full)
            }
        };
        report.walk = kind;
        let database = database_of(lib.database);
        if let Some(plan) = plan {
            self.dry_walk(api, acct, settings, lib, zone, token, &mut report, plan)
                .await?;
            return Ok(report);
        }
        loop {
            match self
                .walk_pages(
                    api,
                    settings,
                    lib,
                    zone,
                    database,
                    token.clone(),
                    generation,
                    run,
                    urls,
                    downloader,
                    &mut report,
                )
                .await
            {
                Err(EngineError::Photos(PhotosError::InvalidSyncToken { .. }))
                    if generation.is_none() =>
                {
                    // The token was refused: list the library in full.
                    tracing::warn!(
                        library = library.get(),
                        "the change token was refused; listing in full"
                    );
                    report.token_rejected = true;
                    let now = icv_catalog::time::now_ms();
                    inner
                        .db(move |c| c.writer()?.reset_library_token(library, now))
                        .await?;
                    let g = inner
                        .db(move |c| c.writer()?.begin_enumeration(library, now))
                        .await?;
                    generation = Some(g);
                    token = None;
                    report.walk = WalkKind::Full;
                }
                Err(EngineError::Photos(PhotosError::InvalidSyncToken { .. })) => {
                    // A resumed listing whose token went stale: start over.
                    report.token_rejected = true;
                    let now = icv_catalog::time::now_ms();
                    let g = inner
                        .db(move |c| c.writer()?.begin_enumeration(library, now))
                        .await?;
                    generation = Some(g);
                    token = None;
                    report.walk = WalkKind::Full;
                }
                Err(e) => return Err(e),
                Ok(final_token) => {
                    if let Some(g) = generation {
                        let run = Some(run);
                        let stats = inner
                            .db(move |c| {
                                c.writer()?.finish_enumeration(
                                    library,
                                    g,
                                    &EnumerationCoverage::all(),
                                    final_token.as_deref(),
                                    run,
                                    icv_catalog::time::now_ms(),
                                )
                            })
                            .await?;
                        add_stats(&mut report.apply, &stats);
                        if let Some(d) = downloader {
                            d.wake.notify_one();
                        }
                    }
                    return Ok(report);
                }
            }
        }
    }

    /// Takes in every page after `token`; returns the final token.
    #[allow(clippy::too_many_arguments)]
    async fn walk_pages(
        &self,
        api: &Api,
        settings: &AccountSettings,
        lib: &Library,
        zone: &ZoneId,
        database: Database,
        token: Option<String>,
        generation: Option<i64>,
        run: SyncRunId,
        urls: &UrlCache,
        downloader: Option<&Arc<Downloader>>,
        report: &mut LibraryReport,
    ) -> Result<Option<String>> {
        let inner = &self.inner;
        let library = lib.id;
        let mut cursor =
            ZoneCursor::new(zone.clone(), token.map(icv_icloud::photos::SyncToken::new));
        let mut pages_here = 0u64;
        let mut last_progress = Instant::now();
        while let Some(query) = cursor.next_query() {
            if api.cancel.is_cancelled() {
                return Err(EngineError::Cancelled);
            }
            let page = api
                .call(|c| {
                    let q = query.clone();
                    Box::pin(async move { c.zone_changes(database, q).await })
                })
                .await?;
            let records = cursor.apply(page)?;
            let mut changes = Vec::with_capacity(records.len());
            let mut share = None;
            for r in &records {
                urls.add_record(r);
                if lib.kind == LibraryKind::SharedCollection {
                    match crate::shared::map_collection_record(r, &settings.options.versions) {
                        crate::shared::CollectionMapped::Change(c) => changes.push(c),
                        crate::shared::CollectionMapped::Share(f) => share = Some(f),
                        crate::shared::CollectionMapped::Ignored => report.ignored += 1,
                    }
                    continue;
                }
                match map_record(r, &settings.options.versions) {
                    Mapped::Change(c) => changes.push(c),
                    Mapped::Ignored | Mapped::Unavailable => report.ignored += 1,
                }
            }
            // A shared album's own record: its name, members and folder.
            if let Some(f) = share {
                self.record_share(lib, &f).await?;
            }
            report.pages += 1;
            report.records += records.len() as u64;
            pages_here += 1;
            let sync_token = cursor.token().map(|t| t.as_str().to_owned());
            let now = icv_catalog::time::now_ms();
            let stats = inner
                .db(move |c| {
                    c.writer()?.apply_changes(
                        &ChangeBatch {
                            library,
                            changes: &changes,
                            sync_token: sync_token.as_deref(),
                            run: Some(run),
                            extract_version: EXTRACT_VERSION,
                            enumeration: generation,
                        },
                        now,
                    )
                })
                .await?;
            add_stats(&mut report.apply, &stats);
            if let Some(d) = downloader {
                d.wake.notify_one();
            }
            if last_progress.elapsed() >= Duration::from_secs(1) {
                last_progress = Instant::now();
                self.progress(
                    lib.account,
                    run,
                    Phase::Listing,
                    Counters {
                        pages: report.pages,
                        records: report.records,
                        assets_new: report.apply.assets_new,
                        assets_changed: report.apply.assets_changed,
                        left_icloud: report.apply.assets_trashed + report.apply.assets_gone,
                        ..Counters::default()
                    },
                );
            }
            reach(
                &inner.config.hooks,
                HookPoint::PageApplied { pages: pages_here },
            )
            .await;
        }
        Ok(cursor.token().map(|t| t.as_str().to_owned()))
    }

    /// Reads the changes a sync would take in and counts what it would do,
    /// writing nothing.
    #[allow(clippy::too_many_arguments)]
    async fn dry_walk(
        &self,
        api: &Api,
        acct: &Account,
        settings: &AccountSettings,
        lib: &Library,
        zone: &ZoneId,
        token: Option<String>,
        report: &mut LibraryReport,
        plan: &mut DryRunPlan,
    ) -> Result<()> {
        let inner = &self.inner;
        let library = lib.id;
        let database = database_of(lib.database);
        let mut cursor =
            ZoneCursor::new(zone.clone(), token.map(icv_icloud::photos::SyncToken::new));
        while let Some(query) = cursor.next_query() {
            if api.cancel.is_cancelled() {
                return Err(EngineError::Cancelled);
            }
            let page = api
                .call(|c| {
                    let q = query.clone();
                    Box::pin(async move { c.zone_changes(database, q).await })
                })
                .await?;
            let records = cursor.apply(page)?;
            report.pages += 1;
            report.records += records.len() as u64;
            plan.records += records.len() as u64;
            let mut changes = Vec::new();
            for r in &records {
                match map_record(r, &settings.options.versions) {
                    Mapped::Change(c) => changes.push(c),
                    _ => report.ignored += 1,
                }
            }
            let names: Vec<String> = changes
                .iter()
                .filter_map(|c| match c {
                    RecordChange::Asset(a) => Some(a.record_name.clone()),
                    RecordChange::Master(m) => Some(m.record_name.clone()),
                    RecordChange::Gone { record_name } => Some(record_name.clone()),
                    _ => None,
                })
                .collect();
            let states = inner
                .db(move |c| {
                    let refs: Vec<&str> = names.iter().map(String::as_str).collect();
                    c.reader()?.record_states(library, &refs)
                })
                .await?;
            let by_name: HashMap<&str, &icv_catalog::RecordState> =
                states.iter().map(|s| (s.record_name.as_str(), s)).collect();
            let dates: HashMap<&str, (Option<i64>, Option<i64>)> = changes
                .iter()
                .filter_map(|c| match c {
                    RecordChange::Asset(a) => a.master_record.as_deref().map(|m| {
                        (
                            m,
                            (
                                a.taken_at.map(|t| t + a.tz_offset.unwrap_or(0) * 1000),
                                None,
                            ),
                        )
                    }),
                    _ => None,
                })
                .collect();
            for c in &changes {
                match c {
                    RecordChange::Asset(a) => match by_name.get(a.record_name.as_str()) {
                        None => {
                            plan.assets_new += 1;
                            if a.trashed || a.expunged {
                                plan.new_in_deleted_states += 1;
                            }
                        }
                        Some(s) => {
                            if s.change_tag == a.change_tag {
                                plan.assets_unchanged += 1;
                            } else {
                                plan.assets_changed += 1;
                                if (a.trashed || a.expunged)
                                    && s.icloud_state == icv_catalog::IcloudState::Present
                                {
                                    plan.leaving_icloud += 1;
                                }
                            }
                        }
                    },
                    RecordChange::Master(m) => {
                        let fresh = by_name
                            .get(m.record_name.as_str())
                            .is_none_or(|s| s.files_written == 0);
                        if fresh {
                            for f in m.files.iter().filter(|f| f.wanted) {
                                plan.files_to_download += 1;
                                plan.bytes_to_download +=
                                    f.size.and_then(|s| u64::try_from(s).ok()).unwrap_or(0);
                                // Of the originals whose date this page
                                // gives (a sync waits for the others').
                                let local = dates.get(m.record_name.as_str()).and_then(|d| d.0);
                                if f.destination == Destination::Backup
                                    && f.kind == icv_catalog::FileKind::Original
                                    && plan.sample_paths.len() < 5
                                    && local.is_some()
                                {
                                    plan.sample_paths.push(settings.template.render(&FileFacts {
                                        local_ms: local,
                                        filename: m.filename.as_deref(),
                                        kind: f.kind,
                                        uti: f.uti.as_deref(),
                                        album: None,
                                        account: &acct.display_name,
                                        media: m.media_kind,
                                        live: false,
                                        item: &m.record_name,
                                    }));
                                }
                            }
                        }
                    }
                    RecordChange::Gone { record_name }
                        if by_name.get(record_name.as_str()).is_some_and(|s| {
                            s.area.is_some() && s.icloud_state == icv_catalog::IcloudState::Present
                        }) =>
                    {
                        plan.leaving_icloud += 1;
                    }
                    _ => {}
                }
            }
        }
        Ok(())
    }

    /// Plans, every `media_plan_interval`, the media work of the items
    /// whose files landed, until [`Planner::finish`].
    fn spawn_planner(&self, account: AccountId) -> Planner {
        let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let wake = Arc::new(tokio::sync::Notify::new());
        let me = self.clone();
        let (s, w) = (stop.clone(), wake.clone());
        let every = self
            .inner
            .config
            .media_plan_interval
            .max(Duration::from_millis(10));
        let task = tokio::spawn(async move {
            loop {
                tokio::select! {
                    () = tokio::time::sleep(every) => {}
                    () = w.notified() => {}
                }
                if s.load(std::sync::atomic::Ordering::SeqCst) {
                    return;
                }
                if let Err(e) = me.plan_media_beside_sync(account, &s).await {
                    tracing::warn!(
                        account = account.get(),
                        error = %e,
                        "planning media work beside the sync failed"
                    );
                }
            }
        });
        Planner {
            stop,
            wake,
            task: Some(task),
        }
    }

    fn spawn_ticker(
        &self,
        account: AccountId,
        run: SyncRunId,
        downloader: Option<Arc<Downloader>>,
    ) -> tokio::task::JoinHandle<()> {
        let me = self.clone();
        tokio::spawn(async move {
            let mut tick = tokio::time::interval(Duration::from_secs(1));
            tick.tick().await;
            loop {
                tick.tick().await;
                if let Some(d) = &downloader {
                    let r = d.report();
                    me.progress(
                        account,
                        run,
                        Phase::Downloading,
                        Counters {
                            files_downloaded: r.files,
                            bytes_downloaded: r.bytes,
                            files_failed: r.failed,
                            files_adopted: r.adopted,
                            ..Counters::default()
                        },
                    );
                }
            }
        })
    }

    pub(crate) fn progress(
        &self,
        account: AccountId,
        run: SyncRunId,
        phase: Phase,
        counters: Counters,
    ) {
        let counts = serde_json::to_value(&counters).unwrap_or_default();
        let cat = self.inner.catalog.clone();
        let now = icv_catalog::time::now_ms();
        // Best effort, off the runtime: the sync history shows it live.
        tokio::task::spawn_blocking(move || {
            if let Ok(mut w) = cat.writer() {
                let _ = w.update_sync_run(run, Some(phase.as_str()), &counts, now);
            }
        });
        self.emit(EngineEvent::Progress {
            account,
            run,
            phase,
            counters,
        });
    }
}

/// The media planning beside a sync's downloads.
struct Planner {
    stop: Arc<std::sync::atomic::AtomicBool>,
    wake: Arc<tokio::sync::Notify>,
    task: Option<tokio::task::JoinHandle<()>>,
}

impl Planner {
    /// Stops it and waits until a planning under way has stopped.
    async fn finish(mut self) {
        self.stop.store(true, std::sync::atomic::Ordering::SeqCst);
        self.wake.notify_one();
        if let Some(t) = self.task.take() {
            let _ = t.await;
        }
    }
}

impl Drop for Planner {
    fn drop(&mut self) {
        self.stop.store(true, std::sync::atomic::Ordering::SeqCst);
        if let Some(t) = &self.task {
            t.abort();
        }
    }
}

/// Aborts a task when dropped.
struct AbortOnDrop(tokio::task::JoinHandle<()>);

impl Drop for AbortOnDrop {
    fn drop(&mut self) {
        self.0.abort();
    }
}

impl Inner {
    /// The folder a destination's paths are relative to. `None` for the
    /// shared albums of an account without its account folder (the older
    /// layout): their files are not where they can be found then.
    pub(crate) fn library_root(
        &self,
        acct: &Account,
        dest: Destination,
    ) -> Option<std::path::PathBuf> {
        match dest {
            Destination::Backup => Some(std::path::PathBuf::from(&acct.backup_dir)),
            Destination::Cache => Some(self.config.cache_dir.clone()),
            Destination::SharedAlbums => acct.shared_albums_dir().map(std::path::PathBuf::from),
        }
    }
}
