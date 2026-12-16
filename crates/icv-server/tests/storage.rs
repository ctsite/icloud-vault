//! The disks in the overview and on the vault page, and the notice of a
//! disk running low: the folders grouped by disk, what the vault's files
//! take on each, the forecast from the daily figures, who sees what (and
//! signed in as someone, what they see), and who is told when. Every name,
//! path and figure is made up; the disks are stand-ins.

mod common;

use std::sync::Arc;
use std::time::Duration;

use common::*;
use icv_catalog::{Actor, UserId};
use icv_server::storage::DiskStandIn;
use serde_json::{Value, json};

const GB: i64 = 1_000_000_000;
const DAY_MS: i64 = 86_400_000;

struct World {
    t: TestServer,
    disks: Arc<DiskStandIn>,
    root: Client,
    root_id: i64,
    ada: Client,
    ann: Client,
    ann_id: i64,
    bob: Client,
    bob_id: i64,
    cat: Client,
    alpha: i64,
    gamma: i64,
    bravo: i64,
}

/// Disk 1 holds `/icloud`, the cache and the data folder (1,000 GB, 400
/// free); disk 2 holds `/vol2` (500 GB, 450 free). Ann owns Alpha (photos
/// on disk 1, files on disk 2) and Gamma (photos on disk 1); Bob owns Bravo
/// (photos on disk 2); Cat views Alpha, without its files; Ada is an
/// administrator without grants.
async fn world() -> World {
    let disks = Arc::new(DiskStandIn::default());
    let d = disks.clone();
    let t = TestServer::start_with(move |o| {
        o.backup_roots = vec!["/icloud".into(), "/vol2".into()];
        let (t1, f1) = (1_000 * GB as u64, 400 * GB as u64);
        d.mount("/icloud", 1, t1, f1);
        d.mount(o.data_dir.clone(), 1, t1, f1);
        d.mount("/vol2", 2, 500 * GB as u64, 450 * GB as u64);
        o.storage.use_disk_stand_in(d).unwrap();
        o.storage.interval = Duration::from_millis(100);
    })
    .await;
    let root = t.setup().await;
    let root_id: i64 = root.get("/api/v1/me").await.body["id"]
        .as_str()
        .unwrap()
        .parse()
        .unwrap();
    let (ada, _) = t.user(&root, "ada", "admin").await;
    let (ann, ann_id) = t.user(&root, "ann", "user").await;
    let (bob, bob_id) = t.user(&root, "bob", "user").await;
    let (cat, cat_id) = t.user(&root, "cat", "user").await;
    let alpha = account(&t, ann_id, "Alpha", "/icloud/ann/alpha/photos");
    let gamma = account(&t, ann_id, "Gamma", "/icloud/ann/gamma/photos");
    let bravo = account(&t, bob_id, "Bravo", "/vol2/bob/bravo/photos");
    t.catalog
        .writer()
        .unwrap()
        .grant_access(
            &Actor::system(),
            icv_catalog::AccountId::new(alpha),
            UserId::new(cat_id),
            icv_catalog::AccessRole::Viewer,
            0,
        )
        .unwrap();
    // Alpha's files are on the other disk.
    let db = raw(&t);
    db.execute(
        "UPDATE accounts SET files_enabled = 1, files_dir = '/vol2/ann/alpha-files' WHERE id = ?1",
        [alpha],
    )
    .unwrap();
    // What the files take: Alpha 100 GB of photos and 10 GB in the cache,
    // 20 GB of files; Gamma 50 GB; Bravo 30 GB.
    let mut sql = String::from("BEGIN;");
    for (acct, dest, size) in [
        (alpha, "backup", 100 * GB),
        (alpha, "cache", 10 * GB),
        (gamma, "backup", 50 * GB),
        (bravo, "backup", 30 * GB),
    ] {
        sql.push_str(&format!(
            "INSERT INTO libraries (account_id, ck_database, zone_name, kind, created_at,
                 updated_at)
             SELECT {acct}, 'private', 'PrimarySync', 'primary', 0, 0
             WHERE NOT EXISTS (SELECT 1 FROM libraries WHERE account_id = {acct});
             INSERT INTO masters (library_id, account_id, record_name, first_seen_at, updated_at)
             SELECT id, {acct}, 'm-{dest}', 0, 0 FROM libraries WHERE account_id = {acct};
             INSERT INTO asset_files (account_id, library_id, master_id, kind, destination,
                 state, local_path, local_size, downloaded_at, created_at, updated_at)
             SELECT {acct}, library_id, id, 'original', '{dest}', 'verified', 'f-{dest}',
                    {size}, 1, 0, 0
             FROM masters WHERE account_id = {acct} AND record_name = 'm-{dest}';"
        ));
    }
    sql.push_str(&format!(
        "INSERT INTO drive_zones (account_id, ck_database, zone_name, created_at, updated_at)
         VALUES ({alpha}, 'private', 'com.apple.CloudDocs', 0, 0);
         INSERT INTO drive_items (account_id, zone_id, doc, kind, first_seen_at, updated_at)
         SELECT {alpha}, id, 'doc-1', 'file', 0, 0 FROM drive_zones WHERE account_id = {alpha};
         INSERT INTO drive_files (item_id, account_id, state, local_path, local_size,
             downloaded_at, created_at)
         SELECT id, {alpha}, 'verified', 'Report.pdf', {size}, 1, 0 FROM drive_items
         WHERE account_id = {alpha};",
        size = 20 * GB
    ));
    // The last 30 days, in place of what the triggers just recorded:
    // Alpha's photos grew by 4 GB a day, Gamma's lost 30 GB ten days ago;
    // on disk 2, Bravo grew by 1 GB yesterday and Alpha's files lost as
    // much. Older days do not count.
    let today = t.clock().now_ms().div_euclid(DAY_MS);
    sql.push_str("DELETE FROM storage_days;");
    for ago in 0..30 {
        sql.push_str(&day_row(today - ago, alpha, "originals", 4 * GB));
    }
    sql.push_str(&day_row(today - 10, gamma, "originals", -30 * GB));
    sql.push_str(&day_row(today - 1, bravo, "originals", GB));
    sql.push_str(&day_row(today - 1, alpha, "drive", -GB));
    sql.push_str(&day_row(today - 40, alpha, "originals", 1_000 * GB));
    sql.push_str(&format!(
        "UPDATE server_state SET value = '{}' WHERE key = 'storage.since_day';
         COMMIT;",
        today - 100
    ));
    db.execute_batch(&sql).unwrap();
    World {
        t,
        disks,
        root,
        root_id,
        ada,
        ann,
        ann_id,
        bob,
        bob_id,
        cat,
        alpha,
        gamma,
        bravo,
    }
}

