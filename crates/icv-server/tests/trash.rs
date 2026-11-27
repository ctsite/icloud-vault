//! Removing from the vault, the trash, restoring, clearing and the end of
//! the trash period, against the real server: who may do it, what the
//! lists, counts and figures say afterwards, the events the website hears,
//! the audit log, and what lands on disk.

mod common;

use common::*;
use icv_catalog::{AccountId, Actor};
use icv_testkit::library::{self, Synthetic};
use icv_testkit::{AppleAccount, Fake};
use serde_json::{Value, json};

const PW: &str = "apple password 1";

struct Lib {
    fake: Fake,
    synthetic: Synthetic,
    t: TestServer,
    root: Client,
    ann: Client,
    bob: Client,
    a: String,
}

/// Ann owns an account of the synthetic library; Bob is its viewer.
async fn library() -> Lib {
    let fake = Fake::start();
    let synthetic = library::populate(&fake, 0, 24);
    fake.add_apple_account(AppleAccount::new("ann@example.invalid", PW));
    let t = TestServer::with_fake_media(&fake, media_without_tools(), |_| {}).await;
    let root = t.setup().await;
    let (ann, _) = t.user(&root, "ann", "user").await;
    let (bob, bob_id) = t.user(&root, "bob", "user").await;
    let a = link_account(
        &t,
        &fake,
        &ann,
        "ann@example.invalid",
        PW,
        json!({"firstRun": "none", "viewerIds": [bob_id.to_string()]}),
    )
    .await;
    sync_now(&ann, &a).await;
    settled(&ann, &a, "ok").await;
    Lib {
        fake,
        synthetic,
        t,
        root,
        ann,
        bob,
        a,
    }
}

async fn list(c: &Client, query: &str) -> Vec<Value> {
    let r = c
        .get(&format!("/api/v1/library/assets?{query}&limit=500"))
        .await;
    assert_eq!(r.status, 200, "{}", r.text);
    r.body["items"].as_array().unwrap().clone()
}

fn ids(items: &[Value]) -> Vec<String> {
    items
        .iter()
        .map(|i| i["id"].as_str().unwrap().to_owned())
        .collect()
}

async fn audit(root: &Client, action: &str) -> Vec<Value> {
    let r = root.get(&format!("/api/v1/audit?action={action}")).await;
    assert_eq!(r.status, 200, "{}", r.text);
    r.body["items"].as_array().unwrap().clone()
}

