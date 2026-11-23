//! Sync runs (the sync history), background jobs, and recovery after a
//! restart.

use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::db::{Reader, Writer};
use crate::error::{Error, Result};
use crate::events::{self, EventDraft};
use crate::ids::{AccountId, AssetId, FileId, JobId, SyncRunId, UserId};
use crate::model::{AccountStatus, RetryPolicy, word_enum};
use crate::sql::parse_json;

word_enum! {
    /// What kind of run.
    RunKind {
        Full = "full",
        Incremental = "incremental",
        DryRun = "dry_run",
    }
}

word_enum! {
    /// Why a run started.
    RunCause {
        Schedule = "schedule",
        Manual = "manual",
        Startup = "startup",
        Retry = "retry",
    }
}

word_enum! {
    /// How a run ended (or that it has not).
    RunStatus {
        Running = "running",
        Succeeded = "succeeded",
        Failed = "failed",
        Cancelled = "cancelled",
        /// The service stopped while it ran.
        Interrupted = "interrupted",
    }
}

word_enum! {
    /// State of a background job.
    JobState {
        Queued = "queued",
        Running = "running",
        Done = "done",
        Failed = "failed",
        Cancelled = "cancelled",
    }
}

/// A sync run, for the sync history.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SyncRun {
    pub id: SyncRunId,
    pub account: AccountId,
    pub kind: RunKind,
    pub cause: RunCause,
    pub status: RunStatus,
    pub phase: Option<String>,
    /// Counters, as the engine reports them.
    pub counts: Value,
    pub error: Option<String>,
    pub started_at: i64,
    pub heartbeat_at: Option<i64>,
    pub finished_at: Option<i64>,
    /// Who asked for a manual run.
    pub started_by: Option<UserId>,
    /// Why it failed, as a code and its arguments (for the website to
    /// word); `error` is the technical English.
    pub error_code: Option<String>,
    pub error_args: Value,
}

/// Why a run failed: a stable code, its arguments, and technical English.
#[derive(Debug, Clone, PartialEq)]
pub struct RunError<'a> {
    pub code: &'a str,
    pub args: Value,
    pub detail: &'a str,
}

/// A failed item, for the failure list of a run.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SyncFailure {
    pub id: i64,
    pub run: Option<SyncRunId>,
    pub account: AccountId,
    pub file: Option<FileId>,
    pub record_name: Option<String>,
    pub stage: String,
    pub error: String,
    pub retryable: bool,
    pub created_at: i64,
    pub resolved_at: Option<i64>,
}

/// A new background job.
#[derive(Debug, Clone)]
pub struct NewJob<'a> {
    pub kind: &'a str,
    pub account: Option<AccountId>,
    pub asset: Option<AssetId>,
    pub payload: Value,
    /// Lower runs first.
    pub priority: i64,
    pub run_after: i64,
    pub max_attempts: i64,
    /// While a job with this key is queued or running, another is not
    /// added.
    pub dedupe_key: Option<&'a str>,
}

/// A job, as stored.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Job {
    pub id: JobId,
    pub kind: String,
    pub account: Option<AccountId>,
    pub asset: Option<AssetId>,
    pub payload: Value,
    pub state: JobState,
    pub priority: i64,
    pub attempts: i64,
    pub max_attempts: i64,
    pub run_after: i64,
    pub progress: Option<f64>,
    pub error: Option<String>,
    pub created_at: i64,
    pub started_at: Option<i64>,
    pub finished_at: Option<i64>,
    /// While it runs: until when it is reserved (renewed as it goes).
    pub lease_until: Option<i64>,
}

/// What [`Writer::recover_after_restart`] put back.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Recovery {
    pub downloads_requeued: usize,
    pub runs_interrupted: usize,
    pub jobs_requeued: usize,
    pub deliveries_requeued: usize,
    pub enumerations_open: usize,
}

const RUN_COLUMNS: &str = "id, account_id, kind, cause, status, phase, counts, error, started_at,
     heartbeat_at, finished_at, started_by, error_code, error_args";

