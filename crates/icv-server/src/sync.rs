//! Syncs as the website sees them: starting one now (also a dry run),
//! pausing, resuming and cancelling it, and its progress, which the
//! engine's events feed and the event stream carries (`sync.progress`
//! about once a second, `sync.finished`, `account.updated`).
//!
//! Scheduled runs come from the engine's [`icv_engine::Scheduler`], which
//! the server runs; runs people ask for are started here, so the answer
//! can name the run. The engine allows one run per account either way.

use std::collections::{HashMap, VecDeque};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use icv_catalog::{AccountId, RunCause, RunKind, SyncRunId, UserId};
use icv_engine::{Cancel, Counters, EngineError, EngineEvent, Phase, SyncMode, SyncRequest};
use serde::Serialize;
use tokio::sync::broadcast;
use utoipa::ToSchema;

use crate::routes::views::UserSummary;
use crate::state::{AppState, Audience, ServerEvent};
use crate::util::{now_ms, rfc3339};

/// A run in progress, as the website shows it.
#[derive(Debug, Clone, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SyncProgress {
    pub run_id: String,
    /// `listing` (the engine's connecting and listing), `downloading`,
    /// `organizing` (deletions), `previews` (media).
    pub stage: String,
    /// `running`, or `paused` by a person.
    pub state: String,
    /// `schedule`, `manual`, `startup` or `retry`.
    pub cause: String,
    /// `full`, `incremental` or `dry_run`.
    pub kind: String,
    pub started_at: String,
    /// Who started a manual run.
    pub started_by: Option<UserSummary>,
    /// Files downloaded in this run.
    pub done: u64,
    /// Files this run will download (those downloaded plus those still
    /// queued), once known.
    pub total: Option<u64>,
    pub bytes_downloaded: u64,
    /// Over the last seconds; null when nothing is downloading.
    pub bytes_per_second: Option<u64>,
    /// From the bytes still queued and the speed, when both are known.
    pub seconds_left: Option<u64>,
    /// Not reported by the engine yet: always null.
    pub current_file: Option<String>,
    /// Files that failed in this run so far.
    pub failed: u64,
    /// The backup of iCloud Drive in this run; only for those who see the
    /// account's files (`null` for anyone else).
    pub files: Option<FilesProgress>,
    /// Apple asked to slow down: no request goes out before then, and the
    /// run goes on by itself. Null otherwise, also once the time passed.
    pub waiting_until: Option<String>,
}

/// The backup of files in a run.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct FilesProgress {
    /// Files of iCloud Drive downloaded in this run.
    pub done: u64,
    /// Files this run will download, once the drive was read.
    pub total: Option<u64>,
    pub bytes_done: u64,
    pub bytes_total: Option<u64>,
}

/// What is known of a run in progress.
#[derive(Debug, Clone)]
struct Live {
    run: SyncRunId,
    kind: RunKind,
    cause: RunCause,
    started_at: i64,
    started_by: Option<UserSummary>,
    phase: Phase,
    counters: Counters,
    /// (when, bytes downloaded) over the last seconds.
    samples: VecDeque<(Instant, u64)>,
    /// Files and bytes still queued, from the catalog.
    queued: Option<(u64, u64)>,
    queued_at: Option<Instant>,
    /// Apple asked to slow down: nothing goes out before then (ms since the
    /// epoch).
    waiting_until: Option<i64>,
}

/// The runs in progress and the manual runs started here.
#[derive(Default)]
pub struct SyncHub {
    live: Mutex<HashMap<AccountId, Live>>,
    /// The last run that finished, per account: a start heard after its
    /// end (a very short run) does not bring it back.
    finished: Mutex<HashMap<AccountId, SyncRunId>>,
    tasks: Mutex<Vec<tokio::task::JoinHandle<()>>>,
}

/// Why a run could not start.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StartRefused {
    AlreadyRunning,
    NoSession,
    /// The account's folders are moving.
    FolderMoving,
    Other(String),
}

fn stage_of(p: Phase) -> &'static str {
    match p {
        Phase::Connecting | Phase::Listing => "listing",
        Phase::Downloading => "downloading",
        Phase::Deletions | Phase::Done => "organizing",
        Phase::Media => "previews",
        Phase::Files => "files",
    }
}

impl SyncHub {
    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<AccountId, Live>> {
        self.live
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn finished(&self) -> std::sync::MutexGuard<'_, HashMap<AccountId, SyncRunId>> {
        self.finished
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// The accounts with a run in progress.
    pub fn running(&self) -> Vec<AccountId> {
        self.lock().keys().copied().collect()
    }
}

impl AppState {
    pub(crate) fn hub(&self) -> &SyncHub {
        &self.inner.hub
    }

