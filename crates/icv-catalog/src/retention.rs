//! Deletions in iCloud: the hold that keeps a sync's deletions back until
//! they are released or confirmed, the account's retention policy, and the
//! purge of local copies.
//!
//! A sync applies its batches with [`ChangeBatch::hold_deletions`]: an
//! asset in the library that iCloud deleted keeps its place and the
//! deletion waits in `deletion_holds`. At the end of the run the engine
//! counts the holds; below its threshold it releases them
//! ([`Writer::release_deletion_holds`]), above it marks the account
//! ([`Writer::hold_account_deletions`]) and someone confirms or dismisses
//! them later. Releasing moves each asset to Recently Deleted or "deleted
//! in iCloud" exactly as an unheld change would have, events included.
//!
//! Purging removes the catalog's rows of items in "deleted in iCloud" (never
//! Recently Deleted) after the engine has removed their files, and leaves a
//! tombstone so that a later full listing of the zone, which still returns
//! their deleted records for a while, does not bring them back.
//!
//! [`ChangeBatch::hold_deletions`]: crate::ChangeBatch::hold_deletions

use std::collections::BTreeSet;

use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::accounts::require_admin_or_owner;
use crate::audit::{self, Actor, AuditEntry};
use crate::db::{Reader, Writer};
use crate::error::{Error, Result};
use crate::events::{self, EventDraft};
use crate::files::{self, Owner};
use crate::ids::{AccountId, AssetId, FileId, LibraryId, SyncRunId};
use crate::ingest::{ApplyStats, Ctx, area_word, emit_asset_event};
use crate::model::{Area, Destination, IcloudState, Retention, RetentionMode, parse_word};
use crate::notifications;

/// The event and notification written when an account's deletions are
/// held for confirmation.
pub const ACCOUNT_DELETIONS_HELD: &str = "account.deletions_held";
/// The event written when the local copy of an item is purged.
pub const ASSET_PURGED: &str = "asset.purged";

/// An account's held deletions.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct HoldSummary {
    /// Deletions waiting.
    pub held: i64,
    /// Of those: to Recently Deleted, and deleted for good.
    pub to_recently_deleted: i64,
    pub to_deleted: i64,
    /// Items in the library or hidden (held ones included): what the
    /// deletions are measured against.
    pub library_items: i64,
    /// Set while the account waits for a confirmation.
    pub held_at: Option<i64>,
}

/// One held deletion.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HeldDeletion {
    pub asset: AssetId,
    pub library: LibraryId,
    pub record_name: String,
    pub target: IcloudState,
    pub detected_at: i64,
}

/// What a release did.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReleaseStats {
    pub released: u64,
    pub retained: u64,
    pub events: u64,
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

