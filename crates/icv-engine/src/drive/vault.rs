//! The vault for files: removing from it (the files' trash), restoring,
//! clearing (the files leave the NAS), mirror mode, the end of the trash
//! period, and the end of the 30 days earlier contents are kept.

use std::path::{Path, PathBuf};

use icv_catalog::{Account, AccountId, Actor, DriveItemId, TrashReason, VaultMode};

use crate::error::{EngineError, Result};
use crate::fsx;
use crate::progress::{EngineEvent, FilesChange};
use crate::{Engine, PURGE_EMPTY, PURGE_EXPIRED, PURGE_NOW};

/// What the vault did for an account's files after a sync.
#[derive(Debug, Default, Clone, Copy, serde::Serialize)]
pub struct FilesVaultReport {
    /// Rows mirror mode moved to the trash.
    pub mirrored: u64,
    /// Rows cleared at the end of the trash period.
    pub purged: u64,
    /// Files removed from the NAS (contents and kept versions).
    pub files_removed: u64,
    /// Earlier contents past their 30 days.
    pub versions_removed: u64,
}

/// Which rows of the files' trash to clear.
#[derive(Debug, Clone)]
pub enum FilesPurge {
    Items(Vec<DriveItemId>),
    All,
}

async fn files_root(engine: &Engine, account: AccountId) -> Result<Option<PathBuf>> {
    let cfg = engine
        .inner
        .db(move |c| c.reader()?.files_config(account))
        .await?;
    Ok(cfg.and_then(|c| c.dir).map(PathBuf::from))
}

