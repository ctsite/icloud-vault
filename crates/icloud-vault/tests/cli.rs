//! The program itself, run as a separate process against a stand-in for
//! iCloud (the engine tests' fake): its commands, exit codes, the data
//! folder's lock, stopping on SIGTERM at a safe point and being killed at
//! random moments.
//!
//! Only debug builds can be pointed at the stand-in (a release build never
//! sends a session elsewhere), so these tests exist only there.

#![cfg(all(unix, debug_assertions))]

#[path = "../../icv-engine/tests/common/mod.rs"]
mod common;

use std::path::PathBuf;
use std::process::{Child, Command, Output, Stdio};
use std::time::{Duration, Instant};

use common::*;
use icv_catalog::{AccountId, Catalog, RunStatus};
use serde_json::Value;

const BIN: &str = env!("CARGO_BIN_EXE_icloud-vault");
const SHORT: &str = env!("CARGO_BIN_EXE_icv");

/// A data folder, a backup folder and the fake, as the program sees them.
struct Cli {
    h: Harness,
    data: PathBuf,
}

impl Cli {
    /// Adds an account through the program and gives it a session.
    fn new(fake: Fake) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path().join("data");
        let backup = dir.path().join("photos").join("family");
        let cache = dir.path().join("cache");
        let sessions = data.join("sessions");
        let mut cli = Self {
            h: Harness {
                catalog_path: data.join("icloud-vault.db"),
                dir,
                fake,
                backup: backup.clone(),
                cache,
                sessions,
                account: AccountId::new(1),
            },
            data,
        };
        let out = cli.run(&[
            "account",
            "add",
            "--name",
            "Family",
            "--apple-id",
            "someone@example.invalid",
            "--folder",
            backup.to_str().unwrap(),
        ]);
        assert_eq!(code(&out), 0, "{}", text(&out));
        assert!(backup.join("photos").is_dir() && backup.join("shared-albums").is_dir());
        let session = cli.h.dir.path().join("start.json");
        std::fs::write(
            &session,
            serde_json::to_vec(&icv_icloud::SessionState::new()).unwrap(),
        )
        .unwrap();
        let out = cli.run(&[
            "account",
            "session",
            "Family",
            "--import",
            session.to_str().unwrap(),
        ]);
        assert_eq!(code(&out), 0, "{}", text(&out));
        cli.h.account = cli.catalog().reader().unwrap().accounts().unwrap()[0].id;
        cli
    }

    fn command(&self, bin: &str, args: &[&str]) -> Command {
        let mut c = Command::new(bin);
        c.args(args)
            .env("ICV_DATA_DIR", &self.data)
            .env("ICV_CACHE_DIR", &self.h.cache)
            .env("ICV_TEST_ICLOUD_BASE", self.h.fake.base())
            .env("ICV_MEDIA", "false")
            .env_remove("ICV_CONFIG")
            .env_remove("ICV_BACKUP_ROOTS")
            .env_remove("ICV_PHOTO_ROOTS")
            .stdin(Stdio::null());
        c
    }

    fn run(&self, args: &[&str]) -> Output {
        self.command(BIN, args).output().unwrap()
    }

    fn json(&self, args: &[&str]) -> Value {
        let mut all = vec!["--json"];
        all.extend_from_slice(args);
        let out = self.run(&all);
        serde_json::from_slice(&out.stdout).unwrap_or_else(|e| panic!("{e}: {}", text(&out)))
    }

    fn spawn(&self, args: &[&str]) -> Child {
        self.command(BIN, args)
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap()
    }

    fn catalog(&self) -> Catalog {
        Catalog::open(&self.h.catalog_path).unwrap()
    }

    fn written(&self) -> i64 {
        let c = self
            .catalog()
            .reader()
            .unwrap()
            .download_counts(self.h.account)
            .unwrap();
        c.downloaded + c.verified
    }

    fn asset_ids(&self) -> Vec<i64> {
        let cat = self.catalog();
        let lib = cat.reader().unwrap().libraries(self.h.account).unwrap()[0].id;
        let names: Vec<String> = self
            .h
            .fake
            .state
            .lock()
            .unwrap()
            .items
            .keys()
            .cloned()
            .collect();
        let refs: Vec<&str> = names.iter().map(String::as_str).collect();
        cat.reader()
            .unwrap()
            .record_states(lib, &refs)
            .unwrap()
            .into_iter()
            .filter_map(|s| s.asset.map(|a| a.get()))
            .collect()
    }
}

