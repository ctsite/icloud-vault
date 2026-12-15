//! `restore-check`, run as a separate process on copies of a vault the
//! engine filled from the fake iCloud: photos, shared albums and the files
//! of iCloud Drive, an Apple sign-in sealed with the master key, a catalog
//! whose last change is only in its WAL file. It must find what is
//! missing or damaged in a copy and leave the copy exactly as it was.

#![cfg(unix)]

#[path = "../../icv-engine/tests/common/mod.rs"]
mod common;

use std::collections::BTreeMap;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::Arc;

use common::*;
use icv_catalog::{Actor, FilesUpdate, RunStatus, migrations};
use icv_engine::SyncMode;
use icv_server::{CatalogSessionStore, KeyRing};
use icv_testkit::collections::{ME, other_user};
use serde_json::Value;
use sha2::{Digest, Sha256};
use tempfile::TempDir;

const BIN: &str = env!("CARGO_BIN_EXE_icloud-vault");

/// A vault the engine filled, its master key, and a copy of both.
struct Vault {
    h: Harness,
    /// The vault's data folder (the catalog is the harness's), with
    /// `secret.key`.
    key: PathBuf,
    /// A temporary folder for each run of the program.
    tmp: TempDir,
}

/// Photos, two shared albums and the sample drive, synced into an account
/// folder; the account's iCloud session sealed with a master key.
fn vault() -> Vault {
    let h = Harness::with_account_folder(Fake::start());
    h.fake.add_photos(0, 30);
    let mine = h.fake.shared_collection("Lisbon", true);
    h.fake.collection_photo(&mine, 1, ME, 1);
    h.fake.collection_photo(&mine, 2, &other_user(1), 1);
    let theirs = h.fake.shared_collection("Kim's garden", false);
    h.fake.collection_photo(&theirs, 3, &other_user(2), 7);
    h.fake.drive_sample();
    h.catalog()
        .writer()
        .unwrap()
        .set_files_settings(
            &Actor::system(),
            h.account,
            &FilesUpdate {
                enabled: true,
                dir: None,
                options: None,
            },
            0,
        )
        .unwrap();
    let r = h.sync(SyncMode::Auto);
    assert_eq!(r.status, RunStatus::Succeeded, "{:?}", r.error);
    assert!(r.files_error.is_none(), "{:?}", r.files_error);
    let key = h.dir.path().join("secret.key");
    let ring = KeyRing::generate();
    ring.write_file(&key).unwrap();
    CatalogSessionStore::new(h.catalog(), Arc::new(ring), None)
        .import(h.account, &icv_icloud::SessionState::new())
        .unwrap();
    Vault {
        h,
        key,
        tmp: tempfile::tempdir().unwrap(),
    }
}

/// A copy of a vault: `data/` (catalog, key) and `icloud/` (the account
/// folders), as a backup would hold them.
struct Copy {
    dir: TempDir,
}

impl Copy {
    fn data(&self) -> PathBuf {
        self.dir.path().join("data")
    }

    fn icloud(&self) -> PathBuf {
        self.dir.path().join("icloud")
    }

    fn db(&self) -> PathBuf {
        self.data().join("icloud-vault.db")
    }

    /// The account folder in the copy.
    fn account(&self) -> PathBuf {
        self.icloud().join("family")
    }
}

fn copy_tree(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for e in std::fs::read_dir(from).unwrap() {
        let e = e.unwrap();
        let t = e.file_type().unwrap();
        let dest = to.join(e.file_name());
        if t.is_dir() {
            copy_tree(&e.path(), &dest);
        } else if t.is_file() {
            std::fs::copy(e.path(), &dest).unwrap();
        }
    }
}

