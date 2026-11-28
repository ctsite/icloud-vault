//! Place names on the real server: a library synced from the fake iCloud
//! with items taken in Taipei gets their places from the built-in place
//! data; the item's detail, the day groups, the search, the place filter
//! and the suggestions give and find them in English and in Chinese
//! (either way of writing Tai); and a catalog whose items have no places
//! yet (an earlier version's) gets them in the background after a
//! restart, without `asset.updated`.

mod common;

use std::collections::BTreeSet;
use std::time::Duration;

use common::*;
use icv_testkit::library;
use icv_testkit::{AppleAccount, Fake};
use percent_encoding::{NON_ALPHANUMERIC, utf8_percent_encode};
use serde_json::{Value, json};

const PW: &str = "apple password 1";

fn enc(s: &str) -> String {
    utf8_percent_encode(s, NON_ALPHANUMERIC).to_string()
}

/// The ids of every library item a list query finds.
async fn found(c: &Client, query: &str) -> BTreeSet<String> {
    let r = c
        .get(&format!("/api/v1/library/assets?{query}&limit=500"))
        .await;
    assert_eq!(r.status, 200, "{query}: {}", r.text);
    assert!(r.body["next"].is_null());
    r.body["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["id"].as_str().unwrap().to_owned())
        .collect()
}

/// Every item's detail, by id.
async fn details(c: &Client) -> Vec<(String, Value)> {
    let mut out = Vec::new();
    for id in found(c, "").await {
        let d = c.get(&format!("/api/v1/assets/{id}")).await;
        assert_eq!(d.status, 200, "{}", d.text);
        out.push((id, d.body));
    }
    out
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn places_are_shown_and_found_in_both_languages() {
    let fake = Fake::start();
    // Every third item has a location in Taipei.
    let synthetic = library::populate(&fake, 0, 30);
    let located = synthetic
        .items
        .iter()
        .filter(|i| i.location.is_some() && !i.hidden)
        .count();
    assert!(located >= 5);
    fake.add_apple_account(AppleAccount::new("ann@example.invalid", PW));
    let mut t = TestServer::with_fake_media(&fake, media_without_tools(), |_| {}).await;
    let root = t.setup().await;
    let (ann, _) = t.user(&root, "ann", "user").await;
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

    // The detail: the place in every language, the address text in English.
    let all = details(&ann).await;
    let mut in_taipei = BTreeSet::new();
    for (id, d) in &all {
        if d["location"].is_null() {
            assert!(d["place"].is_null() && d["placeName"].is_null(), "{d}");
            continue;
        }
        let p = &d["placeName"];
        assert_eq!(p["country"], "TW", "{d}");
        let short = p["short"]["en"].as_str().unwrap();
        assert!(short.ends_with(", Taipei City"), "{short}");
        assert_eq!(d["place"], format!("{short}, Taiwan"));
        assert_eq!(p["full"]["en"], d["place"]);
        // Taipei City, in Chinese, with the official Tai.
        let zh = p["short"]["zhHant"].as_str().unwrap();
        assert!(zh.starts_with("\u{81fa}\u{5317}\u{5e02}"), "{zh}");
        assert!(
            p["full"]["zhHant"]
                .as_str()
                .unwrap()
                .starts_with("\u{81fa}\u{7063}\u{81fa}\u{5317}\u{5e02}")
        );
        in_taipei.insert(id.clone());
    }
    assert_eq!(in_taipei.len(), located);

    // The place filter and the search: English, Chinese, either Tai.
    for query in [
        "place=taipei".to_owned(),
        format!("place={}", enc("\u{81fa}\u{5317}")),
        format!("place={}", enc("\u{53f0}\u{5317}\u{5e02}")),
        "q=taipei".to_owned(),
        format!("q={}", enc("\u{53f0}\u{5317}")),
        format!("q={}", enc("\u{81fa}\u{5317}")),
        format!("q={}", enc("\u{53f0}\u{7063}")),
    ] {
        assert_eq!(found(&ann, &query).await, in_taipei, "{query}");
    }
    assert!(found(&ann, "place=kyoto").await.is_empty());

    // Suggestions in either language; choosing one filters by its name in
    // the language shown or in English, and finds the same items.
    for typed in ["taip", "\u{53f0}\u{5317}"] {
        let s = ann
            .get(&format!("/api/v1/search/suggestions?q={}", enc(typed)))
            .await;
        assert_eq!(s.status, 200, "{}", s.text);
        let places = s.body["places"].as_array().unwrap();
        assert!(!places.is_empty(), "{typed}: {}", s.text);
        let mut total = 0;
        for p in places {
            let name = p["name"].as_str().unwrap();
            assert_eq!(p["placeName"]["short"]["en"], name);
            let zh = p["placeName"]["short"]["zhHant"].as_str().unwrap();
            let by_en = found(&ann, &format!("place={}", enc(name))).await;
            let by_zh = found(&ann, &format!("place={}", enc(zh))).await;
            assert_eq!(by_en, by_zh, "{name} / {zh}");
            assert_eq!(by_en.len(), p["count"].as_u64().unwrap() as usize);
            total += by_en.len();
        }
        assert!(total <= in_taipei.len());
    }

    // The day groups name the day's place.
    let b = ann.get("/api/v1/library/buckets?granularity=day").await;
    assert_eq!(b.status, 200);
    let named: Vec<&Value> = b.body["buckets"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|b| !b["placeName"].is_null())
        .collect();
    assert!(!named.is_empty());
    for g in named {
        assert_eq!(g["place"], g["placeName"]["short"]["en"]);
    }
    let months = ann.get("/api/v1/library/buckets?granularity=month").await;
    assert!(months.body["buckets"][0]["placeName"].is_null());

    // After an upgrade from a version without places: the items have none
    // and the server names them in the background.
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
            "UPDATE assets SET place_id = NULL, place_version = NULL; DELETE FROM places;",
        )
        .unwrap();
        updated(&conn)
    };
    let t = t.restart(&fake, |_| {}).await;
    let ann = t.client();
    assert_eq!(ann.sign_in("ann", PASSWORD).await.status, 200);
    let named = eventually(Duration::from_secs(20), || async {
        found(&ann, "place=taipei").await == in_taipei
    })
    .await;
    assert!(named, "the places were not named again");
    let conn = rusqlite::Connection::open(&db).unwrap();
    assert_eq!(updated(&conn), before);
}
