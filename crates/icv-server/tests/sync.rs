//! Syncs from the website and the event stream: starting one now, a dry
//! run, pausing, resuming and cancelling, the progress the stream carries
//! to those who may see or manage the account (and not to others, also
//! after their access is taken away), replay of missed events after a
//! reconnect, and the history.

mod common;

use std::time::Duration;

use common::*;
use icv_testkit::{AppleAccount, Fake};
use serde_json::json;

const PW: &str = "apple password 1";

fn slow_fake(photos: u64, delay_ms: u64) -> Fake {
    let fake = Fake::start();
    fake.add_photos(0, photos);
    fake.add_apple_account(AppleAccount::new("ann@example.invalid", PW));
    fake.state.lock().unwrap().download_delay_ms = delay_ms;
    fake
}

#[tokio::test]
async fn syncs_are_started_paused_resumed_and_cancelled_with_live_progress() {
    let fake = slow_fake(40, 120);
    let t = TestServer::with_fake(&fake, |_| {}).await;
    let root = t.setup().await;
    let (ada, _) = t.user(&root, "ada", "admin").await;
    let (ann, _) = t.user(&root, "ann", "user").await;
    let (bob, bob_id) = t.user(&root, "bob", "user").await;
    let (cat, _) = t.user(&root, "cat", "user").await;
    let account = link_account(
        &t,
        &fake,
        &ann,
        "ann@example.invalid",
        PW,
        json!({"firstRun": "none", "viewerIds": [bob_id.to_string()]}),
    )
    .await;
    let mut ann_events = Events::open(&ann, None).await;
    let mut bob_events = Events::open(&bob, None).await;
    let mut cat_events = Events::open(&cat, None).await;
    let mut ada_events = Events::open(&ada, None).await;
    let path = format!("/api/v1/accounts/{account}");
    let r = ann.post_empty(&format!("{path}/sync")).await;
    assert_eq!(r.status, 202, "{}", r.text);
    assert_eq!(r.body["state"], "running");
    assert_eq!(r.body["cause"], "manual");
    assert_eq!(r.body["kind"], "full");
    assert_eq!(r.body["startedBy"]["username"], "ann");
    let run = r.body["runId"].as_str().unwrap().to_owned();
    let r = ann.post_empty(&format!("{path}/sync")).await;
    assert_eq!((r.status, r.code()), (409, "sync.already_running"));
    // Progress reaches the owner, the viewer and the administrator.
    let marker = format!("\"accountId\":\"{account}\"");
    for e in [&mut ann_events, &mut bob_events, &mut ada_events] {
        assert!(
            e.until("event: sync.progress", PATIENCE).await,
            "{}",
            e.seen
        );
        assert!(e.seen.contains(&marker));
    }
    // Downloading, then paused: nothing moves.
    let mut downloading = false;
    let end = tokio::time::Instant::now() + PATIENCE;
    while tokio::time::Instant::now() < end {
        let p = ann.get(&path).await.body["sync"].clone();
        if p["stage"] == "downloading" && p["done"].as_u64().unwrap_or(0) > 0 {
            downloading = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    assert!(downloading, "the run never got to downloading");
    let r = ann.post_empty(&format!("{path}/sync/pause")).await;
    assert_eq!(
        (r.status, r.body["state"].clone()),
        (200, json!("paused")),
        "{}",
        r.text
    );
    // Requests under way finish; then nothing more reaches iCloud.
    let id = icv_catalog::AccountId::new(account.parse().unwrap());
    let engine = t.server().state().engine();
    assert!(
        eventually(PATIENCE, || async {
            engine.requests_under_way(id) == Some(0)
        })
        .await
    );
    let served = fake.counters.get(icv_testkit::Endpoint::Download);
    // (A window to see that nothing starts; it cannot fail a paused run.)
    tokio::time::sleep(Duration::from_millis(1500)).await;
    let p = ann.get(&path).await.body["sync"].clone();
    assert_eq!(p["state"], "paused");
    assert_eq!(engine.requests_under_way(id), Some(0));
    assert_eq!(
        fake.counters.get(icv_testkit::Endpoint::Download),
        served,
        "nothing is downloaded while paused"
    );
    assert_eq!(
        ada.get("/api/v1/sync/schedule").await.body["items"][0]["paused"],
        true
    );
    let r = ann.post_empty(&format!("{path}/sync/resume")).await;
    assert_eq!(r.body["state"], "running", "{}", r.text);
    // Bob's access is taken away: his stream hears no more of it.
    ann.delete(&format!("{path}/viewers/{bob_id}")).await;
    bob_events.drain(Duration::from_millis(300)).await;
    let bob_before = bob_events.seen.len();
    // Cancelled: the run ends as such.
    let r = ann.post_empty(&format!("{path}/sync/cancel")).await;
    assert_eq!(r.status, 204, "{}", r.text);
    assert!(ann_events.until("event: sync.finished", PATIENCE).await);
    assert!(ann_events.seen.contains(&format!("\"runId\":\"{run}\"")));
    let d = settled(&ann, &account, "new").await;
    assert!(d["sync"].is_null());
    let r = ann.post_empty(&format!("{path}/sync/cancel")).await;
    assert_eq!((r.status, r.code()), (409, "sync.not_running"));
    let h = ann.get(&format!("{path}/runs")).await;
    assert_eq!(h.body["items"][0]["status"], "cancelled", "{}", h.text);
    assert_eq!(h.body["items"][0]["startedBy"]["username"], "ann");
    bob_events.drain(Duration::from_millis(300)).await;
    assert!(
        !bob_events.seen[bob_before..].contains(&marker),
        "a former viewer still hears of the account: {}",
        &bob_events.seen[bob_before..]
    );
    // Someone unrelated heard nothing of it.
    cat_events.drain(Duration::from_millis(200)).await;
    assert!(!cat_events.seen.contains(&marker), "{}", cat_events.seen);
    assert!(!cat_events.seen.contains("sync.progress"));
    // A dry run lists, writes nothing; its plan names files only for those
    // who see the photos.
    fake.state.lock().unwrap().download_delay_ms = 0;
    let r = ann
        .post(&format!("{path}/sync"), json!({"dryRun": true}))
        .await;
    assert_eq!(r.status, 202, "{}", r.text);
    assert_eq!(r.body["kind"], "dry_run");
    let dry = r.body["runId"].as_str().unwrap().to_owned();
    settled(&ann, &account, "new").await;
    let r = ann.get(&format!("{path}/runs/{dry}")).await;
    assert_eq!(r.body["status"], "succeeded", "{}", r.text);
    // What the cancelled run left queued is still to download.
    assert!(
        r.body["plan"]["already_pending"].as_i64().unwrap() > 0,
        "{}",
        r.text
    );
    assert!(r.body["plan"]["sample_paths"].is_array());
    let r = ada.get(&format!("{path}/runs/{dry}")).await;
    assert!(r.body["plan"]["sample_paths"].is_null(), "{}", r.text);
    assert_eq!(cat.get(&format!("{path}/runs/{dry}")).await.status, 404);
    // A real sync goes to the end.
    sync_now(&ann, &account).await;
    let d = settled(&ann, &account, "ok").await;
    assert_eq!(d["itemCount"], 40);
}

#[tokio::test]
async fn a_reconnecting_stream_gets_what_it_missed() {
    let fake = slow_fake(3, 0);
    let t = TestServer::with_fake(&fake, |o| o.event_buffer = 8).await;
    let root = t.setup().await;
    let (ann, _) = t.user(&root, "ann", "user").await;
    let account = link_account(
        &t,
        &fake,
        &ann,
        "ann@example.invalid",
        PW,
        json!({"firstRun": "none"}),
    )
    .await;
    let first = Events::open(&ann, None).await;
    let ready = first.ids()[0].clone();
    drop(first);
    // While away: a sync and a change.
    sync_now(&ann, &account).await;
    settled(&ann, &account, "ok").await;
    ann.patch(
        &format!("/api/v1/accounts/{account}"),
        json!({"name": "Renamed"}),
    )
    .await;
    let mut back = Events::open(&ann, Some(&ready)).await;
    assert!(
        back.until("event: sync.finished", PATIENCE).await,
        "{}",
        back.seen
    );
    assert!(back.until("event: account.updated", PATIENCE).await);
    // In order, each once, newer than where it left off.
    let ids: Vec<u64> = back
        .ids()
        .iter()
        .skip(1)
        .map(|i| i.parse().unwrap())
        .collect();
    assert!(ids.windows(2).all(|w| w[0] < w[1]), "{}", back.seen);
    assert!(ids.iter().all(|i| *i > ready.parse::<u64>().unwrap()));
    assert!(!back.seen.contains("event: lagged"));
    // An id older than what is kept: reload.
    for _ in 0..12 {
        ann.patch(
            &format!("/api/v1/accounts/{account}"),
            json!({"name": "Again"}),
        )
        .await;
    }
    let mut old = Events::open(&ann, Some(&ready)).await;
    assert!(old.until("event: lagged", PATIENCE).await, "{}", old.seen);
    // An id the server never gave: reload too.
    let mut odd = Events::open(&ann, Some("99999999999999999999")).await;
    assert!(odd.until("event: lagged", PATIENCE).await, "{}", odd.seen);
}

#[tokio::test]
async fn a_stream_opened_during_a_run_gets_its_progress_at_once() {
    let fake = slow_fake(20, 200);
    let t = TestServer::with_fake(&fake, |_| {}).await;
    let root = t.setup().await;
    let (ann, _) = t.user(&root, "ann", "user").await;
    let account = link_account(
        &t,
        &fake,
        &ann,
        "ann@example.invalid",
        PW,
        json!({"firstRun": "none"}),
    )
    .await;
    sync_now(&ann, &account).await;
    // Under way (and paused, so it is still under way when the stream
    // opens, however slow the machine).
    let path = format!("/api/v1/accounts/{account}");
    assert!(
        eventually(PATIENCE, || async {
            ann.get(&path).await.body["sync"]["stage"] == "downloading"
        })
        .await
    );
    let r = ann.post_empty(&format!("{path}/sync/pause")).await;
    assert_eq!(r.status, 200, "{}", r.text);
    let mut e = Events::open(&ann, None).await;
    assert!(e.until("event: sync.progress", PATIENCE).await);
    // At once: the first event after `ready`, before anything else.
    let events: Vec<&str> = e
        .seen
        .lines()
        .filter_map(|l| l.strip_prefix("event: "))
        .collect();
    assert_eq!(events[..2], ["ready", "sync.progress"], "{}", e.seen);
    ann.post_empty(&format!("{path}/sync/cancel")).await;
    settled(&ann, &account, "new").await;
}
