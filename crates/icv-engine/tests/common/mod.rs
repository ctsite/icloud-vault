//! What the engine's integration tests share: a fake iCloud (from
//! `icv-testkit`), a catalog, a backup folder and a cache in a temporary
//! directory, and the checks that must hold after any run (also one that
//! was killed).

#![allow(dead_code)]

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use icv_catalog::{AccountId, Actor, Catalog, Destination, NewAccount, Realm};
use icv_engine::hooks::{HookFuture, HookPoint, Hooks};
use icv_engine::{Engine, EngineConfig, FileSessionStore, SyncMode, SyncReport, SyncRequest};
use icv_icloud::SessionState;
use sha2::{Digest, Sha256};
use tempfile::TempDir;

pub use icv_testkit::icloud::*;

pub struct Harness {
    pub dir: TempDir,
    pub fake: Fake,
    pub catalog_path: PathBuf,
    pub backup: PathBuf,
    pub cache: PathBuf,
    pub sessions: PathBuf,
    pub account: AccountId,
}

pub fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(4)
        .enable_all()
        .build()
        .unwrap()
}

impl Harness {
    pub fn new() -> Self {
        Self::with_fake(Fake::start())
    }

    pub fn with_fake(fake: Fake) -> Self {
        Self::build(fake, false)
    }

    /// An account with an account folder (its photos in `photos/`, its
    /// shared albums in `shared-albums/`), as accounts are linked now.
    pub fn with_account_folder(fake: Fake) -> Self {
        Self::build(fake, true)
    }