impl Vault {
    /// Copies the vault. With `wal`, the catalog's last change (the
    /// account's new name) is only in the WAL file of the copy.
    fn copy(&self, wal: bool) -> Copy {
        let c = Copy {
            dir: tempfile::tempdir().unwrap(),
        };
        std::fs::create_dir_all(c.data()).unwrap();
        copy_tree(&self.h.dir.path().join("icloud"), &c.icloud());
        std::fs::copy(&self.key, c.data().join("secret.key")).unwrap();
        let conn = rusqlite::Connection::open(&self.h.catalog_path).unwrap();
        conn.pragma_update(None, "wal_autocheckpoint", 0).unwrap();
        let name = if wal { "Family (copy)" } else { "Family" };
        conn.execute(
            "UPDATE accounts SET display_name = ?1 WHERE id = ?2",
            rusqlite::params![name, self.h.account],
        )
        .unwrap();
        for suffix in ["", "-wal", "-shm"] {
            let from = PathBuf::from(format!("{}{suffix}", self.h.catalog_path.display()));
            if from.exists() {
                std::fs::copy(&from, format!("{}{suffix}", c.db().display())).unwrap();
            }
        }
        drop(conn);
        if wal {
            let w = PathBuf::from(format!("{}-wal", c.db().display()));
            assert!(w.metadata().unwrap().len() > 0, "no WAL file to read");
        }
        c
    }

    /// The map from the vault's account folders to the copy's.
    fn map(&self, c: &Copy) -> String {
        format!(
            "{}={}",
            self.h.dir.path().join("icloud").display(),
            c.icloud().display()
        )
    }

    fn command(&self, args: &[&str]) -> Command {
        let mut cmd = Command::new(BIN);
        cmd.args(args)
            .env("TMPDIR", self.tmp.path())
            .env_remove("ICV_SECRET_KEY_FILE")
            .env_remove("ICV_SECRET_KEY")
            .env_remove("ICV_DATA_DIR")
            .env_remove("ICV_CONFIG")
            .stdin(Stdio::null());
        cmd
    }

    /// Runs `restore-check` on the copy (mapped) with `--json`.
    fn check(&self, c: &Copy, extra: &[&str]) -> (i32, Value) {
        let data = c.data();
        let map = self.map(c);
        let mut args = vec![
            "--json",
            "restore-check",
            "--data",
            data.to_str().unwrap(),
            "--map",
            &map,
        ];
        args.extend_from_slice(extra);
        let out = self.command(&args).output().unwrap();
        (code(&out), json(&out))
    }
}

fn code(out: &Output) -> i32 {
    out.status.code().unwrap_or(-1)
}

