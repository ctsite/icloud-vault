//! Freeing iCloud space: which photos are safely backed up, and the runs
//! that move them to iCloud's Recently Deleted.
//!
//! A photo can be moved only when the vault holds it safely: it is in
//! iCloud's library (not hidden, not in the vault's trash, not in a shared
//! library), its original is written and matched iCloud's checksum, every
//! other file the account keeps of it is written and verified, and each of
//! those files was checked recently. Kinds of item not yet seen being
//! moved (Live Photos, RAW + JPEG pairs, bursts) are never offered. The
//! sync engine sends the requests; this module keeps the runs: one per
//! account at a time, started by the account's owner only, never in
//! mirror mode, each item's outcome, and one audit entry per run.

use rusqlite::{Connection, OptionalExtension, params, params_from_iter};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::accounts::owner_of;
use crate::audit::{self, Actor, AuditEntry};
use crate::db::{Reader, Writer};
use crate::error::{Error, Result};
use crate::ids::{AccountId, AssetId, FileId, FreeSpaceRunId, LibraryId, UserId};
use crate::model::{Area, IcloudState, MediaFlags, MediaKind, VaultMode};
use crate::sql::placeholders;

/// The audit action of a run that ended after the countdown.
pub const AUDIT_FREE_SPACE_RUN: &str = "free_space.run";
/// The audit action of a run cancelled during its countdown.
pub const AUDIT_FREE_SPACE_CANCEL: &str = "free_space.cancel";

/// Kinds of item never offered yet: what moving them to Recently Deleted
/// does has not been seen (the video of a Live Photo, the other half of a
/// RAW + JPEG pair, the rest of a burst).
pub const UNSUPPORTED_FLAGS: MediaFlags =
    MediaFlags(MediaFlags::LIVE_PHOTO.0 | MediaFlags::RAW.0 | MediaFlags::BURST.0);

/// Whether an item can be moved, or the first reason it cannot.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Readiness {
    Ready,
    /// A kind not offered yet ([`UNSUPPORTED_FLAGS`], or iCloud holds a
    /// second original or a Live Photo video of it).
    Unsupported,
    /// The account does not keep its original.
    NotKept,
    /// A file's last check failed (it is downloaded again).
    VerifyFailed,
    /// A file is not written and verified yet.
    NotDownloaded,
    /// A file was last confirmed before the re-check window.
    NotRechecked,
}

/// What makes an item safe enough, decided by the server.
#[derive(Debug, Clone, Copy)]
pub struct FreeSpaceRules {
    /// Every kept file must have been verified at or after this moment.
    pub checked_since: i64,
}

/// Which items a choice covers, besides being in the account's library.
#[derive(Debug, Clone, Default)]
pub struct FreeSpaceFilter {
    /// Taken before this local time (milliseconds of the capture's wall
    /// clock); items without a date never match.
    pub taken_before: Option<i64>,
    /// Taken at or after this local time, and before `until`; with either
    /// bound, items without a date never match.
    pub from: Option<i64>,
    pub until: Option<i64>,
    pub kind: Option<MediaKind>,
}

/// An item of an account, with what decides whether it can be moved.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FreeSpaceItem {
    pub asset: AssetId,
    pub library: LibraryId,
    pub record_name: String,
    pub master_record: Option<String>,
    /// The asset's change tag when the vault last read it.
    pub change_tag: Option<String>,
    /// The local capture time (or what stands in for it): the order.
    pub local_ms: i64,
    /// When it was taken (UTC), if known.
    pub taken_at: Option<i64>,
    pub media_kind: MediaKind,
    pub flags: MediaFlags,
    pub favorite: bool,
    /// In a shared library.
    pub shared: bool,
    pub area: Area,
    pub hidden: bool,
    pub icloud_state: IcloudState,
    /// Its files in iCloud (the original and the versions iCloud keeps).
    pub bytes: i64,
    pub readiness: Readiness,
    /// The oldest check among its verified files.
    pub oldest_check: Option<i64>,
    pub filename: Option<String>,
    pub duration_ms: Option<i64>,
}

