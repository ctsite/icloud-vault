//! Moving accounts' folders: planning the move of accounts of the older
//! layout to account folders, when a move may start, and the loop that
//! runs the moves (the sync engine does the moving).
//!
//! # When a move may start
//!
//! An older version cannot read the new layout, and an upgrade can still
//! be rolled back to it automatically for a while after the new version
//! starts:
//!
//! * The QNAP package's manager waits up to its health window (120 s, also
//!   for upgrades started on the QTS page, which leave no record here),
//!   then removes the old container, or puts it back.
//! * The Docker helper (the website's upgrade without the package) does the
//!   same with its own window (120 s by default), and records the outcome
//!   in `<data>/upgrades/`.
//! * A manual upgrade (compose, `docker run`) is never rolled back by the
//!   service.
//!
//! So a move after an upgrade starts only when
//!
//! 1. the service has run for [`FolderMoveOptions::after_start`] (10
//!    minutes: well past either window), and
//! 2. no upgrade is being prepared or runs, and, when the newest record in
//!    `<data>/upgrades/` is an upgrade to this version, that upgrade
//!    succeeded (the old container is gone; nothing rolls back).
//!
//! Moves a person asked for (a new owner, another folder) only wait for
//! the second rule and for [`FolderMoveOptions::owner_after_start`] (past
//! the health windows), so a rollback never meets a moved folder. A move
//! that had started when the service stopped goes on at once. An upgrade
//! does not start while a move runs.

use std::path::{Path, PathBuf};
use std::time::Duration;

use icv_catalog::{AccountId, FolderMove, Folders, MoveCause, MoveState, NewFolderMove, UserId};
use icv_engine::{EngineError, MoveOutcome};

use crate::state::AppState;

/// When the service moves accounts' folders.
#[derive(Debug, Clone)]
pub struct FolderMoveOptions {
    /// After the service starts, moves after an upgrade wait this long.
    pub after_start: Duration,
    /// After the service starts, moves people asked for wait this long.
    pub owner_after_start: Duration,
    /// How often the mover looks for moves due (a request wakes it sooner).
    pub interval: Duration,
}

impl Default for FolderMoveOptions {
    fn default() -> Self {
        Self {
            after_start: Duration::from_secs(600),
            owner_after_start: Duration::from_secs(150),
            interval: Duration::from_secs(30),
        }
    }
}

/// The mover's shared state.
pub(crate) struct Mover {
    /// When the service started (ms).
    pub started_at: i64,
    /// Wakes the mover (a move was asked for).
    pub wake: tokio::sync::Notify,
    /// Held while a move runs; an upgrade does not start meanwhile.
    pub running: tokio::sync::Mutex<()>,
}

impl Mover {
    pub fn new(started_at: i64) -> Self {
        Self {
            started_at,
            wake: tokio::sync::Notify::new(),
            running: tokio::sync::Mutex::new(()),
        }
    }
}

/// Whether a move runs now, or has started and waits for its account's
/// sync to end (an upgrade waits). A stuck move does not count: it waits
/// for a person, not for time.
pub(crate) async fn moving(state: &AppState) -> bool {
    if state.inner.folders.running.try_lock().is_err() {
        return true;
    }
    state
        .db(|c| {
            Ok(c.reader()?
                .open_folder_moves()?
                .iter()
                .any(|m| matches!(m.state, MoveState::Moving | MoveState::Undoing)))
        })
        .await
        .unwrap_or(false)
}

/// Whether an upgrade could still be rolled back, or one is under way.
pub(crate) fn rollback_possible(state: &AppState) -> bool {
    if crate::updates::upgrade_busy(state) {
        return true;
    }
    match crate::updates::latest_upgrade(state) {
        Some(u) if crate::updates::release::compare(&u.to, &state.options().version).is_eq() => {
            u.state == crate::updates::record::Outcome::Running
        }
        _ => false,
    }
}

/// The earliest time a move of `cause` may start after this start.
pub(crate) fn earliest(state: &AppState, cause: MoveCause) -> i64 {
    let o = &state.options().folder_moves;
    let wait = match cause {
        MoveCause::Upgrade | MoveCause::Restore => o.after_start,
        MoveCause::Owner | MoveCause::Choose => o.owner_after_start,
    };
    state.inner.folders.started_at + i64::try_from(wait.as_millis()).unwrap_or(i64::MAX)
}

