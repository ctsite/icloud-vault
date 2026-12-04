//! iCloud accounts through the API: who sees and manages what (owner,
//! viewer, an unrelated user, an administrator without a grant, the super
//! administrator), settings and their checks, the layout preview, backup
//! folders (also attempts to leave them), failures and retrying them,
//! mirror mode's held deletions, the vault in numbers, turning an account
//! off and removing it.

mod common;

use std::time::Duration;

use common::*;
use icv_testkit::{AppleAccount, Fake, Fault};
use serde_json::{Value, json};

const PW: &str = "apple password 1";

fn fake(ids: &[&str], photos: u64) -> Fake {
    let fake = Fake::start();
    fake.add_photos(0, photos);
    for id in ids {
        fake.add_apple_account(AppleAccount::new(id, PW));
    }
    fake
}

struct World {
    t: TestServer,
    fake: Fake,
    root: Client,
    ada: Client,
    ann: Client,
    bob: Client,
    cat: Client,
    ada_id: i64,
    bob_id: i64,
    cat_id: i64,
    account: String,
}

/// Ann owns an account Bob may view; Cat is unrelated; Ada is an
/// administrator without a grant; Root is the super administrator.
async fn world(photos: u64) -> World {
    let fake = fake(&["ann@example.invalid"], photos);
    let t = TestServer::with_fake(&fake, |_| {}).await;
    let root = t.setup().await;
    let (ada, ada_id) = t.user(&root, "ada", "admin").await;
    let (ann, _) = t.user(&root, "ann", "user").await;
    let (bob, bob_id) = t.user(&root, "bob", "user").await;
    let (cat, cat_id) = t.user(&root, "cat", "user").await;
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
        fake,
        root,
        ada,
        ann,
        bob,
        cat,
        ada_id,
        bob_id,
        cat_id,
        account,
    }
}

fn ids(r: &Resp) -> Vec<(String, String)> {
    r.body["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|a| {
            (
                a["id"].as_str().unwrap().to_owned(),
                a["access"].as_str().unwrap().to_owned(),
            )
        })
        .collect()
}