fn run_from_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<SyncRun> {
    let kind: String = r.get(2)?;
    let cause: String = r.get(3)?;
    let status: String = r.get(4)?;
    let counts: Option<String> = r.get(6)?;
    Ok(SyncRun {
        id: r.get(0)?,
        account: r.get(1)?,
        kind: crate::model::parse_word(&kind, RunKind::parse)?,
        cause: crate::model::parse_word(&cause, RunCause::parse)?,
        status: crate::model::parse_word(&status, RunStatus::parse)?,
        phase: r.get(5)?,
        counts: parse_json(counts.as_deref()),
        error: r.get(7)?,
        started_at: r.get(8)?,
        heartbeat_at: r.get(9)?,
        finished_at: r.get(10)?,
        started_by: r.get(11)?,
        error_code: r.get(12)?,
        error_args: parse_json(r.get::<_, Option<String>>(13)?.as_deref()),
    })
}

const JOB_COLUMNS: &str = "id, kind, account_id, asset_id, payload, state, priority, attempts,
     max_attempts, run_after, progress, error, created_at, started_at, finished_at, lease_until";

fn job_from_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<Job> {
    let payload: Option<String> = r.get(4)?;
    let state: String = r.get(5)?;
    Ok(Job {
        id: r.get(0)?,
        kind: r.get(1)?,
        account: r.get(2)?,
        asset: r.get(3)?,
        payload: parse_json(payload.as_deref()),
        state: crate::model::parse_word(&state, JobState::parse)?,
        priority: r.get(6)?,
        attempts: r.get(7)?,
        max_attempts: r.get(8)?,
        run_after: r.get(9)?,
        progress: r.get(10)?,
        error: r.get(11)?,
        created_at: r.get(12)?,
        started_at: r.get(13)?,
        finished_at: r.get(14)?,
        lease_until: r.get(15)?,
    })
}

