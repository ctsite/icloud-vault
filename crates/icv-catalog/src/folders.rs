//! Moves of an account's folders, and their journal.
//!
//! A move takes an account from where its folders are to where they
//! should be: from the older layout (a photos folder and a files folder of
//! its own) to an account folder after an upgrade, to the new owner's
//! folder when the owner changes, to a folder a person chose, or back to
//! the older layout before going back to an older version. The sync engine
//! does the moving (renames only); the catalog keeps the plan and every
//! step, written before and after the step, so a move that stopped half
//! way goes on (or is undone) when the service starts again.
//!
//! The paths of an account's files are relative to its folders, so the
//! move ends with one transaction that points the account at its new
//! folders ([`Writer::finish_folder_move`]).

use std::collections::HashSet;

use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::accounts::{check_absolute, check_account_dir, require_admin_or_owner};
use crate::audit::{self, Actor, AuditEntry};
use crate::db::{Reader, Writer};
use crate::error::{Error, Result};
use crate::ids::{AccountId, FolderMoveId, UserId};
use crate::model::{parse_word, word_enum};
use crate::notifications;
use crate::sql::parse_json;

word_enum! {
    /// Why an account's folders move.
    MoveCause {
        /// To the account folder, after an upgrade from the older layout.
        Upgrade = "upgrade",
        /// To the new owner's folder, after the owner changed.
        Owner = "owner",
        /// To an account folder a person chose.
        Choose = "choose",
        /// Back to the older layout, before going back to an older version.
        Restore = "restore",
    }
}

word_enum! {
    /// Where a move is.
    MoveState {
        /// Planned; the account syncs as before.
        Waiting = "waiting",
        /// Moving (or waiting for the account's sync to end first); the
        /// account does not sync.
        Moving = "moving",
        /// A step failed; the steps done are being undone.
        Undoing = "undoing",
        /// Moved; the account uses its new folders.
        Done = "done",
        /// Not moved; nothing changed and the account syncs as before.
        Failed = "failed",
        /// Undoing failed: part of the folders moved. The account does not
        /// sync until a person looks.
        Stuck = "stuck",
    }
}

word_enum! {
    /// What a step of a move does.
    StepOp {
        Mkdir = "mkdir",
        Rename = "rename",
        Rmdir = "rmdir",
    }
}

word_enum! {
    /// Where a step is. `started` and `undoing` are written before the
    /// step (or its undoing) runs, `done` and `undone` after.
    StepState {
        Pending = "pending",
        Started = "started",
        Done = "done",
        Undoing = "undoing",
        Undone = "undone",
    }
}

impl MoveState {
    /// The account's folders may be in the middle of changing: no sync.
    pub fn blocks_sync(self) -> bool {
        matches!(self, Self::Moving | Self::Undoing | Self::Stuck)
    }

    /// Not finished: no other move of the account may be planned.
    pub fn is_open(self) -> bool {
        matches!(
            self,
            Self::Waiting | Self::Moving | Self::Undoing | Self::Stuck
        )
    }
}

/// An account's folders, as a move takes them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Folders {
    /// The account folder; `None` for the older layout.
    pub base: Option<String>,
    pub photos: String,
    /// `None`: the older layout without a files folder.
    pub files: Option<String>,
}

impl Folders {
    /// The folders of an account folder.
    pub fn of_base(base: &str) -> Self {
        let base = base.trim_end_matches('/');
        let (photos, files) = crate::accounts::subfolders(base);
        Self {
            base: Some(base.to_owned()),
            photos,
            files: Some(files),
        }
    }
}

/// A move of an account's folders.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FolderMove {
    pub id: FolderMoveId,
    pub account: AccountId,
    pub cause: MoveCause,
    pub state: MoveState,
    /// The order among the moves planned together after an upgrade.
    pub plan_seq: i64,
    /// 1: vacates a path another account needs; 2: in place; 3: other.
    pub plan_group: i64,
    /// Where the folders were when the move started (when it was planned,
    /// before).
    pub from: Folders,
    pub to: Folders,
    /// The new account folder was chosen by a person.
    pub to_custom: bool,
    /// Why it did not move (`failed`, `stuck`): a code and its arguments.
    pub reason: Option<String>,
    pub reason_args: Value,
    /// Not before this time (ms).
    pub not_before: i64,
    pub created_by: Option<UserId>,
    /// For an owner change: the owner before and after.
    pub owner_before: Option<UserId>,
    pub owner_after: Option<UserId>,
    pub created_at: i64,
    pub started_at: Option<i64>,
    pub finished_at: Option<i64>,
    /// When a person put the notice of a finished move away.
    pub dismissed_at: Option<i64>,
}

