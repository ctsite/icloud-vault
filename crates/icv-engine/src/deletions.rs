//! What iCloud deletions do here, and the vault's own trash.
//!
//! The NAS is the vault: a photo it backed up stays in the timeline, its
//! albums and search when iCloud deletes it; only its iCloud state is
//! recorded (the catalog does this while it takes in changes). What a
//! person no longer wants goes to the vault's trash ("remove from the
//! vault"), from where it can be restored for the account's trash period
//! and is then purged: its files go from the backup folder and the cache
//! (never one another item still uses), then its rows, with a tombstone and
//! an `asset.purged` event.
//!
//! An account in mirror mode sends photos that left iCloud to the trash, at
//! once or some days later. When a sync would send unusually many at once
//! ([`MassDeletionGuard`](crate::config::MassDeletionGuard)) the account
//! waits instead; confirming lets them go, dismissing keeps them for good.

use icv_catalog::{Account, AccountId, Actor, AssetId, SyncRunId, TrashReason, VaultMode};
use serde::Serialize;

use crate::Engine;
use crate::config::AccountSettings;
use crate::error::{EngineError, Result};
use crate::fsx;
use crate::hooks::{HookPoint, reach};
use crate::progress::{EngineEvent, LibraryChange};

/// What the deletion step of a run (or an operation) did.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct DeletionReport {
    /// Mirror mode: photos that left iCloud and are due for the trash.
    pub due_for_mirror: i64,
    /// Mirror mode: moved to the trash.
    pub mirrored: u64,
    /// Mirror mode: the account waits for a confirmation.
    pub awaiting_confirmation: bool,
    /// Purged from the trash.
    pub purged: u64,
    pub files_removed: u64,
}

/// Which photos a purge takes from the trash.
#[derive(Debug, Clone)]
pub enum PurgeSelection {
    /// Everything in the trash ("empty the trash").
    All,
    Assets(Vec<AssetId>),
}

const BATCH: usize = 200;

/// Why photos were purged, as the audit log records it: chosen photos
/// cleared now, the whole trash emptied, or the trash period over.
pub const PURGE_NOW: &str = "now";
pub const PURGE_EMPTY: &str = "empty";
pub const PURGE_EXPIRED: &str = "expired";

pub(crate) async fn after_sync(
    engine: &Engine,
    acct: &Account,
    settings: &AccountSettings,
    run: Option<SyncRunId>,
) -> Result<DeletionReport> {
    let mut report = DeletionReport::default();
    if acct.policy.mode == VaultMode::Mirror {
        mirror(engine, acct, settings, run, &mut report).await?;
    }
    let (purged, files) = purge_expired(engine, acct).await?;
    report.purged = purged;
    report.files_removed = files;
    Ok(report)
}

/// Mirror mode: sends the photos that left iCloud long enough ago to the
/// trash, unless that is too many at once.
async fn mirror(
    engine: &Engine,
    acct: &Account,
    settings: &AccountSettings,
    run: Option<SyncRunId>,
    report: &mut DeletionReport,
) -> Result<()> {
    let inner = &engine.inner;
    let account = acct.id;
    let Some(before) = acct.policy.mirror_before(icv_catalog::time::now_ms()) else {
        return Ok(());
    };
    let summary = inner
        .db(move |c| c.reader()?.mirror_summary(account, before))
        .await?;
    report.due_for_mirror = summary.due;
    if summary.held_at.is_some() {
        if summary.due > 0 {
            report.awaiting_confirmation = true;
            return Ok(());
        }
        // Nothing is due any more (back in iCloud, say): the hold ends.
        let now = icv_catalog::time::now_ms();
        inner
            .db(move |c| c.writer()?.clear_empty_hold(account, now))
            .await?;
    }
    if summary.due == 0 {
        return Ok(());
    }
    let guard = settings.options.mass_deletion;
    let due = u64::try_from(summary.due).unwrap_or(0);
    let library = u64::try_from(summary.library_items).unwrap_or(0);
    if guard.trips(due, library) {
        let now = icv_catalog::time::now_ms();
        let s = summary.clone();
        inner
            .db(move |c| c.writer()?.hold_account_deletions(account, &s, run, now))
            .await?;
        tracing::warn!(
            account = account.get(),
            due,
            library,
            "mirror deletions held for confirmation"
        );
        engine.emit(EngineEvent::DeletionsHeld {
            account,
            held: summary.due,
        });
        report.awaiting_confirmation = true;
        return Ok(());
    }
    report.mirrored = mirror_now(engine, account, before).await?;
    Ok(())
}