impl FreeSpaceItem {
    /// In iCloud's library and the vault's: what a run may move.
    pub fn in_library(&self) -> bool {
        self.icloud_state == IcloudState::Present && self.area == Area::Library && !self.hidden
    }
}

/// A file of the backup folder an item keeps, as recorded.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeptFile {
    pub asset: AssetId,
    pub file: FileId,
    /// Relative to the account's backup folder.
    pub local_path: String,
    pub local_size: Option<i64>,
}

/// The state of a run.
pub mod run_state {
    pub const COUNTDOWN: &str = "countdown";
    pub const RUNNING: &str = "running";
    pub const STOPPING: &str = "stopping";
    pub const FINISHED: &str = "finished";
    pub const CANCELLED: &str = "cancelled";
}

/// What became of an item of a run.
pub mod item_state {
    pub const PENDING: &str = "pending";
    /// In a request whose answer has not been recorded.
    pub const SENDING: &str = "sending";
    pub const MOVED: &str = "moved";
    pub const GONE: &str = "gone";
    pub const CHANGED: &str = "changed";
    pub const BUSY: &str = "busy";
    pub const STOPPED: &str = "stopped";
    pub const SIGNED_OUT: &str = "signed_out";
    /// The states "try again" takes up.
    pub const RETRYABLE: [&str; 3] = [BUSY, STOPPED, SIGNED_OUT];
}

/// An item to put in a new run.
#[derive(Debug, Clone)]
pub struct NewRunItem {
    pub asset: AssetId,
    pub library: LibraryId,
    pub record_name: String,
    pub bytes: i64,
    pub taken_at: Option<i64>,
}

/// A run to start.
#[derive(Debug, Clone)]
pub struct NewFreeSpaceRun<'a> {
    pub account: AccountId,
    /// Oldest first.
    pub items: &'a [NewRunItem],
    pub batch_size: usize,
    pub starts_at: i64,
    pub retry_of: Option<FreeSpaceRunId>,
}

/// How many items of a run are in one state, and their bytes.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct StateCount {
    pub state: String,
    pub count: i64,
    pub bytes: i64,
    /// The first and last batch (from 1) with items in this state.
    pub first_batch: i64,
    pub last_batch: i64,
}

/// A run as stored.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FreeSpaceRun {
    pub id: FreeSpaceRunId,
    pub account: AccountId,
    pub user: Option<UserId>,
    pub state: String,
    pub outcome: Option<String>,
    pub created_at: i64,
    pub starts_at: i64,
    pub finished_at: Option<i64>,
    pub retry_of: Option<FreeSpaceRunId>,
    pub stop_requested: bool,
    pub dismissed: bool,
    pub batch_size: i64,
    pub batches: Value,
    pub total: i64,
    pub bytes: i64,
    pub taken_from: Option<i64>,
    pub taken_to: Option<i64>,
    pub states: Vec<StateCount>,
}

impl FreeSpaceRun {
    /// Counting down, moving or stopping.
    pub fn is_active(&self) -> bool {
        matches!(
            self.state.as_str(),
            run_state::COUNTDOWN | run_state::RUNNING | run_state::STOPPING
        )
    }

    /// Items and bytes in a state.
    pub fn count(&self, state: &str) -> (i64, i64) {
        self.states
            .iter()
            .find(|s| s.state == state)
            .map_or((0, 0), |s| (s.count, s.bytes))
    }
}

/// An item of a run.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RunItem {
    pub position: i64,
    pub asset: Option<AssetId>,
    pub library: Option<LibraryId>,
    pub record_name: String,
    pub bytes: i64,
    pub batch: i64,
    pub state: String,
}