/// A step of a move.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MoveStep {
    pub seq: i64,
    pub op: StepOp,
    /// The renamed path (renames only).
    pub src: Option<String>,
    /// The made or removed folder, or where a rename goes.
    pub dst: String,
    pub state: StepState,
}

impl MoveStep {
    pub fn mkdir(dst: impl Into<String>) -> Self {
        Self::new(StepOp::Mkdir, None, dst.into())
    }

    pub fn rmdir(dst: impl Into<String>) -> Self {
        Self::new(StepOp::Rmdir, None, dst.into())
    }

    pub fn rename(src: impl Into<String>, dst: impl Into<String>) -> Self {
        Self::new(StepOp::Rename, Some(src.into()), dst.into())
    }

    fn new(op: StepOp, src: Option<String>, dst: String) -> Self {
        Self {
            seq: 0,
            op,
            src,
            dst,
            state: StepState::Pending,
        }
    }
}

/// A move to plan.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewFolderMove {
    pub account: AccountId,
    pub cause: MoveCause,
    pub to: Folders,
    pub to_custom: bool,
    pub plan_seq: i64,
    pub plan_group: i64,
    pub not_before: i64,
    pub owner_before: Option<UserId>,
    pub owner_after: Option<UserId>,
}

const MOVE_COLUMNS: &str = "id, account_id, cause, state, plan_seq, plan_group, from_base,
     from_photos, from_files, to_base, to_photos, to_files, to_custom, reason, reason_args,
     not_before, created_by, owner_before, owner_after, created_at, started_at, finished_at,
     dismissed_at";

fn move_from_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<FolderMove> {
    let args: Option<String> = r.get(14)?;
    Ok(FolderMove {
        id: r.get(0)?,
        account: r.get(1)?,
        cause: parse_word(&r.get::<_, String>(2)?, MoveCause::parse)?,
        state: parse_word(&r.get::<_, String>(3)?, MoveState::parse)?,
        plan_seq: r.get(4)?,
        plan_group: r.get(5)?,
        from: Folders {
            base: r.get(6)?,
            photos: r.get(7)?,
            files: r.get(8)?,
        },
        to: Folders {
            base: r.get(9)?,
            photos: r.get(10)?,
            files: r.get(11)?,
        },
        to_custom: r.get(12)?,
        reason: r.get(13)?,
        reason_args: parse_json(args.as_deref()),
        not_before: r.get(15)?,
        created_by: r.get(16)?,
        owner_before: r.get(17)?,
        owner_after: r.get(18)?,
        created_at: r.get(19)?,
        started_at: r.get(20)?,
        finished_at: r.get(21)?,
        dismissed_at: r.get(22)?,
    })
}

fn get_move(conn: &Connection, id: FolderMoveId) -> Result<FolderMove> {
    conn.prepare_cached(&format!(
        "SELECT {MOVE_COLUMNS} FROM folder_moves WHERE id = ?1"
    ))?
    .query_row([id], move_from_row)
    .optional()?
    .ok_or(Error::NotFound("folder move"))
}

fn latest_move(conn: &Connection, account: AccountId) -> Result<Option<FolderMove>> {
    Ok(conn
        .prepare_cached(&format!(
            "SELECT {MOVE_COLUMNS} FROM folder_moves WHERE account_id = ?1
             ORDER BY id DESC LIMIT 1"
        ))?
        .query_row([account], move_from_row)
        .optional()?)
}

/// The account's folders as stored now.
fn current_folders(conn: &Connection, account: AccountId) -> Result<Folders> {
    conn.prepare_cached("SELECT base_dir, backup_dir, files_dir FROM accounts WHERE id = ?1")?
        .query_row([account], |r| {
            Ok(Folders {
                base: r.get(0)?,
                photos: r.get(1)?,
                files: r.get(2)?,
            })
        })
        .optional()?
        .ok_or(Error::NotFound("account"))
}