    fn build(fake: Fake, account_folder: bool) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let catalog_path = dir.path().join("catalog.sqlite3");
        let base = dir.path().join("icloud").join("family");
        let base_text = base.to_str().unwrap().to_owned();
        let backup = if account_folder {
            base.join(icv_catalog::PHOTOS_SUBFOLDER)
        } else {
            dir.path().join("photos").join("family")
        };
        let backup_text = backup.to_str().unwrap().to_owned();
        let cache = dir.path().join("cache");
        let sessions = dir.path().join("sessions");
        let cat = Catalog::open(&catalog_path).unwrap();
        let account = cat
            .writer()
            .unwrap()
            .create_unowned_account(
                &Actor::system(),
                &NewAccount {
                    display_name: "Family",
                    apple_id: "someone@example.invalid",
                    realm: Realm::Global,
                    folder: if account_folder {
                        icv_catalog::AccountFolder::Account {
                            dir: &base_text,
                            custom: false,
                        }
                    } else {
                        icv_catalog::AccountFolder::Photos(&backup_text)
                    },
                    layout_template: icv_engine::DEFAULT_TEMPLATE,
                    schedule: serde_json::json!({}),
                    filters: serde_json::json!({}),
                    options: serde_json::json!({}),
                    save_password: false,
                },
                0,
            )
            .unwrap();
        let store = FileSessionStore::new(&sessions).unwrap();
        let session_file = dir.path().join("start.json");
        std::fs::write(
            &session_file,
            serde_json::to_vec(&SessionState::new()).unwrap(),
        )
        .unwrap();
        store.import(account, &session_file).unwrap();
        Self {
            dir,
            fake,
            catalog_path,
            backup,
            cache,
            sessions,
            account,
        }
    }

    pub fn config(&self) -> EngineConfig {
        let mut c = EngineConfig::new(&self.cache);
        c.realm_override = Some(self.fake.realm());
        c.fsync = false;
        c.attempts_per_run = 2;
        c.max_throttle_wait = std::time::Duration::from_secs(2);
        // Media is planned at the end of a run, whatever the machine's
        // speed, unless a test asks for it beside the downloads.
        c.media_plan_interval = std::time::Duration::from_secs(3600);
        c
    }

    pub fn catalog(&self) -> Catalog {
        Catalog::open(&self.catalog_path).unwrap()
    }

    /// An engine as after a start of the program: a fresh catalog handle,
    /// recovery done.
    pub fn engine_with(&self, config: EngineConfig, rt: &tokio::runtime::Runtime) -> Engine {
        let store = FileSessionStore::new(&self.sessions).unwrap();
        let engine = Engine::new(self.catalog(), config, Arc::new(store), None);
        rt.block_on(engine.recover()).unwrap();
        engine
    }

    pub fn sync(&self, mode: SyncMode) -> SyncReport {
        let rt = runtime();
        let engine = self.engine_with(self.config(), &rt);
        rt.block_on(engine.sync_account(self.account, SyncRequest::new(mode)))
            .unwrap()
    }

    /// Runs a sync that stops for good where `stop` says, as if the
    /// process were killed there; returns once it is stopped.
    pub fn sync_killed_at(&self, stop: impl Fn(HookPoint) -> bool + Send + Sync + 'static) {
        let rt = runtime();
        let reached = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let hooks = Arc::new(KillAt {
            stop: Box::new(stop),
            reached: reached.clone(),
        });
        let mut config = self.config();
        config.hooks = Some(hooks);
        let engine = self.engine_with(config, &rt);
        let account = self.account;
        let handle = rt.spawn(async move {
            engine
                .sync_account(account, SyncRequest::new(SyncMode::Auto))
                .await
        });
        for _ in 0..3000 {
            if reached.load(std::sync::atomic::Ordering::SeqCst) || handle.is_finished() {
                break;
            }
            pause(5);
        }
        assert!(
            reached.load(std::sync::atomic::Ordering::SeqCst),
            "the stopping point was never reached"
        );
        // Let the blocking pool finish what it started (a transaction in
        // flight commits or rolls back, as SQLite guarantees on a kill).
        pause(30);
        rt.shutdown_timeout(std::time::Duration::from_secs(5));
    }

    /// Where the account's files of a destination are now (its photos
    /// folder follows a move of its folders).
    pub fn root(&self, dest: Destination) -> PathBuf {
        match dest {
            Destination::Backup => PathBuf::from(
                self.catalog()
                    .reader()
                    .unwrap()
                    .account(self.account)
                    .unwrap()
                    .unwrap()
                    .backup_dir,
            ),
            Destination::Cache => self.cache.clone(),
            Destination::SharedAlbums => PathBuf::from(
                self.catalog()
                    .reader()
                    .unwrap()
                    .account(self.account)
                    .unwrap()
                    .unwrap()
                    .shared_albums_dir()
                    .expect("an account folder"),
            ),
        }
    }

    /// What must hold after any run: every recorded file exists with its
    /// recorded size and hash; every file in the folders is recorded
    /// (nothing left half-written or twice); no two rows share a path.
    pub fn check_invariants(&self) {
        let cat = self.catalog();
        let mut recorded: HashMap<(Destination, String), Vec<u8>> = HashMap::new();
        let mut after = None;
        loop {
            let files = cat
                .writer()
                .unwrap()
                .local_files(Some(self.account), None, after, 1000)
                .unwrap();
            let Some(last) = files.last() else { break };
            after = Some(last.file);
            for f in files {
                let path = self.root(f.destination).join(&f.local_path);
                let bytes =
                    std::fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
                assert_eq!(Some(bytes.len() as i64), f.size, "{}", path.display());
                let digest = Sha256::digest(&bytes).to_vec();
                assert_eq!(Some(digest.clone()), f.sha256, "{}", path.display());
                let key = (f.destination, f.local_path.to_lowercase());
                assert!(
                    recorded.insert(key, digest).is_none(),
                    "two rows share {}",
                    f.local_path
                );
            }
        }
        // The images of face crops (avatars) are recorded with the crops.
        let conn = rusqlite::Connection::open(&self.catalog_path).unwrap();
        let crops: Vec<String> = conn
            .prepare("SELECT image_path FROM face_crops WHERE image_path IS NOT NULL")
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap();
        for path in crops {
            let bytes =
                std::fs::read(self.cache.join(&path)).unwrap_or_else(|e| panic!("{path}: {e}"));
            let digest = Sha256::digest(&bytes).to_vec();
            assert!(
                recorded
                    .insert((Destination::Cache, path.to_lowercase()), digest)
                    .is_none(),
                "two rows share {path}"
            );
        }
        let shared = self
            .catalog()
            .reader()
            .unwrap()
            .account(self.account)
            .unwrap()
            .unwrap()
            .shared_albums_dir()
            .is_some();
        let mut dests = vec![Destination::Backup, Destination::Cache];
        if shared {
            dests.push(Destination::SharedAlbums);
        }
        for dest in dests {
            let root = self.root(dest);
            for path in walk(&root) {
                let rel = path
                    .strip_prefix(&root)
                    .unwrap()
                    .to_string_lossy()
                    .replace('\\', "/");
                if rel.starts_with(".icloud-vault/") {
                    continue;
                }
                assert!(
                    recorded.contains_key(&(dest, rel.to_lowercase())),
                    "a file nobody recorded: {rel}"
                );
            }
        }
    }

    /// Partial downloads left in the work folders.
    pub fn partial_files(&self) -> usize {
        [&self.backup, &self.cache]
            .iter()
            .map(|r| walk(&r.join(".icloud-vault")).len())
            .sum()
    }

    pub fn files_in_backup(&self) -> usize {
        walk(&self.backup)
            .into_iter()
            .filter(|p| !p.to_string_lossy().contains("/.icloud-vault/"))
            .count()
    }
}

/// Every file under `dir` (none when it does not exist). Any other error
/// fails the test with its cause rather than leaving files out unseen.
pub fn walk(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let entries = match std::fs::read_dir(dir) {
        Ok(e) => e,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return out,
        Err(e) => panic!("reading {}: {e}", dir.display()),
    };
    for e in entries {
        let e = e.unwrap_or_else(|e| panic!("reading {}: {e}", dir.display()));
        let p = e.path();
        let kind = e
            .file_type()
            .unwrap_or_else(|err| panic!("the type of {}: {err}", p.display()));
        if kind.is_dir() {
            out.extend(walk(&p));
        } else {
            out.push(p);
        }
    }
    out
}

struct KillAt {
    stop: Box<dyn Fn(HookPoint) -> bool + Send + Sync>,
    reached: Arc<std::sync::atomic::AtomicBool>,
}

impl Hooks for KillAt {
    fn at(&self, point: HookPoint) -> Option<HookFuture> {
        if (self.stop)(point) {
            self.reached
                .store(true, std::sync::atomic::Ordering::SeqCst);
            Some(Box::pin(std::future::pending()))
        } else {
            None
        }
    }
}

/// Distinct values, for counting.
pub fn distinct<T: std::hash::Hash + Eq>(v: impl IntoIterator<Item = T>) -> usize {
    v.into_iter().collect::<HashSet<_>>().len()
}