fn json(out: &Output) -> Value {
    serde_json::from_slice(&out.stdout).unwrap_or_else(|e| {
        panic!(
            "{e}\nstdout: {}\nstderr: {}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        )
    })
}

/// Every entry below `dir`: its kind, mode, time of change and, for a
/// file, its size and SHA-256.
fn snapshot(dir: &Path) -> BTreeMap<PathBuf, String> {
    let mut out = BTreeMap::new();
    let mut todo = vec![dir.to_path_buf()];
    while let Some(d) = todo.pop() {
        for e in std::fs::read_dir(&d).unwrap() {
            let p = e.unwrap().path();
            let m = std::fs::symlink_metadata(&p).unwrap();
            let rel = p.strip_prefix(dir).unwrap().to_path_buf();
            let what = if m.file_type().is_symlink() {
                format!("link {:?}", std::fs::read_link(&p).unwrap())
            } else if m.is_dir() {
                todo.push(p.clone());
                "dir".to_owned()
            } else {
                let bytes = std::fs::read(&p).unwrap();
                format!("file {} {:x}", bytes.len(), Sha256::digest(&bytes))
            };
            out.insert(
                rel,
                format!(
                    "{what} mode {:o} modified {:?}",
                    m.permissions().mode(),
                    m.modified().unwrap()
                ),
            );
        }
    }
    out
}

/// Makes everything below `dir` read only (and back).
fn read_only(dir: &Path, on: bool) {
    let mut todo = vec![dir.to_path_buf()];
    let mut dirs = Vec::new();
    while let Some(d) = todo.pop() {
        for e in std::fs::read_dir(&d).unwrap() {
            let p = e.unwrap().path();
            let m = std::fs::symlink_metadata(&p).unwrap();
            if m.is_dir() {
                todo.push(p.clone());
                dirs.push(p);
            } else if m.is_file() {
                let mode = if on { 0o444 } else { 0o644 };
                std::fs::set_permissions(&p, std::fs::Permissions::from_mode(mode)).unwrap();
            }
        }
    }
    dirs.push(dir.to_path_buf());
    // Folders last when locking, first when unlocking.
    if !on {
        dirs.reverse();
    }
    for d in dirs {
        let mode = if on { 0o555 } else { 0o755 };
        std::fs::set_permissions(&d, std::fs::Permissions::from_mode(mode)).unwrap();
    }
}

/// The catalog's state that a rehearsal must not touch, read from a copy
/// of `db` (so that reading it changes nothing of it).
fn state(db: &Path) -> Vec<String> {
    let dir = tempfile::tempdir().unwrap();
    let to = dir.path().join("state.db");
    for suffix in ["", "-wal"] {
        let from = PathBuf::from(format!("{}{suffix}", db.display()));
        if from.exists() {
            std::fs::copy(&from, format!("{}{suffix}", to.display())).unwrap();
        }
    }
    let conn = rusqlite::Connection::open(&to).unwrap();
    let mut out = Vec::new();
    for sql in [
        "SELECT id, state, verified_at, check_problem, attempts, next_attempt_at, last_error
         FROM asset_files ORDER BY id",
        "SELECT id, state, verified_at, attempts FROM drive_files ORDER BY id",
        "SELECT id, state FROM jobs ORDER BY id",
        "SELECT key, value FROM server_state ORDER BY key",
        "SELECT id, display_name, status FROM accounts ORDER BY id",
        "SELECT count(*) FROM audit_log",
        "SELECT count(*) FROM sync_runs",
        "SELECT count(*) FROM events",
        "SELECT count(*) FROM notifications",
        "SELECT count(*) FROM account_secrets",
    ] {
        let mut stmt = conn.prepare(sql).unwrap();
        let n = stmt.column_count();
        let rows = stmt
            .query_map([], |r| {
                let cols: Vec<String> = (0..n)
                    .map(|i| format!("{:?}", r.get::<_, rusqlite::types::Value>(i).unwrap()))
                    .collect();
                Ok(cols.join("|"))
            })
            .unwrap();
        out.extend(rows.map(Result::unwrap));
    }
    out
}

/// The written files of a folder of the account in the copy, by the
/// catalog: id and path.
fn written(c: &Copy, sql: &str) -> Vec<(i64, String, i64)> {
    let dir = tempfile::tempdir().unwrap();
    let to = dir.path().join("w.db");
    for suffix in ["", "-wal"] {
        let from = PathBuf::from(format!("{}{suffix}", c.db().display()));
        if from.exists() {
            std::fs::copy(&from, format!("{}{suffix}", to.display())).unwrap();
        }
    }
    let conn = rusqlite::Connection::open(&to).unwrap();
    conn.prepare(sql)
        .unwrap()
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap()
}

const PHOTOS: &str = "SELECT id, local_path, local_size FROM asset_files
    WHERE destination = 'backup' AND state IN ('downloaded', 'verified') ORDER BY id";
const SHARED: &str = "SELECT id, local_path, local_size FROM asset_files
    WHERE destination = 'shared_albums' AND state IN ('downloaded', 'verified') ORDER BY id";
const DRIVE: &str = "SELECT id, local_path, local_size FROM drive_files
    WHERE superseded_at IS NULL AND state IN ('downloaded', 'verified') AND local_size > 0
    ORDER BY id";

/// Flips the first byte of a file: the same size, another content.
fn damage(p: &Path) {
    let mut bytes = std::fs::read(p).unwrap();
    bytes[0] ^= 0xFF;
    std::fs::write(p, bytes).unwrap();
}

#[test]
fn a_rehearsal_finds_what_is_wrong_and_changes_nothing() {
    let v = vault();
    let c = v.copy(true);
    let photos = written(&c, PHOTOS);
    let shared = written(&c, SHARED);
    let drive = written(&c, DRIVE);
    assert!(photos.len() == 30 && shared.len() == 3 && drive.len() > 3);
    let account = c.account();
    // One photo gone, a file of the drive cut short, a shared album's
    // file of the same size with another content.
    std::fs::remove_file(account.join("photos").join(&photos[4].1)).unwrap();
    let cut = account.join("files").join(&drive[0].1);
    let len = std::fs::metadata(&cut).unwrap().len();
    std::fs::File::options()
        .write(true)
        .open(&cut)
        .unwrap()
        .set_len(len - 1)
        .unwrap();
    damage(&account.join("shared-albums").join(&shared[1].1));
    // A copy mounted read only, and the vault itself.
    read_only(c.dir.path(), true);
    let before = snapshot(c.dir.path());
    let live_before = snapshot(v.h.dir.path());
    let state_before = state(&c.db());

    let (code, r) = v.check(&c, &["--full"]);

    let after = snapshot(c.dir.path());
    let state_after = state(&c.db());
    assert_eq!(code, 1, "{r:#}");
    assert_eq!(after, before, "the copy changed");
    assert_eq!(state_after, state_before);
    assert_eq!(snapshot(v.h.dir.path()), live_before, "the vault changed");
    // Nothing left behind in the temporary folder.
    assert_eq!(std::fs::read_dir(v.tmp.path()).unwrap().count(), 0);

    assert_eq!(r["result"], "problems");
    let cat = &r["catalog"];
    assert_eq!(cat["version"], migrations::latest_version());
    assert_eq!(
        (&cat["upgraded"], &cat["with_wal"]),
        (&Value::Bool(false), &Value::Bool(true))
    );
    // What only the WAL file held was read.
    assert_eq!(r["accounts"][0]["name"], "Family (copy)");
    let key = &r["master_key"];
    assert_eq!(key["state"], "ok", "{key:#}");
    assert_eq!(
        key["apple_sign_ins"],
        serde_json::json!({"total": 1, "opened": 1})
    );
    let folders = r["folders"].as_array().unwrap();
    assert_eq!(folders.len(), 3, "{folders:#?}");
    assert!(
        folders
            .iter()
            .all(|f| f["state"] == "ok" && f["problem"] == false)
    );
    let kinds: Vec<&str> = folders
        .iter()
        .map(|f| f["kind"].as_str().unwrap())
        .collect();
    assert_eq!(kinds, ["photos", "shared_albums", "files"]);
    let files = &r["files"];
    let all = (photos.len()
        + shared.len()
        + written(&c, &DRIVE.replace(" AND local_size > 0", "")).len()) as u64;
    assert_eq!(files["files"], all);
    assert_eq!(
        (
            &files["missing"],
            &files["wrong_size"],
            &files["wrong_hash"]
        ),
        (&Value::from(1), &Value::from(1), &Value::from(1))
    );
    assert_eq!(files["ok"], all - 3);
    // --full: every file that was there was read.
    let sample = &r["sample"];
    assert_eq!(sample["mode"], "full");
    assert_eq!(sample["hashed"], all - 2);
    assert!(sample["seed"].is_u64());
    let problems = r["problems"].as_array().unwrap();
    let found: Vec<(&str, &str, bool)> = problems
        .iter()
        .map(|p| {
            (
                p["kind"].as_str().unwrap(),
                p["problem"].as_str().unwrap(),
                p["path"]
                    .as_str()
                    .unwrap()
                    .starts_with(&v.h.dir.path().display().to_string()),
            )
        })
        .collect();
    assert_eq!(
        found,
        [
            ("photos", "missing", true),
            ("shared_albums", "hash", true),
            ("files", "size", true)
        ]
    );
    assert_eq!(problems[2]["found_size"], len - 1);
    assert_eq!(problems[2]["expected_size"], len);
    assert!(
        problems[0]["checked_at"]
            .as_str()
            .unwrap()
            .starts_with(&c.icloud().display().to_string())
    );
    assert_eq!(r["problems_not_listed"], 0);

    // The same in words, and a limit on the list.
    let data = c.data();
    let map = v.map(&c);
    let out = v
        .command(&[
            "restore-check",
            "--data",
            data.to_str().unwrap(),
            "--map",
            &map,
            "--full",
            "--limit",
            "1",
        ])
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&out.stdout);
    assert_eq!(out.status.code(), Some(1), "{text}");
    for want in [
        "1. Catalog: version",
        "It was read with its WAL file.",
        "2. Master key:",
        "opens the saved Apple sign-in, here only: Apple is not contacted.",
        "3. Folders: all 3 folders of 1 account are there",
        "3 files with a problem: 1 missing, 1 of another size, 1 with other content.",
        "Problem files (3; only the first 1 listed, see --limit)",
        "Seed ",
        "(exit 1)",
    ] {
        assert!(text.contains(want), "{want:?} not in:\n{text}");
    }
    assert_eq!(snapshot(c.dir.path()), before);
    read_only(c.dir.path(), false);
}

