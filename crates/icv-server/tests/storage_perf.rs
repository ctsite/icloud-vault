//! How long the overview's storage and the vault summary take on a large
//! vault: 100,000 photos in four accounts (each with its original, two
//! renditions and a derivative), 10,000 files of iCloud Drive, some of
//! each in the trash, and 400 days of daily figures for every account and
//! kind. The disks are the machine's own. Slow, so ignored by default; run
//! it optimized:
//!
//! ```sh
//! cargo test --release -p icv-server --test storage_perf -- --ignored --nocapture
//! ```

mod common;

use std::sync::Arc;
use std::time::{Duration, Instant};

use common::*;
use icv_catalog::time::{Clock, DAY_MS};
use icv_catalog::{Actor, Catalog, UserId};
use icv_server::{KeyRing, NetworkSettings, PasswordParams, ServerOptions};
use serde_json::json;

/// A server on the machine's disks, without the stand-ins of the other
/// tests (which only debug builds take): nothing here reaches Apple,
/// GitHub or a channel, and no sync is scheduled.
async fn server() -> TestServer {
    let dir = tempfile::tempdir().unwrap();
    let catalog = Catalog::open(dir.path().join("icloud-vault.db")).unwrap();
    catalog
        .writer()
        .unwrap()
        .set_setting(
            &Actor::system(),
            "network",
            &NetworkSettings {
                http_port: 0,
                https_port: 0,
                ..NetworkSettings::default()
            },
            0,
        )
        .unwrap();
    let mut o = ServerOptions::new(dir.path());
    o.bind = "127.0.0.1".parse().unwrap();
    o.allow_any_port = true;
    o.password_params = PasswordParams::insecure_for_tests();
    o.clock = Clock::movable_at_local(Duration::from_secs(12 * 3600));
    o.updates.docker_socket = dir.path().join("no-docker.sock");
    o.folder_moves.after_start = Duration::from_secs(400 * 86_400);
    o.backup_roots = vec![dir.path().join("icloud")];
    let keys = Arc::new(KeyRing::generate());
    TestServer::run(dir, catalog, keys, o).await
}

fn account(t: &TestServer, owner: i64, name: &str) -> i64 {
    let folder = t
        .dir
        .path()
        .join("icloud")
        .join(name.to_lowercase())
        .join("photos");
    t.catalog
        .writer()
        .unwrap()
        .create_account(
            &Actor::system(),
            UserId::new(owner),
            &icv_catalog::NewAccount {
                display_name: name,
                apple_id: &format!("{}@example.invalid", name.to_lowercase()),
                realm: icv_catalog::Realm::Global,
                folder: icv_catalog::AccountFolder::Photos(folder.to_str().unwrap()),
                layout_template: "{yyyy}/{mm}/{dd}/{filename}",
                schedule: json!({
                    "every_minutes": 1440,
                    "windows": [{"start": "02:00", "end": "06:00"}],
                }),
                filters: json!({}),
                options: json!({}),
                save_password: true,
            },
            0,
        )
        .unwrap()
        .get()
}

/// `n` photos of `account`, one in 12 in the trash: each an original of
/// 3 MB, two renditions in the cache and a derivative.
fn photos(db: &rusqlite::Connection, account: i64, n: i64) {
    db.execute_batch(&format!(
        "BEGIN;
         INSERT INTO libraries (account_id, ck_database, zone_name, kind, created_at, updated_at)
         VALUES ({account}, 'private', 'PrimarySync', 'primary', 0, 0);
         WITH RECURSIVE k(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM k WHERE i < {n})
         INSERT INTO masters (library_id, account_id, record_name, first_seen_at, updated_at)
         SELECT l.id, {account}, 'bulk-' || i, 0, 0 FROM k, libraries l
         WHERE l.account_id = {account};
         INSERT INTO assets (library_id, account_id, record_name, master_record, sort_key,
             area, media_kind, first_seen_at, updated_at)
         SELECT library_id, account_id, 'item-' || id, record_name, id,
                CASE WHEN id % 12 = 0 THEN 2 ELSE 0 END, 1, 0, 0
         FROM masters WHERE account_id = {account};
         INSERT INTO asset_files (account_id, library_id, master_id, kind, destination,
             state, local_path, local_size, downloaded_at, verified_at, created_at, updated_at)
         SELECT account_id, library_id, id, 'original', 'backup', 'verified',
                printf('%02d/%07d.HEIC', id % 97, id), 3000000 + id % 1000, 1, 1, 0, 0
         FROM masters WHERE account_id = {account};
         INSERT INTO asset_files (account_id, library_id, master_id, kind, destination,
             state, local_path, local_size, downloaded_at, verified_at, created_at, updated_at)
         SELECT m.account_id, m.library_id, m.id, k.kind, 'cache', 'verified',
                printf('c/%07d-%s.jpg', m.id, k.kind), 30000, 1, 1, 0, 0
         FROM masters m, (SELECT 'thumb' AS kind UNION ALL SELECT 'medium') k
         WHERE m.account_id = {account};
         INSERT INTO derivatives (asset_id, account_id, purpose, source, path, size, state,
             created_at, updated_at)
         SELECT id, account_id, 'preview', 'local', printf('d/%07d.webp', id), 70000, 'ready',
                0, 0
         FROM assets WHERE account_id = {account};
         COMMIT;"
    ))
    .unwrap();
}