fn insert_move(
    conn: &Connection,
    m: &NewFolderMove,
    by: Option<UserId>,
    now: i64,
) -> Result<FolderMoveId> {
    let from = current_folders(conn, m.account)?;
    conn.prepare_cached(
        "INSERT INTO folder_moves (account_id, cause, state, plan_seq, plan_group, from_base,
             from_photos, from_files, to_base, to_photos, to_files, to_custom, not_before,
             created_by, owner_before, owner_after, created_at)
         VALUES (?1, ?2, 'waiting', ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16)",
    )?
    .execute(params![
        m.account,
        m.cause,
        m.plan_seq,
        m.plan_group,
        from.base,
        from.photos,
        from.files,
        m.to.base,
        m.to.photos,
        m.to.files,
        m.to_custom,
        m.not_before,
        by,
        m.owner_before,
        m.owner_after,
        now
    ])
    .map_err(|e| crate::error::conflict_on_unique(e, "the account's folders are already moving"))?;
    Ok(FolderMoveId::new(conn.last_insert_rowid()))
}

/// Rewrites, in a stored JSON value, every string that is `from` or a
/// path under it to the same place under `to`.
fn rewrite_paths(v: &mut Value, from: &str, to: &str) -> bool {
    match v {
        Value::String(s) => {
            let rest = if s.as_str() == from {
                Some("")
            } else {
                s.strip_prefix(from).filter(|r| r.starts_with('/'))
            };
            match rest {
                Some(rest) => {
                    *s = format!("{to}{rest}");
                    true
                }
                None => false,
            }
        }
        Value::Array(a) => a
            .iter_mut()
            .fold(false, |ch, x| rewrite_paths(x, from, to) | ch),
        Value::Object(o) => o
            .values_mut()
            .fold(false, |ch, x| rewrite_paths(x, from, to) | ch),
        _ => false,
    }
}