#[test]
fn every_exit_code() {
    let v = vault();
    // All there: 0.
    let c = v.copy(false);
    let (code, r) = v.check(&c, &[]);
    assert_eq!(code, 0, "{r:#}");
    assert_eq!(r["result"], "ok");
    assert_eq!(r["files"]["ok"], r["files"]["files"]);
    // The default sample: every file of an account this small (at least
    // 50 per account).
    assert_eq!(r["sample"]["mode"], "default");
    assert_eq!(r["sample"]["hashed"], r["files"]["files"]);

    // Restored at the paths the catalog has: no --map needed. (The copy's
    // catalog is pointed at the copy's real path, as after a restore.)
    let real = std::fs::canonicalize(c.account()).unwrap();
    let conn = rusqlite::Connection::open(c.db()).unwrap();
    conn.execute(
        "UPDATE accounts SET base_dir = ?1, backup_dir = ?1 || '/photos', files_dir = ?1 || '/files'",
        [real.to_str().unwrap()],
    )
    .unwrap();
    drop(conn);
    let data = c.data();
    let out = v
        .command(&["--json", "restore-check", "--data", data.to_str().unwrap()])
        .output()
        .unwrap();
    let r = json(&out);
    assert_eq!(code_of(&out), 0, "{r:#}");
    assert_eq!(r["folders"][0]["path"], r["folders"][0]["checked_at"]);

    // Something missing: 1.
    std::fs::remove_dir_all(real.join("shared-albums")).unwrap();
    let out = v
        .command(&["--json", "restore-check", "--data", data.to_str().unwrap()])
        .output()
        .unwrap();
    let r = json(&out);
    assert_eq!(code_of(&out), 1, "{r:#}");
    assert_eq!(r["folders"][1]["state"], "missing");
    assert_eq!(r["files"]["in_unusable_folders"], 3);
    assert_eq!(r["problems"], serde_json::json!([]));

    // No copy at all: 2.
    let empty = tempfile::tempdir().unwrap();
    for (what, data) in [
        ("no catalog", empty.path().to_path_buf()),
        ("not a folder", c.db()),
        ("no such folder", empty.path().join("none")),
    ] {
        let out = v
            .command(&["--json", "restore-check", "--data", data.to_str().unwrap()])
            .output()
            .unwrap();
        let r = json(&out);
        assert_eq!(code_of(&out), 2, "{what}: {r:#}");
        assert_eq!(r["result"], "unusable");
        assert!(r["reason"].is_string());
    }
    std::fs::write(
        empty.path().join("icloud-vault.db"),
        b"these are not SQLite pages",
    )
    .unwrap();
    let out = v
        .command(&[
            "--json",
            "restore-check",
            "--data",
            empty.path().to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert_eq!(code_of(&out), 2);
    assert!(
        json(&out)["reason"]
            .as_str()
            .unwrap()
            .contains("is not a catalog of Vault for iCloud")
    );
    // Bad usage is 2 as well.
    let out = v.command(&["restore-check"]).output().unwrap();
    assert_eq!(code_of(&out), 2);
    let out = v
        .command(&[
            "restore-check",
            "--data",
            data.to_str().unwrap(),
            "--map",
            "relative=/x",
        ])
        .output()
        .unwrap();
    assert_eq!(code_of(&out), 2);
    let out = v
        .command(&[
            "restore-check",
            "--data",
            data.to_str().unwrap(),
            "--sample",
            "120",
        ])
        .output()
        .unwrap();
    assert_eq!(code_of(&out), 2);
    assert!(String::from_utf8_lossy(&out.stderr).contains("not a percent from 0 to 100"));
}

fn code_of(out: &Output) -> i32 {
    code(out)
}

#[test]
fn a_newer_catalog_is_refused_and_an_older_one_upgraded_on_the_side() {
    let v = vault();
    // Newer: says which version wrote it.
    let c = v.copy(false);
    let conn = rusqlite::Connection::open(c.db()).unwrap();
    conn.execute(
        "INSERT INTO server_state (key, value, updated_at)
         VALUES ('program', '{\"version\":\"9.9.9\",\"schema\":999}', 1)
         ON CONFLICT (key) DO UPDATE SET value = excluded.value",
        [],
    )
    .unwrap();
    conn.pragma_update(None, "user_version", 999).unwrap();
    drop(conn);
    let before = snapshot(c.dir.path());
    let (code, r) = v.check(&c, &[]);
    assert_eq!(code, 2, "{r:#}");
    let reason = r["reason"].as_str().unwrap();
    assert!(reason.contains("version 999"), "{reason}");
    assert!(
        reason.contains("Use the image of version 9.9.9 or newer"),
        "{reason}"
    );
    assert_eq!(snapshot(c.dir.path()), before);
    // Without the note, it says so.
    let conn = rusqlite::Connection::open(c.db()).unwrap();
    conn.execute("DELETE FROM server_state WHERE key = 'program'", [])
        .unwrap();
    drop(conn);
    let (code, r) = v.check(&c, &[]);
    assert_eq!(code, 2);
    assert!(
        r["reason"]
            .as_str()
            .unwrap()
            .contains("written by a newer version of Vault for iCloud")
    );

    // Older: upgraded on a copy of the copy, which stays at its version.
    let old = tempfile::tempdir().unwrap();
    let data = old.path().join("data");
    std::fs::create_dir(&data).unwrap();
    let base = std::fs::canonicalize(old.path())
        .unwrap()
        .join("icloud")
        .join("ann");
    for sub in ["photos", "files", "shared-albums"] {
        std::fs::create_dir_all(base.join(sub)).unwrap();
    }
    let db = data.join("icloud-vault.db");
    let mut conn = rusqlite::Connection::open(&db).unwrap();
    conn.pragma_update(None, "journal_mode", "WAL").unwrap();
    let last = migrations::MIGRATIONS.len() - 1;
    migrations::migrate(&mut conn, &migrations::MIGRATIONS[..last], None).unwrap();
    let base_text = base.to_str().unwrap();
    conn.execute(
        "INSERT INTO accounts (display_name, apple_id, backup_dir, layout_template, created_at,
             updated_at, base_dir, files_dir)
         VALUES ('Ann', 'ann@example.invalid', ?1 || '/photos', '{yyyy}/{name}', 1, 1, ?1,
                 ?1 || '/files')",
        [base_text],
    )
    .unwrap();
    drop(conn);
    let before = snapshot(old.path());
    let out = v
        .command(&["--json", "restore-check", "--data", data.to_str().unwrap()])
        .output()
        .unwrap();
    let r = json(&out);
    assert_eq!(code_of(&out), 0, "{r:#}");
    assert_eq!(r["catalog"]["upgraded"], true);
    assert_eq!(
        r["catalog"]["version"],
        migrations::MIGRATIONS[last - 1].version
    );
    assert_eq!(
        r["catalog"]["program_version"],
        migrations::latest_version()
    );
    assert_eq!(r["folders"].as_array().unwrap().len(), 3);
    assert_eq!(r["master_key"]["state"], "nothing_sealed");
    assert_eq!(snapshot(old.path()), before);
    assert_eq!(
        icv_catalog::schema_version_of(&db).unwrap(),
        migrations::MIGRATIONS[last - 1].version
    );
    let text = v
        .command(&["restore-check", "--data", data.to_str().unwrap()])
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&text.stdout);
    assert!(text.contains("it upgrades to version"), "{text}");
}

