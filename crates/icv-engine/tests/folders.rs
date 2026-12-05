//! Moving accounts' folders: to account folders after an upgrade, between
//! account folders, and back to the older layout; refusals, undoing, and
//! going on after a kill at every step.

mod common;

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use icv_catalog::{
    AccessRole, AccountFolder, AccountId, Actor, Catalog, FilesUpdate, FolderMoveId, Folders,
    MoveCause, MoveState, NewAccount, NewFolderMove, NewUser, Realm, Role, StepState, UserId,
};
use icv_engine::hooks::{HookFuture, HookPoint, Hooks};
use icv_engine::{Engine, EngineConfig, EngineError, FileSessionStore, MoveOutcome};
use tempfile::TempDir;

use common::{Harness, runtime, walk};

/// A catalog and a backup root with accounts of the older layout.
struct Vault {
    dir: TempDir,
    root: PathBuf,
    users: Vec<(String, UserId)>,
}

impl Vault {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("icloud");
        std::fs::create_dir_all(&root).unwrap();
        Self {
            dir,
            root,
            users: Vec::new(),
        }
    }

    fn catalog(&self) -> Catalog {
        Catalog::open(self.dir.path().join("catalog.sqlite3")).unwrap()
    }

    fn user(&mut self, name: &str) -> UserId {
        if let Some((_, id)) = self.users.iter().find(|u| u.0 == name) {
            return *id;
        }
        let id = self
            .catalog()
            .writer()
            .unwrap()
            .create_user(
                &Actor::system(),
                &NewUser {
                    username: name,
                    display_name: name,
                    password_hash: None,
                    role: if self.users.is_empty() {
                        Role::SuperAdmin
                    } else {
                        Role::User
                    },
                    locale: None,
                    must_change_password: false,
                },
                0,
            )
            .unwrap();
        self.users.push((name.to_owned(), id));
        id
    }

    fn path(&self, rel: &str) -> PathBuf {
        self.root.join(rel)
    }

    /// An account of the older layout with a few files in its photos
    /// folder (and files folder).
    fn legacy(
        &mut self,
        owner: &str,
        apple_id: &str,
        realm: Realm,
        photos: &str,
        files: Option<&str>,
    ) -> AccountId {
        let owner = self.user(owner);
        let photos = self.path(photos);
        for f in [
            "2024/01/02/a.jpg",
            "2025/03/04/b.heic",
            ".icloud-vault/partial/7.part",
        ] {
            put(&photos.join(f), f);
        }
        let cat = self.catalog();
        let mut w = cat.writer().unwrap();
        let id = w
            .create_account(
                &Actor::system(),
                owner,
                &NewAccount {
                    display_name: apple_id,
                    apple_id,
                    realm,
                    folder: AccountFolder::Photos(photos.to_str().unwrap()),
                    layout_template: icv_engine::DEFAULT_TEMPLATE,
                    schedule: serde_json::json!({}),
                    filters: serde_json::json!({}),
                    options: serde_json::json!({}),
                    save_password: false,
                },
                0,
            )
            .unwrap();
        if let Some(files) = files {
            let files = self.path(files);
            for f in ["Documents/c.pdf", ".icloud-vault/versions/1/2-c.pdf"] {
                put(&files.join(f), f);
            }
            w.set_files_settings(
                &Actor::system(),
                id,
                &FilesUpdate {
                    enabled: true,
                    dir: Some(files.to_str().unwrap()),
                    options: None,
                },
                0,
            )
            .unwrap();
        }
        id
    }

    fn engine(&self, hooks: Option<Arc<dyn Hooks>>, rt: &tokio::runtime::Runtime) -> Engine {
        let mut config = EngineConfig::new(self.dir.path().join("cache"));
        config.allowed_roots = vec![self.root.clone()];
        config.fsync = false;
        config.hooks = hooks;
        let store = FileSessionStore::new(self.dir.path().join("sessions")).unwrap();
        let engine = Engine::new(self.catalog(), config, Arc::new(store), None);
        rt.block_on(engine.recover()).unwrap();
        engine
    }

    fn folders(&self, account: AccountId) -> Folders {
        let a = self
            .catalog()
            .reader()
            .unwrap()
            .account(account)
            .unwrap()
            .unwrap();
        Folders {
            base: a.base_dir,
            photos: a.backup_dir,
            files: a.files_dir,
        }
    }

    fn state(&self, m: FolderMoveId) -> icv_catalog::FolderMove {
        self.catalog()
            .reader()
            .unwrap()
            .folder_move(m)
            .unwrap()
            .unwrap()
    }

    /// Plans the upgrade's moves and runs them in order; returns the
    /// moves.
    fn upgrade(&self) -> Vec<(FolderMoveId, MoveOutcome)> {
        let rt = runtime();
        let engine = self.engine(None, &rt);
        rt.block_on(engine.plan_upgrade_moves(0)).unwrap();
        let moves = self
            .catalog()
            .reader()
            .unwrap()
            .open_folder_moves()
            .unwrap();
        moves
            .into_iter()
            .map(|m| (m.id, rt.block_on(engine.run_folder_move(m.id)).unwrap()))
            .collect()
    }

    /// Files under the root, relative, without the work folders' parts.
    fn tree(&self) -> Vec<String> {
        let mut v: Vec<String> = walk(&self.root)
            .into_iter()
            .map(|p| {
                p.strip_prefix(&self.root)
                    .unwrap()
                    .to_string_lossy()
                    .into_owned()
            })
            .collect();
        v.sort();
        v
    }
}