/// When a waiting move may start: its own time and the start's.
pub(crate) fn not_before(state: &AppState, m: &FolderMove) -> i64 {
    m.not_before.max(earliest(state, m.cause))
}

/// Wakes the mover.
pub(crate) fn wake(state: &AppState) {
    state.inner.folders.wake.notify_one();
}

/// The default account folder of an account for an owner: in the root
/// its folders lie in, `<root>/<user name>/<Apple ID>`.
pub(crate) fn default_folder(
    acc: &icv_catalog::Account,
    user_name: &str,
    all: &[icv_catalog::Account],
    roots: &[PathBuf],
) -> PathBuf {
    let here = acc.base_dir.as_deref().unwrap_or(&acc.backup_dir);
    let root = match &acc.base_dir {
        // An account folder in the default layout: two levels down.
        Some(b) if !acc.base_custom => Path::new(b).parent().and_then(Path::parent).map_or_else(
            || icv_engine::folders::root_of(Path::new(here), roots),
            Path::to_path_buf,
        ),
        _ => icv_engine::folders::root_of(Path::new(here), roots),
    };
    icv_engine::folders::default_account_folder(
        &root,
        user_name,
        &acc.apple_id,
        acc.realm,
        icv_engine::folders::has_twin(acc, all),
    )
}

/// After an owner change: plans the account folder's move to the new
/// owner's folder (a folder a person chose stays), or points a planned
/// move to the default place there instead. Returns whether the folders
/// will move. The owner route refuses while a move runs, so a move found
/// started here began in between (logged; a retry later uses the owner of
/// then).
pub(crate) async fn owner_changed(
    state: &AppState,
    account: AccountId,
    before: Option<UserId>,
    after: UserId,
) -> bool {
    let roots = crate::routes::vault::roots(state).await.unwrap_or_default();
    let now = state.now_ms();
    let done = state
        .db(move |c| {
            let r = c.reader()?;
            let Some(acc) = r.account(account)? else {
                return Ok(false);
            };
            let Some(user) = r.user(after)? else {
                return Ok(false);
            };
            let all = r.accounts()?;
            let open = r.latest_folder_move(account)?.filter(|m| m.state.is_open());
            let to = default_folder(&acc, &user.username, &all, &roots);
            let to = Folders::of_base(&to.display().to_string());
            match open {
                // A planned move to the default place goes to the new
                // owner's instead; one to a folder a person chose stays.
                Some(m) if m.state == MoveState::Waiting => {
                    if m.to_custom {
                        return Ok(false);
                    }
                    let owner = (m.cause == MoveCause::Owner).then_some(after);
                    c.writer()?.retarget_folder_move(m.id, &to, false, owner)?;
                    return Ok(true);
                }
                Some(m) => {
                    tracing::warn!(
                        account = account.get(),
                        state = m.state.as_str(),
                        "the owner changed while the account's folders were moving; they stay where that move takes them"
                    );
                    return Ok(false);
                }
                None => {}
            }
            // The older layout without a planned move (planned later, for
            // the owner of then), or a folder a person chose: nothing moves.
            if acc.base_dir.is_none() || acc.base_custom || to.base == acc.base_dir {
                return Ok(false);
            }
            c.writer()?.request_folder_move(
                &icv_catalog::Actor::system(),
                &NewFolderMove {
                    account,
                    cause: MoveCause::Owner,
                    to,
                    to_custom: false,
                    plan_seq: 0,
                    plan_group: icv_engine::folders::GROUP_OTHER,
                    not_before: now,
                    owner_before: before,
                    owner_after: Some(after),
                },
                now,
            )?;
            Ok(true)
        })
        .await;
    match done {
        Ok(moves) => {
            wake(state);
            moves
        }
        Err(e) => {
            tracing::warn!(account = account.get(), error = %e.code, "the folder move after an owner change was not planned");
            false
        }
    }
}