#[test]
fn the_master_key_must_open_the_saved_sign_ins() {
    let v = vault();
    let c = v.copy(false);
    // Another key: the sign-in does not open.
    KeyRing::generate()
        .write_file(&c.data().join("secret.key.new"))
        .unwrap();
    std::fs::rename(c.data().join("secret.key.new"), c.data().join("secret.key")).unwrap();
    let (code, r) = v.check(&c, &[]);
    assert_eq!(code, 1, "{r:#}");
    let key = &r["master_key"];
    assert_eq!(key["state"], "does_not_open");
    assert_eq!(
        key["apple_sign_ins"],
        serde_json::json!({"total": 1, "opened": 0})
    );
    assert_eq!(
        key["apple_sign_ins_not_opened"],
        serde_json::json!([{"account": v.h.account.get(), "name": "Family", "kind": "session"}])
    );
    // The files are fine all the same.
    assert_eq!(r["files"]["ok"], r["files"]["files"]);
    let data = c.data();
    let map = v.map(&c);
    let out = v
        .command(&[
            "restore-check",
            "--data",
            data.to_str().unwrap(),
            "--map",
            &map,
        ])
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(
        text.contains(
            "those accounts must be signed in to Apple again; nothing else of them is lost"
        ),
        "{text}"
    );

    // No key in the copy.
    std::fs::remove_file(c.data().join("secret.key")).unwrap();
    let (code, r) = v.check(&c, &[]);
    assert_eq!(code, 1);
    assert_eq!(r["master_key"]["state"], "missing");
    // Nothing was made in its place.
    assert!(!c.data().join("secret.key").exists());

    // Kept apart from the data folder, as a Docker secret.
    let out = v
        .command(&[
            "--json",
            "restore-check",
            "--data",
            data.to_str().unwrap(),
            "--map",
            &map,
        ])
        .env("ICV_SECRET_KEY_FILE", &v.key)
        .output()
        .unwrap();
    let r = json(&out);
    assert_eq!(code_of(&out), 0, "{r:#}");
    assert_eq!(r["master_key"]["state"], "ok");
    assert!(
        r["master_key"]["source"]
            .as_str()
            .unwrap()
            .starts_with("ICV_SECRET_KEY_FILE")
    );
}