#[tokio::test]
async fn removing_restoring_and_clearing_follow_the_contract() {
    let l = library().await;
    let all = list(&l.ann, "").await;
    let pick = ids(&all[..3]);
    let mut events = Events::open(&l.ann, None).await;
    // A viewer may not remove: refused as a whole.
    let r = l
        .bob
        .post("/api/v1/library/remove", json!({"ids": pick}))
        .await;
    assert_eq!((r.status, r.code()), (403, "library.remove_forbidden"));
    // Nor may an administrator without a grant (who does not even see them).
    let (ada, _) = l.t.user(&l.root, "ada", "admin").await;
    let r = ada
        .post("/api/v1/library/remove", json!({"ids": pick}))
        .await;
    assert_eq!((r.status, r.code()), (404, "not_found"));
    // Wrong lists.
    let r = l
        .ann
        .post("/api/v1/library/remove", json!({"ids": []}))
        .await;
    assert_eq!((r.status, r.code()), (422, "validation.failed"));
    let many: Vec<String> = (1..=10_001).map(|n| n.to_string()).collect();
    let r = l
        .ann
        .post("/api/v1/library/remove", json!({"ids": many}))
        .await;
    assert_eq!((r.status, r.code()), (422, "validation.failed"));
    // A mixed selection with an item that does not exist changes nothing.
    let mut mixed = pick.clone();
    mixed.push("99999999".into());
    let r = l
        .ann
        .post("/api/v1/library/remove", json!({"ids": mixed}))
        .await;
    assert_eq!((r.status, r.code()), (404, "not_found"));
    assert_eq!(list(&l.ann, "area=trash").await.len(), 0);

    // The owner removes three items.
    let r = l
        .ann
        .post("/api/v1/library/remove", json!({"ids": pick}))
        .await;
    assert_eq!(r.status, 200, "{}", r.text);
    assert_eq!(r.body, json!({"removed": 3, "vaultOnly": 0}));
    assert!(
        events.until("\"reason\":\"removed\"", PATIENCE).await,
        "{}",
        events.seen
    );
    assert!(events.seen.contains("event: library.changed"));
    // Again: already there, nothing more.
    let r = l
        .ann
        .post("/api/v1/library/remove", json!({"ids": pick}))
        .await;
    assert_eq!(r.body["removed"], 0);
    // Gone from the library, in the trash in removal order with who and
    // until when.
    let lib = ids(&list(&l.ann, "").await);
    assert!(pick.iter().all(|p| !lib.contains(p)));
    let trash = list(&l.ann, "area=trash").await;
    assert_eq!(ids(&trash).len(), 3);
    for t in &trash {
        assert_eq!(t["area"], "trash");
        assert_eq!(t["trashedBy"]["username"], "ann");
        let at = t["trashedAt"].as_str().unwrap();
        assert!(t["purgeAt"].as_str().unwrap() > at);
    }
    // Grouped by the day of removal.
    let b = l
        .ann
        .get("/api/v1/library/buckets?area=trash&granularity=day")
        .await;
    assert_eq!(b.body["total"], 3);
    // The viewer sees the trash, the figures follow it.
    assert_eq!(list(&l.bob, "area=trash").await.len(), 3);
    let s = l.ann.get("/api/v1/vault/summary").await;
    assert_eq!(s.body["trashCount"], 3);
    assert_eq!(s.body["trashDays"], 30);
    let c = l.ann.get("/api/v1/library/counts").await;
    assert_eq!(c.body["trash"], 3);
    // Audited per account.
    let a = audit(&l.root, "assets.trash").await;
    assert_eq!(
        a[0]["message"],
        "{actor} removed {count} items of {account} from the vault."
    );
    assert_eq!(a[0]["args"]["count"], 3);
    assert_eq!(a[0]["args"]["actor"], "ann");

    // The viewer may not restore or clear.
    let r = l
        .bob
        .post("/api/v1/library/restore", json!({"ids": pick}))
        .await;
    assert_eq!((r.status, r.code()), (403, "library.trash_forbidden"));
    assert_eq!(
        r.body["message"],
        "Only the account's owner or the super administrator can restore or clear its photos in the trash."
    );
    let r = l
        .bob
        .post("/api/v1/library/purge", json!({"ids": pick}))
        .await;
    assert_eq!((r.status, r.code()), (403, "library.trash_forbidden"));
    let r = l
        .bob
        .post("/api/v1/library/empty-trash", json!({"accounts": [l.a]}))
        .await;
    assert_eq!((r.status, r.code()), (403, "library.trash_forbidden"));
    // Without accounts, the viewer's empty-trash clears nothing of Ann's.
    let r = l.bob.post_empty("/api/v1/library/empty-trash").await;
    assert_eq!(r.body["purged"], 0);
    assert_eq!(list(&l.ann, "area=trash").await.len(), 3);

    // The owner restores one; it comes back where it was.
    let r = l
        .ann
        .post("/api/v1/library/restore", json!({"ids": [pick[0]]}))
        .await;
    assert_eq!(r.body, json!({"restored": 1}));
    assert!(ids(&list(&l.ann, "").await).contains(&pick[0]));
    assert!(events.until("\"reason\":\"restored\"", PATIENCE).await);
    let a = audit(&l.root, "assets.restore").await;
    assert_eq!(
        a[0]["message"],
        "{actor} restored {count} item of {account} from the trash."
    );
    // Restoring what is not in the trash counts nothing.
    let r = l
        .ann
        .post("/api/v1/library/restore", json!({"ids": [pick[0]]}))
        .await;
    assert_eq!(r.body["restored"], 0);
    // Purging something in the library skips it.
    let r = l
        .ann
        .post("/api/v1/library/purge", json!({"ids": [pick[0]]}))
        .await;
    assert_eq!(r.body["purged"], 0);
    assert!(ids(&list(&l.ann, "").await).contains(&pick[0]));

    // Clearing one now removes its files and rows.
    let d = l.ann.get(&format!("/api/v1/assets/{}", pick[1])).await;
    let path = d.body["files"]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["kind"] == "original")
        .unwrap()["path"]
        .as_str()
        .unwrap()
        .to_owned();
    let file = l.t.photos().join("ann").join(&path);
    assert!(file.exists());
    let r = l
        .ann
        .post("/api/v1/library/purge", json!({"ids": [pick[1]]}))
        .await;
    assert_eq!(r.body, json!({"purged": 1}), "{}", r.text);
    assert!(!file.exists(), "the original is deleted from the NAS");
    assert_eq!(
        l.ann
            .get(&format!("/api/v1/assets/{}", pick[1]))
            .await
            .status,
        404
    );
    assert!(events.until("\"reason\":\"purged\"", PATIENCE).await);
    let a = audit(&l.root, "assets.purge").await;
    assert_eq!(
        a[0]["message"],
        "{actor} cleared {count} item of {account} from the trash."
    );
    // Emptying the trash: the rest.
    let r = l
        .ann
        .post("/api/v1/library/empty-trash", json!({"accounts": [l.a]}))
        .await;
    assert_eq!(r.body, json!({"purged": 1}), "{}", r.text);
    assert_eq!(list(&l.ann, "area=trash").await.len(), 0);
    let r = l
        .ann
        .post("/api/v1/library/empty-trash", json!({"accounts": []}))
        .await;
    assert_eq!((r.status, r.code()), (422, "validation.failed"));
    let r = l
        .ann
        .post(
            "/api/v1/library/empty-trash",
            json!({"accounts": ["99999"]}),
        )
        .await;
    assert_eq!((r.status, r.code()), (404, "not_found"));
    // A purged item does not come back with the next sync.
    sync_now(&l.ann, &l.a).await;
    settled(&l.ann, &l.a, "ok").await;
    assert_eq!(
        l.ann
            .get(&format!("/api/v1/assets/{}", pick[1]))
            .await
            .status,
        404
    );
    assert_eq!(list(&l.ann, "").await.len(), all.len() - 2);
    drop(l.synthetic);
}

