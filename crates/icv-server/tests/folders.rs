//! Accounts' folders through the API: the account folder a new account
//! gets (the default, one typed, and what is refused), the move of an
//! account of the older layout once an upgrade can no longer be rolled
//! back, a move that could not happen and trying again, the move to a new
//! owner's folder (a folder a person chose stays), moving to another
//! folder, and what an account whose folders move refuses.

mod common;

use std::path::{Path, PathBuf};
use std::time::Duration;

use common::*;
use icv_catalog::{AccountId, Actor, Folders, MoveCause, NewFolderMove};
use icv_server::updates::record::{Download, Journal, Outcome, Request, Runner, RunnerState, Step};
use icv_testkit::{AppleAccount, Fake};
use serde_json::{Value, json};

const PW: &str = "apple password 1";

fn fake() -> Fake {
    let fake = Fake::start();
    fake.add_photos(0, 4);
    fake.add_apple_account(AppleAccount::new("Ann@Example.invalid", PW));
    fake.add_apple_account(AppleAccount::new("cat@example.invalid", PW));
    fake
}

/// A server whose moves start as soon as they may, looked for often.
async fn server(fake: &Fake) -> TestServer {
    TestServer::with_fake(fake, |o| {
        o.folder_moves.after_start = Duration::ZERO;
        o.folder_moves.owner_after_start = Duration::ZERO;
        o.folder_moves.interval = Duration::from_millis(100);
    })
    .await
}

async fn account(c: &Client, id: &str) -> Value {
    let r = c.get(&format!("/api/v1/accounts/{id}")).await;
    assert_eq!(r.status, 200, "{}", r.text);
    r.body
}