#[test]
fn a_folder_reached_through_a_symbolic_link_is_not_used() {
    let v = vault();
    let c = v.copy(false);
    let photos = c.account().join("photos");
    let real = c.account().join("photos-elsewhere");
    std::fs::rename(&photos, &real).unwrap();
    std::os::unix::fs::symlink(&real, &photos).unwrap();
    let (code, r) = v.check(&c, &[]);
    assert_eq!(code, 1, "{r:#}");
    assert_eq!(r["folders"][0]["state"], "symlink");
    assert_eq!(r["folders"][0]["problem"], true);
    assert_eq!(r["files"]["in_unusable_folders"], 30);
    assert_eq!(r["problems"], serde_json::json!([]));
    // A link to a file inside a folder is a problem of that file.
    std::fs::remove_file(&photos).unwrap();
    std::fs::rename(&real, &photos).unwrap();
    let files = written(&c, PHOTOS);
    let one = photos.join(&files[0].1);
    let moved = c.dir.path().join("moved.HEIC");
    std::fs::rename(&one, &moved).unwrap();
    std::os::unix::fs::symlink(&moved, &one).unwrap();
    let (code, r) = v.check(&c, &[]);
    assert_eq!(code, 1, "{r:#}");
    assert_eq!(r["files"]["symlinks"], 1);
    assert_eq!(r["problems"][0]["problem"], "symlink");
}