fn put(path: &Path, content: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, content).unwrap();
}

fn s(p: &Path) -> String {
    p.display().to_string()
}

#[test]
fn an_account_moves_in_place_into_its_user_folder() {
    let mut v = Vault::new();
    let a = v.legacy(
        "lin",
        "Lin@Example.com",
        Realm::Global,
        "lin",
        Some("lin-files"),
    );
    let moves = v.upgrade();
    assert_eq!(moves.len(), 1);
    assert_eq!(moves[0].1, MoveOutcome::Done);
    let base = v.path("lin/lin@example.com");
    assert_eq!(v.folders(a), Folders::of_base(&s(&base)));
    assert_eq!(
        v.tree(),
        vec![
            "lin/lin@example.com/files/.icloud-vault/versions/1/2-c.pdf",
            "lin/lin@example.com/files/Documents/c.pdf",
            "lin/lin@example.com/photos/.icloud-vault/partial/7.part",
            "lin/lin@example.com/photos/2024/01/02/a.jpg",
            "lin/lin@example.com/photos/2025/03/04/b.heic",
        ]
    );
    assert!(base.join("shared-albums").is_dir());
    assert!(!v.path("lin-files").exists());
    let m = v.state(moves[0].0);
    assert_eq!(m.state, MoveState::Done);
    assert_eq!(m.cause, MoveCause::Upgrade);
    assert_eq!(m.from.photos, s(&v.path("lin")));
    assert_eq!(
        m.from.files.as_deref(),
        Some(s(&v.path("lin-files")).as_str())
    );
    // Written to the audit log, and told to the owner.
    let cat = v.catalog();
    let log = cat
        .reader()
        .unwrap()
        .audit_log(&icv_catalog::AuditFilter::default())
        .unwrap();
    assert!(log.iter().any(|e| e.action == "account.folder_move"));
    let owner = v.users[0].1;
    let notes = cat
        .reader()
        .unwrap()
        .notifications(owner, false, None, 10)
        .unwrap();
    assert!(notes.iter().any(|n| n.kind == "account.folder_moved"));
    // Planned once: running again plans nothing.
    assert!(v.upgrade().is_empty());
}

#[test]
fn an_account_elsewhere_moves_whole() {
    let mut v = Vault::new();
    // Photos where an old default put the files; files off.
    let a = v.legacy(
        "ann",
        "ann@example.com",
        Realm::Global,
        "family-files",
        None,
    );
    let moves = v.upgrade();
    assert_eq!(moves[0].1, MoveOutcome::Done);
    let base = v.path("ann/ann@example.com");
    assert_eq!(v.folders(a), Folders::of_base(&s(&base)));
    assert!(base.join("photos/2024/01/02/a.jpg").is_file());
    assert!(base.join("photos/.icloud-vault/partial/7.part").is_file());
    assert!(base.join("files").is_dir());
    assert!(!v.path("family-files").exists());
    assert_eq!(
        v.state(moves[0].0).plan_group,
        icv_engine::folders::GROUP_OTHER
    );
}

#[test]
fn two_accounts_of_one_user_move_in_order() {
    let mut v = Vault::new();
    // The second account is linked first, and its old folder is the user
    // folder the first account's new folder goes into.
    let second = v.legacy("ming", "second@example.com", Realm::Global, "ming", None);
    let first = v.legacy(
        "ming",
        "first@example.com",
        Realm::Global,
        "ming-1",
        Some("ming-1-files"),
    );
    let moves = v.upgrade();
    assert!(moves.iter().all(|m| m.1 == MoveOutcome::Done), "{moves:?}");
    // In place first (the other one's new folder is inside its old one).
    assert_eq!(
        moves[0].0,
        v.catalog()
            .reader()
            .unwrap()
            .latest_folder_move(second)
            .unwrap()
            .unwrap()
            .id
    );
    assert_eq!(
        v.folders(first),
        Folders::of_base(&s(&v.path("ming/first@example.com")))
    );
    assert_eq!(
        v.folders(second),
        Folders::of_base(&s(&v.path("ming/second@example.com")))
    );
    // The first account's folder was not swept into the second's photos.
    assert!(
        v.path("ming/first@example.com/photos/2024/01/02/a.jpg")
            .is_file()
    );
    assert!(
        v.path("ming/first@example.com/files/Documents/c.pdf")
            .is_file()
    );
    assert!(
        v.path("ming/second@example.com/photos/2024/01/02/a.jpg")
            .is_file()
    );
    assert!(
        !v.path("ming/second@example.com/photos/first@example.com")
            .exists()
    );
}

#[test]
fn an_old_folder_that_is_already_the_account_folder_gets_its_subfolders() {
    let mut v = Vault::new();
    let a = v.legacy(
        "ann",
        "ann@example.com",
        Realm::Global,
        "ann/ann@example.com",
        Some("ann-files"),
    );
    let moves = v.upgrade();
    assert_eq!(moves[0].1, MoveOutcome::Done, "{moves:?}");
    let base = v.path("ann/ann@example.com");
    assert_eq!(v.folders(a), Folders::of_base(&s(&base)));
    assert!(base.join("photos/2024/01/02/a.jpg").is_file());
    assert!(base.join("photos/.icloud-vault/partial/7.part").is_file());
    assert!(base.join("files/Documents/c.pdf").is_file());
    assert!(
        base.join("files/.icloud-vault/versions/1/2-c.pdf")
            .is_file()
    );
    assert!(base.join("shared-albums").is_dir());
    assert!(!base.join("2024").exists());
    assert!(!v.path("ann-files").exists());
    assert_eq!(
        v.state(moves[0].0).plan_group,
        icv_engine::folders::GROUP_IN_PLACE
    );
}

