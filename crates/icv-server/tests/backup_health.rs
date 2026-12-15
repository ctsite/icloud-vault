//! The backup health of an account against the real server and the fake
//! iCloud: the figures in the account, the overview's list, the vault
//! summary and the first step of freeing iCloud space; the list of files
//! that can no longer be retrieved from iCloud and who sees their names;
//! checking them again, and when that is refused; and that signed in as
//! someone, the super administrator reads what they read.

mod common;

use common::*;
use icv_catalog::{AccountId, CheckProblem, FileId};
use icv_testkit::{AppleAccount, Fake};
use serde_json::{Value, json};

const PW: &str = "apple password 1";

struct World {
    t: TestServer,
    _fake: Fake,
    ada: Client,
    ann: Client,
    ann_id: i64,
    bob: Client,
    cat: Client,
    account: String,
}

/// Ann owns an account of four photos; Bob views it; Ada is an
/// administrator, Cat a user who sees nothing of it.
async fn world() -> World {
    let fake = Fake::start();
    fake.add_photos(0, 4);
    fake.add_apple_account(AppleAccount::new("ann@example.invalid", PW));
    let t = TestServer::with_fake(&fake, |_| {}).await;
    let root = t.setup().await;
    let (ada, _) = t.user(&root, "ada", "admin").await;
    let (ann, ann_id) = t.user(&root, "ann", "user").await;
    let (bob, bob_id) = t.user(&root, "bob", "user").await;
    let (cat, _) = t.user(&root, "cat", "user").await;
    let account = link_account(
        &t,
        &fake,
        &ann,
        "ann@example.invalid",
        PW,
        json!({"viewerIds": [bob_id.to_string()]}),
    )
    .await;
    settled(&ann, &account, "ok").await;
    World {
        t,
        _fake: fake,
        ada,
        ann,
        ann_id,
        bob,
        cat,
        account,
    }
}

fn path(w: &World, rest: &str) -> String {
    if rest.is_empty() {
        format!("/api/v1/accounts/{}", w.account)
    } else {
        format!("/api/v1/accounts/{}/{rest}", w.account)
    }
}

fn id(w: &World) -> AccountId {
    AccountId::new(w.account.parse().unwrap())
}

/// The account's backup files: id and full path, in id order.
fn files(w: &World) -> Vec<(FileId, std::path::PathBuf)> {
    let a =
        w.t.catalog
            .reader()
            .unwrap()
            .account(id(w))
            .unwrap()
            .unwrap();
    let conn = rusqlite::Connection::open(w.t.catalog.path().unwrap()).unwrap();
    conn.prepare(
        "SELECT id, local_path FROM asset_files WHERE account_id = ?1
         AND destination = 'backup' ORDER BY id",
    )
    .unwrap()
    .query_map([id(w)], |r| {
        let p: String = r.get(1)?;
        Ok((r.get(0)?, std::path::Path::new(&a.backup_dir).join(p)))
    })
    .unwrap()
    .collect::<rusqlite::Result<_>>()
    .unwrap()
}

/// A check found the file missing after its item left iCloud.
fn lost(w: &World, file: FileId) {
    let conn = rusqlite::Connection::open(w.t.catalog.path().unwrap()).unwrap();
    conn.execute(
        "UPDATE asset_files SET remote_removed_at = 1 WHERE id = ?1",
        [file],
    )
    .unwrap();
    w.t.catalog
        .writer()
        .unwrap()
        .record_verification(
            file,
            Some(CheckProblem::Missing),
            icv_catalog::time::now_ms(),
        )
        .unwrap();
}

async fn health_of(c: &Client, w: &World) -> Value {
    let r = c.get(&path(w, "")).await;
    assert_eq!(r.status, 200, "{}", r.text);
    r.body["backupHealth"].clone()
}