fn raw(t: &TestServer) -> rusqlite::Connection {
    rusqlite::Connection::open(t.catalog.path().unwrap()).unwrap()
}

fn day_row(day: i64, account: i64, kind: &str, net: i64) -> String {
    let (added, removed) = if net >= 0 { (net, 0) } else { (0, -net) };
    format!(
        "INSERT INTO storage_days (day, account_id, kind, added, removed)
         VALUES ({day}, {account}, '{kind}', {added}, {removed});"
    )
}

/// An account of `owner` with its photos in `folder` (the older layout,
/// no account folder), never synced on its own.
fn account(t: &TestServer, owner: i64, name: &str, folder: &str) -> i64 {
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
                folder: icv_catalog::AccountFolder::Photos(folder),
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

fn gb(n: i64) -> Value {
    json!(n * GB)
}

/// 0, 4, 8 ... GB: the cumulative growth of 4 GB a day.
fn steady(per_day: i64) -> Vec<Value> {
    (1..=30).map(|i| gb(i * per_day)).collect()
}

#[tokio::test]
async fn the_overview_groups_the_folders_by_disk_and_forecasts_each() {
    let w = world().await;
    let data = w.t.dir.path().display().to_string();
    let cache = w.t.dir.path().join("cache").display().to_string();
    let r = w.root.get("/api/v1/storage").await;
    assert_eq!(r.status, 200, "{}", r.text);
    let disks = r.body["disks"].as_array().unwrap();
    assert_eq!(disks.len(), 2, "{}", r.text);
    let one = &disks[0];
    assert_eq!(
        one["paths"],
        json!([
            {"path": "/icloud", "role": "root"},
            {"path": cache, "role": "cache"},
            {"path": data, "role": "data"},
        ])
    );
    assert_eq!(
        (&one["totalBytes"], &one["freeBytes"], &one["usedBytes"]),
        (&gb(1_000), &gb(400), &gb(600))
    );
    assert_eq!(one["photosBytes"], gb(150));
    assert_eq!(one["sharedAlbumsBytes"], 0);
    assert_eq!(one["filesBytes"], 0);
    assert_eq!(one["cacheBytes"], gb(10));
    // 600 GB used, 160 of them the vault's.
    assert_eq!(one["otherBytes"], gb(440));
    assert_eq!(one["trashBytes"], 0);
    // 120 GB added less 30 removed over 30 days: 3 GB a day; 400 GB last
    // 133 days.
    assert_eq!(
        one["forecast"],
        json!({"state": "estimate", "days": 133, "daysUntilEstimate": null,
               "dailyBytes": 3 * GB, "basisDays": 30})
    );
    assert_eq!(one["state"], "ok");
    assert_eq!(one["fullAccounts"], json!([]));
    let accounts = one["accounts"].as_array().unwrap();
    assert_eq!(accounts.len(), 2);
    let alpha = &accounts[0];
    assert_eq!(alpha["id"], w.alpha.to_string());
    assert_eq!(
        (
            &alpha["photosBytes"],
            &alpha["filesBytes"],
            &alpha["cacheBytes"],
            &alpha["usedBytes"]
        ),
        (&gb(100), &json!(0), &gb(10), &gb(110))
    );
    assert_eq!(alpha["growthBytes"], gb(120));
    assert_eq!(alpha["growth"], json!(steady(4)));
    let gamma = &accounts[1];
    assert_eq!(gamma["id"], w.gamma.to_string());
    assert_eq!(gamma["growthBytes"], gb(-30));
    let g = gamma["growth"].as_array().unwrap();
    assert_eq!((&g[18], &g[19], &g[29]), (&json!(0), &gb(-30), &gb(-30)));

    let two = &disks[1];
    assert_eq!(two["paths"], json!([{"path": "/vol2", "role": "root"}]));
    assert_eq!(
        (&two["photosBytes"], &two["filesBytes"]),
        (&gb(30), &gb(20))
    );
    assert_eq!(two["otherBytes"], 0);
    assert_eq!(
        two["forecast"],
        json!({"state": "no_growth", "days": null, "daysUntilEstimate": null,
               "dailyBytes": 0, "basisDays": 30})
    );
    let names: Vec<&str> = two["accounts"]
        .as_array()
        .unwrap()
        .iter()
        .map(|a| a["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["Alpha", "Bravo"]);

    // The earlier fields stay, the cache now from the catalog.
    assert_eq!(r.body["roots"][0]["path"], "/icloud");
    assert_eq!(r.body["roots"][0]["totalBytes"], gb(1_000));
    assert_eq!(r.body["roots"][0]["accounts"][0]["usedBytes"], gb(100));
    assert_eq!(r.body["roots"][1]["accounts"][0]["filesBytes"], gb(20));
    assert_eq!(r.body["cache"]["usedBytes"], gb(10));
    assert_eq!(
        r.body["totals"],
        json!({"photosBytes": 180 * GB, "filesBytes": 20 * GB, "cacheBytes": 10 * GB})
    );

    // A sync stopped on a full disk marks it.
    raw(&w.t)
        .execute(
            "UPDATE accounts SET status = 'error', status_code = 'sync.disk_full' WHERE id = ?1",
            [w.gamma],
        )
        .unwrap();
    let r = w.ada.get("/api/v1/storage").await;
    let one = &r.body["disks"][0];
    assert_eq!(one["state"], "full");
    assert_eq!(
        one["fullAccounts"],
        json!([{"id": w.gamma.to_string(), "name": "Gamma"}])
    );
    assert_eq!(r.body["disks"][1]["state"], "ok");
    // Which disk was full is not recorded: Alpha's is marked on the one of
    // its disks with the least free.
    raw(&w.t)
        .execute(
            "UPDATE accounts SET status = 'error', status_code = 'sync.disk_full' WHERE id = ?1",
            [w.alpha],
        )
        .unwrap();
    w.disks.set_free(2, 100 * GB as u64);
    let r = w.root.get("/api/v1/storage").await;
    let full: Vec<&Value> = r.body["disks"]
        .as_array()
        .unwrap()
        .iter()
        .map(|d| &d["fullAccounts"])
        .collect();
    assert_eq!(
        full,
        [
            &json!([{"id": w.gamma.to_string(), "name": "Gamma"}]),
            &json!([{"id": w.alpha.to_string(), "name": "Alpha"}]),
        ]
    );
    // Only administrators.
    for c in [&w.ann, &w.cat] {
        assert_eq!(c.get("/api/v1/storage").await.status, 403);
    }
    let _ = (&w.bob, &w.disks, w.ann_id, w.bravo);
}

#[tokio::test]
async fn the_forecast_waits_for_seven_days_of_figures() {
    let w = world().await;
    let today = w.t.clock().now_ms().div_euclid(DAY_MS);
    // Recorded since three days ago (today included): four more to go.
    raw(&w.t)
        .execute(
            "UPDATE server_state SET value = ?1 WHERE key = 'storage.since_day'",
            [(today - 2).to_string()],
        )
        .unwrap();
    let r = w.root.get("/api/v1/storage").await;
    assert_eq!(
        r.body["disks"][0]["forecast"],
        json!({"state": "insufficient", "days": null, "daysUntilEstimate": 4,
               "dailyBytes": null, "basisDays": 3})
    );
    // An account linked since counts from that day; the oldest on a disk
    // decides.
    raw(&w.t)
        .execute(
            "UPDATE server_state SET value = ?1 WHERE key = 'storage.since_day'",
            [(today - 100).to_string()],
        )
        .unwrap();
    for (acct, days_ago) in [(w.alpha, 5), (w.gamma, 3)] {
        raw(&w.t)
            .execute(
                "UPDATE accounts SET created_at = ?2 WHERE id = ?1",
                [acct, (today - days_ago) * DAY_MS + 1_000],
            )
            .unwrap();
    }
    let r = w.root.get("/api/v1/storage").await;
    let f = &r.body["disks"][0]["forecast"];
    assert_eq!(
        (&f["state"], &f["basisDays"]),
        (&json!("insufficient"), &json!(6))
    );
    // The daily figures older than 400 days are pruned once a day.
    raw(&w.t)
        .execute_batch(&day_row(today - 401, w.alpha, "originals", GB))
        .unwrap();
    w.t.advance(Duration::from_secs(86_400));
    let gone = eventually(Duration::from_secs(5), || async {
        raw(&w.t)
            .query_row(
                "SELECT count(*) FROM storage_days WHERE day < ?1",
                [today - 399],
                |r| r.get::<_, i64>(0),
            )
            .unwrap()
            == 0
    })
    .await;
    assert!(gone);
}

/// The keys of an object.
fn keys(v: &Value) -> Vec<&str> {
    let mut k: Vec<&str> = v.as_object().unwrap().keys().map(String::as_str).collect();
    k.sort_unstable();
    k
}

/// The vault page's `space` gives each disk's paths, free bytes, forecast
/// and state, and the use of the accounts one sees: never the disk's size,
/// what is used on it or its share free, the cache, the other data, the
/// trash, the accounts a full disk stopped, or the accounts named in
/// `others`.
fn assert_space_private(space: &Value, others: &[&str]) {
    for d in space["disks"].as_array().unwrap() {
        assert_eq!(
            keys(d),
            ["accounts", "forecast", "freeBytes", "paths", "state"],
            "{d}"
        );
        assert_eq!(
            keys(&d["forecast"]),
            [
                "basisDays",
                "dailyBytes",
                "days",
                "daysUntilEstimate",
                "state"
            ]
        );
        for a in d["accounts"].as_array().unwrap() {
            assert_eq!(
                keys(a),
                [
                    "access",
                    "filesBytes",
                    "id",
                    "name",
                    "photosBytes",
                    "sharedAlbumsBytes",
                    "usedBytes",
                ]
            );
        }
    }
    let text = space.to_string();
    for word in [
        "totalBytes",
        "otherBytes",
        "cacheBytes",
        "trashBytes",
        "fullAccounts",
        "ercent",
        "%",
    ]
    .iter()
    .chain(others)
    {
        assert!(!text.contains(word), "{word}: {text}");
    }
}

/// Each disk on a client's vault page: its paths and its state, as
/// `/icloud low`.
async fn vault_states(c: &Client) -> Vec<String> {
    let r = c.get("/api/v1/vault/summary").await;
    assert_eq!(r.status, 200, "{}", r.text);
    r.body["space"]["disks"]
        .as_array()
        .unwrap()
        .iter()
        .map(|d| {
            let paths: Vec<&str> = d["paths"]
                .as_array()
                .unwrap()
                .iter()
                .map(|p| p.as_str().unwrap())
                .collect();
            format!("{} {}", paths.join(","), d["state"].as_str().unwrap())
        })
        .collect()
}

/// The state of the overview's disk holding `path`.
async fn overview_state(c: &Client, path: &str) -> String {
    let r = c.get("/api/v1/storage").await;
    assert_eq!(r.status, 200, "{}", r.text);
    let disk = r.body["disks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|d| d["paths"][0]["path"] == path)
        .cloned()
        .unwrap();
    disk["state"].as_str().unwrap().to_owned()
}

#[tokio::test]
async fn the_vault_page_says_a_disk_is_almost_full_as_its_notice_does() {
    let w = world().await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(vault_states(&w.ann).await, ["/icloud ok", "/vol2 ok"]);
    assert!(running_low(&w.ann).await.is_empty());

    // Disk 2 does not grow and has 4% free: Bob and Ann are told that it is
    // almost full, and their vault page says so; neither gets the share.
    w.disks.set_free(2, 20 * GB as u64);
    for c in [&w.bob, &w.ann] {
        let n = told(c, 1).await;
        assert_eq!(n[0]["title"], "{path} is on a disk that is almost full");
        assert_eq!(n[0]["args"]["path"], "/vol2");
    }
    assert_eq!(vault_states(&w.bob).await, ["/vol2 low"]);
    // Without an estimate the disk comes after the one with one.
    assert_eq!(vault_states(&w.ann).await, ["/icloud ok", "/vol2 low"]);
    assert_eq!(overview_state(&w.root, "/vol2").await, "low");

    // Disk 1 lasts 20 days (6% free): Ann is told the days.
    w.disks.set_free(1, 60 * GB as u64);
    let n = told(&w.ann, 2).await;
    assert_eq!(
        (&n[0]["title"], &n[0]["args"]["threshold"]),
        (
            &json!("{path} is on a disk that will be full in about {days} days"),
            &json!("month")
        )
    );
    assert_eq!(vault_states(&w.ann).await, ["/icloud low", "/vol2 low"]);

    // 5 days: the notice that asks for action, and `urgent`.
    w.disks.set_free(1, 15 * GB as u64);
    let n = told(&w.ann, 3).await;
    assert_eq!(n[0]["args"]["threshold"], "week");
    assert_eq!(vault_states(&w.ann).await, ["/icloud urgent", "/vol2 low"]);
    assert_eq!(overview_state(&w.root, "/icloud").await, "urgent");
    // A viewer sees the same disk the same way (viewers are not told).
    assert_eq!(vault_states(&w.cat).await, ["/icloud urgent"]);

    // Bob's sync stopped because a disk was full; the server takes it to be
    // the one of his with the least free (disk 2 rather than the cache's).
    // Everyone who sees the disk reads `full`, not whose sync it was.
    w.disks.set_free(2, 10 * GB as u64);
    raw(&w.t)
        .execute(
            "UPDATE accounts SET status = 'error', status_code = 'sync.disk_full' WHERE id = ?1",
            [w.bravo],
        )
        .unwrap();
    assert_eq!(vault_states(&w.bob).await, ["/vol2 full"]);
    assert_eq!(vault_states(&w.ann).await, ["/icloud urgent", "/vol2 full"]);
    assert_eq!(overview_state(&w.root, "/vol2").await, "full");
    for (c, others) in [(&w.ann, &["Bravo"][..]), (&w.bob, &["Alpha", "Gamma"][..])] {
        let r = c.get("/api/v1/vault/summary").await;
        assert_space_private(&r.body["space"], others);
    }
    for c in [&w.ann, &w.bob] {
        for n in running_low(c).await {
            assert_owner_args(&n);
        }
    }
}

#[tokio::test]
async fn the_vault_page_shows_only_the_accounts_one_sees_and_no_disk_totals() {
    let w = world().await;
    let r = w.ann.get("/api/v1/vault/summary").await;
    assert_eq!(r.status, 200, "{}", r.text);
    let space = &r.body["space"];
    assert_eq!(
        space,
        &json!({"disks": [
            {"paths": ["/icloud"], "freeBytes": 400 * GB,
             "forecast": {"state": "estimate", "days": 133, "daysUntilEstimate": null,
                          "dailyBytes": 3 * GB, "basisDays": 30},
             "state": "ok",
             "accounts": [
                 {"id": w.alpha.to_string(), "name": "Alpha", "access": "owner",
                  "photosBytes": 100 * GB, "sharedAlbumsBytes": 0, "filesBytes": 0,
                  "usedBytes": 100 * GB},
                 {"id": w.gamma.to_string(), "name": "Gamma", "access": "owner",
                  "photosBytes": 50 * GB, "sharedAlbumsBytes": 0, "filesBytes": 0,
                  "usedBytes": 50 * GB},
             ]},
            {"paths": ["/vol2"], "freeBytes": 450 * GB,
             "forecast": {"state": "no_growth", "days": null, "daysUntilEstimate": null,
                          "dailyBytes": 0, "basisDays": 30},
             "state": "ok",
             "accounts": [
                 {"id": w.alpha.to_string(), "name": "Alpha", "access": "owner",
                  "photosBytes": 0, "sharedAlbumsBytes": 0, "filesBytes": 20 * GB,
                  "usedBytes": 20 * GB},
             ]},
        ]})
    );
    // Never the disks' size, what is used on them, the cache, the other
    // data or the trash; never other people's accounts.
    assert_space_private(space, &["Bravo"]);
    // A viewer without the files: Alpha's photos only; the disk with only
    // its files is not there.
    let r = w.cat.get("/api/v1/vault/summary").await;
    assert_eq!(
        r.body["space"],
        json!({"disks": [
            {"paths": ["/icloud"], "freeBytes": 400 * GB,
             "forecast": {"state": "estimate", "days": 133, "daysUntilEstimate": null,
                          "dailyBytes": 3 * GB, "basisDays": 30},
             "state": "ok",
             "accounts": [
                 {"id": w.alpha.to_string(), "name": "Alpha", "access": "viewer",
                  "photosBytes": 100 * GB, "sharedAlbumsBytes": 0, "filesBytes": null,
                  "usedBytes": 100 * GB},
             ]},
        ]})
    );
    // Bob: his disk and his account.
    let r = w.bob.get("/api/v1/vault/summary").await;
    let disks = r.body["space"]["disks"].as_array().unwrap();
    assert_eq!(disks.len(), 1);
    assert_eq!(disks[0]["paths"], json!(["/vol2"]));
    assert_eq!(disks[0]["accounts"].as_array().unwrap().len(), 1);
    assert_eq!(disks[0]["accounts"][0]["name"], "Bravo");
    // An administrator without grants sees no account, so no disk.
    let r = w.ada.get("/api/v1/vault/summary").await;
    assert_eq!(r.body["space"], json!({"disks": []}));
    // Signed in as Ann, the super administrator reads what she reads.
    let acting = w.t.client();
    acting.sign_in("root", ROOT_PASSWORD).await;
    let r = acting
        .post_empty(&format!("/api/v1/users/{}/impersonate", w.ann_id))
        .await;
    assert_eq!(r.status, 200, "{}", r.text);
    let r = acting.get("/api/v1/vault/summary").await;
    assert_eq!(r.body["space"], space.clone());
    // Not to API tokens (only administrators make them, over accounts
    // they see).
    let (token, hash, _) = icv_server::auth::new_api_token();
    let mut writer = w.t.catalog.writer().unwrap();
    writer
        .grant_access(
            &Actor::system(),
            icv_catalog::AccountId::new(w.alpha),
            UserId::new(w.root_id),
            icv_catalog::AccessRole::Viewer,
            0,
        )
        .unwrap();
    writer
        .create_api_token(
            &Actor::user(UserId::new(w.root_id)),
            &icv_catalog::NewApiToken {
                name: "reader",
                token_hash: &hash,
                hint: None,
                scopes: &[icv_catalog::TokenScope::CatalogRead],
                accounts: &[icv_catalog::AccountId::new(w.alpha)],
                namespace: None,
                expires_at: None,
            },
            0,
        )
        .unwrap();
    drop(writer);
    let tc = w.t.client();
    for path in ["/api/v1/vault/summary", "/api/v1/storage"] {
        let r = tc
            .raw(
                tc.request(reqwest::Method::GET, path)
                    .bearer_auth(token.as_str()),
            )
            .await;
        assert_eq!(
            (r.status, r.code()),
            (403, "auth.token_not_accepted"),
            "{path}"
        );
    }
    let _ = (&w.root, &w.disks, w.bravo);
}

/// The notifications of a disk running low a client has.
async fn running_low(c: &Client) -> Vec<Value> {
    let r = c.get("/api/v1/notifications").await;
    assert_eq!(r.status, 200, "{}", r.text);
    r.body["items"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|n| n["code"] == "storage.running_low")
        .cloned()
        .collect()
}

/// Waits until `c` has `n` of them; newest first.
async fn told(c: &Client, n: usize) -> Vec<Value> {
    let end = tokio::time::Instant::now() + Duration::from_secs(10);
    loop {
        let got = running_low(c).await;
        if got.len() >= n || tokio::time::Instant::now() > end {
            assert_eq!(got.len(), n, "{got:?}");
            return got;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

#[tokio::test]
async fn a_disk_running_low_is_told_once_per_threshold() {
    let w = world().await;
    // Bob's Delta has its folder on disk 1 too, outside the roots.
    w.disks
        .mount("/elsewhere", 1, 1_000 * GB as u64, 400 * GB as u64);
    let delta = "/elsewhere/bob/delta/photos";
    account(&w.t, w.bob_id, "Delta", delta);
    let cache = w.t.dir.path().join("cache").display().to_string();
    let data = w.t.dir.path().display().to_string();
    let disk_one = json!(["/icloud", delta, cache, data]);
    // Nothing yet: 133 days and 270 days.
    tokio::time::sleep(Duration::from_millis(400)).await;
    for c in [&w.root, &w.ada, &w.ann, &w.bob, &w.cat] {
        assert!(running_low(c).await.is_empty());
    }

    // 60 GB left at 3 GB a day: 20 days.
    w.disks.set_free(1, 60 * GB as u64);
    let n = told(&w.root, 1).await;
    let n = &n[0];
    assert_eq!(
        n["title"],
        "{path} is on a disk that will be full in about {days} days"
    );
    assert!(
        n["body"]
            .as_str()
            .unwrap()
            .starts_with("{freeBytes} free, growing")
    );
    assert_eq!(n["severity"], "warning");
    assert_eq!(n["needsAction"], false);
    assert_eq!(n["link"], json!({"kind": "overview", "section": "storage"}));
    assert_eq!(n["account"], Value::Null);
    for (k, v) in [
        ("audience", json!("administrators")),
        ("threshold", json!("month")),
        ("path", json!("/icloud")),
        ("paths", disk_one.clone()),
        ("days", json!(20)),
        ("freeBytes", gb(60)),
        ("dailyBytes", gb(3)),
    ] {
        assert_eq!(n["args"][k], v, "{k}");
    }
    assert_eq!(
        told(&w.ada, 1).await[0]["args"]["audience"],
        "administrators"
    );
    // Ann, whose two accounts are on it: her version.
    let a = told(&w.ann, 1).await;
    let a = &a[0];
    assert_eq!(
        a["body"],
        "{count} of your accounts are on this disk and use {usedBytes} together. The disk has \
         {freeBytes} free and grows {dailyBytes} a day on average over the last 30 days. Once it \
         is full, new photos cannot be backed up. What you can do is empty your own trash. The \
         rest is up to the administrators, who were notified too."
    );
    assert_eq!(a["link"], json!({"kind": "vault"}));
    assert_eq!(a["needsAction"], false);
    assert_eq!(a["args"]["audience"], "owner");
    // Only the folders she is shown: not the cache, the data folder or
    // Bob's folder on the same disk.
    assert_eq!(
        (&a["args"]["path"], &a["args"]["paths"]),
        (&json!("/icloud"), &json!(["/icloud"]))
    );
    assert_eq!(
        (&a["args"]["days"], &a["args"]["dailyBytes"]),
        (&json!(20), &gb(3))
    );
    assert_eq!(a["args"]["count"], 2);
    assert_eq!(a["args"]["usedBytes"], gb(150));
    assert_eq!(
        a["args"]["accounts"],
        json!([
            {"id": w.alpha.to_string(), "name": "Alpha", "usedBytes": 100 * GB},
            {"id": w.gamma.to_string(), "name": "Gamma", "usedBytes": 50 * GB},
        ])
    );
    // Bob, by his own folder.
    let b = told(&w.bob, 1).await;
    assert_eq!(
        (&b[0]["args"]["path"], &b[0]["args"]["paths"]),
        (&json!(delta), &json!([delta]))
    );
    assert_eq!(
        (&b[0]["args"]["account"], &b[0]["args"]["usedBytes"]),
        (&json!("Delta"), &json!(0))
    );
    // Not viewers.
    assert!(running_low(&w.cat).await.is_empty());
    // Once: looking again tells nothing new.
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(running_low(&w.root).await.len(), 1);
    let attention = w.root.get("/api/v1/attention").await;
    assert_eq!(attention.body["storage"], json!([]));

    // 15 GB: 5 days. Now it needs someone.
    w.disks.set_free(1, 15 * GB as u64);
    let n = told(&w.root, 2).await;
    assert_eq!(n[0]["args"]["threshold"], "week");
    assert_eq!(n[0]["args"]["days"], 5);
    assert_eq!(n[0]["needsAction"], true);
    let a = told(&w.ann, 2).await;
    assert_eq!(a[0]["needsAction"], true);
    let attention = w.root.get("/api/v1/attention").await;
    assert_eq!(
        attention.body["storage"],
        json!([{"path": "/icloud", "paths": disk_one, "days": 5}])
    );
    assert_eq!(
        w.ann.get("/api/v1/attention").await.body["storage"],
        json!([])
    );
    let list = w.root.get("/api/v1/notifications").await;
    assert_eq!(list.body["needsActionCount"], 1);

    // Room again: the notices that asked for action are put away, and the
    // thresholds can be told of again.
    w.disks.set_free(1, 300 * GB as u64);
    let settled = eventually(Duration::from_secs(10), || async {
        running_low(&w.root)
            .await
            .iter()
            .all(|n| n["needsAction"] == false || !n["readAt"].is_null())
    })
    .await;
    assert!(settled);
    for c in [&w.ann, &w.bob] {
        assert_eq!(
            c.get("/api/v1/notifications").await.body["needsActionCount"],
            0
        );
    }
    w.disks.set_free(1, 60 * GB as u64);
    let n = told(&w.root, 3).await;
    assert_eq!(n[0]["args"]["threshold"], "month");

    // Disk 2 does not grow; under 5% free it is told by its share free.
    w.disks.set_free(2, 20 * GB as u64);
    let n = told(&w.root, 4).await;
    assert_eq!(
        n[0]["title"],
        "{path} is on a disk with only {percent}% free"
    );
    assert_eq!(n[0]["args"]["percent"], 4);
    assert_eq!(n[0]["args"]["path"], "/vol2");
    assert!(n[0]["args"].get("dailyBytes").is_none());
    assert_eq!(
        n[0]["body"],
        "{freeBytes} free. You can empty the trash, move thumbnails and previews to another \
         disk, or use a larger disk."
    );
    let b = told(&w.bob, 4).await;
    assert_eq!(b[0]["args"]["account"], "Bravo");
    assert_eq!(b[0]["args"]["paths"], json!(["/vol2"]));
    // Not the share free: with the free bytes, it would give the disk's
    // size and what other people's accounts take of it.
    assert_eq!(b[0]["title"], "{path} is on a disk that is almost full");
    assert_owner_args(&b[0]);
    assert_eq!(
        b[0]["body"],
        "Your account \"{account}\" is on this disk and uses {usedBytes}. The disk has \
         {freeBytes} free. Once it is full, new photos cannot be backed up. What you can do is \
         empty your own trash. The rest is up to the administrators, who were notified too."
    );
    // Ann's files of Alpha are there too.
    let a = told(&w.ann, 4).await;
    assert_eq!(a[0]["args"]["path"], "/vol2");
    assert_eq!(a[0]["args"]["usedBytes"], gb(20));
    assert_eq!(a[0]["title"], "{path} is on a disk that is almost full");
    for c in [&w.ann, &w.bob] {
        for n in running_low(c).await {
            assert_owner_args(&n);
        }
    }
    assert!(running_low(&w.cat).await.is_empty());
}

/// An owner's notice gives the free bytes, the estimate and their own
/// accounts' usage, but nothing from which the disk's size or what others
/// use of it follows: no share free, no total or used bytes.
fn assert_owner_args(n: &Value) {
    assert_eq!(n["args"]["audience"], "owner");
    let allowed = [
        "audience",
        "threshold",
        "path",
        "paths",
        "freeBytes",
        "days",
        "dailyBytes",
        "account",
        "count",
        "usedBytes",
        "accounts",
    ];
    for k in n["args"].as_object().unwrap().keys() {
        assert!(allowed.contains(&k.as_str()), "an owner is given {k}: {n}");
    }
    let title = n["title"].as_str().unwrap();
    assert!(
        !title.contains("percent") && !title.contains('%'),
        "{title}"
    );
}

/// Bytes of the regular files under `dir`.
fn tree_bytes(dir: &std::path::Path) -> i64 {
    let mut total = 0;
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&d) else {
            continue;
        };
        for e in rd.flatten() {
            let t = e.file_type().unwrap();
            if t.is_dir() {
                stack.push(e.path());
            } else if t.is_file() {
                total += i64::try_from(e.metadata().unwrap().len()).unwrap();
            }
        }
    }
    total
}

#[tokio::test]
async fn the_figures_are_the_bytes_a_sync_wrote_and_a_purge_removed() {
    use icv_testkit::{AppleAccount, Fake};
    let fake = Fake::start();
    fake.add_photos(0, 6);
    fake.add_apple_account(AppleAccount::new("ann@example.invalid", "apple password 1"));
    let t = TestServer::with_fake(&fake, |_| {}).await;
    let root = t.setup().await;
    let (ann, _) = t.user(&root, "ann", "user").await;
    let account = link_account(
        &t,
        &fake,
        &ann,
        "ann@example.invalid",
        "apple password 1",
        json!({}),
    )
    .await;
    settled(&ann, &account, "ok").await;
    let a = t
        .catalog
        .reader()
        .unwrap()
        .account(icv_catalog::AccountId::new(account.parse().unwrap()))
        .unwrap()
        .unwrap();
    let photos_dir = std::path::PathBuf::from(&a.backup_dir);
    let cache_dir = t.dir.path().join("cache");
    let figures = || async {
        let r = root.get("/api/v1/storage").await;
        assert_eq!(r.status, 200, "{}", r.text);
        let d = &r.body["disks"][0];
        (
            d["photosBytes"].as_i64().unwrap(),
            d["cacheBytes"].as_i64().unwrap(),
        )
    };
    // No media tools here: the cache holds Apple's renditions only.
    let (photos, cache) = figures().await;
    assert!(photos > 0 && cache > 0, "{photos} {cache}");
    assert_eq!(photos, tree_bytes(&photos_dir));
    assert_eq!(cache, tree_bytes(&cache_dir));
    // The daily figures say the same.
    let ledger = |kind: &str| -> i64 {
        raw(&t)
            .query_row(
                "SELECT coalesce(sum(added - removed), 0) FROM storage_days WHERE kind = ?1",
                [kind],
                |r| r.get(0),
            )
            .unwrap()
    };
    assert_eq!((ledger("originals"), ledger("cache")), (photos, cache));

    // Two items removed from the vault and cleared from the trash.
    let r = ann.get("/api/v1/library/assets?limit=500").await;
    let pick: Vec<String> = r.body["items"].as_array().unwrap()[..2]
        .iter()
        .map(|i| i["id"].as_str().unwrap().to_owned())
        .collect();
    let r = ann
        .post("/api/v1/library/remove", json!({"ids": pick}))
        .await;
    assert_eq!(r.status, 200, "{}", r.text);
    let r = ann.get("/api/v1/storage").await;
    assert_eq!(r.status, 403);
    let trash = root.get("/api/v1/storage").await.body["disks"][0]["trashBytes"]
        .as_i64()
        .unwrap();
    assert!(trash > 0);
    let r = ann
        .post("/api/v1/library/purge", json!({"ids": pick}))
        .await;
    assert_eq!(r.status, 200, "{}", r.text);
    let gone = eventually(Duration::from_secs(10), || async {
        let (p, _) = figures().await;
        p < photos
    })
    .await;
    assert!(gone);
    let (after, cache_after) = figures().await;
    assert_eq!(after, tree_bytes(&photos_dir));
    assert_eq!(cache_after, tree_bytes(&cache_dir));
    assert!(cache_after < cache);
    assert_eq!(photos - after + (cache - cache_after), trash);
    assert_eq!((ledger("originals"), ledger("cache")), (after, cache_after));
}

#[tokio::test]
async fn a_disk_mounted_inside_a_root_is_named_by_the_folders_on_it() {
    let w = world().await;
    // Bob's Echo is under /icloud, on a disk of its own with 4% free.
    w.disks
        .mount("/icloud/bob", 3, 200 * GB as u64, 8 * GB as u64);
    let echo = "/icloud/bob/echo/photos";
    let id = account(&w.t, w.bob_id, "Echo", echo);
    let r = w.root.get("/api/v1/storage").await;
    let disks = r.body["disks"].as_array().unwrap();
    assert_eq!(disks.len(), 3, "{}", r.text);
    let three = disks.iter().find(|d| d["totalBytes"] == gb(200)).unwrap();
    assert_eq!(
        three["paths"],
        json!([{"path": echo, "role": "account_folder"}])
    );
    assert_eq!(three["accounts"][0]["id"], id.to_string());
    assert!(
        disks
            .iter()
            .filter(|d| d["totalBytes"] != gb(200))
            .all(|d| d["accounts"]
                .as_array()
                .unwrap()
                .iter()
                .all(|a| a["name"] != "Echo"))
    );
    // Bob sees it by his folder, not by the root on another disk.
    let r = w.bob.get("/api/v1/vault/summary").await;
    let paths: Vec<&Value> = r.body["space"]["disks"]
        .as_array()
        .unwrap()
        .iter()
        .map(|d| &d["paths"])
        .collect();
    assert_eq!(paths, [&json!([echo]), &json!(["/vol2"])]);
    // Told once, by that folder, however often the disks are looked at;
    // the administrators by the share free, Bob without it.
    let n = told(&w.bob, 1).await;
    assert_eq!(n[0]["args"]["path"], json!(echo));
    assert_eq!(n[0]["title"], "{path} is on a disk that is almost full");
    assert_owner_args(&n[0]);
    let r = told(&w.root, 1).await;
    assert_eq!(r[0]["args"]["paths"], json!([echo]));
    assert_eq!(
        (&r[0]["title"], &r[0]["args"]["percent"]),
        (
            &json!("{path} is on a disk with only {percent}% free"),
            &json!(4)
        )
    );
    tokio::time::sleep(Duration::from_millis(600)).await;
    assert_eq!(running_low(&w.bob).await.len(), 1);
    assert_eq!(running_low(&w.root).await.len(), 1);
}