const ITEM_SQL: &str = "
    SELECT a.id, a.library_id, a.record_name, a.master_record, a.change_tag, a.sort_key,
           a.taken_at, a.media_kind, a.flags, a.favorite, l.kind = 'shared', a.area, a.hidden,
           a.icloud_state, a.duration_ms, m.filename,
           coalesce(sum(f.remote_size), 0),
           max(f.kind IN ('original_alt', 'live_video')),
           max(f.kind = 'original' AND f.state NOT IN ('skipped', 'removed')),
           max(f.kind = 'original' AND f.state = 'verified' AND f.checksum_ok = 1),
           max(f.state NOT IN ('skipped', 'removed')
               AND (f.checksum_ok = 0 OR f.last_error LIKE 'verification%')),
           max(f.state IN ('pending', 'downloading', 'failed', 'downloaded')),
           max(f.state = 'verified' AND coalesce(f.verified_at, 0) < ?1),
           min(CASE WHEN f.state = 'verified' THEN f.verified_at END)
    FROM assets a
    JOIN libraries l ON l.id = a.library_id AND l.removed_at IS NULL
                    AND l.kind NOT IN ('shared_collection', 'shared_stream')
    LEFT JOIN masters m ON m.library_id = a.library_id AND m.record_name = a.master_record
    LEFT JOIN asset_files f ON f.destination = 'backup'
         AND (f.asset_id = a.id OR f.master_id = m.id)
    WHERE a.account_id = ?2";

fn item_from_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<FreeSpaceItem> {
    let flags = MediaFlags(r.get(8)?);
    let flag =
        |i: usize| -> rusqlite::Result<bool> { Ok(r.get::<_, Option<i64>>(i)?.unwrap_or(0) != 0) };
    let extra_original = flag(17)?;
    let readiness = if (flags.0 & UNSUPPORTED_FLAGS.0) != 0 || extra_original {
        Readiness::Unsupported
    } else if !flag(18)? {
        Readiness::NotKept
    } else if flag(20)? {
        Readiness::VerifyFailed
    } else if flag(21)? || !flag(19)? {
        Readiness::NotDownloaded
    } else if flag(22)? {
        Readiness::NotRechecked
    } else {
        Readiness::Ready
    };
    Ok(FreeSpaceItem {
        asset: r.get(0)?,
        library: r.get(1)?,
        record_name: r.get(2)?,
        master_record: r.get(3)?,
        change_tag: r.get(4)?,
        local_ms: r.get(5)?,
        taken_at: r.get(6)?,
        media_kind: MediaKind::from_code(r.get(7)?),
        flags,
        favorite: r.get(9)?,
        shared: r.get(10)?,
        area: Area::from_code(r.get(11)?),
        hidden: r.get(12)?,
        icloud_state: IcloudState::from_code(r.get(13)?),
        duration_ms: r.get(14)?,
        filename: r.get(15)?,
        bytes: r.get(16)?,
        readiness,
        oldest_check: r.get(23)?,
    })
}

const RUN_COLUMNS: &str = "id, account_id, user_id, state, outcome, created_at, starts_at,
    finished_at, retry_of, stop_requested, dismissed, batch_size, batches";

fn run_from_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<FreeSpaceRun> {
    let batches: String = r.get(12)?;
    Ok(FreeSpaceRun {
        id: r.get(0)?,
        account: r.get(1)?,
        user: r.get(2)?,
        state: r.get(3)?,
        outcome: r.get(4)?,
        created_at: r.get(5)?,
        starts_at: r.get(6)?,
        finished_at: r.get(7)?,
        retry_of: r.get(8)?,
        stop_requested: r.get(9)?,
        dismissed: r.get(10)?,
        batch_size: r.get(11)?,
        batches: serde_json::from_str(&batches).unwrap_or(Value::Array(Vec::new())),
        total: 0,
        bytes: 0,
        taken_from: None,
        taken_to: None,
        states: Vec::new(),
    })
}