    /// The progress of the account's run, if one runs.
    pub fn progress(&self, account: AccountId) -> Option<SyncProgress> {
        let paused = self.engine().is_paused(account);
        let live = self.hub().lock().get(&account).cloned()?;
        Some(progress_view(&live, paused, self.now_ms()))
    }

    /// Starts a run now: `mode` auto or dry run, `cause` manual or retry.
    /// Returns the run once the engine has recorded it.
    pub async fn start_sync(
        &self,
        account: AccountId,
        mode: SyncMode,
        cause: RunCause,
        started_by: Option<UserId>,
    ) -> Result<SyncRunId, StartRefused> {
        if self
            .db(|c| c.reader()?.accounts_moving_folders())
            .await
            .is_ok_and(|m| m.contains(&account))
        {
            return Err(StartRefused::FolderMoving);
        }
        if self.engine().is_running(account) {
            return Err(StartRefused::AlreadyRunning);
        }
        let mut events = self.engine().subscribe();
        let engine = self.engine().clone();
        let stop = self.inner.stop.clone();
        let (tx, mut rx) = tokio::sync::oneshot::channel::<Result<(), EngineError>>();
        let handle = tokio::spawn(async move {
            let cancel = Cancel::new();
            let c2 = cancel.clone();
            let watcher = tokio::spawn(async move {
                stop.cancelled().await;
                c2.cancel();
            });
            let req = SyncRequest {
                cause,
                mode,
                download: true,
                cancel: Some(cancel),
                started_by,
            };
            let r = engine.sync_account(account, req).await;
            watcher.abort();
            let _ = tx.send(r.map(|_| ()));
        });
        {
            let mut t = self
                .hub()
                .tasks
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            t.retain(|h| !h.is_finished());
            t.push(handle);
        }
        let deadline = tokio::time::sleep(Duration::from_secs(20));
        tokio::pin!(deadline);
        loop {
            tokio::select! {
                ev = events.recv() => match ev {
                    Ok(EngineEvent::SyncStarted { account: a, run }) if a == account => {
                        // Known at once, so the answer can show it.
                        self.on_started(account, run).await;
                        return Ok(run);
                    }
                    Ok(_) | Err(broadcast::error::RecvError::Lagged(_)) => {}
                    Err(broadcast::error::RecvError::Closed) => {
                        return Err(StartRefused::Other("the engine stopped".into()));
                    }
                },
                r = &mut rx => {
                    return Err(match r {
                        Ok(Err(EngineError::Busy)) => StartRefused::AlreadyRunning,
                        Ok(Err(EngineError::NoSession)) => StartRefused::NoSession,
                        Ok(Err(EngineError::FolderMoving)) => StartRefused::FolderMoving,
                        Ok(Err(e)) => StartRefused::Other(e.to_string()),
                        // Finished before its start was seen: look it up.
                        Ok(Ok(())) | Err(_) => match self.latest_run(account).await {
                            Some(run) => return Ok(run),
                            None => StartRefused::Other("the run ended at once".into()),
                        },
                    });
                }
                () = &mut deadline => {
                    return match self.latest_run(account).await {
                        Some(run) => Ok(run),
                        None => Err(StartRefused::Other("the run did not start".into())),
                    };
                }
            }
        }
    }

    async fn latest_run(&self, account: AccountId) -> Option<SyncRunId> {
        self.db(move |c| c.reader()?.sync_runs(account, None, 1))
            .await
            .ok()?
            .first()
            .map(|r| r.id)
    }

    /// Waits (a little) for the manual runs to stop after a shutdown.
    pub(crate) async fn stop_manual_runs(&self, grace: Duration) {
        let handles: Vec<_> = std::mem::take(
            &mut *self
                .hub()
                .tasks
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner),
        );
        let wait = futures_util::future::join_all(handles);
        let _ = tokio::time::timeout(grace, wait).await;
    }

    fn publish_progress(&self, account: AccountId) {
        let progress = self.progress(account);
        self.publish(ServerEvent {
            audience: Audience::Account(account),
            event: "sync.progress".into(),
            data: serde_json::json!({ "accountId": account.to_string(), "progress": progress }),
        });
    }

    pub(crate) fn account_updated(&self, account: AccountId) {
        self.publish(ServerEvent {
            audience: Audience::Account(account),
            event: "account.updated".into(),
            data: serde_json::json!({ "accountId": account.to_string() }),
        });
    }