#[test]
fn an_old_folder_where_another_account_goes_moves_away_first() {
    let mut v = Vault::new();
    // The second account's old folder sits inside the user folder, right
    // where the first account's new folder goes; the first comes first in
    // the catalog.
    let first = v.legacy("ming", "first@example.com", Realm::Global, "ming-1", None);
    let second = v.legacy(
        "ming",
        "second@example.com",
        Realm::Global,
        "ming/first@example.com",
        None,
    );
    let moves = v.upgrade();
    assert!(moves.iter().all(|m| m.1 == MoveOutcome::Done), "{moves:?}");
    let latest = |a| {
        v.catalog()
            .reader()
            .unwrap()
            .latest_folder_move(a)
            .unwrap()
            .unwrap()
            .id
    };
    assert_eq!(moves[0].0, latest(second));
    assert_eq!(moves[1].0, latest(first));
    assert_eq!(
        v.folders(second),
        Folders::of_base(&s(&v.path("ming/second@example.com")))
    );
    assert_eq!(
        v.folders(first),
        Folders::of_base(&s(&v.path("ming/first@example.com")))
    );
    for who in ["first", "second"] {
        assert!(
            v.path(&format!("ming/{who}@example.com/photos/2024/01/02/a.jpg"))
                .is_file()
        );
    }
    assert!(
        !v.path("ming/first@example.com/photos/2024/01/02/a.jpg/x")
            .exists()
    );
    assert!(!v.path("ming/first@example.com/photos/photos").exists());
}

#[test]
fn an_account_in_another_users_folder_leaves_first() {
    let mut v = Vault::new();
    // Alice's account sits where Bob's user folder goes.
    let alice = v.legacy("alice", "a@example.com", Realm::Global, "bob", None);
    let bob = v.legacy("bob", "b@example.com", Realm::Global, "bobby", None);
    let moves = v.upgrade();
    assert!(moves.iter().all(|m| m.1 == MoveOutcome::Done), "{moves:?}");
    assert_eq!(
        v.folders(alice),
        Folders::of_base(&s(&v.path("alice/a@example.com")))
    );
    assert_eq!(
        v.folders(bob),
        Folders::of_base(&s(&v.path("bob/b@example.com")))
    );
    assert_eq!(
        v.state(moves[0].0).plan_group,
        icv_engine::folders::GROUP_VACATE
    );
}

#[test]
fn the_same_apple_id_in_both_realms() {
    let mut v = Vault::new();
    let global = v.legacy("ann", "ann@example.com", Realm::Global, "ann-g", None);
    let china = v.legacy("ann", "ANN@example.com", Realm::China, "ann-c", None);
    let moves = v.upgrade();
    assert!(moves.iter().all(|m| m.1 == MoveOutcome::Done), "{moves:?}");
    assert_eq!(
        v.folders(global).base,
        Some(s(&v.path("ann/ann@example.com")))
    );
    assert_eq!(
        v.folders(china).base,
        Some(s(&v.path("ann/ann@example.com-china")))
    );
}

#[test]
fn a_china_account_alone_gets_china_after_its_apple_id() {
    let mut v = Vault::new();
    let china = v.legacy("ann", "Ann@example.com", Realm::China, "ann", None);
    let moves = v.upgrade();
    assert!(moves.iter().all(|m| m.1 == MoveOutcome::Done), "{moves:?}");
    assert_eq!(
        v.folders(china),
        Folders::of_base(&s(&v.path("ann/ann@example.com-china")))
    );
    assert!(
        v.path("ann/ann@example.com-china/photos/2024/01/02/a.jpg")
            .is_file()
    );
}

#[test]
fn an_entry_with_the_new_folders_name_stops_the_move() {
    let mut v = Vault::new();
    let a = v.legacy("ann", "ann@example.com", Realm::Global, "ann", None);
    put(&v.path("ann/ann@example.com/x.jpg"), "x");
    let before = v.tree();
    let moves = v.upgrade();
    let MoveOutcome::Failed(r) = &moves[0].1 else {
        panic!("{moves:?}")
    };
    assert_eq!(r.code, "name_taken");
    assert_eq!(v.tree(), before);
    assert_eq!(v.folders(a).photos, s(&v.path("ann")));
    let m = v.state(moves[0].0);
    assert_eq!(m.state, MoveState::Failed);
    assert_eq!(m.reason.as_deref(), Some("name_taken"));
    let notes = v
        .catalog()
        .reader()
        .unwrap()
        .notifications(v.users[0].1, false, None, 10)
        .unwrap();
    assert!(notes.iter().any(|n| n.kind == "account.folder_move_failed"));
}