/// Background jobs name their input by its absolute path: those of a moved
/// account (queued, running, failed) follow its folders.
fn rewrite_jobs(conn: &Connection, account: AccountId, pairs: &[(&str, &str)]) -> Result<usize> {
    let rows: Vec<(i64, String)> = conn
        .prepare_cached("SELECT id, payload FROM jobs WHERE account_id = ?1")?
        .query_map([account], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    let mut n = 0;
    for (id, text) in rows {
        let Ok(mut v) = serde_json::from_str::<Value>(&text) else {
            continue;
        };
        let mut changed = false;
        for (from, to) in pairs {
            if from != to {
                changed |= rewrite_paths(&mut v, from, to);
            }
        }
        if changed {
            conn.execute(
                "UPDATE jobs SET payload = ?2 WHERE id = ?1",
                params![id, v.to_string()],
            )?;
            n += 1;
        }
    }
    Ok(n)
}

fn folders_json(f: &Folders) -> Value {
    json!({ "base": f.base, "photos": f.photos, "files": f.files })
}

impl Writer<'_> {
    /// Records moves planned together (after an upgrade): each account
    /// with a move not finished yet is left out. Returns the moves made.
    pub fn plan_folder_moves(
        &mut self,
        moves: &[NewFolderMove],
        now: i64,
    ) -> Result<Vec<FolderMoveId>> {
        let tx = self.tx()?;
        let mut out = Vec::new();
        for m in moves {
            check_absolute(&m.to.photos)?;
            let open: Option<i64> = tx
                .prepare_cached(
                    "SELECT id FROM folder_moves WHERE account_id = ?1
                     AND state IN ('waiting', 'moving', 'undoing', 'stuck')",
                )?
                .query_row([m.account], |r| r.get(0))
                .optional()?;
            if open.is_some() {
                continue;
            }
            out.push(insert_move(&tx, m, None, now)?);
        }
        tx.commit()?;
        Ok(out)
    }

    /// Plans a move a person asked for: to a folder they chose, again
    /// after it failed, or to the new owner's folder. Administrators or
    /// the owner (the service for owner changes and its command line).
    pub fn request_folder_move(
        &mut self,
        actor: &Actor,
        m: &NewFolderMove,
        now: i64,
    ) -> Result<FolderMoveId> {
        let tx = self.tx()?;
        require_admin_or_owner(&tx, actor, m.account)?;
        if let Some(base) = &m.to.base {
            check_account_dir(&tx, base, Some(m.account))?;
        }
        let id = insert_move(&tx, m, actor.user, now)?;
        tx.commit()?;
        Ok(id)
    }

    /// Points a planned move (not started) elsewhere, e.g. after the owner
    /// changed (`owner_after`: the new owner, for a move to the owner's
    /// folder).
    pub fn retarget_folder_move(
        &mut self,
        id: FolderMoveId,
        to: &Folders,
        custom: bool,
        owner_after: Option<UserId>,
    ) -> Result<()> {
        let tx = self.tx()?;
        let n = tx.execute(
            "UPDATE folder_moves SET to_base = ?2, to_photos = ?3, to_files = ?4, to_custom = ?5,
                 owner_after = COALESCE(?6, owner_after)
             WHERE id = ?1 AND state = 'waiting'",
            params![id, to.base, to.photos, to.files, custom, owner_after],
        )?;
        if n == 0 {
            return Err(Error::Conflict("the move has started".into()));
        }
        tx.commit()?;
        Ok(())
    }

    /// A waiting move starts: the account stops syncing.
    pub fn start_folder_move(&mut self, id: FolderMoveId, now: i64) -> Result<()> {
        let tx = self.tx()?;
        let n = tx.execute(
            "UPDATE folder_moves SET state = 'moving', started_at = coalesce(started_at, ?2)
             WHERE id = ?1 AND state = 'waiting'",
            params![id, now],
        )?;
        if n == 0 {
            return Err(Error::Conflict("the move is not waiting".into()));
        }
        tx.commit()?;
        Ok(())
    }

    /// Writes the steps of a move that has none yet, with where the
    /// account's folders are now.
    pub fn record_folder_move_steps(&mut self, id: FolderMoveId, steps: &[MoveStep]) -> Result<()> {
        let tx = self.tx()?;
        let m = get_move(&tx, id)?;
        if m.state != MoveState::Moving {
            return Err(Error::Conflict("the move is not moving".into()));
        }
        let have: i64 = tx.query_row(
            "SELECT count(*) FROM folder_move_steps WHERE move_id = ?1",
            [id],
            |r| r.get(0),
        )?;
        if have > 0 {
            return Err(Error::Conflict("the move's steps are written".into()));
        }
        let from = current_folders(&tx, m.account)?;
        tx.execute(
            "UPDATE folder_moves SET from_base = ?2, from_photos = ?3, from_files = ?4
             WHERE id = ?1",
            params![id, from.base, from.photos, from.files],
        )?;
        for (i, s) in steps.iter().enumerate() {
            tx.execute(
                "INSERT INTO folder_move_steps (move_id, seq, op, src, dst, state)
                 VALUES (?1, ?2, ?3, ?4, ?5, 'pending')",
                params![id, i64::try_from(i).unwrap_or(i64::MAX), s.op, s.src, s.dst],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    /// Marks a step.
    pub fn set_folder_move_step(
        &mut self,
        id: FolderMoveId,
        seq: i64,
        state: StepState,
    ) -> Result<()> {
        let tx = self.tx()?;
        tx.execute(
            "UPDATE folder_move_steps SET state = ?3 WHERE move_id = ?1 AND seq = ?2",
            params![id, seq, state],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// A step failed: the move undoes the steps done, keeping why.
    pub fn undo_folder_move(&mut self, id: FolderMoveId, reason: &str, args: &Value) -> Result<()> {
        let tx = self.tx()?;
        tx.execute(
            "UPDATE folder_moves SET state = 'undoing', reason = ?2, reason_args = ?3
             WHERE id = ?1 AND state IN ('moving', 'undoing')",
            params![id, reason, args.to_string()],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// The move is done: the account uses its new folders. One
    /// transaction: the folder columns, the background jobs' paths, the
    /// audit log and the notifications (owner and administrators).
    pub fn finish_folder_move(&mut self, id: FolderMoveId, now: i64) -> Result<()> {
        let tx = self.tx()?;
        let m = get_move(&tx, id)?;
        if m.state != MoveState::Moving {
            return Err(Error::Conflict("the move is not moving".into()));
        }
        let custom = m.to.base.is_some() && m.to_custom;
        tx.execute(
            "UPDATE accounts SET base_dir = ?2, backup_dir = ?3, files_dir = ?4, base_custom = ?5,
                 updated_at = ?6
             WHERE id = ?1",
            params![m.account, m.to.base, m.to.photos, m.to.files, custom, now],
        )
        .map_err(|e| crate::error::conflict_on_unique(e, "the new folder is already used"))?;
        let mut pairs = vec![(m.from.photos.as_str(), m.to.photos.as_str())];
        if let (Some(f), Some(t)) = (&m.from.files, &m.to.files) {
            pairs.push((f.as_str(), t.as_str()));
        }
        rewrite_jobs(&tx, m.account, &pairs)?;
        tx.execute(
            "UPDATE folder_moves SET state = 'done', finished_at = ?2, reason = NULL,
                 reason_args = NULL
             WHERE id = ?1",
            params![id, now],
        )?;
        let took = now - m.started_at.unwrap_or(now);
        let detail = json!({
            "cause": m.cause,
            "from": folders_json(&m.from),
            "to": folders_json(&m.to),
            "durationMs": took,
        });
        audit::record(
            &tx,
            &Actor::system(),
            &AuditEntry::new("account.folder_move")
                .target("account", m.account.get())
                .account(m.account)
                .detail(detail.clone()),
            now,
        )?;
        notifications::notify_account(
            &tx,
            m.account,
            "account.folder_moved",
            "success",
            &detail,
            now,
        )?;
        tx.commit()?;
        Ok(())
    }

    /// The move did not happen (`failed`: nothing changed) or stopped
    /// half way (`stuck`), and why. Written to the audit log; the owner
    /// and administrators are told.
    pub fn fail_folder_move(
        &mut self,
        id: FolderMoveId,
        stuck: bool,
        reason: &str,
        args: &Value,
        now: i64,
    ) -> Result<()> {
        let tx = self.tx()?;
        let m = get_move(&tx, id)?;
        if !m.state.is_open() {
            return Err(Error::Conflict("the move is finished".into()));
        }
        let state = if stuck {
            MoveState::Stuck
        } else {
            MoveState::Failed
        };
        tx.execute(
            "UPDATE folder_moves SET state = ?2, reason = ?3, reason_args = ?4, finished_at = ?5
             WHERE id = ?1",
            params![id, state, reason, args.to_string(), now],
        )?;
        let detail = json!({
            "cause": m.cause,
            "from": folders_json(&m.from),
            "to": folders_json(&m.to),
            "reason": reason,
            "args": args,
            "stuck": stuck,
        });
        audit::record(
            &tx,
            &Actor::system(),
            &AuditEntry::new("account.folder_move_failed")
                .target("account", m.account.get())
                .account(m.account)
                .detail(detail.clone()),
            now,
        )?;
        notifications::notify_account(
            &tx,
            m.account,
            "account.folder_move_failed",
            if stuck { "error" } else { "warning" },
            &detail,
            now,
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Puts the notice of the account's last finished move away.
    /// Administrators or the owner.
    pub fn dismiss_folder_move(
        &mut self,
        actor: &Actor,
        account: AccountId,
        now: i64,
    ) -> Result<bool> {
        let tx = self.tx()?;
        require_admin_or_owner(&tx, actor, account)?;
        let n = tx.execute(
            "UPDATE folder_moves SET dismissed_at = ?2
             WHERE id = (SELECT max(id) FROM folder_moves WHERE account_id = ?1)
               AND state IN ('done', 'failed') AND dismissed_at IS NULL",
            params![account, now],
        )?;
        tx.commit()?;
        Ok(n > 0)
    }
}

impl Reader<'_> {
    pub fn folder_move(&self, id: FolderMoveId) -> Result<Option<FolderMove>> {
        self.snapshot(|c| match get_move(c, id) {
            Ok(m) => Ok(Some(m)),
            Err(Error::NotFound(_)) => Ok(None),
            Err(e) => Err(e),
        })
    }

    /// The account's latest move, if any.
    pub fn latest_folder_move(&self, account: AccountId) -> Result<Option<FolderMove>> {
        self.snapshot(|c| latest_move(c, account))
    }

    /// The account's moves, newest first.
    pub fn folder_moves(&self, account: AccountId) -> Result<Vec<FolderMove>> {
        self.snapshot(|c| {
            Ok(c.prepare_cached(&format!(
                "SELECT {MOVE_COLUMNS} FROM folder_moves WHERE account_id = ?1 ORDER BY id DESC"
            ))?
            .query_map([account], move_from_row)?
            .collect::<rusqlite::Result<_>>()?)
        })
    }

    /// Every move not finished (waiting, moving, undoing, stuck), in the
    /// order they were planned.
    pub fn open_folder_moves(&self) -> Result<Vec<FolderMove>> {
        self.snapshot(|c| {
            Ok(c.prepare_cached(&format!(
                "SELECT {MOVE_COLUMNS} FROM folder_moves
                 WHERE state IN ('waiting', 'moving', 'undoing', 'stuck')
                 ORDER BY plan_seq, id"
            ))?
            .query_map([], move_from_row)?
            .collect::<rusqlite::Result<_>>()?)
        })
    }

    /// The accounts whose folders may be changing: they do not sync.
    pub fn accounts_moving_folders(&self) -> Result<HashSet<AccountId>> {
        self.snapshot(|c| {
            Ok(c.prepare_cached(
                "SELECT account_id FROM folder_moves WHERE state IN ('moving', 'undoing', 'stuck')",
            )?
            .query_map([], |r| r.get(0))?
            .collect::<rusqlite::Result<_>>()?)
        })
    }

    /// The accounts of the older layout that never had a move planned:
    /// those the service moves after an upgrade.
    pub fn accounts_to_plan_folders(&self) -> Result<Vec<AccountId>> {
        self.snapshot(|c| {
            Ok(c.prepare_cached(
                "SELECT a.id FROM accounts a WHERE a.base_dir IS NULL
                   AND NOT EXISTS (SELECT 1 FROM folder_moves m WHERE m.account_id = a.id)
                 ORDER BY a.id",
            )?
            .query_map([], |r| r.get(0))?
            .collect::<rusqlite::Result<_>>()?)
        })
    }

    /// Whether an account folder would overlap none of the other
    /// accounts' folders (`except`: the account it is for).
    pub fn account_folder_free(&self, dir: &str, except: Option<AccountId>) -> Result<bool> {
        self.snapshot(|c| match check_account_dir(c, dir, except) {
            Ok(()) => Ok(true),
            Err(Error::Conflict(_)) => Ok(false),
            Err(e) => Err(e),
        })
    }

    /// The steps of a move, in order.
    pub fn folder_move_steps(&self, id: FolderMoveId) -> Result<Vec<MoveStep>> {
        self.snapshot(|c| {
            Ok(c.prepare_cached(
                "SELECT seq, op, src, dst, state FROM folder_move_steps WHERE move_id = ?1
                 ORDER BY seq",
            )?
            .query_map([id], |r| {
                Ok(MoveStep {
                    seq: r.get(0)?,
                    op: parse_word(&r.get::<_, String>(1)?, StepOp::parse)?,
                    src: r.get(2)?,
                    dst: r.get(3)?,
                    state: parse_word(&r.get::<_, String>(4)?, StepState::parse)?,
                })
            })?
            .collect::<rusqlite::Result<_>>()?)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rewrites_paths_under_a_folder_only() {
        let mut v = json!({
            "job": { "Still": { "input": "/icloud/ann/2024/a.jpg", "output_dir": "/cache/x" } },
            "other": "/icloud/anne/b.jpg",
            "same": "/icloud/ann",
            "list": ["/icloud/ann/c.jpg", 3],
        });
        assert!(rewrite_paths(
            &mut v,
            "/icloud/ann",
            "/icloud/ann/x@y/photos"
        ));
        assert_eq!(
            v,
            json!({
                "job": { "Still": { "input": "/icloud/ann/x@y/photos/2024/a.jpg", "output_dir": "/cache/x" } },
                "other": "/icloud/anne/b.jpg",
                "same": "/icloud/ann/x@y/photos",
                "list": ["/icloud/ann/x@y/photos/c.jpg", 3],
            })
        );
    }
}