#[tokio::test]
async fn what_left_icloud_is_listed_for_review_and_removed_from_there() {
    let l = library().await;
    // Three photos leave iCloud.
    let gone: Vec<String> = l
        .synthetic
        .items
        .iter()
        .filter(|i| !i.hidden)
        .take(3)
        .map(|i| i.asset.clone())
        .collect();
    for g in &gone {
        l.fake.expunge(g);
    }
    sync_now(&l.ann, &l.a).await;
    settled(&l.ann, &l.a, "ok").await;
    // They stay in the library, looking like the others.
    let all = list(&l.ann, "").await;
    assert_eq!(all.iter().filter(|i| i["inIcloud"] == false).count(), 3);
    // The review: the last to leave first, grouped by the day they left.
    let today = icv_server::util::rfc3339(icv_server::util::now_ms());
    let from = {
        let day = icv_catalog::time::Day::of_local_ms(icv_server::util::now_ms() - 29 * 86_400_000);
        day.to_string()
    };
    let review = list(&l.ann, &format!("order=left&inIcloud=false&from={from}")).await;
    assert_eq!(review.len(), 3);
    assert!(
        review
            .iter()
            .all(|i| i["leftIcloudAt"].as_str().unwrap() <= today.as_str())
    );
    let b = l
        .ann
        .get(&format!(
            "/api/v1/library/buckets?order=left&inIcloud=false&from={from}&granularity=day"
        ))
        .await;
    assert_eq!(b.body["total"], 3);
    // Removing them from there: two of the photos only the vault has.
    let pick = ids(&review[..2]);
    let r = l
        .ann
        .post("/api/v1/library/remove", json!({"ids": pick}))
        .await;
    assert_eq!(r.body, json!({"removed": 2, "vaultOnly": 2}));
    let review = list(&l.ann, &format!("order=left&inIcloud=false&from={from}")).await;
    assert_eq!(review.len(), 1);
    let s = l.ann.get("/api/v1/vault/summary").await;
    assert_eq!(s.body["onlyInVaultCount"], 1);
    // Restored: back in the review.
    l.ann
        .post("/api/v1/library/restore", json!({"ids": pick}))
        .await;
    let review = list(&l.ann, &format!("order=left&inIcloud=false&from={from}")).await;
    assert_eq!(review.len(), 3);
}