/// Moves every photo due for the mirror's trash there.
async fn mirror_now(engine: &Engine, account: AccountId, before: i64) -> Result<u64> {
    let inner = &engine.inner;
    let mut moved = 0u64;
    loop {
        let ids = inner
            .db(move |c| c.writer()?.mirror_due(account, before, None, BATCH))
            .await?;
        if ids.is_empty() {
            break;
        }
        let now = icv_catalog::time::now_ms();
        let n = inner
            .db(move |c| {
                c.writer()?
                    .trash_assets(&Actor::system(), account, &ids, TrashReason::Mirror, now)
            })
            .await?;
        moved += n as u64;
        if n == 0 {
            break;
        }
    }
    if moved > 0 {
        engine.emit(EngineEvent::LibraryChanged {
            account,
            reason: LibraryChange::Removed,
        });
    }
    Ok(moved)
}

/// Purges what stayed in the trash longer than the account's trash period.
/// Returns (purged, files removed).
async fn purge_expired(engine: &Engine, acct: &Account) -> Result<(u64, u64)> {
    let inner = &engine.inner;
    let account = acct.id;
    let before = acct.policy.purge_before(icv_catalog::time::now_ms());
    let mut purged = 0u64;
    let mut files = 0u64;
    loop {
        let ids = inner
            .db(move |c| c.writer()?.trash_due(account, Some(before), None, BATCH))
            .await?;
        if ids.is_empty() {
            break;
        }
        let (n, f) = purge_ids(engine, acct, &Actor::system(), ids, PURGE_EXPIRED).await?;
        purged += n;
        files += f;
        if n == 0 {
            break;
        }
    }
    if purged > 0 {
        engine.emit(EngineEvent::LibraryChanged {
            account,
            reason: LibraryChange::Purged,
        });
    }
    Ok((purged, files))
}