impl Writer<'_> {
    /// Sets an account's retention policy. Administrators or the owner;
    /// audited.
    pub fn set_retention(
        &mut self,
        actor: &Actor,
        account: AccountId,
        retention: &Retention,
        now: i64,
    ) -> Result<()> {
        if retention.mode == RetentionMode::PurgeAfter && retention.days.is_none_or(|d| d < 1) {
            return Err(Error::Invalid(
                "purging after a number of days needs at least one day".into(),
            ));
        }
        let tx = self.tx()?;
        require_admin_or_owner(&tx, actor, account)?;
        let days = match retention.mode {
            RetentionMode::PurgeAfter => retention.days,
            _ => None,
        };
        let n = tx.execute(
            "UPDATE accounts SET retention_mode = ?2, retention_days = ?3, updated_at = ?4
             WHERE id = ?1",
            params![account, retention.mode, days, now],
        )?;
        if n == 0 {
            return Err(Error::NotFound("account"));
        }
        audit::record(
            &tx,
            actor,
            &AuditEntry::new("account.retention")
                .target("account", account.get())
                .account(account)
                .detail(json!({ "mode": retention.mode, "days": days })),
            now,
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Marks the account as waiting for someone to confirm its held
    /// deletions, writes [`ACCOUNT_DELETIONS_HELD`] and notifies the owner
    /// and the administrators. Returns `false` (and does nothing) when the
    /// account was already waiting.
    pub fn hold_account_deletions(
        &mut self,
        account: AccountId,
        summary: &HoldSummary,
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
            "held": summary.held,
            "to_recently_deleted": summary.to_recently_deleted,
            "to_deleted": summary.to_deleted,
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

    /// Applies held deletions of an account (all, or those of `assets`):
    /// each asset moves where the deletion says, with its events. With
    /// `retain` the assets are also marked as kept, so that no automatic
    /// purge removes them (the owner dismissed the deletions). When no
    /// hold is left the account no longer waits. `audit` names the audit
    /// action for a person's decision; automatic releases pass `None`.
    #[allow(clippy::too_many_arguments)]
    pub fn release_deletion_holds(
        &mut self,
        actor: &Actor,
        account: AccountId,
        assets: Option<&[AssetId]>,
        retain: bool,
        audit_action: Option<&str>,
        run: Option<SyncRunId>,
        now: i64,
    ) -> Result<ReleaseStats> {
        let tx = self.tx()?;
        if audit_action.is_some() {
            require_admin_or_owner(&tx, actor, account)?;
        }
        let rows: Vec<(LibraryId, String, i64, i64, Option<i64>)> = tx
            .prepare_cached(
                "SELECT library_id, record_name, asset_id, target_state, date_expunged
                 FROM deletion_holds WHERE account_id = ?1 ORDER BY asset_id",
            )?
            .query_map([account], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
            })?
            .collect::<rusqlite::Result<_>>()?;
        let only: Option<BTreeSet<i64>> = assets.map(|a| a.iter().map(|x| x.get()).collect());
        let mut stats = ApplyStats::default();
        let mut out = ReleaseStats::default();
        for (library, record_name, asset, target, date_expunged) in rows {
            if only.as_ref().is_some_and(|o| !o.contains(&asset)) {
                continue;
            }
            let mut ctx = Ctx {
                library,
                account,
                run,
                extract_version: 0,
                enumeration: None,
                hold_deletions: false,
                now,
                stats: &mut stats,
                fts: BTreeSet::new(),
                announce: BTreeSet::new(),
            };
            release_one(
                &tx,
                &mut ctx,
                asset,
                IcloudState::from_code(target),
                date_expunged,
            )?;
            tx.prepare_cached(
                "DELETE FROM deletion_holds WHERE library_id = ?1 AND record_name = ?2",
            )?
            .execute(params![library, record_name])?;
            if retain {
                tx.prepare_cached("UPDATE assets SET retained = 1 WHERE id = ?1")?
                    .execute([asset])?;
                out.retained += 1;
            }
            out.released += 1;
        }
        out.events = stats.events;
        let left: i64 = tx.query_row(
            "SELECT count(*) FROM deletion_holds WHERE account_id = ?1",
            [account],
            |r| r.get(0),
        )?;
        if left == 0 {
            tx.execute(
                "UPDATE accounts SET deletions_held_at = NULL, updated_at = ?2 WHERE id = ?1",
                params![account, now],
            )?;
        }
        if let Some(action) = audit_action {
            audit::record(
                &tx,
                actor,
                &AuditEntry::new(action)
                    .target("account", account.get())
                    .account(account)
                    .detail(json!({ "released": out.released, "retained": retain })),
                now,
            )?;
        }
        tx.commit()?;
        Ok(out)
    }

    /// Assets of an account that a purge may take: in "deleted in iCloud",
    /// removed from iCloud before `removed_before` (all when `None`), not
    /// kept by the owner unless `include_retained`. With
    /// `only_without_backup`, only those that have no file in the backup
    /// folder (nothing to keep). In id order after `after`.
    pub fn purge_candidates(
        &mut self,
        account: AccountId,
        removed_before: Option<i64>,
        include_retained: bool,
        only_without_backup: bool,
        after: Option<AssetId>,
        limit: usize,
    ) -> Result<Vec<AssetId>> {
        let conn = self.conn();
        let mut stmt = conn.prepare_cached(
            "SELECT a.id FROM assets a
             WHERE a.account_id = ?1 AND a.area = 3 AND a.id > ?2
               AND (?3 IS NULL OR coalesce(a.removed_at, a.updated_at) <= ?3)
               AND (?4 OR a.retained = 0)
               AND (NOT ?5 OR NOT EXISTS (
                   SELECT 1 FROM asset_files f
                   LEFT JOIN masters m ON m.id = f.master_id
                   WHERE f.destination = 'backup' AND f.local_path IS NOT NULL
                     AND (f.asset_id = a.id
                          OR (m.library_id = a.library_id AND m.record_name = a.master_record))))
             ORDER BY a.id LIMIT ?6",
        )?;
        Ok(stmt
            .query_map(
                params![
                    account,
                    after.map_or(0, AssetId::get),
                    removed_before,
                    include_retained,
                    only_without_backup,
                    crate::audit::limit(limit)
                ],
                |r| r.get(0),
            )?
            .collect::<rusqlite::Result<_>>()?)
    }

    /// The files purging `asset` removes: its own files, its master's when
    /// no item outside `batch` (the items purged together with it) uses
    /// that master, and its local derivatives; never a path another
    /// remaining row still refers to. `None` when the asset does not exist
    /// or is not in "deleted in iCloud".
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
        if Area::from_code(area) != Area::DeletedInIcloud {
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
    /// and one audit entry. Only items of `account` in "deleted in iCloud"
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
        if !actor.is_system() {
            require_admin_or_owner(&tx, actor, account)?;
        }
        let mut purged = Vec::new();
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
            if Area::from_code(area) != Area::DeletedInIcloud {
                continue;
            }
            let mut payload = files::asset_summary(&tx, asset)?;
            if let Value::Object(map) = &mut payload {
                map.insert("area".into(), json!(area_word(Area::DeletedInIcloud)));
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
        }
        if !purged.is_empty() {
            let sample: Vec<AssetId> = purged.iter().take(100).copied().collect();
            audit::record(
                &tx,
                actor,
                &AuditEntry::new("assets.purge")
                    .target("account", account.get())
                    .account(account)
                    .detail(json!({ "count": purged.len(), "reason": reason, "assets": sample })),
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

fn tombstone(
    conn: &Connection,
    library: LibraryId,
    record_name: &str,
    record_type: &str,
    now: i64,
) -> Result<()> {
    conn.prepare_cached(
        "INSERT INTO purged_records (library_id, record_name, record_type, purged_at)
         VALUES (?1, ?2, ?3, ?4)
         ON CONFLICT (library_id, record_name) DO UPDATE SET purged_at = excluded.purged_at",
    )?
    .execute(params![library, record_name, record_type, now])?;
    conn.prepare_cached("DELETE FROM raw_records WHERE library_id = ?1 AND record_name = ?2")?
        .execute(params![library, record_name])?;
    Ok(())
}

/// Moves one held asset where its deletion says, as an unheld change would.
fn release_one(
    conn: &Connection,
    ctx: &mut Ctx<'_>,
    asset: i64,
    target: IcloudState,
    date_expunged: Option<i64>,
) -> Result<()> {
    let Some((area, announced, hidden)): Option<(i64, bool, bool)> = conn
        .prepare_cached("SELECT area, announced_at IS NOT NULL, hidden FROM assets WHERE id = ?1")?
        .query_row([asset], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .optional()?
    else {
        return Ok(());
    };
    let old_area = Area::from_code(area);
    if target == IcloudState::Gone {
        crate::ingest::asset_gone(conn, ctx, asset, old_area, announced, hidden)?;
        return Ok(());
    }
    let new_area = target.area(hidden);
    conn.prepare_cached(
        "UPDATE assets SET icloud_state = ?2, area = ?3,
             trashed_at = CASE WHEN ?2 = 1 THEN coalesce(trashed_at, ?5) END,
             removed_at = CASE WHEN ?2 >= 2 THEN coalesce(removed_at, ?5) END,
             date_expunged = ?4, updated_at = ?5
         WHERE id = ?1",
    )?
    .execute(params![
        asset,
        target.code(),
        new_area.code(),
        date_expunged,
        ctx.now
    ])?;
    if target == IcloudState::Expunged {
        files::drop_pending(conn, Owner::Asset(asset), ctx.now)?;
    }
    if announced && old_area != new_area {
        emit_asset_event(
            conn,
            ctx,
            events::ASSET_DELETED_IN_ICLOUD,
            AssetId::new(asset),
            new_area,
            hidden,
        )?;
    }
    Ok(())
}

impl Reader<'_> {
    /// An account's held deletions, counted.
    pub fn deletion_hold_summary(&self, account: AccountId) -> Result<HoldSummary> {
        self.snapshot(|c| {
            let (held, to_trash): (i64, i64) = c.query_row(
                "SELECT count(*), coalesce(sum(target_state = 1), 0) FROM deletion_holds
                 WHERE account_id = ?1",
                [account],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )?;
            let library_items: i64 = c.query_row(
                "SELECT count(*) FROM assets WHERE account_id = ?1 AND area IN (0, 1)",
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
            Ok(HoldSummary {
                held,
                to_recently_deleted: to_trash,
                to_deleted: held - to_trash,
                library_items,
                held_at,
            })
        })
    }

    /// The held deletions of an account, in asset order after `after`.
    pub fn held_deletions(
        &self,
        account: AccountId,
        after: Option<AssetId>,
        limit: usize,
    ) -> Result<Vec<HeldDeletion>> {
        self.snapshot(|c| {
            let mut stmt = c.prepare_cached(
                "SELECT asset_id, library_id, record_name, target_state, detected_at
                 FROM deletion_holds WHERE account_id = ?1 AND asset_id > ?2
                 ORDER BY asset_id LIMIT ?3",
            )?;
            Ok(stmt
                .query_map(
                    params![
                        account,
                        after.map_or(0, AssetId::get),
                        crate::audit::limit(limit)
                    ],
                    |r| {
                        Ok(HeldDeletion {
                            asset: r.get(0)?,
                            library: r.get(1)?,
                            record_name: r.get(2)?,
                            target: IcloudState::from_code(r.get(3)?),
                            detected_at: r.get(4)?,
                        })
                    },
                )?
                .collect::<rusqlite::Result<_>>()?)
        })
    }
}
