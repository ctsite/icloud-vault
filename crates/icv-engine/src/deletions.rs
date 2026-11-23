//! What happens after iCloud deletes items: the mass-deletion guard at the
//! end of a sync, confirming or dismissing held deletions, the retention
//! policy, and purging local copies.
//!
//! * Every sync stages the deletions it finds (the catalog's hold). At the
//!   end the engine counts the items that would leave the library; below
//!   the account's [`MassDeletionGuard`](crate::config::MassDeletionGuard)
//!   they are applied at once, above it the account waits for its owner or
//!   an administrator, who confirms (apply) or dismisses (apply, but keep
//!   the local copies whatever the retention policy says). While an
//!   account waits, nothing is purged automatically.
//! * Retention acts only on items in "deleted in iCloud", never on those
//!   in Recently Deleted: keep (default), purge after N days, or mirror.
//!   Items that iCloud deleted before any file of theirs was written hold
//!   nothing and are dropped whatever the policy.
//! * A purge removes the item's files from the backup folder and the
//!   cache (never a file another item still uses), then its rows, leaving
//!   a tombstone and an `asset.purged` event; manual purges are audited.

use icv_catalog::{Account, AccountId, Actor, AssetId, Destination, SyncRunId};
use serde::Serialize;

use crate::Engine;
use crate::config::AccountSettings;
use crate::error::{EngineError, Result};
use crate::fsx;
use crate::hooks::{HookPoint, reach};
use crate::progress::EngineEvent;

/// What the deletion step of a run (or an operation) did.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct DeletionReport {
    /// Deletions found waiting at the end of the run.
    pub held: i64,
    /// Applied at once (below the threshold).
    pub released: u64,
    /// The account now waits for a confirmation.
    pub awaiting_confirmation: bool,
    /// Purged by the retention policy.
    pub purged: u64,
    /// Dropped because nothing of them was ever written.
    pub dropped_without_files: u64,
    pub files_removed: u64,
}

/// Which items a manual purge takes.
#[derive(Debug, Clone)]
pub enum PurgeSelection {
    /// Everything in "deleted in iCloud".
    All,
    Assets(Vec<AssetId>),
}

const BATCH: usize = 200;

pub(crate) async fn after_sync(
    engine: &Engine,
    acct: &Account,
    settings: &AccountSettings,
    run: Option<SyncRunId>,
) -> Result<DeletionReport> {
    let inner = &engine.inner;
    let account = acct.id;
    let mut report = DeletionReport::default();
    let summary = inner
        .db(move |c| c.reader()?.deletion_hold_summary(account))
        .await?;
    report.held = summary.held;
    let mut waiting = summary.held_at.is_some();
    if summary.held > 0 && !waiting {
        let guard = settings.options.mass_deletion;
        let held = u64::try_from(summary.held).unwrap_or(0);
        let library = u64::try_from(summary.library_items).unwrap_or(0);
        if guard.trips(held, library) {
            let now = icv_catalog::time::now_ms();
            let s = summary.clone();
            inner
                .db(move |c| c.writer()?.hold_account_deletions(account, &s, run, now))
                .await?;
            tracing::warn!(
                account = account.get(),
                held,
                library,
                "deletions held for confirmation"
            );
            engine.emit(EngineEvent::DeletionsHeld {
                account,
                held: summary.held,
            });
            waiting = true;
        } else {
            let now = icv_catalog::time::now_ms();
            let r = inner
                .db(move |c| {
                    c.writer()?.release_deletion_holds(
                        &Actor::system(),
                        account,
                        None,
                        false,
                        None,
                        run,
                        now,
                    )
                })
                .await?;
            report.released = r.released;
        }
    }
    report.awaiting_confirmation = waiting;
    if !waiting {
        let (purged, dropped, files) = apply_retention(engine, acct).await?;
        report.purged = purged;
        report.dropped_without_files = dropped;
        report.files_removed = files;
    }
    Ok(report)
}

/// Drops file-less deleted items and purges what the policy says is due.
/// Returns (purged, dropped, files removed).
pub(crate) async fn apply_retention(engine: &Engine, acct: &Account) -> Result<(u64, u64, u64)> {
    let inner = &engine.inner;
    let account = acct.id;
    let mut dropped = 0u64;
    let mut files = 0u64;
    loop {
        let ids = inner
            .db(move |c| {
                c.writer()?
                    .purge_candidates(account, None, true, true, None, BATCH)
            })
            .await?;
        if ids.is_empty() {
            break;
        }
        let (n, f) = purge_ids(engine, acct, &Actor::system(), ids, "nothing written").await?;
        dropped += n;
        files += f;
        if n == 0 {
            break;
        }
    }
    let mut purged = 0u64;
    if let Some(before) = acct.retention.purge_before(icv_catalog::time::now_ms()) {
        loop {
            let ids = inner
                .db(move |c| {
                    c.writer()?
                        .purge_candidates(account, Some(before), false, false, None, BATCH)
                })
                .await?;
            if ids.is_empty() {
                break;
            }
            let (n, f) = purge_ids(engine, acct, &Actor::system(), ids, "retention").await?;
            purged += n;
            files += f;
            if n == 0 {
                break;
            }
        }
    }
    Ok((purged, dropped, files))
}