fn code(out: &Output) -> i32 {
    out.status.code().unwrap_or(-1)
}

fn text(out: &Output) -> String {
    format!(
        "exit {:?}\nstdout: {}\nstderr: {}",
        out.status.code(),
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    )
}

fn signal(child: &Child, sig: &str) {
    let status = Command::new("sh")
        .args(["-c", &format!("kill {sig} {}", child.id())])
        .status()
        .unwrap();
    assert!(status.success());
}

/// Waits until `cond` holds (or panics after `secs`).
fn wait_for(secs: u64, what: &str, mut cond: impl FnMut() -> bool) {
    let until = Instant::now() + Duration::from_secs(secs);
    while !cond() {
        assert!(Instant::now() < until, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn commands_and_exit_codes() {
    let cli = Cli::new(Fake::start());
    let a = cli.h.fake.add_photos(0, 20);

    // Bad usage.
    assert_eq!(code(&cli.run(&["sync", "--no-such-flag"])), 2);

    // A sync, then one with nothing to do.
    let out = cli.run(&["sync", "Family"]);
    assert_eq!(code(&out), 0, "{}", text(&out));
    assert!(String::from_utf8_lossy(&out.stdout).contains("succeeded"));
    assert_eq!(cli.h.files_in_backup(), 20);
    cli.h.check_invariants();
    // The program notes its version in the catalog it worked on (for a
    // restore rehearsal with an older one to name it).
    let note: String = rusqlite::Connection::open(&cli.h.catalog_path)
        .unwrap()
        .query_row(
            "SELECT value FROM server_state WHERE key = 'program'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    let note: Value = serde_json::from_str(&note).unwrap();
    assert_eq!(note["version"], env!("CARGO_PKG_VERSION"));
    assert_eq!(note["schema"], icv_catalog::migrations::latest_version());
    let r = cli.json(&["sync", "Family"]);
    assert_eq!(r["status"], "succeeded");
    assert_eq!(r["downloads"]["files"], 0);
    // The short name is the same program.
    let out = cli.command(SHORT, &["--json", "status"]).output().unwrap();
    assert_eq!(code(&out), 0, "{}", text(&out));
    let status: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(status[0]["files"]["verified"], 40);
    assert_eq!(status[0]["only_in_vault"]["items"], 0);

    // verify: all good, then a damaged file (exit 8), downloaded again.
    assert_eq!(code(&cli.run(&["verify"])), 0);
    let victim = walk(&cli.h.backup)
        .into_iter()
        .find(|p| !p.to_string_lossy().contains("/.icloud-vault/"))
        .unwrap();
    std::fs::write(&victim, b"damaged").unwrap();
    let out = cli.run(&["verify", "Family"]);
    assert_eq!(code(&out), 8, "{}", text(&out));
    let r = cli.json(&["sync", "Family"]);
    assert_eq!(r["downloads"]["files"], 1);
    cli.h.check_invariants();

    // Photos that left iCloud stay; they are listed for review.
    cli.h.fake.expunge(&a[0]);
    assert_eq!(code(&cli.run(&["sync"])), 0);
    let left = cli.json(&["left-icloud", "Family"]);
    assert_eq!(left.as_array().unwrap().len(), 1);
    assert_eq!(left[0]["icloud_state"], "gone");
    assert_eq!(cli.h.files_in_backup(), 20);

    // The trash: in, out, in again, purged (only with --yes), emptied.
    let ids = cli.asset_ids();
    let (x, y) = (ids[1].to_string(), ids[2].to_string());
    assert_eq!(
        code(&cli.run(&["trash", "add", "Family", "--asset", &x, "--asset", &y])),
        0
    );
    assert_eq!(
        cli.json(&["trash", "list", "Family"])
            .as_array()
            .unwrap()
            .len(),
        2
    );
    assert_eq!(
        code(&cli.run(&["trash", "restore", "Family", "--asset", &x])),
        0
    );
    assert_eq!(
        cli.json(&["trash", "list", "Family"])
            .as_array()
            .unwrap()
            .len(),
        1
    );
    assert_eq!(
        code(&cli.run(&["trash", "add", "Family", "--asset", &x])),
        0
    );
    assert_eq!(
        code(&cli.run(&["trash", "purge", "Family", "--asset", &x])),
        1
    );
    let r = cli.json(&["trash", "purge", "Family", "--asset", &x, "--yes"]);
    assert_eq!(r["purged"], 1);
    assert_eq!(cli.h.files_in_backup(), 19);
    let r = cli.json(&["trash", "empty", "Family", "--yes"]);
    assert_eq!(r["purged"], 1);
    assert_eq!(cli.h.files_in_backup(), 18);
    cli.h.check_invariants();

    // Some files fail: exit 4.
    let b = cli.h.fake.add_photos(100, 2);
    let key = cli.h.fake.item(&b[0]).original;
    cli.h.fake.fail_file(&key, Fault::Corrupt);
    let out = cli.run(&["sync", "Family"]);
    assert_eq!(code(&out), 4, "{}", text(&out));
    cli.h.fake.clear_file_faults();

    // Throttled, told to stop at once: exit 5.
    cli.h.fake.add_photos(200, 1);
    cli.h
        .fake
        .fail_next(Endpoint::DbChanges, Fault::ThrottledInBody(30));
    let out = cli.run(&["sync", "Family", "--stop-on-throttle"]);
    assert_eq!(code(&out), 5, "{}", text(&out));

    // Mirror mode: asked for --yes; a mass deletion waits (exit 7).
    assert_eq!(
        code(&cli.run(&["account", "configure", "Family", "--mode", "mirror"])),
        1
    );
    let out = cli.run(&[
        "account",
        "configure",
        "Family",
        "--mode",
        "mirror",
        "--yes",
    ]);
    assert_eq!(code(&out), 0, "{}", text(&out));
    let more = cli.h.fake.add_photos(300, 60);
    assert_eq!(code(&cli.run(&["sync", "Family"])), 0);
    for x in &more {
        cli.h.fake.trash(x);
    }
    let out = cli.run(&["sync", "Family"]);
    assert_eq!(code(&out), 7, "{}", text(&out));
    assert_eq!(code(&cli.run(&["mirror", "held", "Family"])), 7);
    let r = cli.json(&["mirror", "confirm", "Family"]);
    assert_eq!(r["mirrored"], 60);
    assert_eq!(code(&cli.run(&["mirror", "held", "Family"])), 0);

    // The session ends: exit 3.
    cli.h.fake.state.lock().unwrap().session_valid = false;
    cli.h.fake.add_photos(500, 1);
    let out = cli.run(&["sync", "Family"]);
    assert_eq!(code(&out), 3, "{}", text(&out));
}

#[test]
fn accounts_get_an_account_folder_and_go_back_to_the_older_layout() {
    let cli = Cli::new(Fake::start());
    let r = cli.json(&["account", "folders", "list"]);
    assert_eq!(r[0]["layout"], "account");
    assert_eq!(r[0]["custom"], true);
    // The flag of earlier versions is refused, clearly.
    let out = cli.run(&[
        "account",
        "add",
        "--name",
        "Old",
        "--apple-id",
        "old@example.invalid",
        "--backup-dir",
        "/tmp/x",
    ]);
    assert_eq!(code(&out), 1, "{}", text(&out));
    assert!(text(&out).contains("--folder"), "{}", text(&out));
    // An account of the older layout, moved into its account folder after
    // an upgrade (in place: its photos folder becomes the user's folder).
    let root = cli.h.dir.path().join("photos");
    let old = root.join("ann");
    let put = |p: PathBuf, text: &str| {
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, text).unwrap();
    };
    put(old.join("2026/05/01/IMG_0001.JPG"), "photo");
    put(old.join(".icloud-vault/partial/9.part"), "part");
    let cat = cli.catalog();
    let a = cat
        .writer()
        .unwrap()
        .create_unowned_account(
            &icv_catalog::Actor::system(),
            &icv_catalog::NewAccount {
                display_name: "Ann",
                apple_id: "Ann@example.invalid",
                realm: icv_catalog::Realm::Global,
                folder: icv_catalog::AccountFolder::Photos(old.to_str().unwrap()),
                layout_template: "{yyyy}/{mm}/{dd}/{filename}",
                schedule: serde_json::json!({}),
                filters: serde_json::json!({}),
                options: serde_json::json!({}),
                save_password: false,
            },
            0,
        )
        .unwrap();
    let base = old.join("ann@example.invalid");
    let m = cat
        .writer()
        .unwrap()
        .request_folder_move(
            &icv_catalog::Actor::system(),
            &icv_catalog::NewFolderMove {
                account: a,
                cause: icv_catalog::MoveCause::Upgrade,
                to: icv_catalog::Folders::of_base(base.to_str().unwrap()),
                to_custom: false,
                plan_seq: 1,
                plan_group: icv_engine::folders::GROUP_IN_PLACE,
                not_before: 0,
                owner_before: None,
                owner_after: None,
            },
            0,
        )
        .unwrap();
    let rt = runtime();
    let engine = cli.h.engine_with(cli.h.config(), &rt);
    assert_eq!(
        rt.block_on(engine.run_folder_move(m)).unwrap(),
        icv_engine::MoveOutcome::Done
    );
    drop(engine);
    assert!(base.join("photos/2026/05/01/IMG_0001.JPG").is_file());
    // Something synced since goes back too; shared albums cannot.
    put(base.join("photos/2026/06/01/IMG_0002.JPG"), "new");
    put(base.join("shared-albums/Trip/IMG_0009.JPG"), "shared");
    let listed = cli.json(&["account", "folders", "list"]);
    let ann = listed
        .as_array()
        .unwrap()
        .iter()
        .find(|v| v["name"] == "Ann")
        .cloned()
        .unwrap();
    assert_eq!(ann["folder"], base.to_str().unwrap());
    assert_eq!(ann["lastMove"]["state"], "done");
    // A dry run moves nothing and says what would.
    let out = cli.run(&["account", "folders", "restore-old-layout", "--dry-run"]);
    assert_eq!(code(&out), 0, "{}", text(&out));
    assert!(
        text(&out).contains("linked with this version"),
        "{}",
        text(&out)
    );
    assert!(text(&out).contains(old.to_str().unwrap()), "{}", text(&out));
    assert!(
        text(&out).contains("shared albums stay in"),
        "{}",
        text(&out)
    );
    assert!(base.is_dir());
    let out = cli.run(&["account", "folders", "restore-old-layout"]);
    assert_eq!(code(&out), 0, "{}", text(&out));
    assert!(old.join("2026/05/01/IMG_0001.JPG").is_file());
    assert!(old.join("2026/06/01/IMG_0002.JPG").is_file());
    assert!(old.join(".icloud-vault/partial/9.part").is_file());
    // The account folder keeps only the shared albums.
    let left: Vec<String> = std::fs::read_dir(&base)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(left, vec!["shared-albums".to_owned()]);
    assert!(base.join("shared-albums/Trip/IMG_0009.JPG").is_file());
    let listed = cli.json(&["account", "folders", "list"]);
    let ann = listed
        .as_array()
        .unwrap()
        .iter()
        .find(|v| v["name"] == "Ann")
        .cloned()
        .unwrap();
    assert_eq!(ann["layout"], "older");
    assert_eq!(ann["photos"], old.to_str().unwrap());
    // Twice: nothing more to do.
    let out = cli.run(&["account", "folders", "restore-old-layout"]);
    assert_eq!(code(&out), 0, "{}", text(&out));
    assert!(
        text(&out).contains("already in the older layout"),
        "{}",
        text(&out)
    );
}

#[test]
fn a_second_process_finds_the_data_folder_busy() {
    let cli = Cli::new(Fake::start());
    cli.h.fake.add_photos(0, 40);
    // Slow enough that the first sync is still busy when the second
    // starts, also on a loaded machine.
    cli.h.fake.state.lock().unwrap().download_delay_ms = 300;
    let mut first = cli.spawn(&["sync", "Family"]);
    wait_for(60, "the first sync to download", || cli.written() >= 2);
    let out = cli.run(&["sync", "Family"]);
    assert_eq!(code(&out), 6, "{}", text(&out));
    assert!(String::from_utf8_lossy(&out.stderr).contains("another icloud-vault process"));
    // Reading is allowed meanwhile.
    assert_eq!(code(&cli.run(&["status"])), 0);
    cli.h.fake.state.lock().unwrap().download_delay_ms = 0;
    assert_eq!(first.wait().unwrap().code(), Some(0));
    cli.h.check_invariants();
}

#[test]
fn sigterm_stops_at_a_safe_point() {
    let cli = Cli::new(Fake::start());
    cli.h.fake.add_photos(0, 40);
    cli.h.fake.state.lock().unwrap().download_delay_ms = 250;
    let mut child = cli.spawn(&["sync", "Family"]);
    wait_for(60, "some downloads", || cli.written() >= 6);
    signal(&child, "-TERM");
    let status = child.wait().unwrap();
    assert_eq!(status.code(), Some(9), "stopped before finishing");
    // Stopped cleanly: the run is recorded as cancelled, what was written
    // is recorded, no lock or lease is left behind.
    let cat = cli.catalog();
    let runs = cat
        .reader()
        .unwrap()
        .sync_runs(cli.h.account, None, 5)
        .unwrap();
    assert_eq!(runs[0].status, RunStatus::Cancelled);
    let counts = cat
        .reader()
        .unwrap()
        .download_counts(cli.h.account)
        .unwrap();
    assert_eq!(counts.downloading, 0, "{counts:?}");
    assert!(counts.pending > 0, "{counts:?}");
    cli.h.check_invariants();
    // The next run finishes the job.
    cli.h.fake.state.lock().unwrap().download_delay_ms = 0;
    let out = cli.run(&["sync", "Family"]);
    assert_eq!(code(&out), 0, "{}", text(&out));
    assert_eq!(cli.h.files_in_backup(), 40);
    cli.h.check_invariants();
}

/// A small generator for the kill times (seeded; the seed is printed so a
/// failure can be repeated with `ICV_KILL_SEED`).
struct Lcg(u64);

impl Lcg {
    fn next(&mut self, below: u64) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (self.0 >> 33) % below
    }
}

#[test]
fn killed_at_random_moments() {
    let seed = std::env::var("ICV_KILL_SEED")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or_else(|| {
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos() as u64
        });
    eprintln!("kill seed: {seed} (repeat with ICV_KILL_SEED={seed})");
    let mut rng = Lcg(seed);
    let cli = Cli::new(Fake::start());
    let items = cli.h.fake.add_photos(0, 150);
    cli.h.fake.add_photos(1000, 3);
    let album = cli.h.fake.add_album("Trips");
    for x in &items[..10] {
        cli.h.fake.add_to_album(x, &album);
    }
    cli.h.fake.state.lock().unwrap().download_delay_ms = 15;
    let mut kills = 0;
    for round in 0..6u64 {
        // iCloud changes between the runs, so each has work to be killed in.
        cli.h.fake.add_photos(2000 + round * 100, 30);
        if round == 3 {
            for x in &items[20..25] {
                cli.h.fake.trash(x);
            }
            cli.h.fake.edit(&items[30]);
        }
        let mut child = cli.spawn(&["sync", "Family"]);
        let after = 30 + rng.next(700);
        std::thread::sleep(Duration::from_millis(after));
        if child.try_wait().unwrap().is_none() {
            signal(&child, "-KILL");
            kills += 1;
        }
        let status = child.wait().unwrap();
        eprintln!(
            "round {round}: after {after} ms: {status:?}, {} written",
            cli.written()
        );
        // Reading works right after a kill.
        assert_eq!(code(&cli.run(&["status"])), 0);
    }
    assert!(
        kills >= 3,
        "only {kills} runs were killed; the library is too small"
    );
    // A run to the end puts everything right.
    cli.h.fake.state.lock().unwrap().download_delay_ms = 0;
    let out = cli.run(&["sync", "Family"]);
    assert_eq!(code(&out), 0, "{}", text(&out));
    let r = cli.json(&["sync", "Family", "--full"]);
    assert_eq!(r["status"], "succeeded");
    assert_eq!(r["downloads"]["files"], 0, "nothing left to fetch: {r}");
    assert_eq!(
        cli.h.files_in_backup(),
        153 + 180 + 1,
        "originals and the edit"
    );
    assert_eq!(cli.h.partial_files(), 0);
    cli.h.check_invariants();
    let out = cli.run(&["verify"]);
    assert_eq!(code(&out), 0, "{}", text(&out));
    // No run is left marked as running.
    let runs = cli
        .catalog()
        .reader()
        .unwrap()
        .sync_runs(cli.h.account, None, 50)
        .unwrap();
    assert!(runs.iter().all(|r| r.status != RunStatus::Running));
}