#[test]
fn a_target_that_exists_stops_the_move() {
    let mut v = Vault::new();
    let a = v.legacy("ann", "ann@example.com", Realm::Global, "family", None);
    put(&v.path("ann/ann@example.com/keep.txt"), "mine");
    let before = v.tree();
    let moves = v.upgrade();
    assert!(
        matches!(&moves[0].1, MoveOutcome::Failed(r) if r.code == "target_exists"),
        "{moves:?}"
    );
    assert_eq!(v.tree(), before);
    assert_eq!(v.folders(a).base, None);
    // An empty one is fine.
    std::fs::remove_file(v.path("ann/ann@example.com/keep.txt")).unwrap();
    let rt = runtime();
    let engine = v.engine(None, &rt);
    let cat = v.catalog();
    let m = cat
        .writer()
        .unwrap()
        .request_folder_move(
            &Actor::system(),
            &NewFolderMove {
                account: a,
                cause: MoveCause::Upgrade,
                to: Folders::of_base(&s(&v.path("ann/ann@example.com"))),
                to_custom: false,
                plan_seq: 0,
                plan_group: 3,
                not_before: 0,
                owner_before: None,
                owner_after: None,
            },
            0,
        )
        .unwrap();
    assert_eq!(
        rt.block_on(engine.run_folder_move(m)).unwrap(),
        MoveOutcome::Done
    );
    assert!(
        v.path("ann/ann@example.com/photos/2024/01/02/a.jpg")
            .is_file()
    );
}

#[cfg(unix)]
#[test]
fn a_symbolic_link_on_the_path_stops_the_move() {
    let mut v = Vault::new();
    let a = v.legacy("ann", "ann@example.com", Realm::Global, "family", None);
    std::fs::create_dir_all(v.dir.path().join("elsewhere")).unwrap();
    std::os::unix::fs::symlink(v.dir.path().join("elsewhere"), v.path("ann")).unwrap();
    let moves = v.upgrade();
    assert!(
        matches!(&moves[0].1, MoveOutcome::Failed(r) if r.code == "symlink"),
        "{moves:?}"
    );
    assert_eq!(v.folders(a).base, None);
    assert!(v.path("family/2024/01/02/a.jpg").is_file());
}

/// Hooks that fail or kill a move at chosen points.
#[derive(Default)]
struct At {
    fail: Mutex<Vec<(HookPoint, String)>>,
}

impl At {
    fn new(point: HookPoint, what: &str) -> Arc<Self> {
        Arc::new(Self {
            fail: Mutex::new(vec![(point, what.to_owned())]),
        })
    }
}

impl Hooks for At {
    fn at(&self, _: HookPoint) -> Option<HookFuture> {
        None
    }

    fn fail(&self, point: HookPoint) -> Option<String> {
        let mut f = self.fail.lock().unwrap();
        let i = f.iter().position(|(p, _)| *p == point)?;
        Some(f.remove(i).1)
    }
}

/// A hook that takes a folder away at a point (someone else deleted it
/// while the move ran).
struct Vanish {
    point: HookPoint,
    path: PathBuf,
}

impl Hooks for Vanish {
    fn at(&self, point: HookPoint) -> Option<HookFuture> {
        if point == self.point {
            let _ = std::fs::remove_dir_all(&self.path);
        }
        None
    }

    fn fail(&self, _: HookPoint) -> Option<String> {
        None
    }
}

#[test]
fn a_source_gone_while_moving_is_undone_not_stuck() {
    let mut v = Vault::new();
    let a = v.legacy("ann", "ann@example.com", Realm::Global, "ann", None);
    let m = plan_one(&v);
    // Steps: the account folder, photos/, files/, then the photos' entries
    // (.icloud-vault, 2024, 2025); 2025 goes before its turn.
    let rt = runtime();
    let engine = v.engine(
        Some(Arc::new(Vanish {
            point: HookPoint::FolderMoveStep {
                seq: 5,
                done: false,
            },
            path: v.path("ann/2025"),
        })),
        &rt,
    );
    let out = rt.block_on(engine.run_folder_move(m)).unwrap();
    let MoveOutcome::Failed(r) = &out else {
        panic!("{out:?}")
    };
    assert!(r.args["path"].as_str().unwrap().ends_with("2025"), "{r:?}");
    let steps = v.catalog().reader().unwrap().folder_move_steps(m).unwrap();
    assert_eq!(
        steps[5].src.as_deref().map(|p| p.ends_with("2025")),
        Some(true)
    );
    assert!(v.path("ann/2024/01/02/a.jpg").is_file());
    assert!(v.path("ann/.icloud-vault/partial/7.part").is_file());
    assert!(!v.path("ann/ann@example.com").exists());
    assert_eq!(v.folders(a).base, None);
}

fn plan_one(v: &Vault) -> FolderMoveId {
    let rt = runtime();
    let engine = v.engine(None, &rt);
    let ids = rt.block_on(engine.plan_upgrade_moves(0)).unwrap();
    assert_eq!(ids.len(), 1);
    ids[0]
}

#[test]
fn crossing_file_systems_is_undone() {
    let mut v = Vault::new();
    let a = v.legacy(
        "ann",
        "ann@example.com",
        Realm::Global,
        "ann",
        Some("ann-files"),
    );
    let before = v.tree();
    let m = plan_one(&v);
    // A photos entry cannot move (after the folders were made and the
    // files folder moved): all of it is undone.
    let rt = runtime();
    let engine = v.engine(
        Some(At::new(
            HookPoint::FolderMoveStep {
                seq: 4,
                done: false,
            },
            "EXDEV",
        )),
        &rt,
    );
    let out = rt.block_on(engine.run_folder_move(m)).unwrap();
    assert!(
        matches!(&out, MoveOutcome::Failed(r) if r.code == "cross_device"),
        "{out:?}"
    );
    assert_eq!(v.tree(), before);
    assert!(!v.path("ann/ann@example.com").exists());
    assert_eq!(v.folders(a).base, None);
    let steps = v.catalog().reader().unwrap().folder_move_steps(m).unwrap();
    assert!(
        steps
            .iter()
            .all(|s| matches!(s.state, StepState::Undone | StepState::Pending))
    );
    // A failed move leaves the account syncing: no move blocks it.
    assert!(
        v.catalog()
            .reader()
            .unwrap()
            .accounts_moving_folders()
            .unwrap()
            .is_empty()
    );
}