/// Fills in a run's figures from its items.
fn with_figures(conn: &Connection, mut run: FreeSpaceRun) -> Result<FreeSpaceRun> {
    let (total, bytes, from, to): (i64, i64, Option<i64>, Option<i64>) = conn
        .prepare_cached(
            "SELECT count(*), coalesce(sum(bytes), 0), min(taken_at), max(taken_at)
             FROM free_space_items WHERE run_id = ?1",
        )?
        .query_row([run.id], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
        })?;
    run.total = total;
    run.bytes = bytes;
    run.taken_from = from;
    run.taken_to = to;
    run.states = conn
        .prepare_cached(
            "SELECT state, count(*), coalesce(sum(bytes), 0), min(batch), max(batch)
             FROM free_space_items WHERE run_id = ?1 GROUP BY state ORDER BY state",
        )?
        .query_map([run.id], |r| {
            Ok(StateCount {
                state: r.get(0)?,
                count: r.get(1)?,
                bytes: r.get(2)?,
                first_batch: r.get(3)?,
                last_batch: r.get(4)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?;
    Ok(run)
}

fn read_run(conn: &Connection, id: FreeSpaceRunId) -> Result<Option<FreeSpaceRun>> {
    let run = conn
        .prepare_cached(&format!(
            "SELECT {RUN_COLUMNS} FROM free_space_runs WHERE id = ?1"
        ))?
        .query_row([id], run_from_row)
        .optional()?;
    run.map(|r| with_figures(conn, r)).transpose()
}

pub(crate) fn active_run(conn: &Connection, account: AccountId) -> Result<Option<FreeSpaceRunId>> {
    Ok(conn
        .prepare_cached(
            "SELECT id FROM free_space_runs
             WHERE account_id = ?1 AND state IN ('countdown', 'running', 'stopping')",
        )?
        .query_row([account], |r| r.get(0))
        .optional()?)
}

impl Reader<'_> {
    /// The account's items in iCloud's library and the vault's (not
    /// hidden, not in the trash) that `filter` covers, oldest first, each
    /// with whether it can be moved. Favourites and shared-library items
    /// are included and marked: the server decides about them. For the
    /// account's owner only (`owner`; anyone else: not found).
    pub fn free_space_items(
        &self,
        owner: UserId,
        account: AccountId,
        filter: &FreeSpaceFilter,
        rules: FreeSpaceRules,
    ) -> Result<Vec<FreeSpaceItem>> {
        let mut sql = format!("{ITEM_SQL} AND a.area = 0 AND a.hidden = 0 AND a.icloud_state = 0");
        let mut args: Vec<rusqlite::types::Value> =
            vec![rules.checked_since.into(), account.get().into()];
        if let Some(t) = filter.taken_before {
            sql.push_str(" AND a.taken_at IS NOT NULL AND a.sort_key < ?");
            args.push(t.into());
        }
        if filter.from.is_some() || filter.until.is_some() {
            sql.push_str(" AND a.taken_at IS NOT NULL");
        }
        if let Some(t) = filter.from {
            sql.push_str(" AND a.sort_key >= ?");
            args.push(t.into());
        }
        if let Some(t) = filter.until {
            sql.push_str(" AND a.sort_key < ?");
            args.push(t.into());
        }
        match filter.kind {
            Some(MediaKind::Video) => sql.push_str(" AND a.media_kind = 2"),
            Some(_) => sql.push_str(" AND a.media_kind <> 2"),
            None => {}
        }
        sql.push_str(" GROUP BY a.id ORDER BY a.sort_key, a.id");
        self.snapshot(|c| {
            if owner_of(c, account)? != Some(owner) {
                return Err(Error::NotFound("account"));
            }
            Ok(c.prepare(&sql)?
                .query_map(params_from_iter(args.iter()), item_from_row)?
                .collect::<rusqlite::Result<_>>()?)
        })
    }

    /// Items of the account by id, wherever they are now (for the checks
    /// right before a batch, by the engine). Ids of other accounts or of no
    /// item are left out.
    pub fn free_space_items_by_id(
        &self,
        account: AccountId,
        ids: &[AssetId],
        rules: FreeSpaceRules,
    ) -> Result<Vec<FreeSpaceItem>> {
        if ids.is_empty() {
            return Ok(Vec::new());
        }
        let mut out = Vec::with_capacity(ids.len());
        self.snapshot(|c| {
            for chunk in ids.chunks(500) {
                let sql = format!(
                    "{ITEM_SQL} AND a.id IN ({}) GROUP BY a.id ORDER BY a.sort_key, a.id",
                    placeholders(chunk.len())
                );
                let mut args: Vec<rusqlite::types::Value> =
                    vec![rules.checked_since.into(), account.get().into()];
                args.extend(chunk.iter().map(|a| a.get().into()));
                let rows: Vec<FreeSpaceItem> = c
                    .prepare(&sql)?
                    .query_map(params_from_iter(args.iter()), item_from_row)?
                    .collect::<rusqlite::Result<_>>()?;
                out.extend(rows);
            }
            Ok(())
        })?;
        Ok(out)
    }

    /// The files in the backup folder the items keep (written ones), for
    /// the engine's checks.
    pub fn kept_files(&self, ids: &[AssetId]) -> Result<Vec<KeptFile>> {
        let mut out = Vec::new();
        self.snapshot(|c| {
            for chunk in ids.chunks(500) {
                let sql = format!(
                    "SELECT a.id, f.id, f.local_path, f.local_size
                     FROM assets a
                     LEFT JOIN masters m ON m.library_id = a.library_id
                          AND m.record_name = a.master_record
                     JOIN asset_files f ON f.destination = 'backup'
                          AND (f.asset_id = a.id OR f.master_id = m.id)
                     WHERE a.id IN ({}) AND f.state NOT IN ('skipped', 'removed')
                           AND f.local_path IS NOT NULL
                     ORDER BY a.id, f.id",
                    placeholders(chunk.len())
                );
                let rows: Vec<KeptFile> = c
                    .prepare(&sql)?
                    .query_map(params_from_iter(chunk.iter().map(|a| a.get())), |r| {
                        Ok(KeptFile {
                            asset: r.get(0)?,
                            file: r.get(1)?,
                            local_path: r.get(2)?,
                            local_size: r.get(3)?,
                        })
                    })?
                    .collect::<rusqlite::Result<_>>()?;
                out.extend(rows);
            }
            Ok(())
        })?;
        Ok(out)
    }

    /// A run, with its figures.
    pub fn free_space_run(&self, id: FreeSpaceRunId) -> Result<Option<FreeSpaceRun>> {
        self.snapshot(|c| read_run(c, id))
    }

    /// A user's runs, newest first (of one account, or all).
    pub fn free_space_runs(
        &self,
        user: UserId,
        account: Option<AccountId>,
        limit: usize,
    ) -> Result<Vec<FreeSpaceRun>> {
        self.snapshot(|c| {
            let ids: Vec<FreeSpaceRunId> = c
                .prepare_cached(
                    "SELECT id FROM free_space_runs
                     WHERE user_id = ?1 AND (?2 IS NULL OR account_id = ?2)
                     ORDER BY id DESC LIMIT ?3",
                )?
                .query_map(
                    params![user, account, i64::try_from(limit).unwrap_or(i64::MAX)],
                    |r| r.get(0),
                )?
                .collect::<rusqlite::Result<_>>()?;
            let mut out = Vec::with_capacity(ids.len());
            for id in ids {
                if let Some(r) = read_run(c, id)? {
                    out.push(r);
                }
            }
            Ok(out)
        })
    }

    /// The items of a run, in order.
    pub fn free_space_run_items(&self, id: FreeSpaceRunId) -> Result<Vec<RunItem>> {
        self.snapshot(|c| {
            Ok(c.prepare_cached(
                "SELECT position, asset_id, library_id, record_name, bytes, batch, state
                 FROM free_space_items WHERE run_id = ?1 ORDER BY position",
            )?
            .query_map([id], |r| {
                Ok(RunItem {
                    position: r.get(0)?,
                    asset: r.get(1)?,
                    library: r.get(2)?,
                    record_name: r.get(3)?,
                    bytes: r.get(4)?,
                    batch: r.get(5)?,
                    state: r.get(6)?,
                })
            })?
            .collect::<rusqlite::Result<_>>()?)
        })
    }

    /// The account's run that counts down or moves, if any.
    pub fn active_free_space_run(&self, account: AccountId) -> Result<Option<FreeSpaceRunId>> {
        self.snapshot(|c| active_run(c, account))
    }

    /// The grid thumbnails of some items of the accounts `owner` owns
    /// (for the choice); other ids are left out.
    pub fn free_space_thumbs(
        &self,
        owner: UserId,
        ids: &[AssetId],
    ) -> Result<Vec<(AssetId, Option<crate::query::ThumbRef>)>> {
        let raw: Vec<i64> = ids.iter().map(|a| a.get()).collect();
        self.snapshot(|c| {
            let mut out = Vec::new();
            for s in crate::query::summaries(c, &raw)? {
                if owner_of(c, s.account)? == Some(owner) {
                    out.push((s.id, s.thumb));
                }
            }
            Ok(out)
        })
    }

    /// The local date (`YYYY-MM-DD`, the server's time zone) `years` years
    /// before `now`.
    pub fn local_date_years_ago(&self, now: i64, years: i64) -> Result<String> {
        self.snapshot(|c| {
            Ok(c.query_row(
                "SELECT date(?1 / 1000, 'unixepoch', 'localtime', ?2)",
                params![now, format!("-{years} years")],
                |r| r.get(0),
            )?)
        })
    }

    /// The runs that count down or move, of every account.
    pub fn active_free_space_runs(&self) -> Result<Vec<FreeSpaceRunId>> {
        self.snapshot(|c| {
            Ok(c.prepare_cached(
                "SELECT id FROM free_space_runs
                 WHERE state IN ('countdown', 'running', 'stopping') ORDER BY id",
            )?
            .query_map([], |r| r.get(0))?
            .collect::<rusqlite::Result<_>>()?)
        })
    }
}

/// Checks that the account may free space now, for `actor`: its owner,
/// the account enabled, not in mirror mode.
fn check_may_free(conn: &Connection, actor: &Actor, account: AccountId) -> Result<()> {
    let row: Option<(bool, String)> = conn
        .prepare_cached("SELECT enabled, vault_mode FROM accounts WHERE id = ?1")?
        .query_row([account], |r| Ok((r.get(0)?, r.get(1)?)))
        .optional()?;
    let Some((enabled, mode)) = row else {
        return Err(Error::NotFound("account"));
    };
    match actor.user {
        Some(u) if owner_of(conn, account)? == Some(u) => {}
        _ => {
            return Err(Error::Forbidden(
                "only the account's owner may free iCloud space",
            ));
        }
    }
    if mode == VaultMode::Mirror.as_str() {
        return Err(Error::Conflict("the account is in mirror mode".into()));
    }
    if !enabled {
        return Err(Error::Conflict("the account is turned off".into()));
    }
    Ok(())
}

impl Writer<'_> {
    /// Starts a run (counting down until `starts_at`). Only the account's
    /// owner, only one run per account at a time, never in mirror mode or
    /// for an account that is turned off.
    pub fn create_free_space_run(
        &mut self,
        actor: &Actor,
        new: &NewFreeSpaceRun<'_>,
        now: i64,
    ) -> Result<FreeSpaceRunId> {
        if new.items.is_empty() || new.batch_size == 0 {
            return Err(Error::Invalid("a run needs items and a batch size".into()));
        }
        let tx = self.tx()?;
        check_may_free(&tx, actor, new.account)?;
        if active_run(&tx, new.account)?.is_some() {
            return Err(Error::Conflict(
                "iCloud space is already being freed for this account".into(),
            ));
        }
        tx.prepare_cached(
            "INSERT INTO free_space_runs (account_id, user_id, state, created_at, starts_at,
                 retry_of, batch_size, updated_at)
             VALUES (?1, ?2, 'countdown', ?3, ?4, ?5, ?6, ?3)",
        )?
        .execute(params![
            new.account,
            actor.user,
            now,
            new.starts_at,
            new.retry_of,
            i64::try_from(new.batch_size).unwrap_or(i64::MAX)
        ])?;
        let id = FreeSpaceRunId::new(tx.last_insert_rowid());
        {
            let mut stmt = tx.prepare_cached(
                "INSERT INTO free_space_items (run_id, position, asset_id, library_id,
                     record_name, bytes, taken_at, batch)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            )?;
            for (i, item) in new.items.iter().enumerate() {
                let position = i64::try_from(i).unwrap_or(i64::MAX);
                let batch = position / i64::try_from(new.batch_size).unwrap_or(1) + 1;
                stmt.execute(params![
                    id,
                    position,
                    item.asset,
                    item.library,
                    item.record_name,
                    item.bytes,
                    item.taken_at,
                    batch
                ])?;
            }
        }
        tx.commit()?;
        Ok(id)
    }

    /// Records where a run is: its state, the stop asked for, its batches.
    pub fn save_free_space_run(
        &mut self,
        id: FreeSpaceRunId,
        state: &str,
        stop_requested: bool,
        batches: &Value,
        now: i64,
    ) -> Result<()> {
        let tx = self.tx()?;
        let n = tx.execute(
            "UPDATE free_space_runs SET state = ?2, stop_requested = ?3, batches = ?4,
                 updated_at = ?5
             WHERE id = ?1 AND state IN ('countdown', 'running', 'stopping')",
            params![id, state, stop_requested, batches.to_string(), now],
        )?;
        if n == 0 {
            return Err(Error::Conflict("the run has ended".into()));
        }
        tx.commit()?;
        Ok(())
    }

    /// Asks a run to stop after the batch in flight. Returns the run's
    /// state before.
    pub fn request_free_space_stop(&mut self, id: FreeSpaceRunId, now: i64) -> Result<String> {
        let tx = self.tx()?;
        let state: Option<String> = tx
            .query_row(
                "SELECT state FROM free_space_runs WHERE id = ?1",
                [id],
                |r| r.get(0),
            )
            .optional()?;
        let Some(state) = state else {
            return Err(Error::NotFound("run"));
        };
        if matches!(state.as_str(), run_state::RUNNING | run_state::STOPPING) {
            tx.execute(
                "UPDATE free_space_runs SET state = 'stopping', stop_requested = 1,
                     updated_at = ?2 WHERE id = ?1",
                params![id, now],
            )?;
        }
        tx.commit()?;
        Ok(state)
    }

    /// Records what became of some items of a run.
    pub fn set_free_space_items(
        &mut self,
        id: FreeSpaceRunId,
        positions: &[i64],
        state: &str,
    ) -> Result<()> {
        let tx = self.tx()?;
        {
            let mut stmt = tx.prepare_cached(
                "UPDATE free_space_items SET state = ?3 WHERE run_id = ?1 AND position = ?2",
            )?;
            for p in positions {
                stmt.execute(params![id, p, state])?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    /// Ends a run: `finished` (its outcome follows from its items) or
    /// `cancelled` (during the countdown). Items still waiting become
    /// `stopped`. Writes the run's audit entry, by the run's owner (or by
    /// `actor` when given, the service after a restart).
    pub fn finish_free_space_run(
        &mut self,
        id: FreeSpaceRunId,
        cancelled: bool,
        batches: &Value,
        actor: Option<&Actor>,
        now: i64,
    ) -> Result<FreeSpaceRun> {
        let tx = self.tx()?;
        let Some(run) = read_run(&tx, id)? else {
            return Err(Error::NotFound("run"));
        };
        if !run.is_active() || (cancelled && run.state != run_state::COUNTDOWN) {
            return Err(Error::Conflict("the run has ended or started".into()));
        }
        tx.execute(
            "UPDATE free_space_items SET state = 'stopped'
             WHERE run_id = ?1 AND state IN ('pending', 'sending')",
            [id],
        )?;
        let retryable: i64 = tx.query_row(
            "SELECT count(*) FROM free_space_items
             WHERE run_id = ?1 AND state IN ('busy', 'stopped', 'signed_out')",
            [id],
            |r| r.get(0),
        )?;
        let (state, outcome) = if cancelled {
            (run_state::CANCELLED, None)
        } else if retryable > 0 {
            (run_state::FINISHED, Some("partial"))
        } else {
            (run_state::FINISHED, Some("done"))
        };
        tx.execute(
            "UPDATE free_space_runs SET state = ?2, outcome = ?3, finished_at = ?4,
                 batches = ?5, updated_at = ?4
             WHERE id = ?1",
            params![id, state, outcome, now, batches.to_string()],
        )?;
        let owner = run.user.map(Actor::user).unwrap_or_else(Actor::system);
        let who = actor.unwrap_or(&owner);
        let entry = if cancelled {
            AuditEntry::new(AUDIT_FREE_SPACE_CANCEL).detail(json!({
                "runId": id.to_string(), "total": run.total,
            }))
        } else {
            let moved: Vec<i64> = tx
                .prepare_cached(
                    "SELECT asset_id FROM free_space_items
                     WHERE run_id = ?1 AND state = 'moved' AND asset_id IS NOT NULL
                     ORDER BY position",
                )?
                .query_map([id], |r| r.get(0))?
                .collect::<rusqlite::Result<_>>()?;
            let moved_count: i64 = tx.query_row(
                "SELECT count(*) FROM free_space_items WHERE run_id = ?1 AND state = 'moved'",
                [id],
                |r| r.get(0),
            )?;
            AuditEntry::new(AUDIT_FREE_SPACE_RUN).detail(json!({
                "runId": id.to_string(),
                "count": moved_count,
                "moved": moved_count,
                "notMoved": run.total - moved_count,
                "assets": moved,
            }))
        };
        audit::record(
            &tx,
            who,
            &entry
                .target("account", run.account.get())
                .account(run.account),
            now,
        )?;
        let out = read_run(&tx, id)?.ok_or(Error::NotFound("run"))?;
        tx.commit()?;
        Ok(out)
    }

    /// The owner has read a run's result.
    pub fn dismiss_free_space_run(&mut self, id: FreeSpaceRunId) -> Result<()> {
        let tx = self.tx()?;
        tx.execute(
            "UPDATE free_space_runs SET dismissed = 1 WHERE id = ?1",
            [id],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// After a restart: a run still counting down is cancelled (nothing
    /// was sent); one that was moving ends as it is, the rest `stopped`
    /// for "try again" (an item whose request may have gone out included:
    /// trying again looks it up first). Nothing is sent again by itself.
    pub fn recover_free_space_runs(
        &mut self,
        batches_of: impl Fn(&FreeSpaceRun) -> Value,
        now: i64,
    ) -> Result<Vec<FreeSpaceRun>> {
        let ids: Vec<(FreeSpaceRunId, String)> = {
            let c = self.conn();
            c.prepare(
                "SELECT id, state FROM free_space_runs
                 WHERE state IN ('countdown', 'running', 'stopping') ORDER BY id",
            )?
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<rusqlite::Result<_>>()?
        };
        let mut out = Vec::new();
        for (id, state) in ids {
            let run = {
                let c = self.conn();
                read_run(c, id)?.ok_or(Error::NotFound("run"))?
            };
            let batches = batches_of(&run);
            // A countdown nobody cancelled is cancelled by the service; a
            // run that moved photos stays its owner's.
            let countdown = state == run_state::COUNTDOWN;
            let system = Actor::system();
            out.push(self.finish_free_space_run(
                id,
                countdown,
                &batches,
                countdown.then_some(&system),
                now,
            )?);
        }
        Ok(out)
    }
}
