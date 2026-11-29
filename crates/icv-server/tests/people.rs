//! People in photos on the real server: a library synced from the fake
//! iCloud with named people gives them in the item's detail (with where
//! their faces are, and their avatars), the search finds their photos by
//! name (a part of a Chinese name too), the `person` filter and the
//! suggestions offer them, and nobody who does not see the account sees any
//! of it. A catalog of the version before people gets them after a restart,
//! from the records it keeps, without `asset.updated`. Every name is made up.

mod common;

use std::collections::BTreeSet;
use std::time::Duration;

use common::*;
use icv_testkit::icloud::content;
use icv_testkit::{AppleAccount, Fake};
use percent_encoding::{NON_ALPHANUMERIC, utf8_percent_encode};
use reqwest::Method;
use serde_json::json;

const PW: &str = "apple password 1";
/// "Chen Meiling", made up, in Chinese characters.
const MEILING: &str = "\u{9673}\u{7f8e}\u{73b2}";

fn enc(s: &str) -> String {
    utf8_percent_encode(s, NON_ALPHANUMERIC).to_string()
}

async fn found(c: &Client, query: &str) -> BTreeSet<String> {
    let r = c
        .get(&format!("/api/v1/library/assets?{query}&limit=500"))
        .await;
    assert_eq!(r.status, 200, "{query}: {}", r.text);
    r.body["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["id"].as_str().unwrap().to_owned())
        .collect()
}

/// The id of the item whose original is `filename`.
async fn item(c: &Client, filename: &str) -> String {
    for id in found(c, "").await {
        let d = c.get(&format!("/api/v1/assets/{id}")).await;
        if d.body["master"]["filename"] == filename {
            return id;
        }
    }
    panic!("no item {filename}")
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn people_are_shown_found_and_kept_to_their_account() {
    let fake = Fake::start();
    let alex = fake.person(1, Some("Alex Example"));
    let mei = fake.person(2, Some(MEILING));
    let nobody = fake.person(3, None);
    let photos = fake.add_photos(1, 3);
    fake.set_faces(
        &photos[0],
        Some((
            &[
                (Some(&alex), 0.25, 0.75, 0.1),
                (Some(&nobody), 0.6, 0.5, 0.05),
            ],
            "UNADJUSTED",
        )),
    );
    fake.set_faces(
        &photos[1],
        Some((&[(Some(&mei), 0.5, 0.5, 0.2)], "UNADJUSTED")),
    );
    let jpeg = content("public.jpeg", 1800, 77);
    fake.face_crop(1, &alex, jpeg.clone());
    fake.add_apple_account(AppleAccount::new("ann@example.invalid", PW));
    let mut t = TestServer::with_fake_media(&fake, media_without_tools(), |_| {}).await;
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

    // The detail: the named people, where their faces are on the photo as
    // shown (4032 × 3024), their avatars; the unnamed one is left out.
    let x = item(&ann, "IMG_0001.HEIC").await;
    let y = item(&ann, "IMG_0002.HEIC").await;
    let d = ann.get(&format!("/api/v1/assets/{x}")).await;
    assert_eq!(d.status, 200, "{}", d.text);
    let people = d.body["people"].as_array().unwrap();
    assert_eq!(people.len(), 1, "{}", d.text);
    assert_eq!(people[0]["name"], "Alex Example");
    let b = &people[0]["box"];
    assert_eq!(b["width"].as_f64().unwrap(), 0.1);
    assert!((b["height"].as_f64().unwrap() - 0.1333).abs() < 1e-4);
    assert_eq!(b["x"].as_f64().unwrap(), 0.2);
    let person = people[0]["id"].as_str().unwrap().to_owned();
    let avatar = people[0]["avatar"].as_str().unwrap().to_owned();
    assert!(avatar.starts_with(&format!("/api/v1/people/{person}/avatar?v=")));
    let res = ann.request(Method::GET, &avatar).send().await.unwrap();
    assert_eq!(res.status(), 200);
    assert_eq!(res.headers()["content-type"], "image/jpeg");
    assert!(
        res.headers()["cache-control"]
            .to_str()
            .unwrap()
            .contains("immutable")
    );
    assert_eq!(res.bytes().await.unwrap().as_ref(), jpeg.as_slice());

    // The search by name (any form, a part of a Chinese name), the filter,
    // the suggestions, the list of people and one person.
    let only = |id: &str| BTreeSet::from([id.to_owned()]);
    assert_eq!(found(&ann, "q=alex").await, only(&x));
    assert_eq!(found(&ann, "q=exam").await, only(&x));
    assert_eq!(
        found(&ann, &format!("q={}", enc("\u{7f8e}\u{73b2}"))).await,
        only(&y)
    );
    assert_eq!(found(&ann, &format!("person={person}")).await, only(&x));
    assert_eq!(
        ann.get("/api/v1/library/assets?person=someone")
            .await
            .status,
        422
    );
    let s = ann.get("/api/v1/search/suggestions?q=ale").await;
    assert_eq!(s.status, 200, "{}", s.text);
    let suggested = s.body["people"].as_array().unwrap();
    assert_eq!(suggested.len(), 1, "{}", s.text);
    assert_eq!(suggested[0]["id"], person.as_str());
    assert_eq!(suggested[0]["name"], "Alex Example");
    assert_eq!(suggested[0]["count"], 1);
    assert_eq!(suggested[0]["avatar"], avatar.as_str());
    let s = ann
        .get(&format!("/api/v1/search/suggestions?q={}", enc("\u{7f8e}")))
        .await;
    assert_eq!(s.body["people"][0]["name"], MEILING);
    assert!(s.body["people"][0]["avatar"].is_null());
    let all = ann.get("/api/v1/people").await;
    assert_eq!(all.status, 200, "{}", all.text);
    assert_eq!(all.body["people"].as_array().unwrap().len(), 2);
    let one = ann.get(&format!("/api/v1/people/{person}")).await;
    assert_eq!(one.body["name"], "Alex Example");

    // Bob does not see the account: nothing of its people.
    let s = bob.get("/api/v1/search/suggestions?q=ale").await;
    assert!(s.body["people"].as_array().unwrap().is_empty());
    assert!(
        bob.get("/api/v1/people").await.body["people"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        bob.get(&format!("/api/v1/people/{person}")).await.status,
        404
    );
    assert_eq!(bob.get(&avatar).await.status, 404);
    assert!(found(&bob, &format!("person={person}")).await.is_empty());
    assert!(found(&bob, "q=alex").await.is_empty());

    // After an upgrade from the version before people: no faces, the
    // names not in the search. The server reads the kept records again.
    t.stop().await;
    let db = t.dir.path().join("icloud-vault.db");
    let updated = |conn: &rusqlite::Connection| -> i64 {
        conn.query_row(
            "SELECT count(*) FROM events WHERE kind = 'asset.updated'",
            [],
            |r| r.get(0),
        )
        .unwrap()
    };
    let before = {
        let conn = rusqlite::Connection::open(&db).unwrap();
        conn.execute_batch(
            "DELETE FROM asset_faces;
             UPDATE assets SET extract_version = 1;
             UPDATE people SET extract_version = 1;
             UPDATE libraries SET reread_version = 0, reread_after = NULL;
             UPDATE assets_fts SET people = '';",
        )
        .unwrap();
        updated(&conn)
    };
    let t = t.restart(&fake, |_| {}).await;
    let ann = t.client();
    assert_eq!(ann.sign_in("ann", PASSWORD).await.status, 200);
    let back = eventually(Duration::from_secs(20), || async {
        found(&ann, "q=alex").await == only(&x)
    })
    .await;
    assert!(back, "the faces were not read again");
    let d = ann.get(&format!("/api/v1/assets/{x}")).await;
    assert_eq!(d.body["people"][0]["name"], "Alex Example");
    let conn = rusqlite::Connection::open(&db).unwrap();
    assert_eq!(updated(&conn), before);
}
