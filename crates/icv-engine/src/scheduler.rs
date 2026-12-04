//! Runs each account's syncs on its schedule, and at once when asked
//! ("sync now"). The server drives one [`Scheduler`]; the command line
//! syncs directly.
//!
//! At most one sync per account runs at a time (the engine refuses a
//! second); accounts do not wait for each other. Shutting down cancels the
//! running syncs, which stop at their next safe point.

use std::collections::HashMap;
use std::time::Duration;

use icv_catalog::{AccountId, RunCause};
use tokio::sync::mpsc;

use crate::Engine;
use crate::config::AccountSettings;
use crate::progress::Cancel;
use crate::sync::{SyncMode, SyncRequest};

/// The host's offset from UTC now, in milliseconds.
pub fn local_offset_ms() -> i64 {
    i64::from(chrono::Local::now().offset().local_minus_utc()) * 1000
}

/// Starts scheduled and requested syncs.
pub struct Scheduler {
    engine: Engine,
    tx: mpsc::UnboundedSender<AccountId>,
    rx: tokio::sync::Mutex<mpsc::UnboundedReceiver<AccountId>>,
    /// Longest sleep between looks at the accounts (their settings may
    /// change meanwhile).
    pub recheck: Duration,
    /// What time it is, and the local time zone (tests fix both).
    pub clock: icv_catalog::time::Clock,
}

impl Scheduler {
    pub fn new(engine: Engine) -> Self {
        let (tx, rx) = mpsc::unbounded_channel();
        Self {
            engine,
            tx,
            rx: tokio::sync::Mutex::new(rx),
            recheck: Duration::from_secs(60),
            clock: icv_catalog::time::Clock::system(),
        }
    }

    /// Asks for a sync of `account` as soon as none is running.
    pub fn sync_now(&self, account: AccountId) {
        let _ = self.tx.send(account);
    }

    /// When each enabled account is due next (UTC milliseconds).
    pub async fn due(&self) -> crate::Result<HashMap<AccountId, i64>> {
        let offset = self.clock.local_offset_ms().unwrap_or_else(local_offset_ms);
        let now = self.clock.now_ms();
        let (accounts, moving) = self
            .engine
            .inner
            .db(|c| {
                let r = c.reader()?;
                Ok((r.accounts()?, r.accounts_moving_folders()?))
            })
            .await?;
        let mut out = HashMap::new();
        // An account that needs a person to sign in again waits for them;
        // one whose folders are moving, for the move.
        for a in accounts.into_iter().filter(|a| {
            a.enabled
                && a.status != icv_catalog::AccountStatus::NeedsReauth
                && !moving.contains(&a.id)
        }) {
            let Ok(settings) = AccountSettings::of(&a) else {
                continue;
            };
            let id = a.id;
            // Dry runs do not count.
            let last = self
                .engine
                .inner
                .db(move |c| c.reader()?.sync_runs(id, None, 10))
                .await?
                .into_iter()
                .find(|r| r.kind != icv_catalog::RunKind::DryRun);
            // A run the service stopped in the middle of goes on: one a
            // person asked for (or a retry of failures) at once, a
            // scheduled one as far as the schedule's windows allow.
            if let Some(r) = &last
                && r.status == icv_catalog::RunStatus::Interrupted
            {
                if matches!(
                    r.cause,
                    icv_catalog::RunCause::Manual | icv_catalog::RunCause::Retry
                ) {
                    out.insert(id, now);
                    continue;
                }
                if settings.schedule.enabled {
                    out.insert(id, settings.schedule.next_allowed(now + offset) - offset);
                    continue;
                }
            }
            if let Some(due) = settings
                .schedule
                .next_run(last.map(|r| r.started_at + offset), now + offset)
            {
                out.insert(id, due - offset);
            }
        }
        Ok(out)
    }

    /// Runs until `shutdown`; then cancels what runs and returns.
    pub async fn run(&self, shutdown: Cancel) -> crate::Result<()> {
        let mut rx = self.rx.lock().await;
        let mut running = tokio::task::JoinSet::new();
        // A run that fails before it is recorded must not be retried at once.
        let mut tried: HashMap<AccountId, i64> = HashMap::new();
        let pause = i64::try_from(self.recheck.as_millis()).unwrap_or(60_000);
        let mut trash_checked = 0i64;
        loop {
            let due = self.due().await?;
            let now = self.clock.now_ms();
            // Trash past its time is purged by a successful sync; accounts
            // that do not sync now (signed out, disabled, unscheduled, or
            // failing) are seen to here, before any sync starts.
            if now - trash_checked >= 3_600_000 {
                trash_checked = now;
                let accounts = self.engine.inner.db(|c| c.reader()?.accounts()).await?;
                for a in accounts {
                    let due_now = due.get(&a.id).is_some_and(|&t| t <= now);
                    if !due_now
                        && !self.engine.is_running(a.id)
                        && let Err(e) = self.engine.expire_trash(a.id).await
                    {
                        tracing::warn!(account = a.id.get(), error = %e, "emptying the trash failed");
                    }
                    // The files' trash and the versions kept after a change.
                    if !due_now
                        && !self.engine.is_running(a.id)
                        && let Err(e) = self.engine.expire_files(a.id).await
                    {
                        tracing::warn!(account = a.id.get(), error = %e, "emptying the files' trash failed");
                    }
                }
            }
            for (&account, &at) in &due {
                let recent = tried.get(&account).is_some_and(|t| now - t < pause);
                if at <= now && !recent && !self.engine.is_running(account) {
                    tried.insert(account, now);
                    self.start(&mut running, account, RunCause::Schedule, &shutdown);
                }
            }
            let next = due
                .values()
                .filter(|&&t| t > now)
                .min()
                .map(|t| Duration::from_millis(u64::try_from(t - now).unwrap_or(0)))
                .unwrap_or(self.recheck)
                .min(self.recheck)
                .max(Duration::from_millis(200));
            tokio::select! {
                () = shutdown.cancelled() => break,
                () = tokio::time::sleep(next) => {}
                Some(account) = rx.recv() => {
                    if !self.engine.is_running(account) {
                        self.start(&mut running, account, RunCause::Manual, &shutdown);
                    }
                }
                Some(_) = running.join_next(), if !running.is_empty() => {}
            }
        }
        // Stop what runs at its next safe point.
        let accounts: Vec<AccountId> = self
            .engine
            .inner
            .active
            .lock()
            .map(|a| a.keys().copied().collect())
            .unwrap_or_default();
        for a in accounts {
            self.engine.cancel(a);
        }
        while running.join_next().await.is_some() {}
        Ok(())
    }

    fn start(
        &self,
        set: &mut tokio::task::JoinSet<()>,
        account: AccountId,
        cause: RunCause,
        shutdown: &Cancel,
    ) {
        let engine = self.engine.clone();
        let cancel = Cancel::new();
        let stop = shutdown.clone();
        let c2 = cancel.clone();
        set.spawn(async move {
            // A shutdown reaches this run too.
            let watcher = tokio::spawn(async move {
                stop.cancelled().await;
                c2.cancel();
            });
            let req = SyncRequest {
                cause,
                mode: SyncMode::Auto,
                download: true,
                cancel: Some(cancel),
                started_by: None,
            };
            if let Err(e) = engine.sync_account(account, req).await {
                tracing::warn!(account = account.get(), error = %e, "scheduled sync did not run");
            }
            watcher.abort();
        });
    }
}