#[tokio::test]
async fn hidden_items_in_the_trash_stay_hidden() {
    let l = library().await;
    l.ann
        .post("/api/v1/session/elevate", json!({"password": PASSWORD}))
        .await;
    let hidden = list(&l.ann, "area=hidden").await;
    let h = hidden[0]["id"].as_str().unwrap().to_owned();
    let r = l
        .ann
        .post("/api/v1/library/remove", json!({"ids": [h]}))
        .await;
    assert_eq!(r.body["removed"], 1);
    assert_eq!(list(&l.ann, "area=trash").await.len(), 1);
    // Another browser, not elevated: neither listed, counted nor named.
    let other = l.t.client();
    other.sign_in("ann", PASSWORD).await;
    assert_eq!(list(&other, "area=trash").await.len(), 0);
    let c = other.get("/api/v1/library/counts").await;
    assert_eq!(c.body["trash"], 0);
    assert_eq!(
        other.get("/api/v1/vault/summary").await.body["trashCount"],
        0
    );
    let r = other
        .post("/api/v1/library/restore", json!({"ids": [h]}))
        .await;
    assert_eq!((r.status, r.code()), (404, "not_found"));
    // Emptying from there leaves it.
    let r = other.post_empty("/api/v1/library/empty-trash").await;
    assert_eq!(r.body["purged"], 0);
    // Restored by the elevated browser, it is hidden again.
    let r = l
        .ann
        .post("/api/v1/library/restore", json!({"ids": [h]}))
        .await;
    assert_eq!(r.body["restored"], 1);
    assert!(ids(&list(&l.ann, "area=hidden").await).contains(&h));
}

#[tokio::test]
async fn the_trash_period_ends_by_itself() {
    let l = library().await;
    let all = list(&l.ann, "").await;
    let pick = ids(&all[..2]);
    l.ann
        .post("/api/v1/library/remove", json!({"ids": pick}))
        .await;
    let mut events = Events::open(&l.ann, None).await;
    // Removed 31 days ago.
    {
        let path = l.t.catalog.path().unwrap().to_path_buf();
        let conn = rusqlite::Connection::open(path).unwrap();
        conn.execute(
            "UPDATE assets SET trashed_at = trashed_at - 31 * 86400000 WHERE area = 2",
            [],
        )
        .unwrap();
    }
    // What the scheduler does every hour for accounts that do not sync.
    let account = AccountId::new(l.a.parse().unwrap());
    let report =
        l.t.server()
            .state()
            .engine()
            .expire_trash(account)
            .await
            .unwrap();
    assert_eq!(report.purged, 2);
    assert!(events.until("\"reason\":\"purged\"", PATIENCE).await);
    assert_eq!(list(&l.ann, "area=trash").await.len(), 0);
    let a = audit(&l.root, "assets.purge").await;
    assert_eq!(
        a[0]["message"],
        "{count} items of {account} were deleted from the NAS after {days} days in the trash."
    );
    assert_eq!(a[0]["args"]["days"], 30);
    assert_eq!(a[0]["args"]["count"], 2);
    assert_eq!(a[0]["actorName"], "system");
    // And a sync does the same at its end.
    let more = ids(&list(&l.ann, "").await[..1]);
    l.ann
        .post("/api/v1/library/remove", json!({"ids": more}))
        .await;
    {
        let path = l.t.catalog.path().unwrap().to_path_buf();
        let conn = rusqlite::Connection::open(path).unwrap();
        conn.execute(
            "UPDATE assets SET trashed_at = trashed_at - 31 * 86400000 WHERE area = 2",
            [],
        )
        .unwrap();
    }
    sync_now(&l.ann, &l.a).await;
    settled(&l.ann, &l.a, "ok").await;
    assert_eq!(list(&l.ann, "area=trash").await.len(), 0);
    let _ = Actor::system();
}

#[tokio::test]
async fn purging_waits_for_a_sync_and_restoring_does_not() {
    let fake = Fake::start();
    library::populate(&fake, 0, 12);
    fake.add_apple_account(AppleAccount::new("ann@example.invalid", PW));
    let t = TestServer::with_fake_media(&fake, media_without_tools(), |_| {}).await;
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
    let all = list(&ann, "").await;
    let pick = ids(&all[..2]);
    ann.post("/api/v1/library/remove", json!({"ids": pick}))
        .await;
    // A slow sync runs.
    fake.add_photos(100, 30);
    fake.state.lock().unwrap().download_delay_ms = 150;
    sync_now(&ann, &a).await;
    assert!(
        eventually(PATIENCE, || {
            let ann = ann.clone();
            let a = a.clone();
            async move { !ann.get(&format!("/api/v1/accounts/{a}")).await.body["sync"].is_null() }
        })
        .await
    );
    let r = ann
        .post("/api/v1/library/purge", json!({"ids": [pick[0]]}))
        .await;
    assert_eq!((r.status, r.code()), (409, "sync.already_running"));
    let r = ann
        .post("/api/v1/library/restore", json!({"ids": [pick[1]]}))
        .await;
    assert_eq!(r.body, json!({"restored": 1}), "{}", r.text);
    fake.state.lock().unwrap().download_delay_ms = 0;
    settled(&ann, &a, "ok").await;
    let r = ann
        .post("/api/v1/library/purge", json!({"ids": [pick[0]]}))
        .await;
    assert_eq!(r.body, json!({"purged": 1}));
    drop(root);
}

