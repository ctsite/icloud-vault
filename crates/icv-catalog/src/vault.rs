//! The vault: what iCloud deletions do here, and the vault's own trash.
//!
//! The NAS keeps every photo it backed up. An asset's state in iCloud
//! (present, in iCloud's Recently Deleted, no longer in iCloud) is recorded
//! but does not move it: it stays in the timeline, its albums and search.
//! Only a person ("remove from the vault") or an account in mirror mode
//! sends a photo to the vault's trash, from where it can be restored for
//! the account's trash period and is then purged: its files are removed
//! (never one another item still uses), its rows go, and a tombstone keeps
//! later listings from bringing it back.
//!
//! In mirror mode, photos that left iCloud go to the trash some days later.
//! When unusually many would go at once the account waits for someone to
//! confirm (they go) or dismiss (they stay, kept for good); see
//! [`Writer::hold_account_deletions`].

use std::collections::BTreeSet;

use rusqlite::{Connection, OptionalExtension, params, params_from_iter};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::accounts::owner_of;
use crate::audit::{self, Actor, AuditEntry, role_of};
use crate::db::{Reader, Writer};
use crate::error::{Error, Result};
use crate::events::{self, EventDraft};
use crate::files;
use crate::ids::{AccountId, AssetId, FileId, LibraryId, SyncRunId, UserId};
use crate::ingest::{area_word, tombstone};
use crate::model::{
    Area, Destination, IN_PHOTO_LIBRARY, IcloudState, TrashReason, VaultMode, VaultPolicy,
    in_photo_library, parse_word,
};
use crate::notifications;
use crate::query::{AssetSummary, Page, SUMMARY_COLUMNS, summary_from_row};
use crate::scope::Viewer;
use crate::sql::placeholders;

/// The event and notification written when an account in mirror mode
/// waits for its deletions to be confirmed.
pub const ACCOUNT_DELETIONS_HELD: &str = "account.deletions_held";
/// An asset went to the vault's trash.
pub const ASSET_TRASHED: &str = "asset.trashed";
/// An asset came back from the vault's trash.
pub const ASSET_RESTORED: &str = "asset.restored";
/// The local copy of an asset was purged.
pub const ASSET_PURGED: &str = "asset.purged";

/// Mirror mode: what waits to go to the trash.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MirrorSummary {
    /// Photos that left iCloud and are due to go to the trash.
    pub due: i64,
    /// Photos in the library or hidden: what `due` is measured against.
    pub library_items: i64,
    /// Set while the account waits for a confirmation.
    pub held_at: Option<i64>,
}

/// A photo in the vault's trash.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrashItem {
    pub asset: AssetId,
    pub record_name: String,
    pub trashed_at: i64,
    pub trashed_by: Option<UserId>,
    pub reason: TrashReason,
    pub icloud_state: IcloudState,
}

/// A file to remove before an asset's rows are purged.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PurgeFile {
    pub file: FileId,
    pub destination: Destination,
    /// Relative to the destination's root.
    pub local_path: String,
}

/// What purging one asset removes from disk.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PurgePlan {
    pub asset: AssetId,
    pub account: AccountId,
    /// Files no other item refers to.
    pub files: Vec<PurgeFile>,
    /// Derivatives made here, relative to the cache root.
    pub derivatives: Vec<String>,
}

/// Photos of an account that live only in the vault.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VaultOnly {
    pub account: AccountId,
    pub items: i64,
    /// Bytes of their files in the backup folder.
    pub bytes: i64,
}