/// Removes the files of these items, then their rows. Returns (items,
/// files removed).
async fn purge_ids(
    engine: &Engine,
    acct: &Account,
    actor: &Actor,
    ids: Vec<AssetId>,
    reason: &str,
) -> Result<(u64, u64)> {
    let inner = &engine.inner;
    let account = acct.id;
    let mut files = 0u64;
    for &asset in &ids {
        let batch = ids.clone();
        let Some(plan) = inner
            .db(move |c| c.writer()?.purge_plan(asset, &batch))
            .await?
        else {
            continue;
        };
        for f in &plan.files {
            let root = inner.library_root(acct, f.destination);
            match fsx::check_no_links(&root, &f.local_path) {
                Ok(path) => {
                    if fsx::remove_if_exists(&path).map_err(|e| EngineError::io(&path, e))? {
                        files += 1;
                    }
                    if let Some(dir) = path.parent() {
                        fsx::prune_empty_dirs(&root, dir);
                    }
                }
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => return Err(EngineError::io(root.join(&f.local_path), e)),
            }
        }
        let cache = inner.library_root(acct, Destination::Cache);
        for d in &plan.derivatives {
            if let Ok(path) = fsx::check_no_links(&cache, d) {
                let _ = fsx::remove_if_exists(&path);
            }
        }
        reach(
            &inner.config.hooks,
            HookPoint::PurgeFilesRemoved { asset: asset.get() },
        )
        .await;
    }
    let actor = actor.clone();
    let reason = reason.to_owned();
    let n = inner
        .db(move |c| {
            c.writer()?
                .purge_assets(&actor, account, &ids, &reason, icv_catalog::time::now_ms())
        })
        .await?;
    Ok((n as u64, files))
}

impl Engine {
    /// Applies an account's held deletions (the owner or an administrator
    /// confirmed them), then its retention policy.
    pub async fn confirm_deletions(
        &self,
        actor: &Actor,
        account: AccountId,
    ) -> Result<DeletionReport> {
        self.release(actor, account, false, "deletions.confirm")
            .await
    }

    /// Applies an account's held deletions but keeps the local copies of
    /// those items whatever the retention policy says (the owner did not
    /// expect them to be deleted).
    pub async fn dismiss_deletions(
        &self,
        actor: &Actor,
        account: AccountId,
    ) -> Result<DeletionReport> {
        self.release(actor, account, true, "deletions.dismiss")
            .await
    }

    async fn release(
        &self,
        actor: &Actor,
        account: AccountId,
        retain: bool,
        action: &'static str,
    ) -> Result<DeletionReport> {
        let _active = self.activate(account, Default::default())?;
        let inner = &self.inner;
        let a = actor.clone();
        let now = icv_catalog::time::now_ms();
        let r = inner
            .db(move |c| {
                c.writer()?.release_deletion_holds(
                    &a,
                    account,
                    None,
                    retain,
                    Some(action),
                    None,
                    now,
                )
            })
            .await?;
        let acct = inner
            .db(move |c| c.reader()?.account(account))
            .await?
            .ok_or_else(|| EngineError::Invalid("no such account".into()))?;
        let mut report = DeletionReport {
            released: r.released,
            ..DeletionReport::default()
        };
        if acct.deletions_held_at.is_none() {
            let (purged, dropped, files) = apply_retention(self, &acct).await?;
            report.purged = purged;
            report.dropped_without_files = dropped;
            report.files_removed = files;
        }
        Ok(report)
    }

    /// Purges local copies of items in "deleted in iCloud" (also those the
    /// owner chose to keep). Audited as done by `actor`.
    pub async fn purge(
        &self,
        actor: &Actor,
        account: AccountId,
        selection: PurgeSelection,
    ) -> Result<DeletionReport> {
        let _active = self.activate(account, Default::default())?;
        let inner = &self.inner;
        let acct = inner
            .db(move |c| c.reader()?.account(account))
            .await?
            .ok_or_else(|| EngineError::Invalid("no such account".into()))?;
        let mut report = DeletionReport::default();
        match selection {
            PurgeSelection::Assets(ids) => {
                for chunk in ids.chunks(BATCH) {
                    let (n, f) = purge_ids(self, &acct, actor, chunk.to_vec(), "manual").await?;
                    report.purged += n;
                    report.files_removed += f;
                }
            }
            PurgeSelection::All => loop {
                let ids = inner
                    .db(move |c| {
                        c.writer()?
                            .purge_candidates(account, None, true, false, None, BATCH)
                    })
                    .await?;
                if ids.is_empty() {
                    break;
                }
                let (n, f) = purge_ids(self, &acct, actor, ids, "manual").await?;
                report.purged += n;
                report.files_removed += f;
                if n == 0 {
                    break;
                }
            },
        }
        Ok(report)
    }

    /// Items of an account in "deleted in iCloud", in id order.
    pub async fn deleted_items(&self, account: AccountId, limit: usize) -> Result<Vec<AssetId>> {
        self.inner
            .db(move |c| {
                c.writer()?
                    .purge_candidates(account, None, true, false, None, limit)
            })
            .await
    }
}