#[tokio::test]
async fn mirror_mode_sends_what_left_icloud_to_the_trash_without_a_person() {
    let l = library().await;
    let r = l
        .ann
        .patch(
            &format!("/api/v1/accounts/{}", l.a),
            json!({"policy": {"mode": "mirror", "mirrorAfterDays": 0, "trashDays": 30},
                   "confirmMirror": true}),
        )
        .await;
    assert_eq!(r.status, 200, "{}", r.text);
    let gone = l
        .synthetic
        .items
        .iter()
        .find(|i| !i.hidden)
        .unwrap()
        .asset
        .clone();
    let mut events = Events::open(&l.ann, None).await;
    l.fake.expunge(&gone);
    sync_now(&l.ann, &l.a).await;
    settled(&l.ann, &l.a, "ok").await;
    let trash = list(&l.ann, "area=trash").await;
    assert_eq!(trash.len(), 1, "{trash:?}");
    // In the trash with nobody as the one who removed it.
    assert!(trash[0].get("trashedBy").is_some());
    assert!(trash[0]["trashedBy"].is_null());
    assert_eq!(trash[0]["inIcloud"], false);
    assert!(
        events.until("\"reason\":\"removed\"", PATIENCE).await,
        "{}",
        events.seen
    );
}

#[tokio::test]
async fn removal_days_follow_the_viewers_offset_from_utc() {
    use icv_catalog::time::Day;
    let l = library().await;
    let all = list(&l.ann, "").await;
    let pick = ids(&all[..2]);
    let r = l
        .ann
        .post("/api/v1/library/remove", json!({"ids": pick}))
        .await;
    assert_eq!(r.status, 200, "{}", r.text);
    let trashed = list(&l.ann, "area=trash").await;
    let at: Vec<i64> = trashed
        .iter()
        .map(|i| icv_server::util::parse_rfc3339(i["trashedAt"].as_str().unwrap()).unwrap())
        .collect();
    // Fourteen hours east and twelve west are always on different days.
    for offset in [840i64, -720, 0] {
        let off_ms = offset * 60_000;
        let mut want: Vec<String> = at
            .iter()
            .map(|t| Day::of_local_ms(t + off_ms).to_string())
            .collect();
        want.sort();
        want.dedup();
        want.reverse();
        let r = l
            .ann
            .get(&format!(
                "/api/v1/library/buckets?area=trash&granularity=day&utcOffset={offset}"
            ))
            .await;
        assert_eq!(r.status, 200, "{}", r.text);
        let buckets = r.body["buckets"].as_array().unwrap();
        let keys: Vec<&str> = buckets.iter().map(|b| b["key"].as_str().unwrap()).collect();
        assert_eq!(keys, want, "{offset}: {}", r.text);
        // A day's start lists it from its newest item.
        let start = buckets[0]["start"].as_str().unwrap();
        let page = list(
            &l.ann,
            &format!("area=trash&utcOffset={offset}&after={start}"),
        )
        .await;
        assert_eq!(page.len(), 2, "{offset}");
        // The days bound the list at the same offset.
        let day = &want[0];
        let from = list(&l.ann, &format!("area=trash&utcOffset={offset}&from={day}")).await;
        assert_eq!(from.len(), 2, "{offset}");
        let later = Day::from_number(Day::of_local_ms(at[0] + off_ms).number() + 1).to_string();
        let none = list(
            &l.ann,
            &format!("area=trash&utcOffset={offset}&from={later}"),
        )
        .await;
        assert!(none.is_empty(), "{offset}");
        let before = list(
            &l.ann,
            &format!("area=trash&utcOffset={offset}&until={day}"),
        )
        .await;
        assert!(before.is_empty(), "{offset}");
    }
    let months = l
        .ann
        .get("/api/v1/library/buckets?area=trash&granularity=month&utcOffset=840")
        .await;
    assert_eq!(
        months.body["buckets"][0]["key"],
        Day::of_local_ms(at[0] + 840 * 60_000).to_string()[..7],
        "{}",
        months.text
    );
    for bad in ["1081", "-1081", "8h", "1.5"] {
        let r = l
            .ann
            .get(&format!(
                "/api/v1/library/buckets?area=trash&granularity=day&utcOffset={bad}"
            ))
            .await;
        assert_eq!(r.status, 422, "{bad}: {}", r.text);
        assert_eq!(r.body["fields"]["utcOffset"]["code"], "value.invalid");
    }
}