/// Waits until the account's move is in `state`.
async fn move_state(c: &Client, id: &str, state: &str) -> Value {
    let mut last = Value::Null;
    let end = tokio::time::Instant::now() + Duration::from_secs(15);
    while tokio::time::Instant::now() < end {
        last = account(c, id).await;
        if last["folderMove"]["state"] == state {
            return last;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("the move never became {state}: {last}");
}

fn path(p: &Path) -> String {
    p.display().to_string()
}

/// Links an Apple ID for `owner` with `extra` added to the request.
async fn link(fake: &Fake, c: &Client, apple_id: &str, owner: &str, extra: Value) -> Value {
    let session = verified_session(fake, c, apple_id, PW, json!({})).await;
    let mut body = json!({
        "session": session,
        "name": "Family",
        "ownerId": owner,
        "firstRun": "none",
    });
    if let (Value::Object(b), Value::Object(e)) = (&mut body, extra) {
        b.extend(e);
    }
    let r = c.post("/api/v1/accounts", body).await;
    assert_eq!(r.status, 201, "{}", r.text);
    r.body
}

/// An account of the older layout (as before an upgrade), made through
/// the catalog: its photos in `photos`.
fn older_account(t: &TestServer, owner: i64, apple_id: &str, photos: &Path) -> AccountId {
    t.catalog
        .writer()
        .unwrap()
        .create_account(
            &Actor::system(),
            icv_catalog::UserId::new(owner),
            &icv_catalog::NewAccount {
                display_name: "Older",
                apple_id,
                realm: icv_catalog::Realm::Global,
                folder: icv_catalog::AccountFolder::Photos(&path(photos)),
                layout_template: "{yyyy}/{mm}/{dd}/{filename}",
                schedule: json!({}),
                filters: json!({}),
                options: json!({}),
                save_password: false,
            },
            0,
        )
        .unwrap()
}

fn put(p: &Path, text: &str) {
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, text).unwrap();
}

/// An upgrade to this version whose helper still runs (it could still
/// put the old version back), as the upgrade journal records it.
fn upgrade_running(t: &TestServer) -> (Journal, String) {
    let j = Journal::new(t.dir.path());
    let now = icv_catalog::time::now_ms();
    let id = Journal::new_id(now);
    let req = Request {
        format: 1,
        id: id.clone(),
        from: "0.0.1".into(),
        to: env!("CARGO_PKG_VERSION").into(),
        runner: Runner::DockerSocket,
        image: "example/icloud-vault@sha256:00".into(),
        started_at: now,
        started_by: None,
        target: None,
        health_timeout_secs: 120,
        stop_timeout_secs: 30,
        step: Step::Verify,
        step_started_at: now,
        download: Download::default(),
        backup: None,
        paused_accounts: Vec::new(),
        new_features: Vec::new(),
        handed_over_at: Some(now),
        failure: None,
        finished_at: None,
        log: Vec::new(),
    };
    j.save_request(&req).unwrap();
    j.save_runner(&RunnerState::new(&id, now)).unwrap();
    (j, id)
}

#[tokio::test]
async fn a_new_account_gets_its_account_folder() {
    let fake = fake();
    let t = server(&fake).await;
    let root = t.setup().await;
    let (ann, ann_id) = t.user(&root, "ann", "user").await;
    let session = verified_session(&fake, &ann, "Ann@Example.invalid", PW, json!({})).await;
    let want = t.photos().join("ann").join("ann@example.invalid");
    // The default: the owner's folder, then the Apple ID, lower-cased.
    let check = |q: String| {
        let ann = &ann;
        async move {
            let r = ann.get(&format!("/api/v1/link/folder?{q}")).await;
            assert_eq!(r.status, 200, "{}", r.text);
            r.body
        }
    };
    let c = check(format!("session={session}&ownerId={ann_id}")).await;
    assert_eq!(c["default"], path(&want));
    assert_eq!(c["path"], path(&want));
    assert_eq!(
        (c["custom"].clone(), c["new"].clone()),
        (json!(false), json!(true))
    );
    assert_eq!(c["photos"], path(&want.join("photos")));
    assert_eq!(c["sharedAlbums"], path(&want.join("shared-albums")));
    assert!(c["error"].is_null(), "{c}");
    // One typed: outside the roots, not empty, or with "..".
    let c = check(format!("session={session}&ownerId={ann_id}&folder=/etc/x")).await;
    assert_eq!(c["error"]["code"], "folder.outside_roots");
    put(&t.photos().join("full").join("a.txt"), "x");
    let full = path(&t.photos().join("full"));
    let c = check(format!("session={session}&ownerId={ann_id}&folder={full}")).await;
    assert_eq!(c["error"]["code"], "folder.not_empty");
    let empty = t.photos().join("empty");
    std::fs::create_dir_all(&empty).unwrap();
    let c = check(format!(
        "session={session}&ownerId={ann_id}&folder={}",
        path(&empty)
    ))
    .await;
    assert!(c["error"].is_null(), "{c}");
    assert_eq!(
        (c["custom"].clone(), c["new"].clone()),
        (json!(true), json!(false))
    );
    // Someone else's account folder is not for a user to look at.
    let (_, cat_id) = t.user(&root, "cat", "user").await;
    let r = ann
        .get(&format!(
            "/api/v1/link/folder?session={session}&ownerId={cat_id}"
        ))
        .await;
    assert_eq!(r.status, 403, "{}", r.text);
    // The field of the older versions is refused, clearly.
    let r = ann
        .post(
            "/api/v1/accounts",
            json!({"session": session, "name": "x", "ownerId": ann_id.to_string(),
                   "backupFolder": path(&t.photos().join("ann"))}),
        )
        .await;
    assert_eq!(r.status, 422, "{}", r.text);
    assert_eq!(
        r.body["fields"]["backupFolder"]["code"], "folder.field_replaced",
        "{}",
        r.text
    );
    let r = ann
        .post(
            "/api/v1/accounts",
            json!({"session": session, "name": "x", "ownerId": ann_id.to_string(),
                   "accountFolder": full}),
        )
        .await;
    assert_eq!(
        r.body["fields"]["accountFolder"]["code"], "folder.not_empty",
        "{}",
        r.text
    );
    // Linked with the default: the account folder and its three
    // subfolders.
    let r = ann
        .post(
            "/api/v1/accounts",
            json!({"session": session, "name": "Ann", "ownerId": ann_id.to_string(),
                   "firstRun": "none"}),
        )
        .await;
    assert_eq!(r.status, 201, "{}", r.text);
    let f = &r.body["folder"];
    assert_eq!(f["path"], path(&want));
    assert_eq!(f["layout"], "account");
    assert_eq!(f["custom"], false);
    assert_eq!(f["photos"], path(&want.join("photos")));
    assert_eq!(f["files"], path(&want.join("files")));
    assert_eq!(r.body["backupFolder"]["path"], path(&want.join("photos")));
    assert!(r.body["folderMove"].is_null());
    for sub in ["photos", "files", "shared-albums"] {
        assert!(want.join(sub).is_dir(), "{sub}");
    }
    let id = r.body["id"].as_str().unwrap().to_owned();
    // Syncing writes into photos/.
    sync_now(&ann, &id).await;
    settled(&ann, &id, "ok").await;
    let count = walk_files(&want.join("photos")).len();
    assert_eq!(count, 4);
    // Files: the account folder's, fixed; turning them on needs no folder.
    let r = ann.get(&format!("/api/v1/accounts/{id}/files")).await;
    assert_eq!(r.body["defaultFolder"], path(&want.join("files")));
    assert_eq!(r.body["folderFixed"], true);
    let r = ann
        .put(
            &format!("/api/v1/accounts/{id}/files"),
            json!({"enabled": true, "folder": path(&t.photos().join("ann-files"))}),
        )
        .await;
    assert_eq!(r.body["fields"]["folder"]["code"], "files.folder_fixed");
    let r = ann
        .put(
            &format!("/api/v1/accounts/{id}/files"),
            json!({"enabled": true}),
        )
        .await;
    assert_eq!(r.status, 200, "{}", r.text);
    assert_eq!(r.body["folder"], path(&want.join("files")));
    // The layout preview shows photos/ of an account folder.
    let r = ann
        .post(
            "/api/v1/accounts/layout-preview",
            json!({"template": "{yyyy}/{filename}", "accountFolder": path(&want)}),
        )
        .await;
    assert!(
        r.body["examples"][0]
            .as_str()
            .unwrap()
            .starts_with(&path(&want.join("photos"))),
        "{}",
        r.text
    );
    // Removing it names the account folder.
    let r = root.get(&format!("/api/v1/accounts/{id}/removal")).await;
    assert_eq!(r.body["accountFolder"], path(&want), "{}", r.text);
    // The same Apple ID in the China realm: "-china" after it.
    let china = verified_session(
        &fake,
        &ann,
        "Ann@Example.invalid",
        PW,
        json!({"realm": "china"}),
    )
    .await;
    let r = ann
        .get(&format!(
            "/api/v1/link/folder?session={china}&ownerId={ann_id}"
        ))
        .await;
    assert_eq!(
        r.body["default"],
        path(&t.photos().join("ann").join("ann@example.invalid-china")),
        "{}",
        r.text
    );
    assert!(r.body["error"].is_null(), "{}", r.text);
    // A folder that overlaps another account's is refused before anything
    // is made.
    let inside = want.join("photos").join("inner");
    let r = ann
        .post(
            "/api/v1/accounts",
            json!({"session": china, "name": "x", "ownerId": ann_id.to_string(),
                   "accountFolder": path(&inside)}),
        )
        .await;
    assert_eq!(
        r.body["fields"]["accountFolder"]["code"], "folder.in_use",
        "{}",
        r.text
    );
    assert!(!inside.exists());
    // Linked: beside the global one, no collision.
    let r = ann
        .post(
            "/api/v1/accounts",
            json!({"session": china, "name": "Ann (China)", "ownerId": ann_id.to_string(),
                   "firstRun": "none"}),
        )
        .await;
    assert_eq!(r.status, 201, "{}", r.text);
    let ann_china = t.photos().join("ann").join("ann@example.invalid-china");
    assert_eq!(r.body["folder"]["path"], path(&ann_china));
    assert_eq!(r.body["folder"]["custom"], false);
    assert!(ann_china.join("photos").is_dir());
    // The China realm first, alone: "-china" all the same; the global one
    // linked later gets the plain name.
    let cat_china = verified_session(
        &fake,
        &ann,
        "cat@example.invalid",
        PW,
        json!({"realm": "china"}),
    )
    .await;
    let r = ann
        .post(
            "/api/v1/accounts",
            json!({"session": cat_china, "name": "Cat (China)", "ownerId": ann_id.to_string(),
                   "firstRun": "none"}),
        )
        .await;
    assert_eq!(r.status, 201, "{}", r.text);
    assert_eq!(
        r.body["folder"]["path"],
        path(&t.photos().join("ann").join("cat@example.invalid-china"))
    );
    // A second account of the same user: beside the first, in her folder.
    let second = link(
        &fake,
        &ann,
        "cat@example.invalid",
        &ann_id.to_string(),
        json!({}),
    )
    .await;
    let other = t.photos().join("ann").join("cat@example.invalid");
    assert_eq!(second["folder"]["path"], path(&other));
    assert_eq!(second["folder"]["custom"], false);
    assert!(other.join("photos").is_dir());
    assert_eq!(walk_files(&want.join("photos")).len(), 4);
}

fn walk_files(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let Ok(rd) = std::fs::read_dir(dir) else {
        return out;
    };
    for e in rd.flatten() {
        let p = e.path();
        if e.file_name().to_string_lossy().starts_with('.') {
            continue;
        }
        if p.is_dir() {
            out.extend(walk_files(&p));
        } else {
            out.push(p);
        }
    }
    out
}

#[tokio::test]
async fn the_older_layout_moves_once_the_upgrade_cannot_be_rolled_back() {
    let fake = fake();
    let t = server(&fake).await;
    let root = t.setup().await;
    let (ann, ann_id) = t.user(&root, "ann", "user").await;
    let (j, upgrade) = upgrade_running(&t);
    // Before this version: the photos right in /icloud/ann.
    let old = t.photos().join("ann");
    put(&old.join("2026/05/01/IMG_0001.JPG"), "photo");
    let a = older_account(&t, ann_id, "Ann@Example.invalid", &old);
    let id = a.to_string();
    let base = old.join("ann@example.invalid");
    // Planned, but waiting: the helper could still put the old version
    // back.
    let d = move_state(&ann, &id, "waiting").await;
    assert_eq!(d["folder"]["layout"], "older", "{d}");
    assert!(d["folder"]["path"].is_null());
    let m = &d["folderMove"];
    assert_eq!(m["cause"], "upgrade");
    assert_eq!(m["waitsForUpgrade"], true);
    assert_eq!(m["to"], path(&base));
    assert_eq!(m["stays"], path(&old));
    assert_eq!(m["rows"][0]["what"], "photos");
    assert_eq!(m["rows"][0]["from"], path(&old));
    assert_eq!(m["rows"][0]["to"], path(&base.join("photos")));
    assert_eq!(m["rows"][0]["entries"], true);
    assert!(m["notBefore"].is_string());
    let r = root.get("/api/v1/accounts").await;
    let listed = r.body["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|i| i["id"] == id.as_str())
        .cloned();
    // The super administrator does not see Ann's account in the album
    // list; the managed list shows the move in brief.
    assert!(listed.is_none());
    let r = root.get("/api/v1/accounts?scope=manage").await;
    let listed = r.body["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|i| i["id"] == id.as_str())
        .cloned()
        .unwrap();
    assert_eq!(listed["folderMove"]["state"], "waiting");
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(account(&ann, &id).await["folderMove"]["state"], "waiting");
    assert!(old.join("2026/05/01/IMG_0001.JPG").exists());
    // The upgrade succeeded: the old version is gone, the folders move.
    let mut runner = j.runner(&upgrade).unwrap();
    runner.outcome = Outcome::Succeeded;
    runner.finished_at = Some(icv_catalog::time::now_ms());
    j.save_runner(&runner).unwrap();
    let d = move_state(&ann, &id, "done").await;
    assert_eq!(d["folder"]["layout"], "account");
    assert_eq!(d["folder"]["path"], path(&base));
    assert_eq!(d["folder"]["custom"], false);
    assert!(d["folderMove"]["durationMs"].is_i64(), "{d}");
    assert!(base.join("photos/2026/05/01/IMG_0001.JPG").exists());
    assert!(!old.join("2026").exists());
    for sub in ["photos", "files", "shared-albums"] {
        assert!(base.join(sub).is_dir(), "{sub}");
    }
    // Written down and told.
    let audit = root.get("/api/v1/audit?action=account.folder_move").await;
    assert_eq!(
        audit.body["items"].as_array().unwrap().len(),
        1,
        "{}",
        audit.text
    );
    let n = ann.get("/api/v1/notifications").await;
    assert!(
        n.body["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|i| i["code"] == "account.folder_moved" && i["severity"] == "success"),
        "{}",
        n.text
    );
    // Put away.
    let r = ann
        .post_empty(&format!("/api/v1/accounts/{id}/folder/dismiss"))
        .await;
    assert_eq!(r.status, 204, "{}", r.text);
    assert!(account(&ann, &id).await["folderMove"].is_null());
    let r = ann
        .post_empty(&format!("/api/v1/accounts/{id}/folder/retry"))
        .await;
    assert_eq!(r.code(), "folder.nothing_to_retry");
}

#[tokio::test]
async fn a_move_that_cannot_happen_leaves_everything_and_can_be_tried_again() {
    let fake = fake();
    let t = server(&fake).await;
    let root = t.setup().await;
    let (cat, cat_id) = t.user(&root, "cat", "user").await;
    let old = t.photos().join("cats-photos");
    put(&old.join("IMG_0001.JPG"), "photo");
    // Something else already where the account folder goes.
    let base = t.photos().join("cat").join("cat@example.invalid");
    put(&base.join("notes.txt"), "mine");
    let a = older_account(&t, cat_id, "cat@example.invalid", &old);
    let id = a.to_string();
    let d = move_state(&cat, &id, "failed").await;
    let m = &d["folderMove"];
    assert_eq!(m["reason"]["code"], "target_exists", "{d}");
    assert_eq!(m["reason"]["args"]["path"], path(&base));
    assert_eq!(d["folder"]["layout"], "older");
    assert!(old.join("IMG_0001.JPG").exists());
    assert!(base.join("notes.txt").exists());
    // On the attention list and told, with the reason.
    let r = cat.get("/api/v1/attention").await;
    let f = &r.body["folders"][0];
    assert_eq!(f["id"], id.as_str(), "{}", r.text);
    assert_eq!(
        (f["state"].clone(), f["reason"].clone()),
        (json!("failed"), json!("target_exists"))
    );
    let n = cat.get("/api/v1/notifications").await;
    let notice = n.body["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|i| i["code"] == "account.folder_move_failed")
        .cloned()
        .unwrap();
    assert_eq!(notice["severity"], "warning");
    assert_eq!(notice["needsAction"], true);
    assert_eq!(notice["args"]["path"], path(&base), "{notice}");
    // Tried again with the folder still there: the same.
    let r = cat
        .post_empty(&format!("/api/v1/accounts/{id}/folder/retry"))
        .await;
    assert_eq!(r.status, 200, "{}", r.text);
    let d = move_state(&cat, &id, "failed").await;
    assert_eq!(d["folderMove"]["reason"]["code"], "target_exists");
    // Moved aside: it moves.
    std::fs::rename(&base, t.photos().join("cat").join("kept")).unwrap();
    let r = cat
        .post_empty(&format!("/api/v1/accounts/{id}/folder/retry"))
        .await;
    assert_eq!(r.status, 200, "{}", r.text);
    let d = move_state(&cat, &id, "done").await;
    assert_eq!(d["folder"]["path"], path(&base));
    assert!(base.join("photos/IMG_0001.JPG").exists());
    assert!(!old.exists());
    let r = cat.get("/api/v1/attention").await;
    assert_eq!(r.body["folders"], json!([]), "{}", r.text);
}

#[tokio::test]
async fn the_account_folder_follows_a_new_owner_unless_a_person_chose_it() {
    let fake = fake();
    fake.drive_sample();
    let t = server(&fake).await;
    let root = t.setup().await;
    let (ann, ann_id) = t.user(&root, "ann", "user").await;
    let (bob, bob_id) = t.user(&root, "bob", "user").await;
    let a = link(
        &fake,
        &ann,
        "Ann@Example.invalid",
        &ann_id.to_string(),
        json!({}),
    )
    .await;
    let id = a["id"].as_str().unwrap().to_owned();
    // Photos and files, both backed up.
    let r = ann
        .put(
            &format!("/api/v1/accounts/{id}/files"),
            json!({"enabled": true, "startSync": true}),
        )
        .await;
    assert_eq!(r.status, 200, "{}", r.text);
    settled(&ann, &id, "ok").await;
    let from = t.photos().join("ann").join("ann@example.invalid");
    let to = t.photos().join("bob").join("ann@example.invalid");
    assert_eq!(walk_files(&from.join("photos")).len(), 4);
    assert!(!walk_files(&from.join("files")).is_empty());
    let s = ann.get("/api/v1/files/search?q=report").await;
    let report = s.body["items"][0]["id"].as_str().unwrap().to_owned();
    // What the owner dialog says first.
    let r = root
        .get(&format!(
            "/api/v1/accounts/{id}/owner/preview?userId={bob_id}"
        ))
        .await;
    assert_eq!(r.status, 200, "{}", r.text);
    assert_eq!(
        (r.body["moves"].clone(), r.body["custom"].clone()),
        (json!(true), json!(false))
    );
    assert_eq!(r.body["from"], path(&from));
    assert_eq!(r.body["to"], path(&to));
    let r = root
        .put(
            &format!("/api/v1/accounts/{id}/owner"),
            json!({"userId": bob_id.to_string()}),
        )
        .await;
    assert_eq!(r.status, 200, "{}", r.text);
    let d = move_state(&bob, &id, "done").await;
    let m = &d["folderMove"];
    assert_eq!(m["cause"], "owner");
    assert_eq!(m["ownerBefore"]["username"], "ann");
    assert_eq!(m["ownerAfter"]["username"], "bob");
    assert_eq!(m["rows"][0]["what"], "folder");
    assert_eq!(m["rows"][0]["from"], path(&from));
    assert_eq!(m["rows"][0]["to"], path(&to));
    assert_eq!(d["folder"]["path"], path(&to));
    assert!(!from.exists());
    assert_eq!(walk_files(&to.join("photos")).len(), 4);
    // The photos are read from their new place, and syncing goes on there.
    let items = bob
        .get(&format!("/api/v1/library/assets?accounts={id}&limit=10"))
        .await;
    let asset = items.body["items"][0]["id"].as_str().unwrap().to_owned();
    let r = bob.get(&format!("/api/v1/assets/{asset}/original")).await;
    assert_eq!(r.status, 200, "{}", r.text);
    // Ann, a viewer with the files now, reads them from the new place.
    let r = ann
        .get(&format!("/api/v1/files/items/{report}/content"))
        .await;
    assert_eq!(r.status, 200, "{}", r.text);
    let d = ann.get(&format!("/api/v1/files/items/{report}")).await;
    assert!(
        d.body["backupPath"]
            .as_str()
            .unwrap()
            .starts_with(&path(&to.join("files"))),
        "{}",
        d.text
    );
    fake.add_photos(4, 2);
    sync_now(&bob, &id).await;
    settled(&bob, &id, "ok").await;
    assert_eq!(walk_files(&to.join("photos")).len(), 6);
    assert!(!from.exists());

    // A folder a person chose stays where it is.
    let chosen = t.photos().join("cats-own");
    let c = link(
        &fake,
        &root,
        "cat@example.invalid",
        &ann_id.to_string(),
        json!({"accountFolder": path(&chosen)}),
    )
    .await;
    assert_eq!(c["folder"]["custom"], true);
    let cid = c["id"].as_str().unwrap().to_owned();
    let r = root
        .get(&format!(
            "/api/v1/accounts/{cid}/owner/preview?userId={bob_id}"
        ))
        .await;
    assert_eq!(
        (r.body["moves"].clone(), r.body["custom"].clone()),
        (json!(false), json!(true))
    );
    let r = root
        .put(
            &format!("/api/v1/accounts/{cid}/owner"),
            json!({"userId": bob_id.to_string()}),
        )
        .await;
    assert_eq!(r.status, 200, "{}", r.text);
    tokio::time::sleep(Duration::from_millis(400)).await;
    let d = account(&bob, &cid).await;
    assert!(d["folderMove"].is_null(), "{d}");
    assert_eq!(d["folder"]["path"], path(&chosen));
}

#[tokio::test]
async fn an_account_moves_to_a_folder_a_person_chooses() {
    let fake = fake();
    let t = server(&fake).await;
    let root = t.setup().await;
    let (ann, ann_id) = t.user(&root, "ann", "user").await;
    let a = link(
        &fake,
        &ann,
        "Ann@Example.invalid",
        &ann_id.to_string(),
        json!({}),
    )
    .await;
    let id = a["id"].as_str().unwrap().to_owned();
    sync_now(&ann, &id).await;
    settled(&ann, &id, "ok").await;
    let from = t.photos().join("ann").join("ann@example.invalid");
    let to = t.photos().join("family").join("ann");
    let at = format!("/api/v1/accounts/{id}/folder");
    let r = ann.put(&at, json!({"folder": path(&from)})).await;
    assert_eq!(
        r.body["fields"]["folder"]["code"], "folder.unchanged",
        "{}",
        r.text
    );
    put(&t.photos().join("busy").join("x"), "x");
    let r = ann
        .put(&at, json!({"folder": path(&t.photos().join("busy"))}))
        .await;
    assert_eq!(r.body["fields"]["folder"]["code"], "folder.not_empty");
    let r = ann.put(&at, json!({"folder": "/etc/somewhere"})).await;
    assert_eq!(r.body["fields"]["folder"]["code"], "folder.outside_roots");
    let r = ann.put(&at, json!({"folder": path(&to)})).await;
    assert_eq!(r.status, 200, "{}", r.text);
    let d = move_state(&ann, &id, "done").await;
    assert_eq!(d["folderMove"]["cause"], "choose");
    assert_eq!(d["folder"]["path"], path(&to));
    assert_eq!(d["folder"]["custom"], true);
    assert_eq!(walk_files(&to.join("photos")).len(), 4);
    assert!(!from.exists());
    // Another user may not move it.
    let (bob, _) = t.user(&root, "bob", "user").await;
    let r = bob
        .put(&at, json!({"folder": path(&t.photos().join("bobs"))}))
        .await;
    assert_eq!(r.status, 404, "{}", r.text);
}

#[tokio::test]
async fn an_account_whose_folders_move_does_not_sync() {
    let fake = fake();
    let t = server(&fake).await;
    let root = t.setup().await;
    let (ann, ann_id) = t.user(&root, "ann", "user").await;
    let a = link(
        &fake,
        &ann,
        "Ann@Example.invalid",
        &ann_id.to_string(),
        json!({}),
    )
    .await;
    let id = a["id"].as_str().unwrap().to_owned();
    let account_id = AccountId::new(id.parse().unwrap());
    // A move that stopped half way (as the engine leaves it when undoing
    // failed): the account waits for a person.
    let base = a["folder"]["path"].as_str().unwrap().to_owned();
    {
        let mut w = t.catalog.writer().unwrap();
        let m = w
            .request_folder_move(
                &Actor::system(),
                &NewFolderMove {
                    account: account_id,
                    cause: MoveCause::Choose,
                    to: Folders::of_base(&path(&t.photos().join("elsewhere"))),
                    to_custom: true,
                    plan_seq: 0,
                    plan_group: 3,
                    // Far ahead: the mover leaves it alone.
                    not_before: i64::MAX / 2,
                    owner_before: None,
                    owner_after: None,
                },
                0,
            )
            .unwrap();
        w.start_folder_move(m, 0).unwrap();
        w.fail_folder_move(m, true, "undo_failed", &json!({"path": base}), 0)
            .unwrap();
    }
    let r = ann.post_empty(&format!("/api/v1/accounts/{id}/sync")).await;
    assert_eq!(
        (r.status, r.code()),
        (409, "account.folder_moving"),
        "{}",
        r.text
    );
    let r = ann
        .put(
            &format!("/api/v1/accounts/{id}/files"),
            json!({"enabled": true}),
        )
        .await;
    assert_eq!(
        (r.status, r.code()),
        (409, "account.folder_moving"),
        "{}",
        r.text
    );
    let r = ann
        .put(
            &format!("/api/v1/accounts/{id}/folder"),
            json!({"folder": path(&t.photos().join("third"))}),
        )
        .await;
    assert_eq!(
        (r.status, r.code()),
        (409, "account.folder_moving"),
        "{}",
        r.text
    );
    let d = account(&ann, &id).await;
    assert_eq!(d["folderMove"]["state"], "stuck");
    assert_eq!(d["folderMove"]["reason"]["code"], "undo_failed");
    let r = ann.get("/api/v1/accounts").await;
    assert_eq!(r.body["items"][0]["folderMove"]["state"], "stuck");
    let r = ann.get("/api/v1/attention").await;
    assert_eq!(r.body["folders"][0]["state"], "stuck", "{}", r.text);
    let n = ann.get("/api/v1/notifications").await;
    assert!(
        n.body["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|i| i["code"] == "account.folder_move_failed" && i["severity"] == "error"),
        "{}",
        n.text
    );
}

#[tokio::test]
async fn moves_wait_for_their_time_and_follow_the_latest_owner() {
    let fake = fake();
    let t = TestServer::with_fake(&fake, |o| {
        o.folder_moves.after_start = Duration::from_secs(600);
        o.folder_moves.owner_after_start = Duration::from_secs(150);
        o.folder_moves.interval = Duration::from_millis(100);
    })
    .await;
    let root = t.setup().await;
    let (ann, ann_id) = t.user(&root, "ann", "user").await;
    let (bob, bob_id) = t.user(&root, "bob", "user").await;
    let (cat, cat_id) = t.user(&root, "cat", "user").await;
    // An account of the older layout waits ten minutes after the start.
    let old = t.photos().join("anns-photos");
    put(&old.join("IMG_0001.JPG"), "photo");
    let older = older_account(&t, ann_id, "cat@example.invalid", &old).to_string();
    let d = move_state(&ann, &older, "waiting").await;
    assert_eq!(d["folderMove"]["waitsForUpgrade"], false);
    assert!(d["folderMove"]["notBefore"].is_string());
    tokio::time::sleep(Duration::from_millis(400)).await;
    assert_eq!(
        account(&ann, &older).await["folderMove"]["state"],
        "waiting"
    );
    // An account folder given to Bob, then to Cat before it moved: it goes
    // to Cat's.
    let a = link(
        &fake,
        &ann,
        "Ann@Example.invalid",
        &ann_id.to_string(),
        json!({}),
    )
    .await;
    let id = a["id"].as_str().unwrap().to_owned();
    let owner = format!("/api/v1/accounts/{id}/owner");
    let r = root
        .put(&owner, json!({"userId": bob_id.to_string()}))
        .await;
    assert_eq!(r.status, 200, "{}", r.text);
    let d = move_state(&bob, &id, "waiting").await;
    assert_eq!(
        d["folderMove"]["to"],
        path(&t.photos().join("bob").join("ann@example.invalid"))
    );
    let r = root
        .put(&owner, json!({"userId": cat_id.to_string()}))
        .await;
    assert_eq!(r.status, 200, "{}", r.text);
    let d = move_state(&cat, &id, "waiting").await;
    let cats = t.photos().join("cat").join("ann@example.invalid");
    assert_eq!(d["folderMove"]["to"], path(&cats));
    assert_eq!(d["folderMove"]["ownerAfter"]["username"], "cat");
    // Time passes: both move.
    t.advance(Duration::from_secs(601));
    let d = move_state(&cat, &id, "done").await;
    assert_eq!(d["folder"]["path"], path(&cats));
    assert!(cats.join("photos").is_dir());
    let d = move_state(&ann, &older, "done").await;
    assert_eq!(
        d["folder"]["path"],
        path(&t.photos().join("ann").join("cat@example.invalid"))
    );
    // While a move runs (here: stuck), the owner stays.
    {
        let mut w = t.catalog.writer().unwrap();
        let m = w
            .request_folder_move(
                &Actor::system(),
                &NewFolderMove {
                    account: AccountId::new(id.parse().unwrap()),
                    cause: MoveCause::Choose,
                    to: Folders::of_base(&path(&t.photos().join("elsewhere"))),
                    to_custom: true,
                    plan_seq: 0,
                    plan_group: 3,
                    not_before: i64::MAX / 2,
                    owner_before: None,
                    owner_after: None,
                },
                0,
            )
            .unwrap();
        w.start_folder_move(m, 0).unwrap();
        w.fail_folder_move(m, true, "undo_failed", &json!({}), 0)
            .unwrap();
    }
    let r = root
        .put(&owner, json!({"userId": ann_id.to_string()}))
        .await;
    assert_eq!(
        (r.status, r.code()),
        (409, "account.folder_moving"),
        "{}",
        r.text
    );
    drop(bob);
}