#[tokio::test]
async fn each_kind_of_user_sees_and_manages_what_they_may() {
    let w = world(3).await;
    let a = w.account.clone();
    let path = format!("/api/v1/accounts/{a}");
    // The list.
    assert_eq!(
        ids(&w.ann.get("/api/v1/accounts").await),
        vec![(a.clone(), "owner".into())]
    );
    assert_eq!(
        ids(&w.bob.get("/api/v1/accounts").await),
        vec![(a.clone(), "viewer".into())]
    );
    assert!(ids(&w.cat.get("/api/v1/accounts").await).is_empty());
    assert!(ids(&w.ada.get("/api/v1/accounts").await).is_empty());
    // The super administrator, like any administrator, sees only what is
    // theirs or shared with them, and manages the rest.
    assert!(ids(&w.root.get("/api/v1/accounts").await).is_empty());
    for c in [&w.ada, &w.root] {
        assert_eq!(
            ids(&c.get("/api/v1/accounts?scope=manage").await),
            vec![(a.clone(), "none".into())]
        );
    }
    assert_eq!(w.cat.get("/api/v1/accounts?scope=manage").await.status, 403);
    // One account.
    let r = w.ann.get(&path).await;
    assert_eq!(r.status, 200, "{}", r.text);
    assert_eq!(r.body["canManage"], true);
    assert_eq!(r.body["itemCount"], 3);
    assert_eq!(r.body["viewers"][0]["username"], "bob");
    // The owner may free iCloud space.
    assert_eq!(r.body["freeSpace"]["allowed"], true, "{}", r.text);
    assert!(r.body["freeSpace"]["reason"].is_null());
    let r = w.bob.get(&path).await;
    assert_eq!((r.status, r.body["canManage"].clone()), (200, json!(false)));
    assert_eq!(
        r.body["freeSpace"]["reason"]["code"],
        "free_space.not_owner"
    );
    assert_eq!(w.cat.get(&path).await.status, 404);
    assert_eq!(w.cat.get(&format!("{path}/runs")).await.status, 404);
    assert_eq!(w.cat.get(&format!("{path}/failures")).await.status, 404);
    let r = w.ada.get(&path).await;
    assert_eq!((r.status, r.body["access"].clone()), (200, json!("none")));
    assert_eq!(r.body["canManage"], true);
    // The super administrator gets an administrator's answer, word for word.
    let mut as_root = w.root.get(&path).await.body;
    let mut as_ada = r.body.clone();
    for v in [&mut as_root, &mut as_ada] {
        v.as_object_mut().unwrap().remove("nextRunAt");
        // The disk's free space moves between two reads.
        v["backupFolder"]
            .as_object_mut()
            .unwrap()
            .remove("freeBytes");
    }
    assert_eq!(as_root, as_ada);
    // Changing it: the owner and administrators; a viewer is refused, a
    // stranger does not even find it.
    let change = json!({"name": "Ann's photos"});
    assert_eq!(w.bob.patch(&path, change.clone()).await.status, 403);
    assert_eq!(w.cat.patch(&path, change.clone()).await.status, 404);
    let r = w.ann.patch(&path, change).await;
    assert_eq!(
        (r.status, r.body["name"].clone()),
        (200, json!("Ann's photos"))
    );
    // Album names in the filters are the library's: those who only manage
    // the account see none, and leave them as they are.
    let r = w
        .ann
        .patch(
            &path,
            json!({"filters": {"albums": ["Family"], "from": null, "to": null, "media": []}}),
        )
        .await;
    assert_eq!(r.body["filters"]["albums"], json!(["Family"]), "{}", r.text);
    for c in [&w.ada, &w.root] {
        assert_eq!(c.get(&path).await.body["filters"]["albums"], json!([]));
    }
    let r = w
        .ada
        .patch(
            &path,
            json!({"filters": {"albums": [], "from": null, "to": null, "media": ["photo"]}}),
        )
        .await;
    assert_eq!(r.status, 200, "{}", r.text);
    assert_eq!(r.body["filters"]["albums"], json!([]));
    let mine = w.ann.get(&path).await.body["filters"].clone();
    assert_eq!(
        (mine["albums"].clone(), mine["media"].clone()),
        (json!(["Family"]), json!(["photo"]))
    );
    w.ann
        .patch(
            &path,
            json!({"filters": {"albums": [], "from": null, "to": null, "media": []}}),
        )
        .await;
    for p in [
        "sync",
        "sync/pause",
        "sync/cancel",
        "failures/retry",
        "held/keep",
        "sign-in",
    ] {
        let r = w.bob.post_empty(&format!("{path}/{p}")).await;
        assert_eq!(r.status, 403, "{p}: {}", r.text);
        let r = w.cat.post_empty(&format!("{path}/{p}")).await;
        assert_eq!(r.status, 404, "{p}: {}", r.text);
    }
    // Who could be added as a viewer: for those who manage it.
    let cand = format!("{path}/viewer-candidates");
    assert_eq!(w.bob.get(&cand).await.status, 403);
    assert_eq!(w.cat.get(&cand).await.status, 404);
    let r = w.ann.get(&cand).await;
    assert_eq!(r.status, 200, "{}", r.text);
    let names: Vec<&str> = r.body["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|u| u["username"].as_str().unwrap())
        .collect();
    assert!(
        names.contains(&"cat") && !names.contains(&"bob") && !names.contains(&"ann"),
        "{names:?}"
    );
    assert!(
        names.contains(&"root"),
        "the super administrator is shared with like anyone"
    );
    // ...but not the caller.
    let r = w.ada.get(&cand).await;
    let names: Vec<&str> = r.body["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|u| u["username"].as_str().unwrap())
        .collect();
    assert!(
        names.contains(&"root") && !names.contains(&"ada"),
        "{names:?}"
    );
    // Viewers: the owner adds and removes; nobody adds themself.
    let cat_path = format!("{path}/viewers/{}", w.cat_id);
    assert_eq!(w.bob.put(&cat_path, json!({})).await.status, 403);
    let r = w.ann.send(reqwest::Method::PUT, &cat_path, None).await;
    assert_eq!(r.status, 200, "{}", r.text);
    assert_eq!(ids(&w.cat.get("/api/v1/accounts").await).len(), 1);
    assert_eq!(w.ann.delete(&cat_path).await.status, 200);
    assert!(ids(&w.cat.get("/api/v1/accounts").await).is_empty());
    let owner = w.ann.get("/api/v1/me").await.body["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let r = w
        .ann
        .send(
            reqwest::Method::PUT,
            &format!("{path}/viewers/{owner}"),
            None,
        )
        .await;
    assert_eq!((r.status, r.code()), (409, "account.owner_is_not_viewer"));
    let root_id = w.root.get("/api/v1/me").await.body["id"]
        .as_str()
        .unwrap()
        .to_owned();
    for (c, id) in [(&w.ada, w.ada_id.to_string()), (&w.root, root_id.clone())] {
        for body in [None, Some(json!({"files": true}))] {
            let r = c
                .send(reqwest::Method::PUT, &format!("{path}/viewers/{id}"), body)
                .await;
            assert_eq!(
                (r.status, r.code()),
                (403, "access.self_grant_forbidden"),
                "{}",
                r.text
            );
        }
        let r = c.put(&format!("{path}/owner"), json!({"userId": id})).await;
        assert_eq!(
            (r.status, r.code()),
            (403, "access.self_grant_forbidden"),
            "{}",
            r.text
        );
        assert!(ids(&c.get("/api/v1/accounts").await).is_empty());
    }
    // Nor files for themself once the owner shared the photos.
    let ada_path = format!("{path}/viewers/{}", w.ada_id);
    assert_eq!(
        w.ann
            .send(reqwest::Method::PUT, &ada_path, None)
            .await
            .status,
        200
    );
    let r = w.ada.put(&ada_path, json!({"files": true})).await;
    assert_eq!(r.code(), "access.self_grant_forbidden", "{}", r.text);
    // Removing themself is fine.
    assert_eq!(w.ada.delete(&ada_path).await.status, 200);
    assert!(ids(&w.ada.get("/api/v1/accounts").await).is_empty());
    // Others they still add.
    let r = w.ada.send(reqwest::Method::PUT, &cat_path, None).await;
    assert_eq!(r.status, 200, "{}", r.text);
    assert_eq!(w.ada.delete(&cat_path).await.status, 200);
    // Signed in as Ada, the super administrator adds neither of the two,
    // and the picker offers neither.
    let r = w
        .root
        .post_empty(&format!("/api/v1/users/{}/impersonate", w.ada_id))
        .await;
    assert_eq!(r.status, 200, "{}", r.text);
    for id in [w.ada_id.to_string(), root_id.clone()] {
        let r = w
            .root
            .send(reqwest::Method::PUT, &format!("{path}/viewers/{id}"), None)
            .await;
        assert_eq!(r.code(), "access.self_grant_forbidden", "{}", r.text);
        let r = w
            .root
            .put(&format!("{path}/owner"), json!({"userId": id}))
            .await;
        assert_eq!(r.code(), "access.self_grant_forbidden", "{}", r.text);
    }
    let r = w.root.get(&cand).await;
    let names: Vec<&str> = r.body["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|u| u["username"].as_str().unwrap())
        .collect();
    assert!(
        !names.contains(&"root") && !names.contains(&"ada") && names.contains(&"cat"),
        "{names:?}"
    );
    assert_eq!(
        w.root.delete("/api/v1/session/impersonation").await.status,
        200
    );
    let audit = w.root.get("/api/v1/audit?action=access.self_grant").await;
    assert!(audit.body["items"].as_array().unwrap().is_empty());
    // Removing: administrators only; erasing the files needs the name
    // typed, keeping them (no body) does not.
    let r = w.ann.delete(&path).await;
    assert_eq!(r.status, 403);
    let r = w
        .ada
        .send(
            reqwest::Method::DELETE,
            &path,
            Some(json!({"files": "erase", "confirmName": "nope"})),
        )
        .await;
    assert_eq!(
        r.body["fields"]["confirmName"]["code"],
        "account.remove_confirmation"
    );
    let r = w.ada.get(&format!("{path}/removal")).await;
    assert_eq!(r.body["files"], 3, "{}", r.text);
    let folder = w.t.photos().join("ann");
    let files_before = count_files(&folder);
    let r = w.ada.delete(&path).await;
    assert_eq!(r.status, 204, "{}", r.text);
    assert_eq!(
        count_files(&folder),
        files_before,
        "keeping files keeps them"
    );
    assert_eq!(w.ann.get(&path).await.status, 404);
    assert!(ids(&w.bob.get("/api/v1/accounts").await).is_empty());
    let _ = (&w.fake, w.bob_id);
}

fn count_files(dir: &std::path::Path) -> usize {
    let mut n = 0;
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        for e in std::fs::read_dir(&d).into_iter().flatten().flatten() {
            let t = e.file_type().unwrap();
            if t.is_dir() {
                if !e.file_name().to_string_lossy().starts_with('.') {
                    stack.push(e.path());
                }
            } else {
                n += 1;
            }
        }
    }
    n
}

#[tokio::test]
async fn removing_with_erase_deletes_only_what_the_vault_wrote() {
    let w = world(3).await;
    let folder = w.t.photos().join("ann");
    std::fs::write(folder.join("my-notes.txt"), b"keep me").unwrap();
    let path = format!("/api/v1/accounts/{}", w.account);
    let r = w
        .root
        .send(
            reqwest::Method::DELETE,
            &path,
            Some(json!({"files": "erase", "confirmName": "ann's iCloud"})),
        )
        .await;
    assert_eq!(r.status, 200, "{}", r.text);
    assert_eq!(r.body["filesErased"], 3);
    assert!(folder.join("my-notes.txt").exists());
    assert_eq!(count_files(&folder), 1);
}

#[tokio::test]
async fn settings_are_checked_and_mirror_mode_needs_confirming() {
    let w = world(2).await;
    let path = format!("/api/v1/accounts/{}", w.account);
    let bad = [
        (
            json!({"schedule": {"enabled": true, "everyMinutes": 5, "cron": null, "windows": []}}),
            "schedule.everyMinutes",
            "schedule.interval_invalid",
        ),
        (
            json!({"schedule": {"enabled": true, "everyMinutes": 20160, "cron": null, "windows": []}}),
            "schedule.everyMinutes",
            "schedule.interval_invalid",
        ),
        (
            json!({"schedule": {"enabled": true, "everyMinutes": null, "cron": "61 * * * *", "windows": []}}),
            "schedule.cron",
            "schedule.cron_invalid",
        ),
        (
            json!({"schedule": {"enabled": true, "everyMinutes": 60, "cron": null, "windows": [{"start": "25:00", "end": "06:00"}]}}),
            "schedule.windows",
            "schedule.window_invalid",
        ),
        (
            json!({"schedule": {"enabled": true, "everyMinutes": 60, "cron": null, "windows": [{"start": "02:00", "end": "02:00"}]}}),
            "schedule.windows",
            "schedule.window_invalid",
        ),
        (
            json!({"filters": {"albums": [], "from": "2024-05-01", "to": "2024-01-01", "media": []}}),
            "filters.to",
            "filters.range_invalid",
        ),
        (
            json!({"filters": {"albums": [], "from": "May 1st", "to": null, "media": []}}),
            "filters.from",
            "filters.date_invalid",
        ),
        (
            json!({"filters": {"albums": [], "from": null, "to": null, "media": ["sound"]}}),
            "filters.media",
            "filters.media_invalid",
        ),
        (
            json!({"filters": {"albums": [], "from": null, "to": null, "media": [], "recent": 0}}),
            "filters.recent",
            "filters.recent_invalid",
        ),
        (json!({"name": "  "}), "name", "name.invalid"),
        (
            json!({"template": "{yyyy}/../{filename}"}),
            "template",
            "template.invalid",
        ),
        (
            json!({"template": "/{filename}"}),
            "template",
            "template.invalid",
        ),
        (json!({"concurrency": 0}), "concurrency", "range.invalid"),
        (json!({"concurrency": 99}), "concurrency", "range.invalid"),
        (
            json!({"policy": {"mode": "vault", "mirrorAfterDays": 400}}),
            "policy.mirrorAfterDays",
            "policy.days_invalid",
        ),
        (
            json!({"policy": {"mode": "vault", "mirrorAfterDays": 0, "trashDays": 0}}),
            "policy.trashDays",
            "range.invalid",
        ),
        (
            json!({"policy": {"mode": "sideways", "mirrorAfterDays": 0}}),
            "policy.mode",
            "value.invalid",
        ),
    ];
    for (body, field, code) in bad {
        let r = w.ann.patch(&path, body.clone()).await;
        assert_eq!(r.status, 422, "{body}: {}", r.text);
        assert_eq!(r.body["fields"][field]["code"], code, "{body}: {}", r.text);
    }
    let good = json!({
        "schedule": {"enabled": true, "everyMinutes": null, "cron": "30 2 * * *", "windows": [{"start": "01:00", "end": "06:00"}]},
        "filters": {"albums": ["Family"], "from": "2020-01-01", "to": null, "media": ["photo", "live"], "recent": 500},
        "versions": {"edited": false, "rawPairs": false},
        "template": "{yyyy}/{mm}/{filename}",
        "concurrency": 2,
    });
    let r = w.ann.patch(&path, good).await;
    assert_eq!(r.status, 200, "{}", r.text);
    assert_eq!(r.body["schedule"]["cron"], "30 2 * * *");
    assert_eq!(r.body["versions"]["edited"], false);
    assert_eq!(r.body["versions"]["originals"], true, "versions merge");
    assert_eq!(r.body["filters"]["recent"], 500);
    assert_eq!(r.body["filters"]["media"], json!(["photo", "live"]));
    assert_eq!(r.body["concurrency"], 2);
    assert_eq!(r.body["backupFolder"]["template"], "{yyyy}/{mm}/{filename}");
    // Mirror mode: confirmed, it applies from now on.
    let mirror = json!({"policy": {"mode": "mirror", "mirrorAfterDays": 7}});
    let r = w.ann.patch(&path, mirror.clone()).await;
    assert_eq!((r.status, r.code()), (409, "account.mirror_unconfirmed"));
    assert_eq!(
        r.body["message"],
        "Confirm turning on mirror mode: photos deleted in iCloud will then be deleted here too."
    );
    let mut confirmed = mirror.clone();
    confirmed["confirmMirror"] = json!(true);
    let r = w.ann.patch(&path, confirmed).await;
    assert_eq!(r.status, 200, "{}", r.text);
    assert_eq!(r.body["mode"], "mirror");
    let since = r.body["policy"]["mirrorSince"].clone();
    assert!(since.is_string(), "{}", r.text);
    assert_eq!(
        r.body["freeSpace"]["reason"]["code"],
        "free_space.mirror_mode"
    );
    // Changing the days within mirror mode needs no new confirmation.
    let r = w
        .ann
        .patch(
            &path,
            json!({"policy": {"mode": "mirror", "mirrorAfterDays": 0, "trashDays": 10}}),
        )
        .await;
    assert_eq!(r.status, 200, "{}", r.text);
    assert_eq!(
        r.body["policy"]["mirrorSince"], since,
        "the delay keeps mirrorSince"
    );
    // Back to vault mode clears it.
    let r = w
        .ann
        .patch(
            &path,
            json!({"policy": {"mode": "vault", "mirrorAfterDays": 0}}),
        )
        .await;
    assert!(r.body["policy"]["mirrorSince"].is_null(), "{}", r.text);
    // Turned off (administrators only): no syncs, no next run; on again.
    let r = w.ann.patch(&path, json!({"enabled": false})).await;
    assert_eq!((r.status, r.code()), (403, "auth.forbidden"));
    let r = w.ada.patch(&path, json!({"enabled": false})).await;
    assert_eq!(r.body["status"], "disabled", "{}", r.text);
    assert!(r.body["nextRunAt"].is_null());
    let r = w.ann.post_empty(&format!("{path}/sync")).await;
    assert_eq!((r.status, r.code()), (409, "account.disabled"));
    let r = w.ada.patch(&path, json!({"enabled": true})).await;
    assert_eq!(r.body["status"], "ok");
    // Forgetting the stored password.
    let r = w.ann.patch(&path, json!({"savePassword": false})).await;
    assert_eq!(r.body["signIn"]["passwordStored"], false);
    // The layout preview.
    let r = w
        .ann
        .post(
            "/api/v1/accounts/layout-preview",
            json!({"template": "{yyyy}/{album}/{filename}", "backupFolder": "/icloud/ann"}),
        )
        .await;
    assert_eq!(r.status, 200, "{}", r.text);
    let ex: Vec<&str> = r.body["examples"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap())
        .collect();
    assert_eq!(ex.len(), 3);
    assert!(ex[0].starts_with("/icloud/ann/2026/"), "{ex:?}");
    assert!(ex[1].contains("/Summer/IMG_3301.JPG"), "{ex:?}");
    // {account}: the name being typed, else the account's, else "iCloud".
    let preview = |body: Value| {
        let ann = w.ann.clone();
        async move {
            let r = ann.post("/api/v1/accounts/layout-preview", body).await;
            assert_eq!(r.status, 200, "{}", r.text);
            r.body["examples"][0].as_str().unwrap().to_owned()
        }
    };
    let name = w.ann.get(&path).await.body["name"]
        .as_str()
        .unwrap()
        .to_owned();
    let t = "{account}/{filename}";
    assert_eq!(
        preview(json!({"template": t})).await,
        "iCloud/IMG_5012.HEIC"
    );
    assert_eq!(
        preview(json!({"template": t, "accountName": "Ann's phone"})).await,
        "Ann's phone/IMG_5012.HEIC"
    );
    assert_eq!(
        preview(json!({"template": t, "accountId": w.account})).await,
        format!("{name}/IMG_5012.HEIC")
    );
    // Only an account the caller manages.
    let r = w
        .cat
        .post(
            "/api/v1/accounts/layout-preview",
            json!({"template": t, "accountId": w.account}),
        )
        .await;
    assert_eq!(r.status, 404, "{}", r.text);
    let r = w
        .ann
        .post(
            "/api/v1/accounts/layout-preview",
            json!({"template": "{nope}"}),
        )
        .await;
    assert_eq!(r.body["fields"]["template"]["code"], "template.invalid");
}

#[tokio::test]
async fn backup_roots_are_real_folders_and_backups_stay_inside_them() {
    let fake = fake(&[], 0);
    let t = TestServer::with_fake(&fake, |_| {}).await;
    let root = t.setup().await;
    let (ann, _) = t.user(&root, "ann", "user").await;
    let photos = t.photos();
    std::fs::create_dir_all(&photos).unwrap();
    // Mounted folders, apart from the service's data folder.
    let mounts = tempfile::tempdir().unwrap();
    let vol = mounts.path().join("vol");
    std::fs::create_dir_all(vol.join("family/2024")).unwrap();
    std::fs::create_dir_all(vol.join("ann")).unwrap();
    std::fs::create_dir_all(mounts.path().join("other")).unwrap();
    let outside = mounts.path().join("outside");
    std::fs::create_dir_all(&outside).unwrap();
    std::fs::create_dir_all(t.dir.path().join("inside")).unwrap();
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(&outside, mounts.path().join("sneaky")).unwrap();
        // A link on the way into the data folder.
        std::os::unix::fs::symlink(t.dir.path(), mounts.path().join("detour")).unwrap();
    }
    let d = |s: &str| mounts.path().join(s).display().to_string();
    let v = |s: &str| vol.join(s).display().to_string();
    // The roots start as the mounts.
    let r = root.get("/api/v1/settings/roots").await;
    assert_eq!(r.status, 200, "{}", r.text);
    assert_eq!(r.body["items"][0]["path"], photos.display().to_string());
    assert_eq!(r.body["items"][0]["accounts"], json!([]));
    let bad = [
        ("relative/path".to_owned(), "root.not_absolute"),
        (
            format!("{}/../outside", photos.display()),
            "root.not_absolute",
        ),
        ("/".to_owned(), "root.system"),
        ("/etc/ssl".to_owned(), "root.system"),
        ("/var".to_owned(), "root.system"),
        // The service's own data folder, around it, inside it, or there
        // through a link.
        (t.dir.path().display().to_string(), "root.system"),
        (
            t.dir.path().join("inside").display().to_string(),
            "root.system",
        ),
        #[cfg(unix)]
        (format!("{}/inside", d("detour")), "root.system"),
        (d("missing"), "root.missing"),
        #[cfg(unix)]
        (d("sneaky"), "root.missing"),
    ];
    for (path, code) in bad {
        let r = root
            .post("/api/v1/settings/roots", json!({ "path": path }))
            .await;
        assert_eq!(r.status, 422, "{path}: {}", r.text);
        assert_eq!(r.body["fields"]["path"]["code"], code, "{path}: {}", r.text);
    }
    let r = ann
        .post(
            "/api/v1/settings/roots",
            json!({"path": vol.display().to_string()}),
        )
        .await;
    assert_eq!(r.status, 403);
    let r = root
        .post(
            "/api/v1/settings/roots",
            json!({"path": format!("{}/", vol.display())}),
        )
        .await;
    assert_eq!(r.status, 201, "{}", r.text);
    assert_eq!(r.body["path"], vol.display().to_string());
    assert!(r.body["totalBytes"].as_u64().unwrap() > 0);
    // Not inside (or around) a root already allowed.
    let r = root
        .post("/api/v1/settings/roots", json!({ "path": v("family") }))
        .await;
    assert_eq!(
        r.body["fields"]["path"]["code"], "root.overlaps",
        "{}",
        r.text
    );
    assert_eq!(
        r.body["fields"]["path"]["args"]["other"],
        vol.display().to_string()
    );
    let audit = root.get("/api/v1/audit?action=roots.add").await;
    assert_eq!(
        audit.body["items"][0]["message"],
        "{actor} allowed backups under {path}."
    );
    assert_eq!(
        audit.body["items"][0]["args"]["path"],
        vol.display().to_string()
    );
    // The mount goes; the last root stays; an unknown one is not found.
    let del = |p: String| {
        let root = root.clone();
        async move {
            root.delete(&format!("/api/v1/settings/roots?path={}", urlencode(&p)))
                .await
        }
    };
    assert_eq!(del(photos.display().to_string()).await.status, 204);
    let r = del(vol.display().to_string()).await;
    assert_eq!((r.status, r.code()), (409, "root.last"));
    assert_eq!(del(d("nope")).await.status, 404);
    // Folders: the roots, and real folders inside them.
    let r = ann.get("/api/v1/backup-folders").await;
    assert_eq!(r.body["items"].as_array().unwrap().len(), 1, "{}", r.text);
    let r = ann
        .get(&format!("/api/v1/backup-folders?path={}", v("family")))
        .await;
    assert_eq!(r.status, 200, "{}", r.text);
    assert_eq!(r.body["items"][0]["path"], v("family/2024"));
    for (path, code) in [
        (outside.display().to_string(), "backup.outside_roots"),
        (format!("{}/../..", v("family")), "backup.path_invalid"),
        (d("sneaky"), "backup.outside_roots"),
    ] {
        let r = ann
            .get(&format!("/api/v1/backup-folders?path={}", urlencode(&path)))
            .await;
        assert_eq!(r.status, 422, "{path}: {}", r.text);
        assert_eq!(r.body["fields"]["path"]["code"], code, "{path}: {}", r.text);
    }
    // A root accounts back up under stays; the engine takes the new root.
    let account = t
        .catalog
        .writer()
        .unwrap()
        .create_unowned_account(
            &icv_catalog::Actor::system(),
            &icv_catalog::NewAccount {
                display_name: "Ann's",
                apple_id: "ann@example.invalid",
                realm: icv_catalog::Realm::Global,
                folder: icv_catalog::AccountFolder::Photos(&v("ann")),
                layout_template: icv_engine::DEFAULT_TEMPLATE,
                schedule: json!({}),
                filters: json!({}),
                options: json!({}),
                save_password: false,
            },
            1,
        )
        .unwrap();
    assert!(
        t.server()
            .state()
            .engine()
            .config()
            .check_backup_dir(std::path::Path::new(&v("ann")))
            .is_ok()
    );
    let r = root
        .post("/api/v1/settings/roots", json!({ "path": d("other") }))
        .await;
    assert_eq!(r.status, 201, "{}", r.text);
    let r = del(vol.display().to_string()).await;
    assert_eq!((r.status, r.code()), (409, "root.in_use"), "{}", r.text);
    assert_eq!(
        r.body["message"],
        "{count} iCloud account backs up under {path}. Move its backup folder first."
    );
    let r = root.get("/api/v1/settings/roots").await;
    let listed = r.body["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|i| i["path"] == vol.display().to_string())
        .cloned()
        .unwrap();
    assert_eq!(listed["accounts"][0]["id"], account.to_string());
    assert_eq!(listed["accounts"][0]["backupFolder"], v("ann"));
    // Users kept from linking cannot browse.
    root.patch("/api/v1/settings", json!({"usersMayLinkAccounts": false}))
        .await;
    assert_eq!(
        ann.get("/api/v1/backup-folders").await.code(),
        "link.not_allowed"
    );
}

#[tokio::test]
async fn owners_change_and_requiring_two_step_shows_who_is_affected() {
    let w = world(1).await;
    let path = format!("/api/v1/accounts/{}/owner", w.account);
    let bob = w.bob_id.to_string();
    let r = w.ann.put(&path, json!({ "userId": bob })).await;
    assert_eq!(r.status, 403, "only administrators");
    let r = w.ada.put(&path, json!({"userId": "999"})).await;
    assert_eq!(r.body["fields"]["userId"]["code"], "owner.required");
    // The owner before is named by the name people see.
    let r = w
        .ann
        .patch("/api/v1/me", json!({"displayName": "Ann Lin"}))
        .await;
    assert_eq!(r.status, 200, "{}", r.text);
    let r = w.ada.put(&path, json!({ "userId": bob })).await;
    assert_eq!(r.status, 200, "{}", r.text);
    assert_eq!(r.body["owner"]["username"], "bob");
    // The owner before still sees it, as a viewer.
    let names: Vec<&str> = r.body["viewers"]
        .as_array()
        .unwrap()
        .iter()
        .map(|u| u["username"].as_str().unwrap())
        .collect();
    assert_eq!(names, vec!["ann"], "{}", r.text);
    let audit = w
        .root
        .get("/api/v1/audit?action=account.owner_change")
        .await;
    let entry = &audit.body["items"][0];
    assert_eq!(
        entry["message"],
        "{actor} made {target} the owner of an iCloud account; {previous}, the owner before, can still see it as a viewer.",
        "{}",
        audit.text
    );
    assert_eq!(entry["args"]["previous"], "Ann Lin", "{}", audit.text);
    assert_eq!(entry["detail"]["previousOwnerName"], "Ann Lin");
    assert_eq!(entry["detail"]["previousOwnerIsViewer"], true);
    assert!(entry["accountId"].is_string());
    // Not an access grant any more.
    let grants = w.root.get("/api/v1/audit?action=access.grant").await;
    assert!(
        grants.body["items"]
            .as_array()
            .unwrap()
            .iter()
            .all(|e| e["detail"]["role"] != "owner"),
        "{}",
        grants.text
    );
    // Now Ann can be deleted; the history keeps her name.
    let ann_id = my_id(&w.ann).await;
    let r = w.root.delete(&format!("/api/v1/users/{ann_id}")).await;
    assert_eq!(r.status, 204, "{}", r.text);
    let audit = w.root.get("/api/v1/audit?action=user.delete").await;
    assert_eq!(
        audit.body["items"][0]["args"]["target"], "ann",
        "{}",
        audit.text
    );
    // The owner change keeps the name written with it.
    let audit = w
        .root
        .get("/api/v1/audit?action=account.owner_change")
        .await;
    assert_eq!(
        audit.body["items"][0]["args"]["previous"], "Ann Lin",
        "{}",
        audit.text
    );
    let audit = w.root.get("/api/v1/audit?action=user.create").await;
    let texts = audit.text.clone();
    assert!(!texts.contains("#"), "{texts}");
    // Two-step verification: who has none.
    let r = w.root.get("/api/v1/settings/security").await;
    assert_eq!(r.status, 200, "{}", r.text);
    assert_eq!(r.body["userCount"], 4);
    assert_eq!(
        r.body["withoutTotp"].as_array().unwrap().len(),
        4,
        "{}",
        r.text
    );
    assert_eq!(w.bob.get("/api/v1/settings/security").await.status, 403);
    let _ = (&w.fake, &w.cat, w.ada_id, w.cat_id);
}

fn urlencode(s: &str) -> String {
    s.bytes()
        .map(|b| match b {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'/' => {
                (b as char).to_string()
            }
            _ => format!("%{b:02X}"),
        })
        .collect()
}

#[tokio::test]
async fn failures_are_listed_and_retried() {
    let fake = fake(&["ann@example.invalid"], 0);
    let ids = fake.add_photos(0, 3);
    let broken = fake.item(&ids[1]).original;
    fake.fail_file(&broken, Fault::Corrupt);
    let t = TestServer::with_fake(&fake, |_| {}).await;
    let root = t.setup().await;
    let (ada, _) = t.user(&root, "ada", "admin").await;
    let (ann, _) = t.user(&root, "ann", "user").await;
    let account = link_account(&t, &fake, &ann, "ann@example.invalid", PW, json!({})).await;
    let d = settled(&ann, &account, "ok").await;
    assert_eq!(d["itemCount"], 3);
    let r = ann
        .get(&format!("/api/v1/accounts/{account}/failures"))
        .await;
    let items = r.body["items"].as_array().unwrap();
    assert_eq!(items.len(), 1, "{}", r.text);
    assert_eq!(items[0]["stage"], "download");
    assert_eq!(
        items[0]["reason"]["code"], "sync.verify_failed",
        "{}",
        r.text
    );
    let name = items[0]["fileName"].as_str().unwrap().to_owned();
    assert!(name.starts_with("IMG_"));
    // An administrator without a grant (the super administrator too)
    // manages it without file names: the kind, the error code and the time
    // only.
    let stem = name.split('.').next().unwrap();
    for c in [&ada, &root] {
        let r = c.get(&format!("/api/v1/accounts/{account}/failures")).await;
        assert_eq!(r.body["items"][0]["fileName"], "", "{}", r.text);
        assert!(r.body["items"][0]["detail"].is_null());
        assert_eq!(r.body["items"][0]["stage"], "download");
        assert_eq!(r.body["items"][0]["reason"]["code"], "sync.verify_failed");
        assert!(r.body["items"][0]["createdAt"].is_string());
        assert!(!r.text.contains(stem), "{}", r.text);
    }
    // The history shows it.
    let r = ann.get(&format!("/api/v1/accounts/{account}/runs")).await;
    let run = &r.body["items"][0];
    assert_eq!(run["status"], "succeeded");
    assert_eq!(run["counts"]["failed"], 1);
    assert_eq!(run["counts"]["added"], 3);
    assert_eq!(run["cause"], "manual");
    assert_eq!(run["startedBy"]["username"], "ann");
    // Fixed, retried: it goes through.
    fake.clear_file_faults();
    let r = ann
        .post_empty(&format!("/api/v1/accounts/{account}/failures/retry"))
        .await;
    assert_eq!(r.status, 200, "{}", r.text);
    assert_eq!(r.body["queued"], 1);
    settled(&ann, &account, "ok").await;
    let r = ann.get(&format!("/api/v1/accounts/{account}/runs")).await;
    assert_eq!(r.body["items"][0]["cause"], "retry", "{}", r.text);
    let r = ann
        .get(&format!("/api/v1/accounts/{account}/failures"))
        .await;
    assert!(r.body["items"].as_array().unwrap().is_empty(), "{}", r.text);
}

#[tokio::test]
async fn the_vault_in_numbers_follows_who_sees_what() {
    let w = world(4).await;
    // Two photos leave iCloud; they stay here.
    let ids: Vec<String> = w.fake.state.lock().unwrap().items.keys().cloned().collect();
    w.fake.expunge(&ids[0]);
    w.fake.trash(&ids[1]);
    sync_now(&w.ann, &w.account).await;
    settled(&w.ann, &w.account, "ok").await;
    let mine = w.ann.get("/api/v1/vault/summary").await;
    assert_eq!(mine.body["onlyInVaultCount"], 2, "{}", mine.text);
    assert!(mine.body["freedBytes"].as_i64().unwrap() > 0);
    assert_eq!(mine.body["accounts"][0]["access"], "owner");
    // A viewer sees the account's share, but owns nothing.
    let bob = w.bob.get("/api/v1/vault/summary").await;
    assert_eq!(bob.body["onlyInVaultCount"], 0);
    assert_eq!(
        bob.body["accounts"][0]["onlyInVaultCount"], 2,
        "{}",
        bob.text
    );
    // Nothing for others, the super administrator included.
    for c in [&w.cat, &w.ada, &w.root] {
        let r = c.get("/api/v1/vault/summary").await;
        assert!(
            r.body["accounts"].as_array().unwrap().is_empty(),
            "{}",
            r.text
        );
        assert_eq!(r.body["onlyInVaultCount"], 0);
    }
    // The account's page says the same.
    let d = w.ann.get(&format!("/api/v1/accounts/{}", w.account)).await;
    assert_eq!(d.body["vault"]["onlyInVaultCount"], 2);
    assert_eq!(d.body["itemCount"], 4, "they stay in the vault");
}

#[tokio::test]
async fn mirror_mode_holds_large_deletions_for_a_decision() {
    let w = world(6).await;
    let path = format!("/api/v1/accounts/{}", w.account);
    let r = w
        .ann
        .patch(
            &path,
            json!({"policy": {"mode": "mirror", "mirrorAfterDays": 0, "trashDays": 30}, "confirmMirror": true}),
        )
        .await;
    assert_eq!(r.status, 200, "{}", r.text);
    // A guard that trips on few items, for the test.
    let id = icv_catalog::AccountId::new(w.account.parse().unwrap());
    let opts = json!({"mass_deletion": {"enabled": true, "min_items": 2, "fraction": 0.1, "always_at": 1000}});
    w.t.catalog
        .writer()
        .unwrap()
        .update_account(
            &icv_catalog::Actor::system(),
            id,
            &icv_catalog::AccountUpdate {
                options: Some(opts),
                ..Default::default()
            },
            0,
        )
        .unwrap();
    let ids: Vec<String> = w.fake.state.lock().unwrap().items.keys().cloned().collect();
    for i in &ids[..3] {
        w.fake.expunge(i);
    }
    sync_now(&w.ann, &w.account).await;
    settled(&w.ann, &w.account, "ok").await;
    let d = w.ann.get(&path).await;
    assert_eq!(d.body["held"]["count"], 3, "{}", d.text);
    assert_eq!(d.body["heldCount"], 3);
    let att = w.ann.get("/api/v1/attention").await;
    assert_eq!(att.body["held"][0]["id"], w.account);
    let n = w.ann.get("/api/v1/notifications").await;
    assert!(n.text.contains("account.deletions_held"), "{}", n.text);
    // Only those who see the photos list them.
    assert_eq!(w.ada.get(&format!("{path}/held/items")).await.status, 403);
    let r = w.ann.get(&format!("{path}/held/items")).await;
    assert_eq!(r.body["items"].as_array().unwrap().len(), 3, "{}", r.text);
    // Kept for good: nothing goes to the trash.
    let r = w.ann.post_empty(&format!("{path}/held/keep")).await;
    assert_eq!(r.status, 200, "{}", r.text);
    assert!(r.body["held"].is_null());
    let r = w.ann.post_empty(&format!("{path}/held/confirm")).await;
    assert_eq!((r.status, r.code()), (409, "account.nothing_held"));
    let _ = (w.bob_id, w.cat_id);
}

#[tokio::test]
async fn the_scheduler_says_what_runs_when() {
    let w = world(1).await;
    let r = w.ada.get("/api/v1/sync/schedule").await;
    assert_eq!(r.status, 200, "{}", r.text);
    let item = &r.body["items"][0];
    assert_eq!(item["accountId"], w.account);
    assert!(item["nextRunAt"].is_string(), "{}", r.text);
    assert_eq!(item["running"], false);
    assert_eq!(w.ann.get("/api/v1/sync/schedule").await.status, 403);
    let d: Value = w
        .ann
        .get(&format!("/api/v1/accounts/{}", w.account))
        .await
        .body;
    assert!(d["nextRunAt"].is_string());
}

#[tokio::test]
async fn accounts_added_from_the_command_line_belong_to_the_super_administrator() {
    let fake = fake(&[], 0);
    let t = TestServer::with_fake(&fake, |_| {}).await;
    let added = |name: &str| {
        let folder = t.photos().join(name).display().to_string();
        t.catalog
            .writer()
            .unwrap()
            .create_unowned_account(
                &icv_catalog::Actor::system(),
                &icv_catalog::NewAccount {
                    display_name: name,
                    apple_id: &format!("{name}@example.invalid"),
                    realm: icv_catalog::Realm::Global,
                    folder: icv_catalog::AccountFolder::Photos(&folder),
                    layout_template: icv_engine::DEFAULT_TEMPLATE,
                    schedule: json!({}),
                    filters: json!({}),
                    options: json!({}),
                    save_password: false,
                },
                1,
            )
            .unwrap()
    };
    // Before setup: added, nobody to own it yet. A problem with it then
    // (as a sync's) has nobody to tell...
    let first = added("first");
    let told = t
        .catalog
        .writer()
        .unwrap()
        .notify_account(
            first,
            "sync.failed",
            "error",
            &json!({"title": "{account} could not sync", "body": "Check the backup folder.", "args": {}}),
            2,
        )
        .unwrap();
    assert_eq!(told, 0);
    let root = t.setup().await;
    let r = root.get(&format!("/api/v1/accounts/{first}")).await;
    assert_eq!(r.body["owner"]["username"], "root", "{}", r.text);
    // Its session came from the host: never verified with a code here.
    assert!(r.body["signIn"]["lastVerifiedAt"].is_null(), "{}", r.text);
    let list = root.get("/api/v1/accounts").await;
    assert!(
        list.body["items"][0]["lastVerifiedAt"].is_null(),
        "{}",
        list.text
    );
    // ...so the super administrator hears of it once setup made them.
    let n = root.get("/api/v1/notifications").await;
    let items = n.body["items"].as_array().unwrap();
    assert_eq!(
        items.iter().filter(|i| i["code"] == "sync.failed").count(),
        1,
        "{}",
        n.text
    );
    assert_eq!(items[0]["account"]["id"], first.to_string());
    // After setup: owned when the server starts again.
    let second = added("second");
    let mut t = t;
    t.stop().await;
    let t = t.restart(&fake, |_| {}).await;
    let root = t.client();
    root.sign_in("root", ROOT_PASSWORD).await;
    let r = root.get(&format!("/api/v1/accounts/{second}")).await;
    assert_eq!(r.body["owner"]["username"], "root", "{}", r.text);
    assert_eq!(r.body["access"], "owner");
}

#[tokio::test]
async fn the_overview_shows_storage_and_recent_activity_to_administrators() {
    let w = world(2).await;
    for path in ["/api/v1/storage", "/api/v1/activity"] {
        assert_eq!(w.ann.get(path).await.status, 403, "{path}");
    }
    let r = w.ada.get("/api/v1/storage").await;
    assert_eq!(r.status, 200, "{}", r.text);
    let root = &r.body["roots"][0];
    assert_eq!(root["path"], w.t.photos().display().to_string());
    assert!(root["totalBytes"].as_u64().unwrap() >= root["freeBytes"].as_u64().unwrap());
    assert_eq!(root["accounts"][0]["id"], w.account);
    assert!(root["accounts"][0]["usedBytes"].as_i64().unwrap() > 0);
    assert_eq!(root["accounts"][0]["disabled"], false);
    assert!(r.body["cache"]["path"].is_string());
    let r = w.ada.get("/api/v1/activity?limit=10").await;
    assert_eq!(r.status, 200, "{}", r.text);
    let items = r.body["items"].as_array().unwrap();
    let done = items
        .iter()
        .find(|i| i["message"] == "{account} finished syncing: {added} added, {updated} updated")
        .unwrap_or_else(|| panic!("{}", r.text));
    assert_eq!(done["tone"], "ok");
    assert_eq!(done["args"]["added"], 2);
    assert_eq!(done["accountId"], w.account);
    let viewer = items
        .iter()
        .find(|i| i["message"] == "{actor} made {target} a viewer of {account}")
        .unwrap_or_else(|| panic!("{}", r.text));
    assert_eq!(viewer["args"]["target"], "bob");
    assert_eq!(viewer["tone"], "neutral");
    let _ = (
        &w.fake, &w.root, &w.bob, &w.cat, w.ada_id, w.bob_id, w.cat_id,
    );
}

#[tokio::test]
async fn a_turned_off_account_is_not_scheduled_until_turned_on() {
    let fake = fake(&["ann@example.invalid"], 1);
    let t = TestServer::with_fake(&fake, |_| {}).await;
    let root = t.setup().await;
    let (ann, _) = t.user(&root, "ann", "user").await;
    let off = json!({"enabled": false, "everyMinutes": 15, "cron": null, "windows": []});
    let account = link_account(
        &t,
        &fake,
        &ann,
        "ann@example.invalid",
        PW,
        json!({"firstRun": "none", "schedule": off}),
    )
    .await;
    let path = format!("/api/v1/accounts/{account}");
    let r = root.patch(&path, json!({"enabled": false})).await;
    assert_eq!(r.body["status"], "disabled", "{}", r.text);
    // Due at once (it never ran), but turned off: nothing runs.
    let on = json!({"enabled": true, "everyMinutes": 15, "cron": null, "windows": []});
    let r = ann.patch(&path, json!({ "schedule": on })).await;
    assert_eq!(r.status, 200, "{}", r.text);
    assert!(r.body["nextRunAt"].is_null());
    tokio::time::sleep(Duration::from_millis(1500)).await;
    let runs = ann.get(&format!("{path}/runs")).await;
    assert!(
        runs.body["items"].as_array().unwrap().is_empty(),
        "{}",
        runs.text
    );
    // On again: back as it was, and the schedule runs it.
    let r = root.patch(&path, json!({"enabled": true})).await;
    assert_eq!(r.body["status"], "new", "{}", r.text);
    settled(&ann, &account, "ok").await;
    let runs = ann.get(&format!("{path}/runs")).await;
    assert_eq!(runs.body["items"][0]["cause"], "schedule", "{}", runs.text);
}

#[tokio::test]
async fn a_user_who_owns_accounts_cannot_be_deleted() {
    let w = world(1).await;
    let ann_id = my_id(&w.ann).await;
    let r = w.root.delete(&format!("/api/v1/users/{ann_id}")).await;
    assert_eq!(
        (r.status, r.code()),
        (409, "user.owns_accounts"),
        "{}",
        r.text
    );
    assert_eq!(
        r.body["message"],
        "This user owns {count} iCloud account. Give it another owner or remove it first, or disable the user instead."
    );
    assert_eq!(r.body["args"]["count"], 1);
    // A viewer can be; the account just loses that viewer.
    let r = w.root.delete(&format!("/api/v1/users/{}", w.bob_id)).await;
    assert_eq!(r.status, 204, "{}", r.text);
    let r = w.ann.get(&format!("/api/v1/accounts/{}", w.account)).await;
    assert_eq!(r.body["viewers"], json!([]), "{}", r.text);
}