impl Writer<'_> {
    /// Marks an account's open failures of a step (not tied to a file) as
    /// resolved: the step worked again.
    pub fn resolve_sync_failures(
        &mut self,
        account: AccountId,
        stage: &str,
        now: i64,
    ) -> Result<usize> {
        Ok(self.conn().execute(
            "UPDATE sync_failures SET resolved_at = ?3
             WHERE account_id = ?1 AND stage = ?2 AND file_id IS NULL AND resolved_at IS NULL",
            params![account, stage, now],
        )?)
    }

    /// Records a failure of a run that is not tied to one file (`stage`
    /// names the step, such as `media`).
    pub fn record_sync_failure(
        &mut self,
        run: Option<SyncRunId>,
        account: AccountId,
        stage: &str,
        error: &str,
        retryable: bool,
        now: i64,
    ) -> Result<()> {
        let error: String = error.chars().take(1000).collect();
        self.conn().execute(
            "INSERT INTO sync_failures (run_id, account_id, stage, error, retryable, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![run, account, stage, error, retryable, now],
        )?;
        Ok(())
    }

    /// Starts a sync run; the account shows as syncing.
    pub fn start_sync_run(
        &mut self,
        account: AccountId,
        kind: RunKind,
        cause: RunCause,
        now: i64,
    ) -> Result<SyncRunId> {
        self.start_sync_run_by(account, kind, cause, None, now)
    }

    /// Starts a sync run that `started_by` asked for (a manual run).
    pub fn start_sync_run_by(
        &mut self,
        account: AccountId,
        kind: RunKind,
        cause: RunCause,
        started_by: Option<UserId>,
        now: i64,
    ) -> Result<SyncRunId> {
        let tx = self.tx()?;
        let running: Option<i64> = tx
            .query_row(
                "SELECT id FROM sync_runs WHERE account_id = ?1 AND status = 'running'",
                [account],
                |r| r.get(0),
            )
            .optional()?;
        if running.is_some() {
            return Err(Error::Conflict("a sync of this account is running".into()));
        }
        tx.execute(
            "INSERT INTO sync_runs (account_id, kind, cause, status, started_at, heartbeat_at,
                                    started_by)
             VALUES (?1, ?2, ?3, 'running', ?4, ?4, ?5)",
            params![account, kind, cause, now, started_by],
        )?;
        let id = SyncRunId::new(tx.last_insert_rowid());
        tx.execute(
            "UPDATE accounts SET status = 'syncing', last_sync_at = ?2, updated_at = ?2 WHERE id = ?1",
            params![account, now],
        )?;
        tx.commit()?;
        Ok(id)
    }

    /// Reports a run's phase and counters (shown live in the website).
    pub fn update_sync_run(
        &mut self,
        run: SyncRunId,
        phase: Option<&str>,
        counts: &Value,
        now: i64,
    ) -> Result<()> {
        let tx = self.tx()?;
        let n = tx.execute(
            "UPDATE sync_runs SET phase = coalesce(?2, phase), counts = ?3, heartbeat_at = ?4
             WHERE id = ?1 AND status = 'running'",
            params![run, phase, counts.to_string(), now],
        )?;
        if n == 0 {
            return Err(Error::NotFound("running sync"));
        }
        tx.commit()?;
        Ok(())
    }

    /// Ends a run. Writes `sync.completed` (with the counters and the
    /// assets announced during the run) or `sync.failed`, and sets the
    /// account's state unless it already needs attention.
    pub fn finish_sync_run(
        &mut self,
        run: SyncRunId,
        status: RunStatus,
        counts: &Value,
        error: Option<&str>,
        now: i64,
    ) -> Result<()> {
        let coded = error.map(|detail| RunError {
            code: if status == RunStatus::Cancelled {
                "sync.cancelled"
            } else {
                "sync.failed"
            },
            args: Value::Null,
            detail,
        });
        self.finish_sync_run_coded(run, status, counts, coded.as_ref(), now)
    }

    /// [`Writer::finish_sync_run`] with the reason as a code: a failed
    /// run's code also becomes the account's (unless it needs signing in
    /// again or is disabled).
    pub fn finish_sync_run_coded(
        &mut self,
        run: SyncRunId,
        status: RunStatus,
        counts: &Value,
        failure: Option<&RunError<'_>>,
        now: i64,
    ) -> Result<()> {
        let error = failure.map(|f| f.detail);
        let code = failure.map(|f| f.code);
        let args = failure
            .filter(|f| !f.args.is_null())
            .map(|f| f.args.to_string());
        if status == RunStatus::Running {
            return Err(Error::Invalid("a finished run needs a final status".into()));
        }
        let tx = self.tx()?;
        let (account, kind): (AccountId, String) = tx
            .query_row(
                "SELECT account_id, kind FROM sync_runs WHERE id = ?1 AND status = 'running'",
                [run],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?
            .ok_or(Error::NotFound("running sync"))?;
        if kind == RunKind::DryRun.as_str() {
            // A dry run changed nothing: no event, the account's state and
            // last success stay as they were.
            tx.execute(
                "UPDATE sync_runs SET status = ?2, counts = ?3, error = ?4, finished_at = ?5,
                     heartbeat_at = ?5, error_code = ?6, error_args = ?7 WHERE id = ?1",
                params![run, status, counts.to_string(), error, now, code, args],
            )?;
            tx.execute(
                "UPDATE accounts SET updated_at = ?2, status = CASE WHEN status = 'syncing' THEN
                     coalesce((SELECT CASE r.status WHEN 'succeeded' THEN 'ok' ELSE 'error' END
                               FROM sync_runs r WHERE r.account_id = ?1 AND r.kind <> 'dry_run'
                                 AND r.status IN ('succeeded', 'failed')
                               ORDER BY r.id DESC LIMIT 1), 'new')
                     ELSE status END
                 WHERE id = ?1",
                params![account, now],
            )?;
            tx.commit()?;
            return Ok(());
        }
        tx.execute(
            "UPDATE sync_runs SET status = ?2, counts = ?3, error = ?4, finished_at = ?5,
                 heartbeat_at = ?5, error_code = ?6, error_args = ?7 WHERE id = ?1",
            params![run, status, counts.to_string(), error, now, code, args],
        )?;
        let added: Vec<AssetId> = tx
            .prepare_cached(
                "SELECT asset_id FROM events WHERE run_id = ?1 AND kind = 'asset.added'
                 AND hidden = 0 ORDER BY id",
            )?
            .query_map([run], |r| r.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        let succeeded = status == RunStatus::Succeeded;
        let kind = if succeeded {
            events::SYNC_COMPLETED
        } else {
            events::SYNC_FAILED
        };
        events::emit(
            &tx,
            &EventDraft {
                kind,
                account: Some(account),
                asset: None,
                run: Some(run),
                hidden: false,
                payload: json!({
                    "run": run,
                    "account": account,
                    "status": status,
                    "counts": counts,
                    "error": error,
                    "added_assets": added,
                }),
            },
            now,
        )?;
        // A cancelled run says nothing about the account: it is as after
        // its last finished run.
        let new_status = if succeeded {
            AccountStatus::Ok
        } else if status == RunStatus::Cancelled {
            let last: Option<i64> = tx.query_row(
                "SELECT last_success_at FROM accounts WHERE id = ?1",
                [account],
                |r| r.get(0),
            )?;
            if last.is_some() {
                AccountStatus::Ok
            } else {
                AccountStatus::New
            }
        } else {
            AccountStatus::Error
        };
        let (code, args) = if status == RunStatus::Cancelled {
            (None, None)
        } else {
            (code, args)
        };
        let error = if status == RunStatus::Cancelled {
            None
        } else {
            error
        };
        tx.execute(
            "UPDATE accounts SET
                 status = CASE WHEN status IN ('needs_reauth', 'disabled') THEN status ELSE ?2 END,
                 status_detail = CASE WHEN status IN ('needs_reauth', 'disabled')
                                      THEN status_detail ELSE ?3 END,
                 status_code = CASE WHEN status IN ('needs_reauth', 'disabled')
                                    THEN status_code ELSE ?6 END,
                 status_args = CASE WHEN status IN ('needs_reauth', 'disabled')
                                    THEN status_args ELSE ?7 END,
                 last_success_at = CASE WHEN ?4 THEN ?5 ELSE last_success_at END,
                 updated_at = ?5
             WHERE id = ?1",
            params![account, new_status, error, succeeded, now, code, args],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Queues a job; returns `None` when an equal one (same dedupe key) is
    /// already queued or running.
    pub fn enqueue_job(&mut self, job: &NewJob<'_>, now: i64) -> Result<Option<JobId>> {
        let tx = self.tx()?;
        let n = tx.execute(
            "INSERT OR IGNORE INTO jobs (kind, account_id, asset_id, payload, state, priority,
                 max_attempts, run_after, dedupe_key, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, 'queued', ?5, ?6, ?7, ?8, ?9, ?9)",
            params![
                job.kind,
                job.account,
                job.asset,
                job.payload.to_string(),
                job.priority,
                job.max_attempts.max(1),
                job.run_after,
                job.dedupe_key,
                now
            ],
        )?;
        let id = (n == 1).then(|| JobId::new(tx.last_insert_rowid()));
        tx.commit()?;
        Ok(id)
    }

    /// Claims the next due job of one of `kinds` for `lease_ms`.
    pub fn claim_job(&mut self, kinds: &[&str], lease_ms: i64, now: i64) -> Result<Option<Job>> {
        let tx = self.tx()?;
        let mut found = None;
        {
            let mut stmt = tx.prepare_cached(&format!(
                "SELECT {JOB_COLUMNS} FROM jobs
                 WHERE ((state = 'queued' AND run_after <= ?1)
                     OR (state = 'running' AND lease_until <= ?1))
                 ORDER BY priority, run_after, id"
            ))?;
            let mut rows = stmt.query([now])?;
            while let Some(r) = rows.next()? {
                let job = job_from_row(r)?;
                if kinds.contains(&job.kind.as_str()) {
                    found = Some(job);
                    break;
                }
            }
        }
        let Some(mut job) = found else {
            return Ok(None);
        };
        tx.execute(
            "UPDATE jobs SET state = 'running', attempts = attempts + 1, lease_until = ?2,
                 started_at = coalesce(started_at, ?3), updated_at = ?3 WHERE id = ?1",
            params![job.id, now + lease_ms, now],
        )?;
        tx.commit()?;
        job.state = JobState::Running;
        job.attempts += 1;
        Ok(Some(job))
    }

    /// Extends a running job's lease and reports progress (0 to 1).
    pub fn heartbeat_job(
        &mut self,
        job: JobId,
        progress: Option<f64>,
        lease_until: i64,
        now: i64,
    ) -> Result<()> {
        let tx = self.tx()?;
        tx.execute(
            "UPDATE jobs SET progress = coalesce(?2, progress), lease_until = ?3, updated_at = ?4
             WHERE id = ?1 AND state = 'running'",
            params![job, progress, lease_until, now],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// A job succeeded.
    pub fn complete_job(&mut self, job: JobId, now: i64) -> Result<()> {
        let tx = self.tx()?;
        tx.execute(
            "UPDATE jobs SET state = 'done', progress = 1, lease_until = NULL, error = NULL,
                 finished_at = ?2, updated_at = ?2 WHERE id = ?1",
            params![job, now],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// A job failed; it runs again after a backoff unless it is out of
    /// attempts or the failure is permanent.
    pub fn fail_job(
        &mut self,
        job: JobId,
        error: &str,
        retryable: bool,
        retry: &RetryPolicy,
        now: i64,
    ) -> Result<JobState> {
        let tx = self.tx()?;
        let (attempts, max): (i64, i64) = tx
            .query_row(
                "SELECT attempts, max_attempts FROM jobs WHERE id = ?1",
                [job],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?
            .ok_or(Error::NotFound("job"))?;
        let state = if retryable && attempts < max {
            JobState::Queued
        } else {
            JobState::Failed
        };
        tx.execute(
            "UPDATE jobs SET state = ?2, error = ?3, lease_until = NULL,
                 run_after = CASE WHEN ?2 = 'queued' THEN ?4 ELSE run_after END,
                 finished_at = CASE WHEN ?2 = 'failed' THEN ?5 END, updated_at = ?5
             WHERE id = ?1",
            params![job, state, error, now + retry.delay(attempts), now],
        )?;
        tx.commit()?;
        Ok(state)
    }

    /// Queues failed jobs of these kinds again, those whose error starts
    /// with `error_prefix` (all when `None`): for example the jobs that
    /// failed because a tool was missing, once it is there.
    pub fn requeue_failed_jobs(
        &mut self,
        kinds: &[&str],
        error_prefix: Option<&str>,
        now: i64,
    ) -> Result<usize> {
        let tx = self.tx()?;
        let mut n = 0;
        for kind in kinds {
            // A job whose key is queued or running again (or twice among
            // the failed ones) stays failed: the newer one does its work.
            n += tx.execute(
                "UPDATE OR IGNORE jobs SET state = 'queued', attempts = 0, run_after = ?3,
                     error = NULL, finished_at = NULL, updated_at = ?3
                 WHERE kind = ?1 AND state = 'failed'
                   AND (?2 IS NULL OR substr(coalesce(error, ''), 1, length(?2)) = ?2)",
                params![kind, error_prefix, now],
            )?;
        }
        tx.commit()?;
        Ok(n)
    }

    /// Cancels a queued or running job.
    pub fn cancel_job(&mut self, job: JobId, now: i64) -> Result<bool> {
        let tx = self.tx()?;
        let n = tx.execute(
            "UPDATE jobs SET state = 'cancelled', lease_until = NULL, finished_at = ?2,
                 updated_at = ?2 WHERE id = ?1 AND state IN ('queued', 'running')",
            params![job, now],
        )?;
        tx.commit()?;
        Ok(n > 0)
    }

    /// Deletes finished jobs older than `before`.
    pub fn prune_jobs(&mut self, before: i64) -> Result<usize> {
        let tx = self.tx()?;
        let n = tx.execute(
            "DELETE FROM jobs WHERE state IN ('done', 'failed', 'cancelled') AND updated_at < ?1",
            [before],
        )?;
        tx.commit()?;
        Ok(n)
    }

    /// Call once at startup, before any worker runs: nothing can be in
    /// progress then. Claimed downloads, jobs and deliveries go back to
    /// their queues (downloads keep their partial files); running syncs
    /// are marked interrupted. Full enumerations stay open: the engine
    /// resumes or restarts them.
    pub fn recover_after_restart(&mut self, now: i64) -> Result<Recovery> {
        let tx = self.tx()?;
        let downloads = tx.execute(
            "UPDATE asset_files SET state = 'pending', lease_until = NULL, updated_at = ?1
             WHERE state = 'downloading'",
            [now],
        )?;
        let accounts: Vec<AccountId> = tx
            .prepare("SELECT account_id FROM sync_runs WHERE status = 'running'")?
            .query_map([], |r| r.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        let runs = tx.execute(
            "UPDATE sync_runs SET status = 'interrupted', finished_at = ?1,
                 error = coalesce(error, 'the service stopped during the run')
             WHERE status = 'running'",
            [now],
        )?;
        for a in accounts {
            tx.execute(
                "UPDATE accounts SET status = 'ok', updated_at = ?2
                 WHERE id = ?1 AND status = 'syncing'",
                params![a, now],
            )?;
        }
        let jobs = tx.execute(
            "UPDATE jobs SET state = 'queued', lease_until = NULL, updated_at = ?1
             WHERE state = 'running'",
            [now],
        )?;
        let deliveries = tx.execute(
            "UPDATE deliveries SET state = 'pending', lease_until = NULL, updated_at = ?1
             WHERE state = 'delivering'",
            [now],
        )?;
        let enumerations: i64 = tx.query_row(
            "SELECT count(*) FROM libraries WHERE enumerating = 1",
            [],
            |r| r.get(0),
        )?;
        tx.commit()?;
        Ok(Recovery {
            downloads_requeued: downloads,
            runs_interrupted: runs,
            jobs_requeued: jobs,
            deliveries_requeued: deliveries,
            enumerations_open: usize::try_from(enumerations).unwrap_or(0),
        })
    }
}

impl Reader<'_> {
    /// An account's sync history, newest first. For the owner and
    /// administrators; the server checks.
    pub fn sync_runs(
        &self,
        account: AccountId,
        before: Option<SyncRunId>,
        limit: usize,
    ) -> Result<Vec<SyncRun>> {
        self.snapshot(|c| {
            let mut stmt = c.prepare_cached(&format!(
                "SELECT {RUN_COLUMNS} FROM sync_runs
                 WHERE account_id = ?1 AND (?2 IS NULL OR id < ?2)
                 ORDER BY id DESC LIMIT ?3"
            ))?;
            Ok(stmt
                .query_map(
                    params![account, before, crate::audit::limit(limit)],
                    run_from_row,
                )?
                .collect::<rusqlite::Result<_>>()?)
        })
    }

    pub fn sync_run(&self, run: SyncRunId) -> Result<Option<SyncRun>> {
        self.snapshot(|c| {
            Ok(c.prepare_cached(&format!(
                "SELECT {RUN_COLUMNS} FROM sync_runs WHERE id = ?1"
            ))?
            .query_row([run], run_from_row)
            .optional()?)
        })
    }

    /// Failed items of a run, or the unresolved ones of an account.
    pub fn sync_failures(
        &self,
        account: AccountId,
        run: Option<SyncRunId>,
        unresolved_only: bool,
        limit: usize,
    ) -> Result<Vec<SyncFailure>> {
        self.snapshot(|c| {
            let mut stmt = c.prepare_cached(
                "SELECT id, run_id, account_id, file_id, record_name, stage, error, retryable,
                        created_at, resolved_at
                 FROM sync_failures
                 WHERE account_id = ?1 AND (?2 IS NULL OR run_id = ?2)
                   AND (?3 = 0 OR resolved_at IS NULL)
                 ORDER BY id DESC LIMIT ?4",
            )?;
            Ok(stmt
                .query_map(
                    params![account, run, unresolved_only, crate::audit::limit(limit)],
                    |r| {
                        Ok(SyncFailure {
                            id: r.get(0)?,
                            run: r.get(1)?,
                            account: r.get(2)?,
                            file: r.get(3)?,
                            record_name: r.get(4)?,
                            stage: r.get(5)?,
                            error: r.get(6)?,
                            retryable: r.get(7)?,
                            created_at: r.get(8)?,
                            resolved_at: r.get(9)?,
                        })
                    },
                )?
                .collect::<rusqlite::Result<_>>()?)
        })
    }

    pub fn job(&self, job: JobId) -> Result<Option<Job>> {
        self.snapshot(|c| {
            Ok(
                c.prepare_cached(&format!("SELECT {JOB_COLUMNS} FROM jobs WHERE id = ?1"))?
                    .query_row([job], job_from_row)
                    .optional()?,
            )
        })
    }

    /// Jobs in a state, oldest first.
    pub fn jobs(&self, state: JobState, limit: usize) -> Result<Vec<Job>> {
        self.snapshot(|c| {
            let mut stmt = c.prepare_cached(&format!(
                "SELECT {JOB_COLUMNS} FROM jobs WHERE state = ?1 ORDER BY id LIMIT ?2"
            ))?;
            Ok(stmt
                .query_map(params![state, crate::audit::limit(limit)], job_from_row)?
                .collect::<rusqlite::Result<_>>()?)
        })
    }
}
