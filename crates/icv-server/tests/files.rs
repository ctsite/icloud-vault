//! Files (the backup of iCloud Drive) end to end against the fake iCloud:
//! turning it on, the first sync, later changes in iCloud (added, edited,
//! renamed, moved, deleted, Recently Deleted and back), and the website's
//! API over it: browsing, details, contents and ranges, previews, text,
//! archives, search, removing from the vault, the trash, what left iCloud.
//! And that nobody without the files of an account reaches them: a viewer
//! of the photos only, an administrator without a grant, another owner, a
//! token without `drive:read`.

mod common;

use std::collections::HashMap;

use common::*;
use icv_testkit::drive::SampleDrive;
use icv_testkit::{AppleAccount, Fake};
use reqwest::Method;
use serde_json::{Value, json};

const PW: &str = "apple password 1";

struct World {
    fake: Fake,
    sample: SampleDrive,
    t: TestServer,
    root: Client,
    ann: Client,
    /// Views Ann's photos only.
    bob: Client,
    bob_id: i64,
    /// Views Ann's photos and files.
    cat: Client,
    /// An administrator without a grant.
    ada: Client,
    /// Owns an account of her own, with files.
    dee: Client,
    a: String,
    files_dir: std::path::PathBuf,
}

async fn token(root: &Client, scopes: &[&str], account: &str) -> String {
    let r = root
        .post(
            "/api/v1/tokens",
            json!({"name": format!("t-{}", scopes.join("-")), "scopes": scopes, "accounts": [account]}),
        )
        .await;
    assert_eq!(r.status, 201, "{}", r.text);
    r.body["secret"].as_str().unwrap().to_owned()
}

async fn bearer(c: &Client, token: &str, path: &str) -> Resp {
    c.raw(c.request(Method::GET, path).bearer_auth(token)).await
}

async fn fetch(
    c: &Client,
    path: &str,
    headers: &[(&str, &str)],
) -> (u16, reqwest::header::HeaderMap, Vec<u8>) {
    let mut req = c.request(Method::GET, path);
    for (k, v) in headers {
        req = req.header(*k, *v);
    }
    let res = req.send().await.unwrap();
    let status = res.status().as_u16();
    let h = res.headers().clone();
    (status, h, res.bytes().await.unwrap().to_vec())
}