#[test]
fn a_map_says_where_the_folders_are() {
    let v = vault();
    let c = v.copy(false);
    // Mapped to where nothing is: every folder is missing.
    let data = c.data();
    let nowhere = format!(
        "{}={}",
        v.h.dir.path().join("icloud").display(),
        c.dir.path().join("nowhere").display()
    );
    let out = v
        .command(&[
            "--json",
            "restore-check",
            "--data",
            data.to_str().unwrap(),
            "--map",
            &nowhere,
        ])
        .output()
        .unwrap();
    let r = json(&out);
    assert_eq!(code_of(&out), 1, "{r:#}");
    assert!(
        r["folders"]
            .as_array()
            .unwrap()
            .iter()
            .all(|f| f["state"] == "missing")
    );
    // A longer map for one folder wins over the shorter one.
    let photos = c.account().join("photos");
    let moved = c.dir.path().join("photos-moved");
    std::fs::rename(&photos, &moved).unwrap();
    let longer = format!(
        "{}={}",
        v.h.dir
            .path()
            .join("icloud")
            .join("family")
            .join("photos")
            .display(),
        moved.display()
    );
    let (code, r) = v.check(&c, &["--map", &longer]);
    assert_eq!(code, 0, "{r:#}");
    assert_eq!(r["folders"][0]["checked_at"], moved.display().to_string());
}