/// How many of an account's photos live only in the vault (not in the
/// trash; `extra` narrows them further, on `a`) and the bytes of their
/// backup files, each file counted once (two items may share an original).
fn vault_only_figures(c: &Connection, account: AccountId, extra: &str) -> Result<(i64, i64)> {
    let only = format!(
        "a.account_id = ?1 AND a.icloud_state <> 0 AND a.area <> 2 AND {IN_PHOTO_LIBRARY}{extra}"
    );
    let items: i64 = c.query_row(
        &format!("SELECT count(*) FROM assets a WHERE {only}"),
        [account],
        |r| r.get(0),
    )?;
    let bytes: i64 = c.query_row(
        &format!(
            "SELECT coalesce(sum(f.local_size), 0) FROM asset_files f
             WHERE f.destination = 'backup' AND f.local_path IS NOT NULL AND f.id IN (
                 SELECT x.id FROM assets a JOIN asset_files x ON x.asset_id = a.id WHERE {only}
                 UNION
                 SELECT x.id FROM assets a
                 JOIN masters m ON m.library_id = a.library_id AND m.record_name = a.master_record
                 JOIN asset_files x ON x.master_id = m.id WHERE {only})"
        ),
        [account],
        |r| r.get(0),
    )?;
    Ok((items, bytes))
}

/// The account's owner (or the service); nobody else, whatever their role.
pub(crate) fn require_owner(conn: &Connection, actor: &Actor, account: AccountId) -> Result<()> {
    if actor.is_system() {
        return Ok(());
    }
    match actor.user {
        Some(u) if role_of(conn, u)?.is_some() && owner_of(conn, account)? == Some(u) => Ok(()),
        _ => Err(Error::Forbidden("only the owner may do this")),
    }
}

fn emit_for(
    conn: &Connection,
    kind: &str,
    account: AccountId,
    asset: AssetId,
    hidden: bool,
    extra: Value,
    now: i64,
) -> Result<()> {
    let mut payload = files::asset_summary(conn, asset)?;
    if let (Value::Object(map), Value::Object(more)) = (&mut payload, extra) {
        map.extend(more);
    }
    events::emit(
        conn,
        &EventDraft {
            kind,
            account: Some(account),
            asset: Some(asset),
            run: None,
            hidden,
            payload,
        },
        now,
    )?;
    Ok(())
}