    async fn on_started(&self, account: AccountId, run: SyncRunId) {
        if self
            .hub()
            .lock()
            .get(&account)
            .is_some_and(|l| l.run == run)
        {
            return;
        }
        let row = self
            .db(move |c| {
                let r = c.reader()?;
                let run = r.sync_run(run)?;
                let user = match run.as_ref().and_then(|x| x.started_by) {
                    Some(u) => r.user(u)?,
                    None => None,
                };
                Ok((run, user))
            })
            .await
            .unwrap_or((None, None));
        let (kind, cause, started_at) = row
            .0
            .as_ref()
            .map_or((RunKind::Incremental, RunCause::Schedule, now_ms()), |r| {
                (r.kind, r.cause, r.started_at)
            });
        let finished = self.hub().finished();
        if finished.get(&account).is_some_and(|f| f.get() >= run.get()) {
            return;
        }
        let mut live = self.hub().lock();
        // The start is heard twice (the request that started the run and
        // the engine's events): the one that came first may already have
        // recorded progress, or a wait for Apple, which must stay.
        if live.get(&account).is_some_and(|l| l.run == run) {
            return;
        }
        live.insert(
            account,
            Live {
                run,
                kind,
                cause,
                started_at,
                started_by: row.1.as_ref().map(UserSummary::from),
                phase: Phase::Connecting,
                counters: Counters::default(),
                samples: VecDeque::new(),
                queued: None,
                queued_at: None,
                waiting_until: None,
            },
        );
        drop(live);
        drop(finished);
        self.account_updated(account);
        self.publish_progress(account);
    }

    async fn on_progress(&self, account: AccountId, run: SyncRunId, phase: Phase, c: Counters) {
        let (known, refresh) = {
            let mut live = self.hub().lock();
            match live.get_mut(&account) {
                Some(l) if l.run == run => {
                    let now = Instant::now();
                    if phase == Phase::Files {
                        // The files' own figures; the photos' stay.
                        if c.drive_total.is_some() || c.drive_done > 0 {
                            l.counters.drive_done = c.drive_done;
                            l.counters.drive_total = c.drive_total;
                            l.counters.drive_bytes = c.drive_bytes;
                            l.counters.drive_bytes_total = c.drive_bytes_total;
                        }
                    } else if phase == Phase::Downloading || c.files_downloaded > 0 {
                        // The listing phases report no counters: keep the
                        // download's.
                        l.counters = c;
                    }
                    l.phase = phase;
                    l.samples.push_back((now, l.counters.bytes_downloaded));
                    while l
                        .samples
                        .front()
                        .is_some_and(|(t, _)| now.duration_since(*t) > Duration::from_secs(10))
                        || l.samples.len() > 32
                    {
                        l.samples.pop_front();
                    }
                    let refresh = phase == Phase::Downloading
                        && l.queued_at
                            .is_none_or(|t| now.duration_since(t) > Duration::from_secs(2));
                    if refresh {
                        l.queued_at = Some(now);
                    }
                    (true, refresh)
                }
                _ => (false, false),
            }
        };
        if !known {
            self.on_started(account, run).await;
            return;
        }
        if refresh && let Ok(q) = self.db(move |c| c.reader()?.download_counts(account)).await {
            let files = u64::try_from(q.pending + q.downloading).unwrap_or(0);
            let bytes = u64::try_from(q.pending_bytes).unwrap_or(0);
            if let Some(l) = self.hub().lock().get_mut(&account) {
                l.queued = Some((files, bytes));
            }
        }
        self.publish_progress(account);
    }

    /// Apple asked the run to slow down until `until`: the progress says
    /// so now, and again (without it) once the wait is over, as a run that
    /// waits sends no progress of its own.
    fn on_waiting(&self, account: AccountId, run: SyncRunId, until: i64) {
        let known = match self.hub().lock().get_mut(&account) {
            Some(l) if l.run == run => {
                l.waiting_until = Some(until);
                true
            }
            _ => false,
        };
        if !known {
            return;
        }
        self.publish_progress(account);
        let state = self.clone();
        let wait = u64::try_from(until.saturating_sub(icv_catalog::time::now_ms())).unwrap_or(0);
        let handle = tokio::spawn(async move {
            let stop = state.inner.stop.clone();
            tokio::select! {
                () = tokio::time::sleep(Duration::from_millis(wait)) => {}
                () = stop.cancelled() => return,
            }
            let over = match state.hub().lock().get_mut(&account) {
                // A later answer may have made the wait longer: that one
                // ends it.
                Some(l) if l.run == run && l.waiting_until == Some(until) => {
                    l.waiting_until = None;
                    true
                }
                _ => false,
            };
            if over {
                state.publish_progress(account);
            }
        });
        let mut t = self
            .hub()
            .tasks
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        t.retain(|h| !h.is_finished());
        t.push(handle);
    }