#[tokio::test]
async fn backup_health_follows_what_checks_found_and_who_looks() {
    let w = world().await;
    // Everything written and confirmed by the first sync.
    let h = health_of(&w.ann, &w).await;
    assert_eq!(h["state"], "ok", "{h}");
    assert_eq!(h["files"], 4);
    assert_eq!(h["recentlyConfirmed"], 4);
    assert_eq!(h["notRecentlyConfirmed"], 0);
    assert_eq!(h["recheckDays"], 30);
    assert_eq!(h["coversDriveFiles"], false);
    assert!(h["fullyConfirmedAt"].is_string());
    // Each download matched iCloud's checksum.
    assert_eq!(h["sizeOnly"], 0);
    let detail = w.ann.get(&path(&w, "")).await.body;
    assert_eq!(detail["sharedAlbums"]["health"]["files"], 0);
    assert_eq!(detail["sharedAlbums"]["health"]["state"], "ok");

    // One file was downloaded without iCloud's checksum (of a kind not
    // known): compared with its size only.
    let f = files(&w);
    rusqlite::Connection::open(w.t.catalog.path().unwrap())
        .unwrap()
        .execute(
            "UPDATE asset_files SET checksum_ok = NULL WHERE id = ?1",
            [f[2].0],
        )
        .unwrap();
    assert_eq!(health_of(&w.ann, &w).await["sizeOnly"], 1);

    // Two files a check found missing after their items left iCloud; one
    // of them is still missing on the disk.
    lost(&w, f[0].0);
    lost(&w, f[1].0);
    std::fs::remove_file(&f[1].1).unwrap();
    for c in [&w.ann, &w.bob, &w.ada] {
        let h = health_of(c, &w).await;
        assert_eq!(h["state"], "lost", "{h}");
        assert_eq!(h["unrecoverable"], 2);
        assert_eq!(h["files"], 4);
        assert!(h["lastFoundAt"].is_string());
    }
    assert_eq!(w.cat.get(&path(&w, "")).await.status, 404);
    // The overview's list of accounts.
    let r = w.ada.get("/api/v1/accounts?scope=manage").await;
    assert_eq!(r.body["items"][0]["backupHealth"]["state"], "lost");
    // The vault summary: the accounts one sees, every one for
    // administrators.
    for (c, access) in [(&w.ann, "owner"), (&w.bob, "viewer"), (&w.ada, "none")] {
        let r = c.get("/api/v1/vault/summary").await;
        assert_eq!(r.status, 200, "{}", r.text);
        let rows = r.body["backupHealth"].as_array().unwrap();
        assert_eq!(rows.len(), 1, "{}", r.text);
        assert_eq!(rows[0]["id"], w.account.as_str());
        assert_eq!(rows[0]["access"], access);
        assert_eq!(rows[0]["status"], "ok");
        assert_eq!(rows[0]["health"]["unrecoverable"], 2);
    }
    let r = w.cat.get("/api/v1/vault/summary").await;
    assert_eq!(r.body["backupHealth"], json!([]));
    // The first step of freeing iCloud space.
    let r = w
        .ann
        .get(&path(&w, "free-space/candidates?taken=range"))
        .await;
    assert_eq!(r.status, 200, "{}", r.text);
    assert_eq!(r.body["health"]["state"], "lost");

    // The list, for the owner and the viewer.
    for c in [&w.ann, &w.bob] {
        let r = c.get(&path(&w, "backup-health/unrecoverable")).await;
        assert_eq!(r.status, 200, "{}", r.text);
        let b = &r.body;
        assert_eq!(b["group"], "photos");
        assert_eq!(b["contentHidden"], false);
        assert!(b["folder"].as_str().unwrap().ends_with("/ann"), "{b}");
        let items = b["items"].as_array().unwrap();
        assert_eq!(items.len(), 2, "{b}");
        for i in items {
            assert_eq!(i["kind"], "missing");
            assert_eq!(i["mediaKind"], "photo");
            assert!(i["fileName"].as_str().unwrap().starts_with("IMG_"), "{i}");
            assert!(i["path"].as_str().unwrap().starts_with("photos/"), "{i}");
            assert!(i["takenAt"].is_string() && i["assetId"].is_string());
        }
        assert_eq!(b["kinds"][0]["kind"], "missing");
        assert_eq!(b["kinds"][0]["count"], 2);
        assert_eq!(b["kinds"][0]["photos"], 2);
        assert_eq!(b["kinds"][1]["count"], 0);
        assert!(b["next"].is_null());
    }
    // Pages.
    let r = w
        .ann
        .get(&path(&w, "backup-health/unrecoverable?limit=1"))
        .await;
    assert_eq!(r.body["items"].as_array().unwrap().len(), 1);
    assert_eq!(r.body["next"], "1");
    let r = w
        .ann
        .get(&path(&w, "backup-health/unrecoverable?limit=1&cursor=1"))
        .await;
    assert_eq!(r.body["items"].as_array().unwrap().len(), 1);
    assert!(r.body["next"].is_null());
    let r = w
        .ann
        .get(&path(&w, "backup-health/unrecoverable?group=shared_albums"))
        .await;
    assert_eq!(r.body["group"], "shared_albums");
    assert_eq!(r.body["items"], json!([]));
    for bad in ["group=drive", "limit=0", "limit=201", "cursor=x"] {
        let r = w
            .ann
            .get(&path(&w, &format!("backup-health/unrecoverable?{bad}")))
            .await;
        assert_eq!(r.status, 422, "{bad}: {}", r.text);
    }
    // An administrator who does not see the photos: the figures by kind,
    // nothing that names a file.
    let r = w.ada.get(&path(&w, "backup-health/unrecoverable")).await;
    assert_eq!(r.status, 200, "{}", r.text);
    assert_eq!(r.body["contentHidden"], true);
    assert_eq!(r.body["items"], json!([]));
    assert_eq!(r.body["kinds"][0]["count"], 2);
    assert!(
        !r.text.contains("IMG_") && !r.text.contains("photos/"),
        "{}",
        r.text
    );
    // Others: nothing at all.
    let r = w.cat.get(&path(&w, "backup-health/unrecoverable")).await;
    assert_eq!(r.status, 404);

    // Signed in as Ann, the super administrator reads what she reads.
    let acting = w.t.client();
    acting.sign_in("root", ROOT_PASSWORD).await;
    let r = acting
        .post_empty(&format!("/api/v1/users/{}/impersonate", w.ann_id))
        .await;
    assert_eq!(r.status, 200, "{}", r.text);
    for rest in ["", "backup-health/unrecoverable"] {
        let mut a = w.ann.get(&path(&w, rest)).await.body;
        let mut b = acting.get(&path(&w, rest)).await.body;
        for v in [&mut a, &mut b] {
            v.as_object_mut().unwrap().remove("requestId");
            v.as_object_mut().unwrap().remove("nextRunAt");
        }
        assert_eq!(a, b, "{rest}");
    }

    // Checking again: not for viewers, nor while other work holds the
    // account.
    let r = w.bob.post_empty(&path(&w, "backup-health/recheck")).await;
    assert_eq!(r.status, 403, "{}", r.text);
    let r = w.cat.post_empty(&path(&w, "backup-health/recheck")).await;
    assert_eq!(r.status, 404, "{}", r.text);
    {
        let _hold = w.t.server().state().engine().hold(id(&w)).unwrap();
        let r = w.ann.post_empty(&path(&w, "backup-health/recheck")).await;
        assert_eq!(r.status, 409, "{}", r.text);
        assert_eq!(r.code(), "sync.already_running");
    }
    // The file that is there leaves the list; the missing one stays.
    let r = w.ann.post_empty(&path(&w, "backup-health/recheck")).await;
    assert_eq!(r.status, 200, "{}", r.text);
    assert_eq!(
        r.body,
        json!({"checked": 2, "confirmed": 1, "stillUnrecoverable": 1, "requeued": 0,
               "unreadable": 0, "changed": 0, "remaining": 0})
    );
    let r = w.ann.get(&path(&w, "backup-health/unrecoverable")).await;
    assert_eq!(r.body["items"].as_array().unwrap().len(), 1);
    assert_eq!(r.body["items"][0]["fileId"], f[1].0.to_string());
    let h = health_of(&w.ann, &w).await;
    assert_eq!(
        (h["unrecoverable"].as_i64(), h["files"].as_i64()),
        (Some(1), Some(4))
    );
    // Confirmed against what was written, which had matched iCloud's
    // checksum: not compared with the size only. The other one still is.
    assert_eq!(h["sizeOnly"], 1);
    // Administrators may check again too, without seeing the names.
    let r = w.ada.post_empty(&path(&w, "backup-health/recheck")).await;
    assert_eq!(r.status, 200, "{}", r.text);
    assert_eq!(r.body["stillUnrecoverable"], 1);

    // A copy older than the version iCloud last had (which the vault never
    // got) stays on the list, even found as written.
    rusqlite::Connection::open(w.t.catalog.path().unwrap())
        .unwrap()
        .execute(
            "UPDATE asset_files SET state = 'removed', check_problem = 'missing',
                 check_failed_at = 1, remote_removed_at = 1, remote_changed_at = downloaded_at
             WHERE id = ?1",
            [f[0].0],
        )
        .unwrap();
    let r = w.ann.post_empty(&path(&w, "backup-health/recheck")).await;
    assert_eq!(r.status, 200, "{}", r.text);
    assert_eq!(
        (
            r.body["confirmed"].as_u64(),
            r.body["stillUnrecoverable"].as_u64()
        ),
        (Some(0), Some(2)),
        "{}",
        r.text
    );
    let r = w.ann.get(&path(&w, "backup-health/unrecoverable")).await;
    assert_eq!(r.body["items"].as_array().unwrap().len(), 2);
}