/// Removes a file below `root` (no links followed); a missing one is fine.
fn remove_under(root: &Path, rel: &str) -> Result<bool> {
    match fsx::check_no_links(root, rel) {
        Ok(path) => {
            let gone = fsx::remove_if_exists(&path).map_err(|e| EngineError::io(&path, e))?;
            if let Some(dir) = path.parent() {
                fsx::prune_empty_dirs(root, dir);
            }
            Ok(gone)
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(EngineError::io(root.join(rel), e)),
    }
}

/// Clears rows of the trash: their files, then their rows. Returns (rows,
/// files removed).
async fn purge_rows(
    engine: &Engine,
    account: AccountId,
    actor: &Actor,
    roots: Vec<DriveItemId>,
    reason: &str,
) -> Result<(u64, u64)> {
    if roots.is_empty() {
        return Ok((0, 0));
    }
    let inner = &engine.inner;
    let _trash = engine.trash_lock(account).lock_owned().await;
    let root = files_root(engine, account).await?;
    let r2 = roots.clone();
    let (files, folders) = inner
        .db(move |c| c.writer()?.drive_purge_plan(account, &r2))
        .await?;
    let mut removed = 0u64;
    if let Some(root) = &root {
        for f in &files {
            if remove_under(root, f)? {
                removed += 1;
            }
        }
        for d in &folders {
            if let Ok(p) = fsx::check_no_links(root, d) {
                // Only empty folders go: anything else in them stays.
                let _ = std::fs::remove_dir(&p);
                if let Some(parent) = p.parent() {
                    fsx::prune_empty_dirs(root, parent);
                }
            }
        }
    }
    let actor = actor.clone();
    let reason = reason.to_owned();
    let n = inner
        .db(move |c| {
            c.writer()?.purge_drive_items(
                &actor,
                account,
                &roots,
                &reason,
                icv_catalog::time::now_ms(),
            )
        })
        .await?;
    Ok((n as u64, removed))
}

/// After a sync (or every hour for accounts that do not sync): mirror
/// mode, the end of the trash period, earlier contents past their days.
pub(crate) async fn after_sync(engine: &Engine, acct: &Account) -> Result<FilesVaultReport> {
    let inner = &engine.inner;
    let account = acct.id;
    let now = icv_catalog::time::now_ms();
    let mut report = FilesVaultReport::default();
    if acct.policy.mode == VaultMode::Mirror
        && let Some(before) = acct.policy.mirror_before(now)
    {
        let due = inner
            .db(move |c| c.writer()?.drive_mirror_due(account, before))
            .await?;
        if !due.is_empty() {
            let n = inner
                .db(move |c| {
                    c.writer()?.trash_drive_items(
                        &Actor::system(),
                        account,
                        &due,
                        TrashReason::Mirror,
                        now,
                    )
                })
                .await?;
            report.mirrored = n as u64;
        }
    }
    let before = acct.policy.purge_before(now);
    let due = inner
        .db(move |c| c.writer()?.drive_trash_due(account, Some(before)))
        .await?;
    let (purged, files) = purge_rows(engine, account, &Actor::system(), due, PURGE_EXPIRED).await?;
    report.purged = purged;
    report.files_removed = files;
    let versions = inner
        .db(move |c| c.writer()?.drive_versions_due(account, now))
        .await?;
    if !versions.is_empty() {
        let root = files_root(engine, account).await?;
        let mut gone = Vec::new();
        for (id, path) in versions {
            if let (Some(root), Some(p)) = (&root, &path) {
                remove_under(root, p)?;
            }
            gone.push(id);
        }
        report.versions_removed = gone.len() as u64;
        inner
            .db(move |c| c.writer()?.drop_drive_files(&gone))
            .await?;
    }
    if report.mirrored > 0 || report.purged > 0 {
        engine.emit(EngineEvent::FilesChanged {
            account,
            reason: FilesChange::Purged,
        });
    }
    Ok(report)
}

impl Engine {
    /// Removes files and folders from the vault: they go to the files'
    /// trash (restorable for the account's trash period). The owner or the
    /// super administrator.
    pub async fn trash_files(
        &self,
        actor: &Actor,
        account: AccountId,
        items: Vec<DriveItemId>,
    ) -> Result<usize> {
        let a = actor.clone();
        let now = icv_catalog::time::now_ms();
        let n = self
            .inner
            .db(move |c| {
                c.writer()?
                    .trash_drive_items(&a, account, &items, TrashReason::Removed, now)
            })
            .await?;
        if n > 0 {
            self.emit(EngineEvent::FilesChanged {
                account,
                reason: FilesChange::Removed,
            });
        }
        Ok(n)
    }

    /// Brings rows of the files' trash back. It waits while a purge of the
    /// account removes files.
    pub async fn restore_files(
        &self,
        actor: &Actor,
        account: AccountId,
        items: Vec<DriveItemId>,
    ) -> Result<usize> {
        let _trash = self.trash_lock(account).lock_owned().await;
        let a = actor.clone();
        let now = icv_catalog::time::now_ms();
        let n = self
            .inner
            .db(move |c| c.writer()?.restore_drive_items(&a, account, &items, now))
            .await?;
        if n > 0 {
            self.emit(EngineEvent::FilesChanged {
                account,
                reason: FilesChange::Restored,
            });
        }
        Ok(n)
    }

    /// Clears rows of the files' trash now (the given ones, or all), their
    /// files leaving the NAS. Refused (busy) while the account syncs.
    pub async fn purge_files(
        &self,
        actor: &Actor,
        account: AccountId,
        selection: FilesPurge,
    ) -> Result<u64> {
        let _active = self.activate(account, Default::default())?;
        let (roots, reason) = match selection {
            FilesPurge::Items(ids) => (ids, PURGE_NOW),
            FilesPurge::All => (
                self.inner
                    .db(move |c| c.writer()?.drive_trash_due(account, None))
                    .await?,
                PURGE_EMPTY,
            ),
        };
        let (n, _) = purge_rows(self, account, actor, roots, reason).await?;
        if n > 0 {
            self.emit(EngineEvent::FilesChanged {
                account,
                reason: FilesChange::Purged,
            });
        }
        Ok(n)
    }

    /// The end of the files' trash period and of kept versions, outside a
    /// sync (for accounts that do not sync for a while).
    pub async fn expire_files(&self, account: AccountId) -> Result<FilesVaultReport> {
        let _active = self.activate(account, Default::default())?;
        let acct = self
            .inner
            .db(move |c| c.reader()?.account(account))
            .await?
            .ok_or_else(|| EngineError::Invalid("no such account".into()))?;
        after_sync(self, &acct).await
    }
}