/// The items of a folder by name.
async fn folder(c: &Client, id: &str) -> HashMap<String, Value> {
    let r = c.get(&format!("/api/v1/files/folders/{id}")).await;
    assert_eq!(r.status, 200, "{}", r.text);
    r.body["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| (i["name"].as_str().unwrap().to_owned(), i.clone()))
        .collect()
}

async fn root_id(c: &Client, account: &str) -> String {
    let r = c.get("/api/v1/files/locations").await;
    assert_eq!(r.status, 200, "{}", r.text);
    r.body["drives"]
        .as_array()
        .unwrap()
        .iter()
        .find(|d| d["accountId"] == account)
        .and_then(|d| d["rootId"].as_str())
        .unwrap_or_else(|| panic!("no drive of {account}: {}", r.text))
        .to_owned()
}

async fn sync_and_settle(c: &Client, account: &str) {
    sync_now(c, account).await;
    settled(c, account, "ok").await;
}

async fn world() -> World {
    let fake = Fake::start();
    let sample = fake.drive_sample();
    fake.add_apple_account(AppleAccount::new("ann@example.invalid", PW));
    fake.add_apple_account(AppleAccount::new("dee@example.invalid", PW));
    let t = TestServer::with_fake(&fake, |_| {}).await;
    let root = t.setup().await;
    let (ann, _) = t.user(&root, "ann", "user").await;
    let (bob, bob_id) = t.user(&root, "bob", "user").await;
    let (cat, cat_id) = t.user(&root, "cat", "user").await;
    let (ada, _) = t.user(&root, "ada", "admin").await;
    let (dee, _) = t.user(&root, "dee", "user").await;
    let a = link_account(
        &t,
        &fake,
        &ann,
        "ann@example.invalid",
        PW,
        json!({"firstRun": "none"}),
    )
    .await;
    let d = link_account(
        &t,
        &fake,
        &dee,
        "dee@example.invalid",
        PW,
        json!({"firstRun": "none"}),
    )
    .await;
    // Bob sees the photos only; Cat the files too.
    let r = ann
        .put(&format!("/api/v1/accounts/{a}/viewers/{bob_id}"), json!({}))
        .await;
    assert_eq!(r.status, 200, "{}", r.text);
    let r = ann
        .put(
            &format!("/api/v1/accounts/{a}/viewers/{cat_id}"),
            json!({"files": true}),
        )
        .await;
    assert_eq!(r.status, 200, "{}", r.text);
    assert_eq!(r.body["fileViewers"], json!([cat_id.to_string()]));

    // Before turning it on: the settings and what iCloud has.
    let r = ann.get(&format!("/api/v1/accounts/{a}/files")).await;
    assert_eq!(r.status, 200, "{}", r.text);
    assert_eq!(r.body["enabled"], false);
    assert_eq!(r.body["state"], "off");
    let default_folder = r.body["defaultFolder"].as_str().unwrap().to_owned();
    // The account folder's files/, fixed.
    assert!(default_folder.ends_with("/ann/files"), "{default_folder}");
    assert_eq!(r.body["folder"], default_folder.as_str());
    assert_eq!(r.body["folderFixed"], true);
    let r = ann
        .get(&format!("/api/v1/accounts/{a}/files/estimate"))
        .await;
    assert_eq!(r.status, 200, "{}", r.text);
    let names: Vec<&str> = r.body["folders"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| f["name"].as_str().unwrap())
        .collect();
    assert_eq!(
        names,
        ["Documents", "Empty", "Numbers", "Pages"],
        "{}",
        r.text
    );
    assert_eq!(r.body["looseFiles"]["count"], 2);
    assert!(
        r.body["folders"][0]["items"].as_i64().unwrap() >= 7,
        "{}",
        r.text
    );
    // Viewers cannot ask; others do not see the account.
    assert_eq!(
        cat.get(&format!("/api/v1/accounts/{a}/files/estimate"))
            .await
            .status,
        403
    );
    assert_eq!(
        dee.get(&format!("/api/v1/accounts/{a}/files")).await.status,
        404
    );

    // Turn it on (another folder is refused: the account folder's is
    // fixed) and sync.
    let r = ann
        .put(
            &format!("/api/v1/accounts/{a}/files"),
            json!({"enabled": true, "folder": "/etc/ann-files"}),
        )
        .await;
    assert_eq!(r.status, 422, "{}", r.text);
    assert_eq!(r.body["fields"]["folder"]["code"], "files.folder_fixed");
    let r = ann
        .put(
            &format!("/api/v1/accounts/{a}/files"),
            json!({"enabled": true, "folder": default_folder, "startSync": true}),
        )
        .await;
    assert_eq!(r.status, 200, "{}", r.text);
    assert_eq!(r.body["enabled"], true);
    settled(&ann, &a, "ok").await;
    // The folder is set once.
    let r = ann
        .put(
            &format!("/api/v1/accounts/{a}/files"),
            json!({"enabled": true, "folder": format!("{default_folder}2")}),
        )
        .await;
    assert_eq!(
        r.body["fields"]["folder"]["code"], "files.folder_fixed",
        "{}",
        r.text
    );
    // Dee backs up her drive too (the fake has one drive for both).
    let r = dee
        .put(
            &format!("/api/v1/accounts/{d}/files"),
            json!({"enabled": true, "startSync": true}),
        )
        .await;
    assert_eq!(r.status, 200, "{}", r.text);
    settled(&dee, &d, "ok").await;
    // Ann shares her photos and files with the super administrator, who
    // makes the tokens below (only for what they see).
    let root_user = my_id(&root).await;
    let r = ann
        .put(
            &format!("/api/v1/accounts/{a}/viewers/{root_user}"),
            json!({"files": true}),
        )
        .await;
    assert_eq!(r.status, 200, "{}", r.text);
    World {
        fake,
        sample,
        t,
        root,
        ann,
        bob,
        bob_id,
        cat,
        ada,
        dee,
        a,
        files_dir: default_folder.into(),
    }
}

#[tokio::test]
async fn the_drive_is_backed_up_browsed_and_downloaded() {
    let w = world().await;
    let (ann, a) = (&w.ann, &w.a);
    let r = ann.get(&format!("/api/v1/accounts/{a}/files")).await;
    assert_eq!(r.body["state"], "ok", "{}", r.text);
    assert_eq!(r.body["figures"]["files"], w.sample.files.len());
    let acc = ann.get(&format!("/api/v1/accounts/{a}")).await;
    assert_eq!(
        acc.body["files"]["fileCount"],
        w.sample.files.len(),
        "{}",
        acc.text
    );
    // On the NAS as in iCloud Drive.
    for p in [
        "Documents/Report.pdf",
        "Documents/Trips/Lisbon 2024/Clip.mov",
        "Pages/Letter.pages",
        "README",
    ] {
        assert!(w.files_dir.join(p).is_file(), "{p}");
    }

    let root = root_id(ann, a).await;
    let top = folder(ann, &root).await;
    let page = ann.get(&format!("/api/v1/files/folders/{root}")).await;
    let order: Vec<&str> = page.body["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["name"].as_str().unwrap())
        .collect();
    assert_eq!(
        order,
        [
            "Documents",
            "Empty",
            "Numbers",
            "Pages",
            "Archive.zip",
            "README"
        ]
    );
    assert_eq!(top["Pages"]["appFolder"], true);
    assert_eq!(top["Documents"]["itemCount"], 4);
    let docs = top["Documents"]["id"].as_str().unwrap().to_owned();
    let inside = folder(ann, &docs).await;
    let report = inside["Report.pdf"].clone();
    assert_eq!(report["state"], "verified");
    assert_eq!(report["preview"], "pdf");
    assert_eq!(report["contentType"], "application/pdf");
    assert_eq!(report["inIcloud"], true);
    let rid = report["id"].as_str().unwrap();

    // Details.
    let d = ann.get(&format!("/api/v1/files/items/{rid}")).await;
    assert_eq!(d.status, 200, "{}", d.text);
    assert_eq!(d.body["path"][0]["name"], "ann's iCloud");
    assert_eq!(d.body["path"][1]["name"], "Documents");
    assert_eq!(d.body["checksum"], "matched");
    assert_eq!(d.body["icloudState"], "present");
    assert!(
        d.body["backupPath"]
            .as_str()
            .unwrap()
            .ends_with("/ann/files/Documents/Report.pdf")
    );
    assert_eq!(d.body["canRemove"], true);

    // Content, ranges, inline view, text.
    let want = w.fake.drive_content(&w.sample.files[0]);
    let content = d.body["contentUrl"].as_str().unwrap();
    let (s, h, bytes) = fetch(ann, content, &[]).await;
    assert_eq!(s, 200);
    assert_eq!(bytes, want);
    assert!(
        h["content-disposition"]
            .to_str()
            .unwrap()
            .starts_with("attachment")
    );
    assert_eq!(h["x-content-type-options"], "nosniff");
    let (s, h, bytes) = fetch(ann, content, &[("range", "bytes=10-19")]).await;
    assert_eq!(s, 206);
    assert_eq!(bytes, &want[10..20]);
    assert_eq!(h["content-range"], format!("bytes 10-19/{}", want.len()));
    let (s, h, _) = fetch(ann, d.body["viewUrl"].as_str().unwrap(), &[]).await;
    assert_eq!(s, 200);
    assert_eq!(h["content-type"], "application/pdf");
    assert!(h.get("content-disposition").is_none());
    let notes = inside["Notes.txt"]["id"].as_str().unwrap();
    let t = ann.get(&format!("/api/v1/files/items/{notes}/text")).await;
    assert_eq!(t.status, 200, "{}", t.text);
    assert_eq!(t.body["text"], "Things to pack:\n- passport\n");
    assert_eq!(t.body["truncated"], false);
    let v = ann.get(&format!("/api/v1/files/items/{notes}/view")).await;
    assert_eq!((v.status, v.code()), (409, "files.no_preview"));
    let empty = inside["Empty.txt"].clone();
    assert_eq!(empty["state"], "verified");
    assert_eq!(empty["size"], 0);

    // Search.
    let s = ann.get("/api/v1/files/search?q=report").await;
    assert_eq!(s.body["total"], 1, "{}", s.text);
    let s = ann.get("/api/v1/files/search?q=lisbon").await;
    assert!(
        s.body["total"].as_i64().unwrap() >= 4,
        "names in the folder: {}",
        s.text
    );
    let sug = ann
        .get("/api/v1/search/suggestions?q=itin&scope=files")
        .await;
    assert_eq!(
        sug.body["files"][0]["name"], "Itinerary.csv",
        "{}",
        sug.text
    );
    assert_eq!(sug.body["albums"], json!([]));

    // An archive of the folder keeps its structure.
    let e = ann
        .post("/api/v1/files/zip/estimate", json!({"ids": [docs]}))
        .await;
    assert_eq!(e.status, 200, "{}", e.text);
    assert_eq!(e.body["files"], 7);
    assert_eq!(e.body["confirmRequired"], false);
    let z = ann.post("/api/v1/files/zip", json!({"ids": [docs]})).await;
    assert_eq!(z.status, 201, "{}", z.text);
    assert_eq!(z.body["filename"], "Documents.zip");
    let (s, _, zip) = fetch(ann, z.body["url"].as_str().unwrap(), &[]).await;
    assert_eq!(s, 200);
    let entries = icv_server::zip::read_archive(&zip).unwrap();
    let names: Vec<&str> = entries.iter().map(|(n, _)| n.as_str()).collect();
    assert!(names.contains(&"Documents/Report.pdf"), "{names:?}");
    assert!(
        names.contains(&"Documents/Trips/Lisbon 2024/Clip.mov"),
        "{names:?}"
    );
    let pdf = entries
        .iter()
        .find(|(n, _)| n == "Documents/Report.pdf")
        .unwrap();
    assert_eq!(pdf.1, want);
    // Someone else's ticket is nobody's.
    let (s, _, _) = fetch(&w.cat, z.body["url"].as_str().unwrap(), &[]).await;
    assert_eq!(s, 404);

    // Events for integrations with drive:read.
    let tok = token(&w.root, &["drive:read"], a).await;
    let ev = bearer(ann, &tok, "/api/v1/integrations/events?limit=1000").await;
    assert_eq!(ev.status, 200, "{}", ev.text);
    let added: Vec<&Value> = ev.body["items"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| e["type"] == "file.added")
        .collect();
    assert_eq!(added.len(), w.sample.files.len(), "{}", ev.text);
    assert!(
        added[0]["data"]["file"]["contentUrl"]
            .as_str()
            .unwrap()
            .ends_with("/content")
    );
    let r = bearer(ann, &tok, &format!("/api/v1/files/items/{rid}")).await;
    assert_eq!(r.status, 200, "{}", r.text);
    let _ = (&w.t, &w.dee);
}

#[tokio::test]
async fn nobody_without_the_files_reaches_them() {
    let w = world().await;
    let a = &w.a;
    let root = root_id(&w.ann, a).await;
    let docs = folder(&w.ann, &root).await["Documents"]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let report = folder(&w.ann, &docs).await["Report.pdf"]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let notes_id = folder(&w.ann, &docs).await["Notes.txt"]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let gets = [
        format!("/api/v1/files/folders/{root}"),
        format!("/api/v1/files/folders/{docs}"),
        format!("/api/v1/files/items/{report}"),
        format!("/api/v1/files/items/{report}/content"),
        format!("/api/v1/files/items/{report}/view"),
        format!("/api/v1/files/items/{report}/thumb"),
        format!("/api/v1/files/items/{notes_id}/text"),
        format!("/api/v1/files/items/{report}/versions/1"),
    ];
    // Something in Ann's trash and something that left iCloud, so the
    // lists below have rows of her account to keep from others.
    let r = w
        .ann
        .post("/api/v1/files/remove", json!({"ids": [notes_id]}))
        .await;
    assert_eq!(r.body["removed"], 1, "{}", r.text);
    w.fake.drive_delete(&w.sample.files[7]);
    sync_and_settle(&w.ann, a).await;
    let mine = |v: &Value| {
        v["items"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|i| i["accountId"] == *a)
            .count()
    };
    assert_eq!(mine(&w.ann.get("/api/v1/files/trash").await.body), 1);
    assert_eq!(mine(&w.ann.get("/api/v1/files/left-icloud").await.body), 1);
    // Bob views Ann's photos, not her files; Ada administers without a
    // grant; Dee owns another account.
    for (who, c) in [("bob", &w.bob), ("ada", &w.ada), ("dee", &w.dee)] {
        for p in &gets {
            let r = c.get(p).await;
            assert_eq!(
                (r.status, r.code()),
                (404, "not_found"),
                "{who} {p}: {}",
                r.text
            );
        }
        let l = c.get("/api/v1/files/locations").await;
        assert!(
            l.body["drives"]
                .as_array()
                .unwrap()
                .iter()
                .all(|d| d["accountId"] != *a),
            "{who}: {}",
            l.text
        );
        let s = c.get("/api/v1/files/search?q=report").await;
        assert!(
            s.body["items"]
                .as_array()
                .unwrap()
                .iter()
                .all(|i| i["accountId"] != *a),
            "{who}: {}",
            s.text
        );
        let s = c.get("/api/v1/search/suggestions?q=report").await;
        assert!(
            s.body["files"]
                .as_array()
                .unwrap()
                .iter()
                .all(|i| i["accountId"] != *a),
            "{who}: {}",
            s.text
        );
        for (path, body) in [
            ("/api/v1/files/zip/estimate", json!({"ids": [docs]})),
            ("/api/v1/files/zip", json!({"ids": [report]})),
            ("/api/v1/files/remove/preview", json!({"ids": [docs]})),
            ("/api/v1/files/remove", json!({"ids": [report]})),
            ("/api/v1/files/trash/restore", json!({"ids": [report]})),
            ("/api/v1/files/trash/purge", json!({"ids": [report]})),
        ] {
            let r = c.post(path, body).await;
            assert_eq!(
                (r.status, r.code()),
                (404, "not_found"),
                "{who} {path}: {}",
                r.text
            );
        }
        let t = c.get("/api/v1/files/trash").await;
        assert_eq!(t.status, 200, "{who}: {}", t.text);
        assert_eq!(mine(&t.body), 0, "{who}: {}", t.text);
        let t = c.get(&format!("/api/v1/files/trash?accounts={a}")).await;
        assert_eq!(mine(&t.body), 0, "{who}: {}", t.text);
        let l = c.get("/api/v1/files/left-icloud").await;
        assert_eq!(l.status, 200, "{who}: {}", l.text);
        assert_eq!(mine(&l.body), 0, "{who}: {}", l.text);
        let e = c
            .post("/api/v1/files/trash/empty", json!({"accounts": [a]}))
            .await;
        assert_eq!(
            (e.status, e.code()),
            (404, "not_found"),
            "{who}: {}",
            e.text
        );
        let loc = c.get("/api/v1/files/locations").await;
        assert!(
            loc.body["drives"]
                .as_array()
                .unwrap()
                .iter()
                .all(|d| d["accountId"] != *a),
            "{who}: {}",
            loc.text
        );
        let acc = c.get(&format!("/api/v1/accounts/{a}")).await;
        if acc.status == 200 {
            assert!(acc.body["files"].is_null(), "{who}: {}", acc.text);
        }
    }
    // Ada manages the account: the estimate's totals, not its folders'
    // names; choosing folders needs the files.
    let mine_est = w
        .ann
        .get(&format!("/api/v1/accounts/{a}/files/estimate"))
        .await;
    let ada_est = w
        .ada
        .get(&format!("/api/v1/accounts/{a}/files/estimate"))
        .await;
    assert_eq!(ada_est.status, 200, "{}", ada_est.text);
    assert_eq!(ada_est.body["foldersHidden"], true);
    assert_eq!(ada_est.body["folders"], json!([]));
    assert_eq!(ada_est.body["total"], mine_est.body["total"]);
    assert_eq!(mine_est.body["foldersHidden"], false);
    let r = w
        .ada
        .put(
            &format!("/api/v1/accounts/{a}/files"),
            json!({"enabled": true, "selection": {"folders": [], "newFolders": true,
                   "exclude": [], "maxFileBytes": null}}),
        )
        .await;
    assert_eq!((r.status, r.code()), (403, "auth.forbidden"), "{}", r.text);
    // Ann chooses a folder; Ada may still change the rest, leaving the
    // folders out or sending them as they are, but not change them.
    let key = mine_est.body["folders"][0]["key"].clone();
    let selection = |folders: Option<Value>, exclude: &str| {
        let mut sel = json!({"newFolders": false, "exclude": [exclude], "maxFileBytes": null});
        if let Some(f) = folders {
            sel["folders"] = f;
        }
        json!({"enabled": true, "selection": sel})
    };
    let path = format!("/api/v1/accounts/{a}/files");
    let r = w
        .ann
        .put(&path, selection(Some(json!([key])), "*.tmp"))
        .await;
    assert_eq!(r.status, 200, "{}", r.text);
    assert_eq!(r.body["selection"]["folders"], json!([key]));
    let r = w.ada.put(&path, selection(None, "*.bak")).await;
    assert_eq!(r.status, 200, "{}", r.text);
    assert_eq!(r.body["selection"]["folders"], json!([key]));
    assert_eq!(r.body["selection"]["exclude"], json!(["*.bak"]));
    let r = w
        .ada
        .put(&path, selection(Some(json!([key])), "*.old"))
        .await;
    assert_eq!(r.status, 200, "{}", r.text);
    assert_eq!(r.body["selection"]["folders"], json!([key]));
    for other in [Value::Null, json!([])] {
        let r = w.ada.put(&path, selection(Some(other), "*.old")).await;
        assert_eq!((r.status, r.code()), (403, "auth.forbidden"), "{}", r.text);
    }
    let r = w.ann.put(&path, selection(Some(Value::Null), "")).await;
    assert_eq!(r.status, 422, "an empty pattern: {}", r.text);
    let r = w
        .ann
        .put(
            &path,
            json!({"enabled": true, "selection": {"folders": null, "newFolders": true,
                   "exclude": [], "maxFileBytes": null}}),
        )
        .await;
    assert_eq!(r.status, 200, "{}", r.text);
    assert_eq!(r.body["selection"]["folders"], Value::Null);
    // Bob sees the account (its photos) but not its files' settings.
    assert_eq!(
        w.bob
            .get(&format!("/api/v1/accounts/{a}/files"))
            .await
            .status,
        404
    );
    // Cat (files too) reads, but may not remove.
    assert_eq!(
        w.cat
            .get(&format!("/api/v1/files/items/{report}"))
            .await
            .status,
        200
    );
    let r = w
        .cat
        .post("/api/v1/files/remove", json!({"ids": [report]}))
        .await;
    assert_eq!((r.status, r.code()), (403, "files.remove_forbidden"));
    // Bob is given the files, then they are taken away again.
    let r = w
        .ann
        .put(
            &format!("/api/v1/accounts/{a}/viewers/{}", w.bob_id),
            json!({"files": true}),
        )
        .await;
    assert_eq!(r.status, 200);
    assert_eq!(
        w.bob
            .get(&format!("/api/v1/files/items/{report}"))
            .await
            .status,
        200
    );
    w.ann
        .put(
            &format!("/api/v1/accounts/{a}/viewers/{}", w.bob_id),
            json!({"files": false}),
        )
        .await;
    assert_eq!(
        w.bob
            .get(&format!("/api/v1/files/items/{report}"))
            .await
            .status,
        404
    );
    // Tokens: without drive:read, refused; with it, its accounts only.
    let photos = token(&w.root, &["catalog:read", "files:read"], a).await;
    for p in [
        "/api/v1/files/locations",
        "/api/v1/files/trash",
        "/api/v1/files/left-icloud",
        "/api/v1/files/search?q=report",
    ] {
        let r = bearer(&w.ann, &photos, p).await;
        assert_eq!(
            (r.status, r.code()),
            (403, "auth.forbidden"),
            "{p}: {}",
            r.text
        );
    }
    let r = bearer(&w.ann, &photos, &format!("/api/v1/files/items/{report}")).await;
    assert_eq!(r.status, 403, "{}", r.text);
    let s = bearer(&w.ann, &photos, "/api/v1/search/suggestions?q=report").await;
    assert_eq!(s.body["files"], json!([]), "{}", s.text);
    let ev = bearer(&w.ann, &photos, "/api/v1/integrations/events?limit=1000").await;
    assert!(
        ev.body["items"]
            .as_array()
            .unwrap()
            .iter()
            .all(|e| !e["type"].as_str().unwrap().starts_with("file.")),
        "{}",
        ev.text
    );
    let drive = token(&w.root, &["drive:read"], a).await;
    let r = bearer(
        &w.ann,
        &drive,
        &format!("/api/v1/files/items/{report}/content"),
    )
    .await;
    assert_eq!(r.status, 200);
    let r = bearer(&w.ann, &drive, "/api/v1/library/assets").await;
    assert_eq!(r.status, 403, "drive:read reaches no photo: {}", r.text);
    // Removing is for web sessions.
    let r = w
        .ann
        .raw(
            w.ann
                .request(Method::POST, "/api/v1/files/remove")
                .bearer_auth(&drive)
                .json(&json!({"ids": [report]})),
        )
        .await;
    assert_eq!(r.status, 403, "{}", r.text);
}

#[tokio::test]
async fn icloud_changes_follow_and_the_vault_keeps_and_clears() {
    let w = world().await;
    let (ann, a, f) = (&w.ann, &w.a, &w.fake);
    let s = &w.sample;
    let (report, notes, archive, readme) = (&s.files[0], &s.files[1], &s.files[7], &s.files[8]);
    let (documents, trips) = (&s.folders[0], &s.folders[1]);
    let new_file = f.drive_file(documents, "New", Some("txt"), b"fresh\n".to_vec());
    f.drive_rename(report, "Annual report");
    f.drive_move(readme, documents);
    f.drive_edit(notes, b"Things to pack:\n- passport\n- charger\n".to_vec());
    f.drive_delete(archive);
    f.drive_trash(trips);
    sync_and_settle(ann, a).await;

    let root = root_id(ann, a).await;
    let top = folder(ann, &root).await;
    // Deleted in iCloud: still here, only in the vault.
    assert_eq!(top["Archive.zip"]["inIcloud"], false);
    assert!(!top.contains_key("README"));
    let docs = top["Documents"]["id"].as_str().unwrap().to_owned();
    let inside = folder(ann, &docs).await;
    assert!(
        inside.contains_key("Annual report.pdf"),
        "{:?}",
        inside.keys()
    );
    assert!(inside.contains_key("README"));
    assert!(inside.contains_key("New.txt"));
    assert_eq!(inside["Trips"]["inIcloud"], false);
    assert!(w.files_dir.join("Documents/Annual report.pdf").is_file());
    assert!(!w.files_dir.join("Documents/Report.pdf").exists());
    // The edit: the new content, the one before kept 30 days.
    let nid = inside["Notes.txt"]["id"].as_str().unwrap().to_owned();
    let t = ann.get(&format!("/api/v1/files/items/{nid}/text")).await;
    assert_eq!(t.body["text"], "Things to pack:\n- passport\n- charger\n");
    let d = ann.get(&format!("/api/v1/files/items/{nid}")).await;
    assert_eq!(
        d.body["versions"].as_array().unwrap().len(),
        1,
        "{}",
        d.text
    );
    let (st, _, old) = fetch(ann, d.body["versions"][0]["url"].as_str().unwrap(), &[]).await;
    assert_eq!(st, 200);
    assert_eq!(old, b"Things to pack:\n- passport\n");
    // What left iCloud: the deleted file and the folder in Recently Deleted.
    let left = ann.get("/api/v1/files/left-icloud").await;
    let names: Vec<&str> = left.body["items"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|i| i["accountId"] == *a)
        .map(|i| i["name"].as_str().unwrap())
        .collect();
    assert!(
        names.contains(&"Archive.zip") && names.contains(&"Trips"),
        "{}",
        left.text
    );
    let trips_row = left.body["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|i| i["name"] == "Trips" && i["accountId"] == *a)
        .unwrap()
        .clone();
    assert!(trips_row["nested"].as_i64().unwrap() >= 5, "{trips_row}");
    let tid = trips_row["id"].as_str().unwrap().to_owned();
    let d = ann.get(&format!("/api/v1/files/items/{tid}")).await;
    assert_eq!(d.body["icloudState"], "recently_deleted");
    assert!(d.body["icloudExpiresAt"].is_string(), "{}", d.text);

    // Back from Recently Deleted: in iCloud again.
    f.drive_put_back(trips);
    sync_and_settle(ann, a).await;
    let d = ann.get(&format!("/api/v1/files/items/{tid}")).await;
    assert_eq!(d.body["icloudState"], "present", "{}", d.text);
    assert_eq!(d.body["inIcloud"], true);

    // Remove Documents from the vault: one row of the trash, everything in it along.
    let p = ann
        .post("/api/v1/files/remove/preview", json!({"ids": [docs]}))
        .await;
    assert_eq!(p.status, 200, "{}", p.text);
    assert_eq!(p.body["folders"], 1);
    assert!(p.body["nested"].as_i64().unwrap() >= 9, "{}", p.text);
    // Those who see the files hear of it; a viewer of the photos does not.
    let mut ann_events = Events::open(ann, None).await;
    let mut bob_events = Events::open(&w.bob, None).await;
    let r = ann
        .post("/api/v1/files/remove", json!({"ids": [docs]}))
        .await;
    assert_eq!(r.status, 200, "{}", r.text);
    assert_eq!(r.body["removed"], 1);
    assert!(
        ann_events
            .until("event: files.changed", std::time::Duration::from_secs(5))
            .await
    );
    assert!(ann_events.seen.contains("\"reason\":\"removed\""));
    bob_events.settle().await;
    assert!(
        !bob_events.seen.contains("files.changed"),
        "{}",
        bob_events.seen
    );
    assert!(!folder(ann, &root).await.contains_key("Documents"));
    let tr = ann.get("/api/v1/files/trash").await;
    let row = tr.body["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|i| i["id"] == docs.as_str())
        .unwrap_or_else(|| panic!("{}", tr.text))
        .clone();
    assert_eq!(row["trashedBy"]["username"], "ann");
    assert!(row["nested"].as_i64().unwrap() >= 9);
    // Viewers see the trash but may not change it.
    let r = w
        .cat
        .post("/api/v1/files/trash/restore", json!({"ids": [docs]}))
        .await;
    assert_eq!((r.status, r.code()), (403, "files.trash_forbidden"));
    let r = ann
        .post("/api/v1/files/trash/restore", json!({"ids": [docs]}))
        .await;
    assert_eq!(r.body["restored"], 1, "{}", r.text);
    assert!(folder(ann, &root).await.contains_key("Documents"));
    // Removed again and cleared: the files leave the NAS; iCloud keeps them
    // and later syncs do not bring them back.
    ann.post("/api/v1/files/remove", json!({"ids": [docs]}))
        .await;
    let r = ann
        .post("/api/v1/files/trash/purge", json!({"ids": [docs]}))
        .await;
    assert_eq!(r.body["purged"], 1, "{}", r.text);
    let left_over: Vec<_> = walk_dir(&w.files_dir.join("Documents"));
    assert!(!w.files_dir.join("Documents").exists(), "{left_over:?}");
    assert!(f.drive_node(&new_file).is_some(), "iCloud is untouched");
    sync_and_settle(ann, a).await;
    assert!(!folder(ann, &root).await.contains_key("Documents"));
    assert!(!w.files_dir.join("Documents").exists());
    // Only what was cleared stays out: a file iCloud adds to the folder is
    // backed up, the folder made again for it.
    f.drive_file(documents, "Later", Some("txt"), b"later\n".to_vec());
    sync_and_settle(ann, a).await;
    let top = folder(ann, &root).await;
    let docs2 = top["Documents"]["id"].as_str().unwrap().to_owned();
    let inside = folder(ann, &docs2).await;
    let names: Vec<&String> = inside.keys().collect();
    assert_eq!(names, ["Later.txt"], "the cleared ones stay out");
    assert_eq!(inside["Later.txt"]["state"], "verified");
    assert_eq!(
        std::fs::read(w.files_dir.join("Documents/Later.txt")).unwrap(),
        b"later\n"
    );
    assert!(!w.files_dir.join("Documents/Notes.txt").exists());
    let audit = w.root.get("/api/v1/audit?limit=500").await;
    let actions: Vec<&str> = audit.body["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["action"].as_str().unwrap())
        .collect();
    for want in [
        "files.enable",
        "files.trash",
        "files.restore",
        "files.purge",
    ] {
        assert!(actions.contains(&want), "{want}: {actions:?}");
    }
    let _ = &w.t;
}

#[tokio::test]
async fn large_archives_are_confirmed_first() {
    let w = world().await;
    let root = root_id(&w.ann, &w.a).await;
    // Over the limit of files: many small ones in a folder.
    let big = w.fake.drive_folder(&w.sample.folders[3], "Scans");
    for n in 0..1001 {
        w.fake.drive_file(
            &big,
            &format!("scan {n}"),
            Some("txt"),
            format!("{n}\n").into_bytes(),
        );
    }
    sync_and_settle(&w.ann, &w.a).await;
    let empty = folder(&w.ann, &root).await["Empty"]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let scans = folder(&w.ann, &empty).await["Scans"]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let e = w
        .ann
        .post("/api/v1/files/zip/estimate", json!({"ids": [scans]}))
        .await;
    let fails = w
        .ann
        .get(&format!("/api/v1/accounts/{}/failures", w.a))
        .await;
    assert_eq!(e.body["files"], 1001, "{} {}", e.text, fails.text);
    assert_eq!(e.body["confirmRequired"], true);
    let r = w
        .ann
        .post("/api/v1/files/zip", json!({"ids": [scans]}))
        .await;
    assert_eq!((r.status, r.code()), (409, "files.zip_large"), "{}", r.text);
    assert_eq!(r.body["args"]["count"], 1001);
    let r = w
        .ann
        .post(
            "/api/v1/files/zip",
            json!({"ids": [scans], "confirm": true}),
        )
        .await;
    assert_eq!(r.status, 201, "{}", r.text);
}

fn walk_dir(d: &std::path::Path) -> Vec<String> {
    let mut out = Vec::new();
    if let Ok(rd) = std::fs::read_dir(d) {
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() {
                out.extend(walk_dir(&p));
            } else {
                out.push(p.display().to_string());
            }
        }
    }
    out
}