#[test]
fn the_same_seed_draws_the_same_sample() {
    let v = vault();
    let c = v.copy(false);
    let photos = written(&c, PHOTOS);
    // Another content, the same size: only a file in the sample shows it.
    damage(&c.account().join("photos").join(&photos[7].1));
    let run = |seed: u64| {
        let s = seed.to_string();
        let (code, r) = v.check(&c, &["--sample", "20", "--seed", &s]);
        assert_eq!(r["sample"]["seed"], seed);
        assert_eq!(r["sample"]["mode"], "percent");
        (
            code,
            r["files"]["wrong_hash"].as_u64().unwrap(),
            r["sample"].clone(),
        )
    };
    let mut hit = None;
    let mut miss = None;
    for seed in 1..200 {
        let (code, wrong, _) = run(seed);
        match wrong {
            1 if hit.is_none() => {
                assert_eq!(code, 1);
                hit = Some(seed);
            }
            0 if miss.is_none() => {
                assert_eq!(code, 0);
                miss = Some(seed);
            }
            _ => {}
        }
        if hit.is_some() && miss.is_some() {
            break;
        }
    }
    let (hit, miss) = (hit.unwrap(), miss.unwrap());
    // Again, the same: the same files are drawn.
    for seed in [hit, miss] {
        let first = run(seed);
        let again = run(seed);
        assert_eq!(first, again);
    }
    assert_eq!(run(hit).1, 1);
    assert_eq!(run(miss).1, 0);
    // 20% of each account's 30 photos, 3 shared album files and the
    // drive's files, rounded up.
    let (_, _, sample) = run(hit);
    let drive = written(&c, &DRIVE.replace(" AND local_size > 0", "")).len();
    let total = photos.len() + 3 + drive;
    assert_eq!(sample["drawn"], (total * 20).div_ceil(100));
}

#[test]
fn a_data_folder_in_use_is_refused() {
    let v = vault();
    let c = v.copy(false);
    let lock = c.data().join("icloud-vault.lock");
    std::fs::write(&lock, b"").unwrap();
    let held = std::fs::File::options().write(true).open(&lock).unwrap();
    held.try_lock().unwrap();
    let before = snapshot(c.dir.path());
    let (code, r) = v.check(&c, &[]);
    assert_eq!(code, 2, "{r:#}");
    assert!(
        r["reason"]
            .as_str()
            .unwrap()
            .contains("a running service uses"),
        "{r:#}"
    );
    assert!(r.get("catalog").is_none());
    assert_eq!(snapshot(c.dir.path()), before);
    // Once the service is gone, the same folder is fine.
    held.unlock().unwrap();
    drop(held);
    let (code, r) = v.check(&c, &[]);
    assert_eq!(code, 0, "{r:#}");
}