#[test]
fn a_failed_undo_leaves_the_account_stuck() {
    let mut v = Vault::new();
    let a = v.legacy("ann", "ann@example.com", Realm::Global, "family", None);
    let m = plan_one(&v);
    let rt = runtime();
    let hooks = Arc::new(At {
        fail: Mutex::new(vec![
            // Fail the last step; then fail undoing the photos' rename.
            (
                HookPoint::FolderMoveStep {
                    seq: 4,
                    done: false,
                },
                "disk".into(),
            ),
            (
                HookPoint::FolderMoveUndo {
                    seq: 3,
                    done: false,
                },
                "disk".into(),
            ),
        ]),
    });
    let engine = v.engine(Some(hooks), &rt);
    let out = rt.block_on(engine.run_folder_move(m)).unwrap();
    assert!(
        matches!(&out, MoveOutcome::Stuck(r) if r.code == "undo_failed"),
        "{out:?}"
    );
    assert_eq!(v.state(m).state, MoveState::Stuck);
    assert!(
        v.catalog()
            .reader()
            .unwrap()
            .accounts_moving_folders()
            .unwrap()
            .contains(&a)
    );
}

/// Kills a move at every point a step passes, then starts it again: it
/// ends moved, with every file in its place.
#[test]
fn a_kill_at_any_step_goes_on() {
    for in_place in [true, false] {
        for seq in 0..8 {
            for done in [false, true] {
                let mut v = Vault::new();
                let photos = if in_place { "ann" } else { "family" };
                let a = v.legacy(
                    "ann",
                    "ann@example.com",
                    Realm::Global,
                    photos,
                    Some("ann-files"),
                );
                let m = plan_one(&v);
                let rt = runtime();
                let engine = v.engine(
                    Some(At::new(HookPoint::FolderMoveStep { seq, done }, "KILL")),
                    &rt,
                );
                let first = rt.block_on(engine.run_folder_move(m));
                let steps = v.catalog().reader().unwrap().folder_move_steps(m).unwrap();
                if (seq as usize) >= steps.len() {
                    // Fewer steps: it moved without stopping.
                    assert_eq!(first.unwrap(), MoveOutcome::Done);
                    continue;
                }
                assert!(matches!(first, Err(EngineError::Cancelled)), "{first:?}");
                assert_eq!(v.state(m).state, MoveState::Moving);
                // Started again: it goes on.
                drop(engine);
                let rt = runtime();
                let engine = v.engine(None, &rt);
                let out = rt.block_on(engine.run_folder_move(m)).unwrap();
                assert_eq!(
                    out,
                    MoveOutcome::Done,
                    "in place {in_place}, step {seq} {done}"
                );
                let base = v.path("ann/ann@example.com");
                assert_eq!(v.folders(a), Folders::of_base(&s(&base)));
                assert!(base.join("photos/2024/01/02/a.jpg").is_file());
                assert!(base.join("photos/.icloud-vault/partial/7.part").is_file());
                assert!(base.join("files/Documents/c.pdf").is_file());
                assert!(base.join("shared-albums").is_dir());
                // Running it again does nothing.
                assert!(rt.block_on(engine.run_folder_move(m)).is_err());
            }
        }
    }
}

/// Kills the undoing of a failed move half way; started again, it
/// finishes undoing.
#[test]
fn a_kill_while_undoing_goes_on_undoing() {
    let mut v = Vault::new();
    let a = v.legacy(
        "ann",
        "ann@example.com",
        Realm::Global,
        "ann",
        Some("ann-files"),
    );
    let before = v.tree();
    let m = plan_one(&v);
    let rt = runtime();
    let hooks = Arc::new(At {
        fail: Mutex::new(vec![
            (
                HookPoint::FolderMoveStep {
                    seq: 5,
                    done: false,
                },
                "disk".into(),
            ),
            (
                HookPoint::FolderMoveUndo { seq: 3, done: true },
                "KILL".into(),
            ),
        ]),
    });
    let engine = v.engine(Some(hooks), &rt);
    assert!(matches!(
        rt.block_on(engine.run_folder_move(m)),
        Err(EngineError::Cancelled)
    ));
    assert_eq!(v.state(m).state, MoveState::Undoing);
    drop(engine);
    let rt = runtime();
    let engine = v.engine(None, &rt);
    let out = rt.block_on(engine.run_folder_move(m)).unwrap();
    assert!(
        matches!(&out, MoveOutcome::Failed(r) if r.code == "io"),
        "{out:?}"
    );
    assert_eq!(v.tree(), before);
    assert_eq!(v.folders(a).base, None);
}