/// `n` files of iCloud Drive of `account`, one in 20 in the trash.
fn drive(db: &rusqlite::Connection, account: i64, n: i64) {
    db.execute_batch(&format!(
        "BEGIN;
         UPDATE accounts SET files_enabled = 1 WHERE id = {account};
         INSERT INTO drive_zones (account_id, ck_database, zone_name, created_at, updated_at)
         VALUES ({account}, 'private', 'com.apple.CloudDocs', 0, 0);
         WITH RECURSIVE k(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM k WHERE i < {n})
         INSERT INTO drive_items (account_id, zone_id, doc, kind, area, first_seen_at,
             updated_at)
         SELECT {account}, z.id, 'doc-' || i, 'file', CASE WHEN i % 20 = 0 THEN 2 ELSE 0 END,
                0, 0
         FROM k, drive_zones z WHERE z.account_id = {account};
         INSERT INTO drive_files (item_id, account_id, state, local_path, local_size,
             downloaded_at, created_at)
         SELECT id, account_id, 'verified', 'f/' || doc, 500000, 1, 0
         FROM drive_items WHERE account_id = {account};
         COMMIT;"
    ))
    .unwrap();
}

/// The median and the slowest of `runs` requests.
async fn time(c: &Client, path: &str, runs: usize) -> (Duration, Duration) {
    let mut took = Vec::with_capacity(runs);
    for _ in 0..runs {
        let t = Instant::now();
        let r = c.get(path).await;
        took.push(t.elapsed());
        assert_eq!(r.status, 200, "{}", r.text);
    }
    took.sort();
    (took[runs / 2], took[runs - 1])
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "slow: builds a catalog of 100,000 photos"]
async fn the_disks_of_a_hundred_thousand_photos() {
    let t = server().await;
    let root = t.setup().await;
    let (ann, ann_id) = t.user(&root, "ann", "user").await;
    let (bob, bob_id) = t.user(&root, "bob", "user").await;
    let built = Instant::now();
    let db = rusqlite::Connection::open(t.catalog.path().unwrap()).unwrap();
    let mut accounts = Vec::new();
    for (owner, name, n) in [
        (ann_id, "Alpha", 40_000),
        (ann_id, "Gamma", 30_000),
        (bob_id, "Bravo", 20_000),
        (bob_id, "Delta", 10_000),
    ] {
        let a = account(&t, owner, name);
        photos(&db, a, n);
        accounts.push(a);
    }
    drive(&db, accounts[0], 10_000);
    // 400 days of figures for every account and kind (in place of today's,
    // which the rows above recorded).
    let today = t.clock().now_ms().div_euclid(DAY_MS);
    db.execute_batch(&format!(
        "BEGIN;
         DELETE FROM storage_days;
         WITH RECURSIVE d(i) AS (SELECT 0 UNION ALL SELECT i + 1 FROM d WHERE i < 399)
         INSERT INTO storage_days (day, account_id, kind, added, removed)
         SELECT {today} - i, a.id, k.kind, 2000000000 + (i * 7919) % 1000000, (i * 104729) % 300000000
         FROM d, accounts a,
              (SELECT 'originals' AS kind UNION ALL SELECT 'shared_albums'
               UNION ALL SELECT 'drive' UNION ALL SELECT 'cache') k;
         UPDATE server_state SET value = '{since}' WHERE key = 'storage.since_day';
         COMMIT;
         ANALYZE;",
        since = today - 400,
    ))
    .unwrap();
    let (files, days): (i64, i64) = db
        .query_row(
            "SELECT (SELECT count(*) FROM asset_files), (SELECT count(*) FROM storage_days)",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    eprintln!(
        "built in {:?}: {files} photo files, 10,000 Drive files, {days} daily rows",
        built.elapsed()
    );
    assert_eq!(days, 400 * 4 * 4);

    // The figures are right before they are timed.
    let r = root.get("/api/v1/storage").await;
    assert_eq!(r.status, 200, "{}", r.text);
    let disks = r.body["disks"].as_array().unwrap();
    let photos_bytes: i64 = disks
        .iter()
        .map(|d| d["photosBytes"].as_i64().unwrap())
        .sum();
    let originals: i64 = db
        .query_row(
            "SELECT sum(local_size) FROM asset_files WHERE destination = 'backup'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(photos_bytes, originals);
    assert!(disks.iter().any(|d| d["trashBytes"].as_i64().unwrap() > 0));
    let r = ann.get("/api/v1/vault/summary").await;
    assert_eq!(
        r.body["space"]["disks"][0]["accounts"]
            .as_array()
            .unwrap()
            .len(),
        2,
        "{}",
        r.text
    );

    // The catalog's part: what the files take (with and without the
    // trash) and the last 30 days of figures.
    let r = t.catalog.reader().unwrap();
    for (what, trash) in [("without the trash", false), ("with the trash", true)] {
        let mut took: Vec<Duration> = (0..21)
            .map(|_| {
                let at = Instant::now();
                r.storage_usage(trash).unwrap();
                at.elapsed()
            })
            .collect();
        took.sort();
        eprintln!("what the files take, {what}: median {:?}", took[10]);
    }
    let mut took: Vec<Duration> = (0..21)
        .map(|_| {
            let at = Instant::now();
            r.storage_days(today - 29).unwrap();
            at.elapsed()
        })
        .collect();
    took.sort();
    eprintln!("the last 30 days of figures: median {:?}", took[10]);
    drop(r);

    let (median, max) = time(&root, "/api/v1/storage", 21).await;
    eprintln!("GET /storage (administrators): median {median:?}, slowest {max:?}");
    let (s_median, s_max) = time(&ann, "/api/v1/vault/summary", 21).await;
    eprintln!("GET /vault/summary (Ann, 70,000 photos): median {s_median:?}, slowest {s_max:?}");
    let (b_median, b_max) = time(&bob, "/api/v1/vault/summary", 21).await;
    eprintln!("GET /vault/summary (Bob, 30,000 photos): median {b_median:?}, slowest {b_max:?}");
    assert!(median < Duration::from_secs(1), "{median:?}");
    assert!(s_median < Duration::from_secs(1), "{s_median:?}");
}