    fn on_finished(&self, account: AccountId, run: SyncRunId) {
        {
            let mut finished = self.hub().finished();
            finished.insert(account, run);
            let mut live = self.hub().lock();
            if live.get(&account).is_some_and(|l| l.run.get() <= run.get()) {
                live.remove(&account);
            }
        }
        self.publish(ServerEvent {
            audience: Audience::Account(account),
            event: "sync.progress".into(),
            data: serde_json::json!({ "accountId": account.to_string(), "progress": null }),
        });
        self.publish(ServerEvent {
            audience: Audience::Account(account),
            event: "sync.finished".into(),
            data: serde_json::json!({ "accountId": account.to_string(), "runId": run.to_string() }),
        });
        self.account_updated(account);
    }
}

fn progress_view(l: &Live, paused: bool, now: i64) -> SyncProgress {
    let rate = match (l.samples.front(), l.samples.back()) {
        (Some((t0, b0)), Some((t1, b1))) if t1 > t0 && l.phase == Phase::Downloading => {
            let secs = t1.duration_since(*t0).as_secs_f64();
            Some(((b1.saturating_sub(*b0)) as f64 / secs) as u64)
        }
        _ => None,
    };
    let total = l
        .queued
        .map(|(files, _)| l.counters.files_downloaded + files);
    let seconds_left = match (l.queued, rate) {
        (Some((_, bytes)), Some(r)) if r > 0 => Some(bytes / r),
        _ => None,
    };
    SyncProgress {
        run_id: l.run.to_string(),
        stage: stage_of(l.phase).into(),
        state: if paused { "paused" } else { "running" }.into(),
        cause: l.cause.as_str().into(),
        kind: l.kind.as_str().into(),
        started_at: rfc3339(l.started_at),
        started_by: l.started_by.clone(),
        done: l.counters.files_downloaded,
        total,
        bytes_downloaded: l.counters.bytes_downloaded,
        bytes_per_second: rate,
        seconds_left,
        current_file: None,
        failed: l.counters.files_failed,
        files: (l.phase == Phase::Files || l.counters.drive_total.is_some()).then_some(
            FilesProgress {
                done: l.counters.drive_done,
                total: l.counters.drive_total,
                bytes_done: l.counters.drive_bytes,
                bytes_total: l.counters.drive_bytes_total,
            },
        ),
        waiting_until: l.waiting_until.filter(|u| *u > now).map(rfc3339),
    }
}

/// Takes the files' figures out of a progress for those who do not see
/// the account's files.
pub fn without_files(mut p: SyncProgress) -> SyncProgress {
    p.files = None;
    p
}

/// Forwards the engine's events to the event stream until shutdown.
pub(crate) async fn forward_engine_events(state: AppState) {
    let mut events = state.engine().subscribe();
    let stop = state.inner.stop.clone();
    loop {
        let ev = tokio::select! {
            ev = events.recv() => ev,
            () = stop.cancelled() => return,
        };
        match ev {
            Ok(EngineEvent::SyncStarted { account, run }) => state.on_started(account, run).await,
            Ok(EngineEvent::Progress {
                account,
                run,
                phase,
                counters,
            }) => state.on_progress(account, run, phase, counters).await,
            Ok(EngineEvent::SyncFinished {
                account, run, ok, ..
            }) => {
                state.on_finished(account, run);
                // What the run brought (or what it ended) shows in the lists,
                // and the media it planned starts at once.
                state.library_changed(account, "synced");
                state.inner.media_wake.notify_one();
                crate::notify::after_run(&state, account, run, ok).await;
            }
            Ok(EngineEvent::Waiting {
                account,
                run,
                until,
            }) => state.on_waiting(account, run, until),
            Ok(EngineEvent::LibraryChanged { account, reason }) => {
                state.library_changed(account, reason.as_str());
            }
            Ok(EngineEvent::FilesChanged { account, reason }) => {
                state.publish(ServerEvent {
                    audience: Audience::AccountFiles(account),
                    event: "files.changed".into(),
                    data: serde_json::json!({
                        "accountId": account.to_string(),
                        "reason": reason.as_str(),
                    }),
                });
            }
            Ok(EngineEvent::NeedsReauth { account }) => {
                state.account_updated(account);
                crate::link::after_session_ended(&state, account).await;
            }
            Ok(EngineEvent::DeletionsHeld { account, .. }) => state.account_updated(account),
            Ok(EngineEvent::MediaJobDone { account, ok, .. }) => {
                if ok {
                    crate::media::job_done(&state, account);
                }
            }
            Ok(EngineEvent::MediaPlanned {
                account,
                jobs_queued,
                ..
            }) => crate::media::planned(&state, account, jobs_queued),
            Err(broadcast::error::RecvError::Lagged(n)) => {
                tracing::debug!(missed = n, "the engine's events came too fast");
            }
            Err(broadcast::error::RecvError::Closed) => return,
        }
    }
}