#[test]
fn a_move_holds_the_account() {
    let mut v = Vault::new();
    let a = v.legacy("ann", "ann@example.com", Realm::Global, "family", None);
    let m = plan_one(&v);
    let rt = runtime();
    let engine = v.engine(None, &rt);
    let _hold = engine.hold(a).unwrap();
    // Busy while other work runs; the move has started, so no sync starts.
    assert!(matches!(
        rt.block_on(engine.run_folder_move(m)),
        Err(EngineError::Busy)
    ));
    assert_eq!(v.state(m).state, MoveState::Moving);
    assert!(
        v.catalog()
            .reader()
            .unwrap()
            .accounts_moving_folders()
            .unwrap()
            .contains(&a)
    );
    drop(_hold);
    assert_eq!(
        rt.block_on(engine.run_folder_move(m)).unwrap(),
        MoveOutcome::Done
    );
}

/// Moves an account (already in an account folder) to `to`.
fn move_to(v: &Vault, a: AccountId, cause: MoveCause, to: Folders) -> MoveOutcome {
    let rt = runtime();
    let engine = v.engine(None, &rt);
    let m = v
        .catalog()
        .writer()
        .unwrap()
        .request_folder_move(
            &Actor::system(),
            &NewFolderMove {
                account: a,
                cause,
                to,
                to_custom: false,
                plan_seq: 0,
                plan_group: 3,
                not_before: 0,
                owner_before: None,
                owner_after: None,
            },
            0,
        )
        .unwrap();
    rt.block_on(engine.run_folder_move(m)).unwrap()
}

#[test]
fn an_account_folder_moves_to_a_new_owner() {
    let mut v = Vault::new();
    let a = v.legacy("ann", "ann@example.com", Realm::Global, "ann", None);
    v.upgrade();
    v.user("bob");
    let to = Folders::of_base(&s(&v.path("bob/ann@example.com")));
    assert_eq!(
        move_to(&v, a, MoveCause::Owner, to.clone()),
        MoveOutcome::Done
    );
    assert_eq!(v.folders(a), to);
    assert!(
        v.path("bob/ann@example.com/photos/2024/01/02/a.jpg")
            .is_file()
    );
    // Ann's user folder stays.
    assert!(v.path("ann").is_dir());
}

#[test]
fn back_to_the_older_layout() {
    for (photos, files) in [("ann", Some("ann-files")), ("family", None)] {
        let mut v = Vault::new();
        let a = v.legacy("ann", "ann@example.com", Realm::Global, photos, files);
        let before = v.tree();
        let moves = v.upgrade();
        let m = v.state(moves[0].0);
        // Something synced after the move: it goes back too.
        put(
            &v.path("ann/ann@example.com/photos/2026/01/01/new.jpg"),
            "new",
        );
        let out = move_to(
            &v,
            a,
            MoveCause::Restore,
            Folders {
                base: None,
                photos: m.from.photos.clone(),
                files: m.from.files.clone(),
            },
        );
        assert_eq!(out, MoveOutcome::Done, "{photos}");
        let mut after = v.tree();
        after.retain(|p| !p.ends_with("new.jpg"));
        assert_eq!(after, before, "{photos}");
        assert!(v.path(&format!("{photos}/2026/01/01/new.jpg")).is_file());
        let f = v.folders(a);
        assert_eq!(f.base, None);
        assert_eq!(f.photos, s(&v.path(photos)));
        assert!(!v.path("ann/ann@example.com").exists() || photos == "ann");
    }
}

/// An earlier version let the files folder lie inside the photos folder:
/// it moves to files/ on its own (not into photos/ with the photos), and
/// goes back there.
#[test]
fn a_files_folder_inside_the_photos_folder_moves_and_goes_back() {
    for (photos, files) in [
        // In place, one of the photos folder's entries.
        ("ann", "ann/drive"),
        // In place, deeper.
        ("ann", "ann/x/drive"),
        // The old photos folder already is the account folder.
        ("ann/ann@example.com", "ann/ann@example.com/drive"),
        // ... and the files folder already is its files/.
        ("ann/ann@example.com", "ann/ann@example.com/files"),
        // Elsewhere, an entry and deeper.
        ("family", "family/drive"),
        ("family", "family/x/drive"),
    ] {
        let mut v = Vault::new();
        // Linked with the files elsewhere, then pointed inside, as the
        // catalog of an earlier version may hold it.
        let a = v.legacy(
            "ann",
            "ann@example.com",
            Realm::Global,
            photos,
            Some("elsewhere"),
        );
        std::fs::create_dir_all(v.path(files).parent().unwrap()).unwrap();
        std::fs::rename(v.path("elsewhere"), v.path(files)).unwrap();
        rusqlite::Connection::open(v.dir.path().join("catalog.sqlite3"))
            .unwrap()
            .execute(
                "UPDATE accounts SET files_dir = ?2 WHERE id = ?1",
                rusqlite::params![a.get(), s(&v.path(files))],
            )
            .unwrap();
        let before = v.tree();
        let moves = v.upgrade();
        assert_eq!(moves[0].1, MoveOutcome::Done, "{files}: {moves:?}");
        let base = v.path("ann/ann@example.com");
        assert_eq!(v.folders(a), Folders::of_base(&s(&base)), "{files}");
        assert!(base.join("photos/2024/01/02/a.jpg").is_file(), "{files}");
        assert!(base.join("files/Documents/c.pdf").is_file(), "{files}");
        assert!(
            base.join("files/.icloud-vault/versions/1/2-c.pdf")
                .is_file(),
            "{files}"
        );
        // Not also among the photos.
        let rel = Path::new(files).strip_prefix(photos).unwrap();
        assert!(!base.join("photos").join(rel).exists(), "{files}");
        let stays = v.path(files) == base.join("files");
        assert_eq!(v.path(files).exists(), stays, "{files}");
        // Back: both where they were, with what synced since.
        let m = v.state(moves[0].0);
        put(&base.join("photos/2026/01/01/new.jpg"), "new");
        put(&base.join("files/Documents/new.txt"), "new");
        let out = move_to(
            &v,
            a,
            MoveCause::Restore,
            Folders {
                base: None,
                photos: m.from.photos.clone(),
                files: m.from.files.clone(),
            },
        );
        assert_eq!(out, MoveOutcome::Done, "{files}");
        let mut after = v.tree();
        after.retain(|p| !p.ends_with("new.jpg") && !p.ends_with("new.txt"));
        assert_eq!(after, before, "{files}");
        assert!(
            v.path(&format!("{photos}/2026/01/01/new.jpg")).is_file(),
            "{files}"
        );
        assert!(
            v.path(&format!("{files}/Documents/new.txt")).is_file(),
            "{files}"
        );
        let f = v.folders(a);
        assert_eq!(f.base, None, "{files}");
        assert_eq!(f.photos, s(&v.path(photos)), "{files}");
        assert_eq!(f.files, Some(s(&v.path(files))), "{files}");
        assert!(!base.join("photos").exists(), "{files}");
        assert_eq!(base.join("files").exists(), stays, "{files}");
    }
}

