//! Shared albums through the API: the list, an album, its items, the
//! viewer's block, the account's settings and figures, following iCloud's
//! deletions with its decisions, removing an album from the vault, and
//! that API tokens and other users see none of it.

mod common;

use common::*;
use icv_testkit::collections::{ME, other_user};
use icv_testkit::shared_albums::CALLER_ID;
use icv_testkit::{AppleAccount, Fake};
use reqwest::Method;
use serde_json::{Value, json};

const PW: &str = "apple password 1";

async fn album_list(c: &Client) -> Vec<Value> {
    let r = c.get("/api/v1/shared-albums").await;
    assert_eq!(r.status, 200, "{}", r.text);
    r.body["items"].as_array().unwrap().clone()
}

fn by_name<'a>(items: &'a [Value], name: &str) -> &'a Value {
    items
        .iter()
        .find(|a| a["name"] == name)
        .unwrap_or_else(|| panic!("no shared album {name} in {items:?}"))
}

async fn account(c: &Client, id: &str) -> Value {
    let r = c.get(&format!("/api/v1/accounts/{id}")).await;
    assert_eq!(r.status, 200, "{}", r.text);
    r.body
}

/// The original file names of a list's items.
async fn names(c: &Client, query: &str) -> Vec<String> {
    let r = c.get(&format!("/api/v1/library/assets?{query}")).await;
    assert_eq!(r.status, 200, "{}", r.text);
    let mut out = Vec::new();
    for i in r.body["items"].as_array().unwrap() {
        let id = i["id"].as_str().unwrap();
        let d = c.get(&format!("/api/v1/assets/{id}")).await;
        assert_eq!(d.status, 200, "{}", d.text);
        out.push(d.body["master"]["filename"].as_str().unwrap().to_owned());
    }
    out.sort();
    out
}