/// Plans the moves of the accounts of the older layout (once each).
async fn plan(state: &AppState) {
    let not_before = earliest(state, MoveCause::Upgrade);
    match state.engine().plan_upgrade_moves(not_before).await {
        Ok(ids) if !ids.is_empty() => {
            tracing::info!(
                moves = ids.len(),
                "planned moving accounts to account folders"
            );
            let moves = state
                .db(move |c| {
                    let r = c.reader()?;
                    let mut out = Vec::new();
                    for id in ids {
                        out.extend(r.folder_move(id)?.map(|m| m.account));
                    }
                    Ok(out)
                })
                .await
                .unwrap_or_default();
            for a in moves {
                state.account_updated(a);
            }
        }
        Ok(_) => {}
        Err(e) => tracing::warn!(error = %e, "planning the folder moves failed"),
    }
}

/// Whether `m` waits for an earlier move whose account's folders overlap
/// its new folder.
fn waits_for_earlier(
    m: &FolderMove,
    earlier: &[FolderMove],
    folders: &std::collections::HashMap<AccountId, Vec<PathBuf>>,
) -> bool {
    let Some(base) = m.to.base.as_deref().map(Path::new) else {
        return false;
    };
    earlier.iter().any(|e| {
        e.account != m.account
            && folders
                .get(&e.account)
                .is_some_and(|fs| fs.iter().any(|f| icv_engine::folders::overlaps(f, base)))
    })
}

/// One look at the moves: runs those due, one at a time, in the order
/// planned. Returns whether one waits for an account's sync to end.
pub(crate) async fn run_due(state: &AppState) -> bool {
    let Ok((open, folders)) = state
        .db(|c| {
            let r = c.reader()?;
            let open = r.open_folder_moves()?;
            let mut folders = std::collections::HashMap::new();
            for m in &open {
                if let Some(a) = r.account(m.account)? {
                    let mut v = vec![PathBuf::from(&a.backup_dir)];
                    v.extend(a.files_dir.map(PathBuf::from));
                    v.extend(a.base_dir.map(PathBuf::from));
                    folders.insert(a.id, v);
                }
            }
            Ok((open, folders))
        })
        .await
    else {
        return false;
    };
    let mut busy = false;
    let now = state.now_ms();
    for (i, m) in open.iter().enumerate() {
        if state.inner.stop.is_cancelled() {
            break;
        }
        match m.state {
            MoveState::Stuck | MoveState::Done | MoveState::Failed => continue,
            MoveState::Waiting => {
                if not_before(state, m) > now
                    || rollback_possible(state)
                    || waits_for_earlier(m, &open[..i], &folders)
                {
                    continue;
                }
            }
            // Started before: goes on at once.
            MoveState::Moving | MoveState::Undoing => {}
        }
        let _one = state.inner.folders.running.lock().await;
        if m.state == MoveState::Waiting && crate::updates::upgrade_busy(state) {
            continue;
        }
        let outcome = state.engine().run_folder_move(m.id).await;
        drop(_one);
        match outcome {
            Ok(o) => {
                match &o {
                    MoveOutcome::Done => {}
                    MoveOutcome::Failed(r) | MoveOutcome::Stuck(r) => {
                        tracing::warn!(
                            account = m.account.get(),
                            reason = r.code,
                            "an account's folders did not move"
                        );
                    }
                }
                state.account_updated(m.account);
            }
            Err(EngineError::Busy) => {
                // Its sync (or other work) ends first; no new one starts.
                busy = true;
                state.account_updated(m.account);
            }
            Err(e) => {
                tracing::warn!(account = m.account.get(), error = %e, "moving an account's folders stopped");
            }
        }
    }
    busy
}

/// Plans the moves after an upgrade, then runs the moves as they come due
/// until the service stops.
pub(crate) async fn run(state: AppState) {
    plan(&state).await;
    let interval = state.options().folder_moves.interval;
    loop {
        let busy = run_due(&state).await;
        // Accounts that got an owner since (the first administrator) are
        // planned too.
        plan(&state).await;
        let pause = if busy {
            interval.min(Duration::from_secs(2))
        } else {
            interval
        };
        tokio::select! {
            () = state.inner.stop.cancelled() => break,
            () = tokio::time::sleep(pause) => {}
            () = state.inner.folders.wake.notified() => {}
        }
    }
}