/// A synced account moves; the next sync finds every file in its new
/// place (nothing downloaded again) and writes new ones there.
#[test]
fn syncing_after_a_move_uses_the_new_folders() {
    let h = Harness::new();
    h.fake.add_photos(0, 10);
    h.sync(icv_engine::SyncMode::Auto);
    h.check_invariants();
    let downloaded = h.files_in_backup();
    assert!(downloaded > 0);
    let cat = h.catalog();
    let owner = cat
        .writer()
        .unwrap()
        .create_user(
            &Actor::system(),
            &NewUser {
                username: "fam",
                display_name: "Family",
                password_hash: None,
                role: Role::SuperAdmin,
                locale: None,
                must_change_password: false,
            },
            0,
        )
        .unwrap();
    cat.writer()
        .unwrap()
        .grant_access(&Actor::system(), h.account, owner, AccessRole::Owner, 0)
        .unwrap();
    let rt = runtime();
    let engine = h.engine_with(h.config(), &rt);
    let ids = rt.block_on(engine.plan_upgrade_moves(0)).unwrap();
    assert_eq!(
        rt.block_on(engine.run_folder_move(ids[0])).unwrap(),
        MoveOutcome::Done
    );
    drop(engine);
    let base = h.dir.path().join("photos/fam/someone@example.invalid");
    assert_eq!(
        h.root(icv_catalog::Destination::Backup),
        base.join("photos")
    );
    assert!(!h.backup.exists());
    h.check_invariants();
    let report = h.sync(icv_engine::SyncMode::Full);
    assert_eq!(report.downloads.files, 0, "{report:?}");
    assert_eq!(report.downloads.adopted, 0, "{report:?}");
    h.check_invariants();
    let count = || {
        walk(&base.join("photos"))
            .iter()
            .filter(|p| !p.to_string_lossy().contains("/.icloud-vault/"))
            .count()
    };
    assert_eq!(count(), downloaded);
    // New photos go to the new place.
    h.fake.add_photos(10, 5);
    let report = h.sync(icv_engine::SyncMode::Auto);
    assert!(report.downloads.files > 0, "{report:?}");
    assert_eq!(count(), downloaded + 5);
    assert!(!h.backup.exists());
    h.check_invariants();
}

/// Moves the harness's account to `to`, with `hooks`.
fn run_move(
    h: &Harness,
    cause: MoveCause,
    to: Folders,
    hooks: Option<Arc<dyn Hooks>>,
) -> (FolderMoveId, Result<MoveOutcome, EngineError>) {
    let m = h
        .catalog()
        .writer()
        .unwrap()
        .request_folder_move(
            &Actor::system(),
            &NewFolderMove {
                account: h.account,
                cause,
                to,
                to_custom: false,
                plan_seq: 0,
                plan_group: 3,
                not_before: 0,
                owner_before: None,
                owner_after: None,
            },
            0,
        )
        .unwrap();
    (m, resume_move(h, m, hooks))
}

fn resume_move(
    h: &Harness,
    m: FolderMoveId,
    hooks: Option<Arc<dyn Hooks>>,
) -> Result<MoveOutcome, EngineError> {
    let rt = runtime();
    let mut config = h.config();
    config.hooks = hooks;
    let engine = h.engine_with(config, &rt);
    rt.block_on(engine.run_folder_move(m))
}

/// The files under a folder, relative, sorted.
fn files_under(dir: &Path) -> Vec<String> {
    let mut v: Vec<String> = walk(dir)
        .into_iter()
        .map(|p| p.strip_prefix(dir).unwrap().to_string_lossy().into_owned())
        .collect();
    v.sort();
    v
}