#[tokio::test(flavor = "multi_thread")]
async fn shared_albums_are_listed_opened_and_kept_from_others() {
    let fake = Fake::start();
    fake.add_photos(10, 2);
    let lisbon = fake.shared_collection("Lisbon", true);
    fake.collection_photo(&lisbon, 1, ME, 1);
    fake.collection_photo(&lisbon, 2, &other_user(1), 1);
    let garden = fake.shared_album("Garden", false, false);
    let other = fake.shared_album_other(&garden);
    fake.shared_photo(&garden, 5, &other);
    fake.shared_video(&garden, 6, CALLER_ID);
    fake.add_apple_account(AppleAccount::new("ann@example.invalid", PW));
    let t = TestServer::with_fake_media(&fake, media_without_tools(), |_| {}).await;
    let root = t.setup().await;
    let (ann, _) = t.user(&root, "ann", "user").await;
    let (bob, _) = t.user(&root, "bob", "user").await;
    let a = link_account(
        &t,
        &fake,
        &ann,
        "ann@example.invalid",
        PW,
        json!({"firstRun": "none"}),
    )
    .await;
    sync_now(&ann, &a).await;
    settled(&ann, &a, "ok").await;

    // The list: one card each, the newest addition first.
    let items = album_list(&ann).await;
    assert_eq!(items.len(), 2, "{items:?}");
    let l = by_name(&items, "Lisbon");
    assert_eq!(l["owned"], true);
    assert_eq!(l["count"], 2);
    assert_eq!(l["accountId"], a.as_str());
    assert_eq!(l["copies"].as_array().unwrap().len(), 1);
    assert_eq!(l["notSharedSince"], Value::Null);
    assert_eq!(l["reduced"], false);
    let g = by_name(&items, "Garden");
    assert_eq!(g["owned"], false);
    assert_eq!(g["ownerName"], "Kim Lee");
    assert_eq!(g["count"], 2);
    assert_eq!(g["videos"], 1);
    assert_eq!(g["reduced"], true);
    let lid = l["id"].as_str().unwrap().to_owned();
    let gid = g["id"].as_str().unwrap().to_owned();

    // An album: its people, what was added together, its folder.
    let r = ann.get(&format!("/api/v1/shared-albums/{gid}")).await;
    assert_eq!(r.status, 200, "{}", r.text);
    let d = &r.body;
    assert_eq!(d["name"], "Garden");
    let members = d["members"].as_array().unwrap();
    assert!(
        members
            .iter()
            .any(|m| m["owner"] == true && m["name"] == "Kim Lee"),
        "{members:?}"
    );
    assert!(members.iter().any(|m| m["isAccount"] == true));
    let batches = d["batches"].as_array().unwrap();
    assert_eq!(
        batches
            .iter()
            .map(|b| b["count"].as_i64().unwrap())
            .sum::<i64>(),
        2
    );
    assert!(batches.iter().any(|b| b["byAccount"] == true));
    assert!(d["folder"].as_str().unwrap().contains("Garden"));
    assert_eq!(d["error"], Value::Null);
    assert_eq!(d["held"], Value::Null);
    assert_eq!(ann.get("/api/v1/shared-albums/999999").await.status, 404);
    assert_eq!(ann.get("/api/v1/shared-albums/x").await.status, 404);

    // Its items, and the library without them.
    assert_eq!(
        names(&ann, &format!("sharedAlbum={lid}")).await,
        vec!["IMG_0001.HEIC", "IMG_0002.HEIC"]
    );
    let library = names(&ann, "").await;
    assert_eq!(library.len(), 2, "{library:?}");
    assert!(!library.iter().any(|n| n.starts_with("IMG_000")));
    assert_eq!(names(&ann, "sharedAlbums=true").await.len(), 4);
    let r = ann
        .get(&format!("/api/v1/library/assets?sharedAlbum={lid}&album=1"))
        .await;
    assert_eq!(r.status, 422, "{}", r.text);
    assert!(r.body["fields"]["sharedAlbum"].is_object());
    let r = ann
        .get(&format!(
            "/api/v1/library/assets?sharedAlbum={lid}&sharedAlbums=true"
        ))
        .await;
    assert_eq!(r.status, 422, "{}", r.text);
    assert!(r.body["fields"]["sharedAlbums"].is_object());

    // The viewer's block.
    let r = ann
        .get(&format!("/api/v1/library/assets?sharedAlbum={lid}"))
        .await;
    let item = r.body["items"][0]["id"].as_str().unwrap().to_owned();
    let r = ann.get(&format!("/api/v1/assets/{item}")).await;
    assert_eq!(r.status, 200, "{}", r.text);
    let s = &r.body["sharedAlbum"];
    assert_eq!(s["id"], lid.as_str());
    assert_eq!(s["name"], "Lisbon");
    assert_eq!(s["owned"], true);
    assert_eq!(s["total"], 2);
    let library_item = ann.get("/api/v1/library/assets").await.body["items"][0]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let r = ann.get(&format!("/api/v1/assets/{library_item}")).await;
    assert_eq!(r.body["sharedAlbum"], Value::Null);

    // The account's settings and figures.
    let acc = account(&ann, &a).await;
    let s = &acc["sharedAlbums"];
    assert_eq!(s["enabled"], true);
    assert_eq!(s["follow"], false);
    assert_eq!(s["blocked"], Value::Null);
    assert_eq!(s["albums"], 2);
    assert_eq!(s["owned"], 1);
    assert_eq!(s["subscribed"], 1);
    assert_eq!(s["items"], 4);
    assert_eq!(s["held"], json!([]));

    // Bob sees none of it.
    assert_eq!(album_list(&bob).await, Vec::<Value>::new());
    assert_eq!(
        bob.get(&format!("/api/v1/shared-albums/{lid}"))
            .await
            .status,
        404
    );
    assert_eq!(bob.get(&format!("/api/v1/assets/{item}")).await.status, 404);
    assert_eq!(names(&bob, "sharedAlbums=true").await, Vec::<String>::new());
    let r = bob
        .get(&format!("/api/v1/library/assets?sharedAlbum={lid}"))
        .await;
    assert_eq!(r.status, 404, "{}", r.text);
    assert_eq!(
        bob.post_empty(&format!("/api/v1/shared-albums/{lid}/remove"))
            .await
            .status,
        404
    );

    // Nor does an API token, even with every read scope (the super
    // administrator makes it, once ann shares her account with them).
    let root_id: i64 = my_id(&root).await.parse().unwrap();
    let r = ann
        .put(
            &format!("/api/v1/accounts/{a}/viewers/{root_id}"),
            json!({}),
        )
        .await;
    assert!(r.status < 300, "{}", r.text);
    let token = {
        use icv_catalog::{AccountId, Actor, NewApiToken, TokenScope, UserId};
        let (token, hash, hint) = icv_server::auth::new_api_token();
        t.catalog
            .writer()
            .unwrap()
            .create_api_token(
                &Actor::user(UserId::new(root_id)),
                &NewApiToken {
                    name: "tagger",
                    token_hash: &hash,
                    hint: Some(&hint),
                    scopes: &[TokenScope::CatalogRead, TokenScope::FilesRead],
                    accounts: &[AccountId::new(a.parse().unwrap())],
                    namespace: None,
                    expires_at: None,
                },
                0,
            )
            .unwrap();
        token.to_string()
    };
    let get = |path: String| {
        let c = t.client();
        let token = token.clone();
        async move {
            c.raw(c.request(Method::GET, &path).bearer_auth(token))
                .await
        }
    };
    let r = get("/api/v1/shared-albums".into()).await;
    assert_eq!((r.status, &r.body["items"]), (200, &json!([])));
    assert_eq!(
        get(format!("/api/v1/shared-albums/{lid}")).await.status,
        404
    );
    assert_eq!(get(format!("/api/v1/assets/{item}")).await.status, 404);
    assert_eq!(
        get(format!("/api/v1/assets/{item}/original")).await.status,
        404
    );
    let r = get(format!("/api/v1/library/assets?sharedAlbum={lid}")).await;
    assert_eq!(r.status, 404, "{}", r.text);
    let r = get("/api/v1/library/assets?sharedAlbums=true".into()).await;
    assert_eq!((r.status, &r.body["items"]), (200, &json!([])));
    let r = get("/api/v1/library/assets".into()).await;
    assert_eq!(r.body["items"].as_array().unwrap().len(), 2);

    // A viewer sees the album but may neither remove it nor decide what
    // it holds back; the super administrator, a viewer here too, may not
    // remove it either (it is not theirs).
    let bob_id = my_id(&bob).await;
    let r = ann
        .put(&format!("/api/v1/accounts/{a}/viewers/{bob_id}"), json!({}))
        .await;
    assert!(r.status < 300, "{}", r.text);
    assert_eq!(album_list(&bob).await.len(), 2);
    for c in [&bob, &root] {
        let r = c
            .post_empty(&format!("/api/v1/shared-albums/{lid}/remove"))
            .await;
        assert_eq!((r.status, r.code()), (403, "library.remove_forbidden"));
    }
    let r = bob
        .post_empty(&format!("/api/v1/shared-albums/{lid}/held/keep"))
        .await;
    assert_eq!(r.status, 403, "{}", r.text);
    assert_eq!(
        ann.get(&format!("/api/v1/shared-albums/{lid}")).await.body["count"],
        2
    );

    // Removing an album from the vault: its items go to the vault's trash.
    let r = ann
        .post_empty(&format!("/api/v1/shared-albums/{lid}/remove"))
        .await;
    assert_eq!(r.status, 200, "{}", r.text);
    assert_eq!(r.body, json!({"removed": 2, "copies": 1}));
    let r = ann.get(&format!("/api/v1/shared-albums/{lid}")).await;
    assert_eq!(r.body["count"], 0);
    assert_eq!(
        names(&ann, &format!("sharedAlbum={lid}&area=trash")).await,
        vec!["IMG_0001.HEIC", "IMG_0002.HEIC"]
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn following_deletions_waits_for_the_owner_and_the_switch_keeps_albums_out() {
    let fake = Fake::start();
    fake.add_photos(10, 1);
    let lisbon = fake.shared_collection("Lisbon", true);
    fake.collection_photo(&lisbon, 1, ME, 1);
    fake.collection_photo(&lisbon, 2, ME, 1);
    let porto = fake.shared_collection("Porto", false);
    fake.collection_photo(&porto, 3, &other_user(3), 1);
    fake.add_apple_account(AppleAccount::new("ann@example.invalid", PW));
    fake.add_apple_account(AppleAccount::new("bobby@example.invalid", PW));
    let t = TestServer::with_fake_media(&fake, media_without_tools(), |_| {}).await;
    let root = t.setup().await;
    let (ann, ann_id) = t.user(&root, "ann", "user").await;
    let (bob, _) = t.user(&root, "bob", "user").await;
    let a = link_account(
        &t,
        &fake,
        &ann,
        "ann@example.invalid",
        PW,
        json!({"firstRun": "none"}),
    )
    .await;
    sync_now(&ann, &a).await;
    settled(&ann, &a, "ok").await;
    let items = album_list(&ann).await;
    let lid = by_name(&items, "Lisbon")["id"].as_str().unwrap().to_owned();
    let pid = by_name(&items, "Porto")["id"].as_str().unwrap().to_owned();

    // Following iCloud's deletions, then both albums leave the account.
    let r = ann
        .patch(
            &format!("/api/v1/accounts/{a}"),
            json!({"sharedAlbumsFollow": true}),
        )
        .await;
    assert_eq!(r.status, 200, "{}", r.text);
    let acc = account(&ann, &a).await;
    assert_eq!(acc["sharedAlbums"]["follow"], true);
    assert!(acc["sharedAlbums"]["followSince"].is_string());
    fake.collection_listed(&lisbon, false);
    fake.collection_listed(&porto, false);
    sync_now(&ann, &a).await;
    settled(&ann, &a, "ok").await;

    // A whole album always waits for the owner, items kept meanwhile.
    let acc = account(&ann, &a).await;
    let held = acc["sharedAlbums"]["held"].as_array().unwrap().clone();
    assert_eq!(held.len(), 2, "{held:?}");
    let h = held.iter().find(|h| h["id"] == lid.as_str()).unwrap();
    assert_eq!(h["name"], "Lisbon");
    assert_eq!(h["count"], 2);
    assert_eq!(h["whole"], true);
    assert_eq!(acc["sharedAlbums"]["notShared"], 2);
    let r = ann.get(&format!("/api/v1/shared-albums/{lid}")).await;
    assert!(r.body["notSharedSince"].is_string(), "{}", r.text);
    assert_eq!(r.body["count"], 2);
    assert_eq!(r.body["held"]["whole"], true);
    let notes = ann.get("/api/v1/notifications").await.body;
    let note = notes["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|n| n["code"] == "shared_album.deletions_held")
        .unwrap_or_else(|| panic!("no notice in {notes}"))
        .clone();
    assert_eq!(note["needsAction"], true);
    assert_eq!(note["title"], "{account} is on hold");

    // An administrator who does not see the account's photos sees the
    // figures without names, no album, and may decide.
    let acc = account(&root, &a).await;
    let held = acc["sharedAlbums"]["held"].as_array().unwrap();
    assert_eq!(held.len(), 2);
    assert!(held.iter().all(|h| h["name"].is_null()), "{held:?}");
    assert_eq!(album_list(&root).await, Vec::<Value>::new());
    assert_eq!(
        root.get(&format!("/api/v1/shared-albums/{lid}"))
            .await
            .status,
        404
    );

    // Others cannot decide; deciding twice finds nothing.
    let keep = format!("/api/v1/shared-albums/{lid}/held/keep");
    assert_eq!(bob.post_empty(&keep).await.status, 404);
    let r = root.post_empty(&keep).await;
    assert_eq!(r.status, 200, "{}", r.text);
    assert_eq!(r.body, json!({"removed": 0, "kept": 2}));
    let r = ann.post_empty(&keep).await;
    assert_eq!((r.status, r.code()), (409, "account.nothing_held"));
    let r = ann
        .post_empty(&format!("/api/v1/shared-albums/{pid}/held/confirm"))
        .await;
    assert_eq!(r.status, 200, "{}", r.text);
    assert_eq!(r.body, json!({"removed": 1, "kept": 0}));
    assert_eq!(
        ann.get(&format!("/api/v1/shared-albums/{lid}")).await.body["count"],
        2
    );
    assert_eq!(
        ann.get(&format!("/api/v1/shared-albums/{pid}")).await.body["count"],
        0
    );
    assert_eq!(account(&ann, &a).await["sharedAlbums"]["held"], json!([]));
    let audit = root.get("/api/v1/audit").await;
    assert!(
        audit.text.contains("deletions.dismiss") && audit.text.contains("shared_album"),
        "{}",
        audit.text
    );

    // The switch: off, then on again.
    let r = ann
        .patch(
            &format!("/api/v1/accounts/{a}"),
            json!({"sharedAlbums": false}),
        )
        .await;
    assert_eq!(r.status, 200, "{}", r.text);
    assert_eq!(account(&ann, &a).await["sharedAlbums"]["enabled"], false);
    let r = ann
        .patch(
            &format!("/api/v1/accounts/{a}"),
            json!({"sharedAlbums": true}),
        )
        .await;
    assert_eq!(r.status, 200, "{}", r.text);

    // Linked with the switch off: none of the account's shared albums.
    let b = link_account(
        &t,
        &fake,
        &bob,
        "bobby@example.invalid",
        PW,
        json!({"firstRun": "none", "sharedAlbums": false}),
    )
    .await;
    assert_eq!(account(&bob, &b).await["sharedAlbums"]["enabled"], false);
    fake.collection_listed(&lisbon, true);
    sync_now(&bob, &b).await;
    settled(&bob, &b, "ok").await;
    assert_eq!(album_list(&bob).await, Vec::<Value>::new());

    // An account on the older layout says why it has none.
    let old = t.account(ann_id, "ann-old");
    let acc = account(&ann, &old.to_string()).await;
    assert_eq!(acc["sharedAlbums"]["enabled"], true);
    assert_eq!(
        acc["sharedAlbums"]["blocked"]["code"],
        "shared_albums.needs_account_folder"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn one_album_in_two_accounts_is_one_card_read_by_batches_and_removed_from_both() {
    let fake = Fake::start();
    fake.add_photos(10, 1);
    let lisbon = fake.shared_collection("Lisbon", true);
    fake.collection_photo(&lisbon, 1, ME, 1);
    fake.collection_photo(&lisbon, 2, ME, 1);
    fake.collection_photo(&lisbon, 3, &other_user(1), 2);
    // Both of ann's Apple IDs have the album (the fake gives every account
    // the same shared albums).
    fake.add_apple_account(AppleAccount::new("ann@example.invalid", PW));
    fake.add_apple_account(AppleAccount::new("ann.two@example.invalid", PW));
    let t = TestServer::with_fake_media(&fake, media_without_tools(), |_| {}).await;
    let root = t.setup().await;
    let (ann, _) = t.user(&root, "ann", "user").await;
    let mut accounts = Vec::new();
    for apple_id in ["ann@example.invalid", "ann.two@example.invalid"] {
        let a = link_account(&t, &fake, &ann, apple_id, PW, json!({"firstRun": "none"})).await;
        sync_now(&ann, &a).await;
        settled(&ann, &a, "ok").await;
        accounts.push(a);
    }

    // One card, both copies behind it.
    let items = album_list(&ann).await;
    assert_eq!(items.len(), 1, "{items:?}");
    let card = &items[0];
    assert_eq!(card["count"], 3);
    let copies = card["copies"].as_array().unwrap();
    assert_eq!(copies.len(), 2);
    let mut copy_accounts: Vec<&str> = copies
        .iter()
        .map(|c| c["accountId"].as_str().unwrap())
        .collect();
    copy_accounts.sort_unstable();
    let mut want: Vec<&str> = accounts.iter().map(String::as_str).collect();
    want.sort_unstable();
    assert_eq!(copy_accounts, want);
    let id = card["id"].as_str().unwrap().to_owned();
    let opening = card["accountId"].as_str().unwrap().to_owned();
    let other = accounts.iter().find(|a| **a != opening).unwrap().clone();

    // Batches, newest first, each opening its page.
    let d = ann.get(&format!("/api/v1/shared-albums/{id}")).await.body;
    let batches = d["batches"].as_array().unwrap();
    assert_eq!(
        batches
            .iter()
            .map(|b| b["count"].as_i64().unwrap())
            .collect::<Vec<_>>(),
        vec![1, 2]
    );
    assert_eq!(batches[0]["byAccount"], false);
    assert_eq!(batches[1]["byAccount"], true);
    let filename = |id: String| {
        let ann = ann.clone();
        async move {
            ann.get(&format!("/api/v1/assets/{id}")).await.body["master"]["filename"]
                .as_str()
                .unwrap()
                .to_owned()
        }
    };
    let page = ann
        .get(&format!(
            "/api/v1/library/assets?sharedAlbum={id}&after={}",
            batches[1]["after"].as_str().unwrap()
        ))
        .await;
    assert_eq!(page.status, 200, "{}", page.text);
    let first = page.body["items"][0]["id"].as_str().unwrap().to_owned();
    assert_eq!(filename(first).await, "IMG_0002.HEIC");

    // The newest addition first; buckets and paging around an item.
    let page = ann
        .get(&format!("/api/v1/library/assets?sharedAlbum={id}"))
        .await
        .body;
    let ids: Vec<String> = page["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["id"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(ids.len(), 3);
    assert_eq!(filename(ids[0].clone()).await, "IMG_0003.HEIC");
    for query in [
        format!("sharedAlbum={id}&granularity=none"),
        "sharedAlbums=true&granularity=month".to_owned(),
    ] {
        let r = ann.get(&format!("/api/v1/library/buckets?{query}")).await;
        assert_eq!(r.status, 200, "{query}: {}", r.text);
        assert_eq!(r.body["total"], 3, "{query}: {}", r.text);
    }
    let r = ann
        .get(&format!(
            "/api/v1/library/assets?sharedAlbum={id}&around={}",
            ids[1]
        ))
        .await;
    assert_eq!(r.status, 200, "{}", r.text);
    assert!(
        r.body["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|i| i["id"] == ids[1].as_str())
    );

    // The viewer names the user's other account that has it too.
    let r = ann.get(&format!("/api/v1/assets/{}", ids[0])).await;
    assert_eq!(
        r.body["sharedAlbum"]["otherAccountIds"],
        json!([other.as_str()])
    );

    // Removing it empties both copies.
    let r = ann
        .post_empty(&format!("/api/v1/shared-albums/{id}/remove"))
        .await;
    assert_eq!(r.status, 200, "{}", r.text);
    assert_eq!(r.body, json!({"removed": 6, "copies": 2}));
    for c in copies {
        let r = ann
            .get(&format!(
                "/api/v1/shared-albums/{}",
                c["id"].as_str().unwrap()
            ))
            .await;
        assert_eq!(r.body["count"], 0, "{}", r.text);
    }
}