/// Removes the files of these trashed photos, then their rows. Returns
/// (photos, files removed).
async fn purge_ids(
    engine: &Engine,
    acct: &Account,
    actor: &Actor,
    ids: Vec<AssetId>,
    reason: &str,
) -> Result<(u64, u64)> {
    let inner = &engine.inner;
    let account = acct.id;
    // A restore waits while files of the trash are being removed.
    let _trash = engine.trash_lock(account).lock_owned().await;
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
            // A shared album's file while the account has the older
            // layout cannot be found: it stays where it is.
            let Some(root) = inner.library_root(acct, f.destination) else {
                continue;
            };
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
        let cache = inner.config.cache_dir.clone();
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
    async fn account_of(&self, account: AccountId) -> Result<Account> {
        self.inner
            .db(move |c| c.reader()?.account(account))
            .await?
            .ok_or_else(|| EngineError::Invalid("no such account".into()))
    }

    /// Removes photos from the vault: they go to its trash (restorable for
    /// the account's trash period). The owner.
    pub async fn trash(
        &self,
        actor: &Actor,
        account: AccountId,
        assets: Vec<AssetId>,
    ) -> Result<usize> {
        let a = actor.clone();
        let now = icv_catalog::time::now_ms();
        let n = self
            .inner
            .db(move |c| {
                c.writer()?
                    .trash_assets(&a, account, &assets, TrashReason::Removed, now)
            })
            .await?;
        if n > 0 {
            self.emit(EngineEvent::LibraryChanged {
                account,
                reason: LibraryChange::Removed,
            });
        }
        Ok(n)
    }

    /// Brings photos back from the trash. It waits while a purge of the
    /// account removes files (it may be erasing these very ones); a sync
    /// does not stop it.
    pub async fn restore(
        &self,
        actor: &Actor,
        account: AccountId,
        assets: Vec<AssetId>,
    ) -> Result<usize> {
        let _trash = self.trash_lock(account).lock_owned().await;
        let a = actor.clone();
        let now = icv_catalog::time::now_ms();
        let n = self
            .inner
            .db(move |c| c.writer()?.restore_assets(&a, account, &assets, now))
            .await?;
        if n > 0 {
            self.emit(EngineEvent::LibraryChanged {
                account,
                reason: LibraryChange::Restored,
            });
        }
        Ok(n)
    }

    /// Purges what stayed in the account's trash longer than its trash
    /// period, outside a sync (a sync does it at its end): for accounts
    /// that do not sync for a while, such as one that needs to be signed in
    /// again.
    pub async fn expire_trash(&self, account: AccountId) -> Result<DeletionReport> {
        let _active = self.activate(account, Default::default())?;
        let acct = self.account_of(account).await?;
        let (purged, files_removed) = purge_expired(self, &acct).await?;
        Ok(DeletionReport {
            purged,
            files_removed,
            ..DeletionReport::default()
        })
    }

    /// Purges photos from the trash now (all of it, or the given ones; any
    /// other photo is left alone). Audited as done by `actor`.
    pub async fn purge(
        &self,
        actor: &Actor,
        account: AccountId,
        selection: PurgeSelection,
    ) -> Result<DeletionReport> {
        let _active = self.activate(account, Default::default())?;
        let acct = self.account_of(account).await?;
        let mut report = DeletionReport::default();
        match selection {
            PurgeSelection::Assets(ids) => {
                for chunk in ids.chunks(BATCH) {
                    let (n, f) = purge_ids(self, &acct, actor, chunk.to_vec(), PURGE_NOW).await?;
                    report.purged += n;
                    report.files_removed += f;
                }
            }
            PurgeSelection::All => loop {
                let ids = self
                    .inner
                    .db(move |c| c.writer()?.trash_due(account, None, None, BATCH))
                    .await?;
                if ids.is_empty() {
                    break;
                }
                let (n, f) = purge_ids(self, &acct, actor, ids, PURGE_EMPTY).await?;
                report.purged += n;
                report.files_removed += f;
                if n == 0 {
                    break;
                }
            },
        }
        if report.purged > 0 {
            self.emit(EngineEvent::LibraryChanged {
                account,
                reason: LibraryChange::Purged,
            });
        }
        Ok(report)
    }

    /// Mirror mode: lets the held photos go to the trash now.
    pub async fn confirm_deletions(
        &self,
        actor: &Actor,
        account: AccountId,
    ) -> Result<DeletionReport> {
        let _active = self.activate(account, Default::default())?;
        let a = actor.clone();
        let now = icv_catalog::time::now_ms();
        self.inner
            .db(move |c| c.writer()?.resolve_held_deletions(&a, account, false, now))
            .await?;
        let acct = self.account_of(account).await?;
        let mut report = DeletionReport::default();
        if let Some(before) = acct.policy.mirror_before(now) {
            report.mirrored = mirror_now(self, account, before).await?;
        }
        Ok(report)
    }

    /// Mirror mode: keeps the held photos for good instead.
    pub async fn dismiss_deletions(&self, actor: &Actor, account: AccountId) -> Result<usize> {
        let _active = self.activate(account, Default::default())?;
        let a = actor.clone();
        let now = icv_catalog::time::now_ms();
        self.inner
            .db(move |c| c.writer()?.resolve_held_deletions(&a, account, true, now))
            .await
    }
}