/// Going back to the older layout leaves the shared albums in the account
/// folder (an earlier version has no place for them). Moving the account
/// there again, as an upgrade after going back does, takes them as they
/// are: not in the way, not moved among the photos, not made again, and
/// never removed when the move is undone. Whether the old photos folder
/// lies elsewhere, holds the account folder or is it.
#[test]
fn shared_albums_left_by_going_back_are_taken_again() {
    use icv_testkit::collections::{ME, other_user};
    for target in [
        "fam/someone@example.invalid",
        "family/someone@example.invalid",
        "family",
    ] {
        let h = Harness::new();
        h.fake.add_photos(0, 3);
        let zone = h.fake.shared_collection("Lisbon", true);
        h.fake.collection_photo(&zone, 1, ME, 1);
        h.fake.collection_photo(&zone, 2, &other_user(1), 1);
        let album = h.fake.shared_album("Garden", false, false);
        let other = h.fake.shared_album_other(&album);
        h.fake.shared_photo(&album, 5, &other);
        h.sync(icv_engine::SyncMode::Auto);
        let old = h.backup.clone();
        let base = h.dir.path().join("photos").join(target);
        let shared = base.join("shared-albums");
        let to = Folders::of_base(&s(&base));

        // Into the account folder; the shared albums sync there.
        let (up, out) = run_move(&h, MoveCause::Upgrade, to.clone(), None);
        assert_eq!(out.unwrap(), MoveOutcome::Done, "{target}");
        let report = h.sync(icv_engine::SyncMode::Auto);
        assert!(report.downloads.files >= 3, "{target}: {report:?}");
        h.check_invariants();
        let albums = files_under(&shared);
        assert_eq!(albums.len(), 3, "{target}: {albums:?}");
        let photos = files_under(&base.join("photos"));

        // Back to the older layout: the shared albums stay.
        let from = h
            .catalog()
            .reader()
            .unwrap()
            .folder_move(up)
            .unwrap()
            .unwrap()
            .from;
        let (_, out) = run_move(&h, MoveCause::Restore, from, None);
        assert_eq!(out.unwrap(), MoveOutcome::Done, "{target}");
        assert_eq!(h.root(icv_catalog::Destination::Backup), old, "{target}");
        assert!(!base.join("photos").exists(), "{target}");
        assert_eq!(files_under(&shared), albums, "{target}");
        let mut back = files_under(&old);
        back.retain(|p| !p.contains("shared-albums/"));
        assert_eq!(back, photos, "{target}");

        // Moving there again, undone half way: the shared albums stay.
        let (m, out) = run_move(
            &h,
            MoveCause::Upgrade,
            to.clone(),
            Some(At::new(
                HookPoint::FolderMoveStep {
                    seq: 1,
                    done: false,
                },
                "EXDEV",
            )),
        );
        assert!(
            matches!(&out, Ok(MoveOutcome::Failed(r)) if r.code == "cross_device"),
            "{target}: {out:?}"
        );
        let steps = h.catalog().reader().unwrap().folder_move_steps(m).unwrap();
        assert!(
            steps.iter().all(|step| step.dst != s(&shared)),
            "{target}: {steps:?}"
        );
        assert_eq!(files_under(&shared), albums, "{target}");
        assert_eq!(
            h.catalog()
                .reader()
                .unwrap()
                .account(h.account)
                .unwrap()
                .unwrap()
                .base_dir,
            None
        );

        // Again, stopped after a step as if killed, then resumed.
        let (m, out) = run_move(
            &h,
            MoveCause::Upgrade,
            to.clone(),
            Some(At::new(
                HookPoint::FolderMoveStep { seq: 1, done: true },
                "KILL",
            )),
        );
        assert!(
            matches!(out, Err(EngineError::Cancelled)),
            "{target}: {out:?}"
        );
        assert_eq!(
            resume_move(&h, m, None).unwrap(),
            MoveOutcome::Done,
            "{target}"
        );
        let a = h
            .catalog()
            .reader()
            .unwrap()
            .account(h.account)
            .unwrap()
            .unwrap();
        let now = Folders {
            base: a.base_dir,
            photos: a.backup_dir,
            files: a.files_dir,
        };
        assert_eq!(now, to, "{target}");
        assert_eq!(files_under(&shared), albums, "{target}");
        assert_eq!(files_under(&base.join("photos")), photos, "{target}");
        assert!(!base.join("photos/shared-albums").exists(), "{target}");
        // The catalog's files are where it says, and nothing is fetched
        // again.
        h.check_invariants();
        let report = h.sync(icv_engine::SyncMode::Auto);
        assert_eq!(report.downloads.files, 0, "{target}: {report:?}");
        h.check_invariants();
    }
}

/// Only a real folder named exactly `shared-albums` is taken as the
/// shared albums left there: a link of that name, or another spelling,
/// is in the way as before.
#[cfg(unix)]
#[test]
fn only_a_real_shared_albums_folder_is_taken_again() {
    for (name, link) in [("shared-albums", true), ("Shared-Albums", false)] {
        let mut v = Vault::new();
        let a = v.legacy("ann", "ann@example.com", Realm::Global, "family", None);
        let base = v.path("ann/ann@example.com");
        if link {
            std::fs::create_dir_all(v.path("elsewhere")).unwrap();
            std::fs::create_dir_all(&base).unwrap();
            std::os::unix::fs::symlink(v.path("elsewhere"), base.join(name)).unwrap();
        } else {
            put(&base.join(name).join("Trip/a.jpg"), "a");
        }
        let moves = v.upgrade();
        assert!(
            matches!(&moves[0].1, MoveOutcome::Failed(r) if r.code == "target_exists"),
            "{name}: {moves:?}"
        );
        assert_eq!(v.folders(a).base, None, "{name}");
        assert!(v.path("family/2024/01/02/a.jpg").is_file(), "{name}");
    }
}