impl Writer<'_> {
    /// Sets an account's vault policy. Administrators or the owner;
    /// audited.
    pub fn set_vault_policy(
        &mut self,
        actor: &Actor,
        account: AccountId,
        policy: &VaultPolicy,
        now: i64,
    ) -> Result<()> {
        if policy.mirror_after_days < 0 || policy.trash_days < 0 {
            return Err(Error::Invalid("days cannot be negative".into()));
        }
        let tx = self.tx()?;
        crate::accounts::require_admin_or_owner(&tx, actor, account)?;
        // Photos taken out of iCloud would leave the vault too.
        if policy.mode == VaultMode::Mirror
            && crate::free_space::active_run(&tx, account)?.is_some()
        {
            let current: Option<String> = tx
                .query_row(
                    "SELECT vault_mode FROM accounts WHERE id = ?1",
                    [account],
                    |r| r.get(0),
                )
                .optional()?;
            if current.as_deref() != Some(VaultMode::Mirror.as_str()) {
                return Err(Error::Conflict(
                    "the account is freeing iCloud space".into(),
                ));
            }
        }
        let n = tx.execute(
            "UPDATE accounts SET vault_mode = ?2, mirror_after_days = ?3, trash_days = ?4,
                 mirror_since = CASE WHEN ?2 = 'mirror'
                                     THEN CASE WHEN vault_mode = 'mirror' THEN mirror_since
                                               ELSE ?5 END END,
                 deletions_held_at = CASE WHEN ?2 = 'mirror' THEN deletions_held_at END,
                 files_held_at = CASE WHEN ?2 = 'mirror' THEN files_held_at END,
                 updated_at = ?5
             WHERE id = ?1",
            params![
                account,
                policy.mode,
                policy.mirror_after_days,
                policy.trash_days,
                now
            ],
        )?;
        if n == 0 {
            return Err(Error::NotFound("account"));
        }
        audit::record(
            &tx,
            actor,
            &AuditEntry::new("account.vault_policy")
                .target("account", account.get())
                .account(account)
                .detail(json!(policy)),
            now,
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Moves assets of an account to the vault's trash ("remove from the
    /// vault", or the mirror mode). The owner;
    /// audited, with events. Assets already there, or of another account,
    /// are skipped. Returns how many moved.
    pub fn trash_assets(
        &mut self,
        actor: &Actor,
        account: AccountId,
        assets: &[AssetId],
        reason: TrashReason,
        now: i64,
    ) -> Result<usize> {
        let tx = self.tx()?;
        require_owner(&tx, actor, account)?;
        let mut moved = Vec::new();
        for &asset in assets {
            let row: Option<bool> = tx
                .prepare_cached(
                    "UPDATE assets SET area = 2, trashed_at = ?3, trashed_by = ?4, trash_reason = ?5,
                         updated_at = ?3
                     WHERE id = ?1 AND account_id = ?2 AND area <> 2 RETURNING hidden",
                )?
                .query_row(params![asset, account, now, actor.user, reason], |r| r.get(0))
                .optional()?;
            if let Some(hidden) = row {
                emit_for(
                    &tx,
                    ASSET_TRASHED,
                    account,
                    asset,
                    hidden,
                    json!({ "area": "trash", "reason": reason }),
                    now,
                )?;
                moved.push(asset);
            }
        }
        if !moved.is_empty() {
            let sample: Vec<AssetId> = moved.iter().take(100).copied().collect();
            audit::record(
                &tx,
                actor,
                &AuditEntry::new("assets.trash")
                    .target("account", account.get())
                    .account(account)
                    .detail(json!({ "count": moved.len(), "reason": reason, "assets": sample })),
                now,
            )?;
        }
        tx.commit()?;
        Ok(moved.len())
    }

    /// Brings assets back from the vault's trash to where they were. The
    /// owner; audited, with events.
    pub fn restore_assets(
        &mut self,
        actor: &Actor,
        account: AccountId,
        assets: &[AssetId],
        now: i64,
    ) -> Result<usize> {
        let tx = self.tx()?;
        require_owner(&tx, actor, account)?;
        let mut restored = Vec::new();
        for &asset in assets {
            let row: Option<bool> = tx
                .prepare_cached(
                    "UPDATE assets SET area = CASE WHEN hidden THEN 1 ELSE 0 END, trashed_at = NULL,
                         trashed_by = NULL, trash_reason = NULL,
                         mirror_keep = CASE WHEN icloud_state <> 0 THEN 1 ELSE 0 END,
                         updated_at = ?3
                     WHERE id = ?1 AND account_id = ?2 AND area = 2 RETURNING hidden",
                )?
                .query_row(params![asset, account, now], |r| r.get(0))
                .optional()?;
            if let Some(hidden) = row {
                emit_for(
                    &tx,
                    ASSET_RESTORED,
                    account,
                    asset,
                    hidden,
                    json!({ "area": if hidden { "hidden" } else { "library" } }),
                    now,
                )?;
                restored.push(asset);
            }
        }
        if !restored.is_empty() {
            let sample: Vec<AssetId> = restored.iter().take(100).copied().collect();
            audit::record(
                &tx,
                actor,
                &AuditEntry::new("assets.restore")
                    .target("account", account.get())
                    .account(account)
                    .detail(json!({ "count": restored.len(), "assets": sample })),
                now,
            )?;
        }
        tx.commit()?;
        Ok(restored.len())
    }

    /// Assets of an account in the vault's trash since before `before`
    /// (all when `None`), in id order after `after`: what a purge takes.
    pub fn trash_due(
        &mut self,
        account: AccountId,
        before: Option<i64>,
        after: Option<AssetId>,
        limit: usize,
    ) -> Result<Vec<AssetId>> {
        Ok(self
            .conn()
            .prepare_cached(
                "SELECT id FROM assets WHERE account_id = ?1 AND area = 2 AND id > ?2
                   AND (?3 IS NULL OR trashed_at <= ?3)
                 ORDER BY id LIMIT ?4",
            )?
            .query_map(
                params![
                    account,
                    after.map_or(0, AssetId::get),
                    before,
                    crate::audit::limit(limit)
                ],
                |r| r.get(0),
            )?
            .collect::<rusqlite::Result<_>>()?)
    }

    /// Mirror mode: photos that left iCloud before `left_before`, are not
    /// in the trash and were not kept, in id order after `after`.
    pub fn mirror_due(
        &mut self,
        account: AccountId,
        left_before: i64,
        after: Option<AssetId>,
        limit: usize,
    ) -> Result<Vec<AssetId>> {
        Ok(self
            .conn()
            .prepare_cached(concat!(
                "SELECT a.id FROM assets a WHERE a.account_id = ?1 AND a.icloud_state <> 0
                   AND a.area <> 2 AND a.mirror_keep = 0 AND a.left_icloud_at <= ?2
                   AND a.id > ?3 AND ",
                in_photo_library!(),
                " AND a.left_icloud_at >= (SELECT coalesce(mirror_since, 0) FROM accounts
                                           WHERE id = ?1)
                 ORDER BY a.id LIMIT ?4"
            ))?
            .query_map(
                params![
                    account,
                    left_before,
                    after.map_or(0, AssetId::get),
                    crate::audit::limit(limit)
                ],
                |r| r.get(0),
            )?
            .collect::<rusqlite::Result<_>>()?)
    }

    /// Mirror mode: marks the account as waiting for someone to confirm the
    /// photos due to go to the trash, writes [`ACCOUNT_DELETIONS_HELD`] and
    /// notifies the owner and the administrators. Returns `false` (and does
    /// nothing) when it was already waiting.
    pub fn hold_account_deletions(
        &mut self,
        account: AccountId,
        summary: &MirrorSummary,
        run: Option<SyncRunId>,
        now: i64,
    ) -> Result<bool> {
        let tx = self.tx()?;
        let n = tx.execute(
            "UPDATE accounts SET deletions_held_at = ?2, updated_at = ?2
             WHERE id = ?1 AND deletions_held_at IS NULL",
            params![account, now],
        )?;
        if n == 0 {
            return Ok(false);
        }
        let payload = json!({
            "account": account,
            "due": summary.due,
            "library_items": summary.library_items,
        });
        events::emit(
            &tx,
            &EventDraft {
                kind: ACCOUNT_DELETIONS_HELD,
                account: Some(account),
                asset: None,
                run,
                hidden: false,
                payload: payload.clone(),
            },
            now,
        )?;
        notifications::notify_account(
            &tx,
            account,
            ACCOUNT_DELETIONS_HELD,
            "warning",
            &payload,
            now,
        )?;
        tx.commit()?;
        Ok(true)
    }

    /// Ends an account's wait. With `keep`, the photos due to go to the
    /// trash are kept for good instead (dismissed: they stay until they are
    /// back in iCloud and leave it again); otherwise they may go (the
    /// engine moves them). The owner or an administrator; audited.
    /// Ends a hold that has nothing left to wait for (what was due came
    /// back to iCloud or was restored). Returns whether there was one.
    pub fn clear_empty_hold(&mut self, account: AccountId, now: i64) -> Result<bool> {
        let n = self.conn().execute(
            "UPDATE accounts SET deletions_held_at = NULL, updated_at = ?2
             WHERE id = ?1 AND deletions_held_at IS NOT NULL",
            params![account, now],
        )?;
        Ok(n > 0)
    }

    pub fn resolve_held_deletions(
        &mut self,
        actor: &Actor,
        account: AccountId,
        keep: bool,
        now: i64,
    ) -> Result<usize> {
        let tx = self.tx()?;
        crate::accounts::require_admin_or_owner(&tx, actor, account)?;
        let kept = if keep {
            tx.execute(
                concat!(
                    "UPDATE assets AS a SET mirror_keep = 1, updated_at = ?2
                     WHERE a.account_id = ?1 AND a.icloud_state <> 0 AND a.area <> 2
                       AND a.mirror_keep = 0 AND ",
                    in_photo_library!()
                ),
                params![account, now],
            )?
        } else {
            0
        };
        tx.execute(
            "UPDATE accounts SET deletions_held_at = NULL, updated_at = ?2 WHERE id = ?1",
            params![account, now],
        )?;
        audit::record(
            &tx,
            actor,
            &AuditEntry::new(if keep {
                "deletions.dismiss"
            } else {
                "deletions.confirm"
            })
            .target("account", account.get())
            .account(account)
            .detail(json!({ "kept": kept })),
            now,
        )?;
        tx.commit()?;
        Ok(kept)
    }

    /// The files purging `asset` removes: its own files, its master's when
    /// no item outside `batch` (the items purged together with it) uses
    /// that master, and its local derivatives; never a path another
    /// remaining row still refers to. `None` when the asset does not exist
    /// or is not in the vault's trash.
    pub fn purge_plan(&mut self, asset: AssetId, batch: &[AssetId]) -> Result<Option<PurgePlan>> {
        let conn = self.conn();
        let Some((account, library, area, master)) = conn
            .prepare_cached(
                "SELECT account_id, library_id, area, master_record FROM assets WHERE id = ?1",
            )?
            .query_row([asset], |r| {
                Ok((
                    r.get::<_, AccountId>(0)?,
                    r.get::<_, LibraryId>(1)?,
                    r.get::<_, i64>(2)?,
                    r.get::<_, Option<String>>(3)?,
                ))
            })
            .optional()?
        else {
            return Ok(None);
        };
        if Area::from_code(area) != Area::Trash {
            return Ok(None);
        }
        let master_id = master_alone(conn, library, master.as_deref(), asset, batch)?;
        let mut files: Vec<PurgeFile> = Vec::new();
        let mut ids: Vec<i64> = Vec::new();
        {
            let mut stmt = conn.prepare_cached(
                "SELECT id, destination, local_path FROM asset_files
                 WHERE (asset_id = ?1 OR master_id = ?2) AND local_path IS NOT NULL",
            )?;
            let rows = stmt.query_map(params![asset, master_id], |r| {
                Ok((
                    r.get::<_, FileId>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                ))
            })?;
            for row in rows {
                let (file, dest, path) = row?;
                ids.push(file.get());
                files.push(PurgeFile {
                    file,
                    destination: parse_word(&dest, Destination::parse)?,
                    local_path: path,
                });
            }
        }
        // A path another row keeps (a shared or adopted file) stays.
        let mut keep = Vec::new();
        for f in &files {
            let others: i64 = conn
                .prepare_cached(
                    "SELECT count(*) FROM asset_files
                     WHERE account_id = ?1 AND destination = ?2
                       AND local_path = ?3 COLLATE NOCASE AND id NOT IN (SELECT value FROM json_each(?4))",
                )?
                .query_row(
                    params![account, f.destination, f.local_path, json!(ids).to_string()],
                    |r| r.get(0),
                )?;
            keep.push(others == 0);
        }
        let files = files
            .into_iter()
            .zip(keep)
            .filter_map(|(f, k)| k.then_some(f))
            .collect();
        let derivatives = conn
            .prepare_cached(
                "SELECT path FROM derivatives WHERE asset_id = ?1 AND source = 'local'
                 AND path IS NOT NULL",
            )?
            .query_map([asset], |r| r.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        Ok(Some(PurgePlan {
            asset,
            account,
            files,
            derivatives,
        }))
    }

    /// Removes the rows of purged items (their files are already gone):
    /// the asset, its master when no other item uses it, their raw records
    /// and memberships. Leaves tombstones, writes [`ASSET_PURGED`] per item
    /// and one audit entry. Only items of `account` in the vault's trash
    /// are purged; others are skipped. Returns how many were purged.
    pub fn purge_assets(
        &mut self,
        actor: &Actor,
        account: AccountId,
        assets: &[AssetId],
        reason: &str,
        now: i64,
    ) -> Result<usize> {
        let tx = self.tx()?;
        require_owner(&tx, actor, account)?;
        let mut purged = Vec::new();
        let mut libraries = BTreeSet::new();
        for &asset in assets {
            let row: Option<(LibraryId, i64, String, Option<String>, bool)> = tx
                .prepare_cached(
                    "SELECT library_id, area, record_name, master_record, hidden FROM assets
                     WHERE id = ?1 AND account_id = ?2",
                )?
                .query_row(params![asset, account], |r| {
                    Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
                })
                .optional()?;
            let Some((library, area, record, master, hidden)) = row else {
                continue;
            };
            if Area::from_code(area) != Area::Trash {
                continue;
            }
            let mut payload = files::asset_summary(&tx, asset)?;
            if let Value::Object(map) = &mut payload {
                map.insert("area".into(), json!(area_word(Area::Trash)));
                map.insert("reason".into(), json!(reason));
            }
            events::emit(
                &tx,
                &EventDraft {
                    kind: ASSET_PURGED,
                    account: Some(account),
                    asset: Some(asset),
                    run: None,
                    hidden,
                    payload,
                },
                now,
            )?;
            if let Some(master_id) = master_alone(&tx, library, master.as_deref(), asset, &[])? {
                let name = master.as_deref().unwrap_or_default();
                tx.prepare_cached("DELETE FROM masters WHERE id = ?1")?
                    .execute([master_id])?;
                tombstone(&tx, library, name, "CPLMaster", now)?;
            }
            let members: Vec<String> = tx
                .prepare_cached(
                    "DELETE FROM album_members WHERE library_id = ?1 AND asset_record = ?2
                     RETURNING record_name",
                )?
                .query_map(params![library, record], |r| r.get(0))?
                .collect::<rusqlite::Result<_>>()?;
            for m in members {
                tx.prepare_cached(
                    "DELETE FROM raw_records WHERE library_id = ?1 AND record_name = ?2",
                )?
                .execute(params![library, m])?;
            }
            tx.prepare_cached("DELETE FROM assets WHERE id = ?1")?
                .execute([asset])?;
            tombstone(&tx, library, &record, "CPLAsset", now)?;
            purged.push(asset);
            libraries.insert(library);
        }
        // Albums deleted in iCloud that were kept for these photos alone.
        for library in libraries {
            crate::ingest::drop_empty_gone_albums(&tx, library)?;
        }
        if !purged.is_empty() {
            let sample: Vec<AssetId> = purged.iter().take(100).copied().collect();
            // The trash period at the time, for "after {days} days".
            let days: Option<i64> = tx
                .prepare_cached("SELECT trash_days FROM accounts WHERE id = ?1")?
                .query_row([account], |r| r.get(0))
                .optional()?;
            audit::record(
                &tx,
                actor,
                &AuditEntry::new("assets.purge")
                    .target("account", account.get())
                    .account(account)
                    .detail(json!({
                        "count": purged.len(),
                        "reason": reason,
                        "days": days,
                        "assets": sample,
                    })),
                now,
            )?;
        }
        tx.commit()?;
        Ok(purged.len())
    }
}

/// The master of `asset` when no asset row other than it and those in
/// `besides` uses it (and it exists).
fn master_alone(
    conn: &Connection,
    library: LibraryId,
    master: Option<&str>,
    asset: AssetId,
    besides: &[AssetId],
) -> Result<Option<i64>> {
    let Some(name) = master else {
        return Ok(None);
    };
    let besides: Vec<i64> = besides.iter().map(|a| a.get()).collect();
    let others: i64 = conn
        .prepare_cached(
            "SELECT count(*) FROM assets WHERE library_id = ?1 AND master_record = ?2 AND id <> ?3
             AND id NOT IN (SELECT value FROM json_each(?4))",
        )?
        .query_row(
            params![library, name, asset, json!(besides).to_string()],
            |r| r.get(0),
        )?;
    if others > 0 {
        return Ok(None);
    }
    Ok(conn
        .prepare_cached("SELECT id FROM masters WHERE library_id = ?1 AND record_name = ?2")?
        .query_row(params![library, name], |r| r.get(0))
        .optional()?)
}

impl Reader<'_> {
    /// Mirror mode: how many photos are due to go to the trash before
    /// `left_before`, against the library's size.
    pub fn mirror_summary(&self, account: AccountId, left_before: i64) -> Result<MirrorSummary> {
        self.snapshot(|c| {
            let due: i64 = c.query_row(
                concat!(
                    "SELECT count(*) FROM assets a WHERE a.account_id = ?1
                       AND a.icloud_state <> 0 AND a.area <> 2 AND a.mirror_keep = 0
                       AND a.left_icloud_at <= ?2 AND ",
                    in_photo_library!(),
                    " AND a.left_icloud_at >= (SELECT coalesce(mirror_since, 0) FROM accounts
                                               WHERE id = ?1)"
                ),
                params![account, left_before],
                |r| r.get(0),
            )?;
            let library_items: i64 = c.query_row(
                concat!(
                    "SELECT count(*) FROM assets a WHERE a.account_id = ?1
                       AND a.area IN (0, 1) AND ",
                    in_photo_library!()
                ),
                [account],
                |r| r.get(0),
            )?;
            let held_at: Option<i64> = c
                .query_row(
                    "SELECT deletions_held_at FROM accounts WHERE id = ?1",
                    [account],
                    |r| r.get(0),
                )
                .optional()?
                .ok_or(Error::NotFound("account"))?;
            Ok(MirrorSummary {
                due,
                library_items,
                held_at,
            })
        })
    }

    /// The vault's trash of an account, most recently trashed first. For
    /// the owner and administrators (the server checks).
    pub fn trash(&self, account: AccountId, limit: usize) -> Result<Vec<TrashItem>> {
        self.snapshot(|c| {
            let mut stmt = c.prepare_cached(
                "SELECT id, record_name, trashed_at, trashed_by, trash_reason, icloud_state
                 FROM assets WHERE account_id = ?1 AND area = 2
                 ORDER BY trashed_at DESC, id DESC LIMIT ?2",
            )?;
            Ok(stmt
                .query_map(params![account, crate::audit::limit(limit)], |r| {
                    let reason: Option<String> = r.get(4)?;
                    Ok(TrashItem {
                        asset: r.get(0)?,
                        record_name: r.get(1)?,
                        trashed_at: r.get::<_, Option<i64>>(2)?.unwrap_or(0),
                        trashed_by: r.get(3)?,
                        reason: parse_word(
                            reason.as_deref().unwrap_or("removed"),
                            TrashReason::parse,
                        )?,
                        icloud_state: IcloudState::from_code(r.get(5)?),
                    })
                })?
                .collect::<rusqlite::Result<_>>()?)
        })
    }

    /// An account's photos that left iCloud since `since` and are not in the
    /// trash, the most recent departures first (asset, record name, when it
    /// left, its iCloud state). For the command line; the website uses
    /// [`Reader::left_icloud`].
    pub fn left_icloud_of_account(
        &self,
        account: AccountId,
        since: i64,
        limit: usize,
    ) -> Result<Vec<(AssetId, String, i64, IcloudState)>> {
        self.snapshot(|c| {
            let mut stmt = c.prepare_cached(concat!(
                "SELECT a.id, a.record_name, a.left_icloud_at, a.icloud_state FROM assets a
                 WHERE a.account_id = ?1 AND a.icloud_state <> 0 AND a.area <> 2
                   AND a.left_icloud_at >= ?2 AND ",
                in_photo_library!(),
                " ORDER BY a.left_icloud_at DESC, a.id DESC LIMIT ?3"
            ))?;
            Ok(stmt
                .query_map(params![account, since, crate::audit::limit(limit)], |r| {
                    Ok((
                        r.get(0)?,
                        r.get(1)?,
                        r.get(2)?,
                        IcloudState::from_code(r.get(3)?),
                    ))
                })?
                .collect::<rusqlite::Result<_>>()?)
        })
    }

    /// How many of an account's photos (not in the trash, hidden ones
    /// included) live only in the vault, and the bytes of their backup
    /// files. For the command line and the administrators' overview.
    pub fn vault_only_of_account(&self, account: AccountId) -> Result<VaultOnly> {
        self.snapshot(|c| {
            let (items, bytes) = vault_only_figures(c, account, "")?;
            Ok(VaultOnly {
                account,
                items,
                bytes,
            })
        })
    }

    /// Photos the viewer sees that left iCloud within the last `days` and
    /// are not in the trash, the most recent departures first: the "recently
    /// deleted from iCloud" review. `before` continues after the last of
    /// the previous page (its departure time and id).
    pub fn left_icloud(
        &self,
        viewer: &Viewer,
        days: i64,
        before: Option<(i64, AssetId)>,
        limit: usize,
        now: i64,
    ) -> Result<Page<(AssetSummary, i64)>> {
        self.scoped(viewer, |c, scope| {
            scope.require_catalog()?;
            let accounts: Vec<i64> = scope.accounts.iter().map(|a| a.get()).collect();
            if accounts.is_empty() {
                return Ok(Page {
                    items: Vec::new(),
                    next: None,
                });
            }
            let since = now.saturating_sub(days.max(0).saturating_mul(86_400_000));
            let hidden = if scope.hidden {
                ""
            } else {
                " AND a.hidden = 0"
            };
            let (bt, bi) = before.map_or((i64::MAX, i64::MAX), |(t, i)| (t, i.get()));
            let sql = format!(
                "SELECT {SUMMARY_COLUMNS}, a.left_icloud_at FROM assets a
                 WHERE a.account_id IN ({}) AND a.icloud_state <> 0 AND a.area <> 2
                   AND {IN_PHOTO_LIBRARY} AND a.left_icloud_at >= ?{hidden}
                   AND (a.left_icloud_at < ? OR (a.left_icloud_at = ? AND a.id < ?))
                 ORDER BY a.left_icloud_at DESC, a.id DESC LIMIT ?",
                placeholders(accounts.len())
            );
            let mut args: Vec<i64> = accounts;
            let n = i64::try_from(limit.clamp(1, 1000)).unwrap_or(100);
            args.extend([since, bt, bt, bi, n + 1]);
            let mut stmt = c.prepare(&sql)?;
            let rows: Vec<(AssetSummary, i64)> = stmt
                .query_map(params_from_iter(args.iter()), |r| {
                    Ok((summary_from_row(r)?, r.get(crate::query::SUMMARY_LEN)?))
                })?
                .collect::<rusqlite::Result<_>>()?;
            let mut items = rows;
            let more = items.len() as i64 > n;
            items.truncate(usize::try_from(n).unwrap_or(100));
            let mut summaries: Vec<AssetSummary> = items.iter().map(|(s, _)| s.clone()).collect();
            crate::query::fill_thumbs(c, &mut summaries)?;
            for ((s, _), filled) in items.iter_mut().zip(summaries) {
                *s = filled;
            }
            let next = if more {
                items.last().map(|(s, t)| crate::query::Cursor {
                    key: *t,
                    id: s.id.get(),
                })
            } else {
                None
            };
            Ok(Page { items, next })
        })
    }

    /// Per account the viewer sees: how many photos (not in the trash)
    /// live only in the vault, and the bytes of their backup files, for
    /// "freed for iCloud". Hidden photos count only for viewers who may
    /// see them.
    pub fn vault_only(&self, viewer: &Viewer) -> Result<Vec<VaultOnly>> {
        self.scoped(viewer, |c, scope| {
            scope.require_catalog()?;
            let hidden = if scope.hidden {
                ""
            } else {
                " AND a.hidden = 0"
            };
            let mut out = Vec::new();
            let mut seen = BTreeSet::new();
            for &account in &scope.accounts {
                if !seen.insert(account) {
                    continue;
                }
                let (items, bytes) = vault_only_figures(c, account, hidden)?;
                out.push(VaultOnly {
                    account,
                    items,
                    bytes,
                });
            }
            Ok(out)
        })
    }
}
