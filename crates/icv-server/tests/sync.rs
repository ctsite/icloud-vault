//! Syncs from the website and the event stream: starting one now, a dry
//! run, pausing, resuming and cancelling, the progress the stream carries
//! to those who may see or manage the account (and not to others, also
//! after their access is taken away), replay of missed events after a
//! reconnect, and the history.

mod common;

use std::time::Duration;

use common::*;
use icv_testkit::{AppleAccount, AuthFault, AuthStep, Endpoint, Fake, Fault};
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
    bob_events.settle().await;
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
    bob_events.settle().await;
    assert!(
        !bob_events.seen[bob_before..].contains(&marker),
        "a former viewer still hears of the account: {}",
        &bob_events.seen[bob_before..]
    );
    // Someone unrelated heard nothing of it.
    cat_events.settle().await;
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

/// The account `account` in `GET /accounts` as `c` sees it.
async fn listed(c: &common::Client, account: &str) -> serde_json::Value {
    let r = c.get("/api/v1/accounts").await;
    assert_eq!(r.status, 200, "{}", r.text);
    r.body["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|a| a["id"] == account)
        .cloned()
        .unwrap_or_else(|| panic!("{account} is not listed: {}", r.text))
}

fn ms_of(time: &serde_json::Value) -> i64 {
    let t = time
        .as_str()
        .unwrap_or_else(|| panic!("not a time: {time}"));
    icv_server::util::parse_rfc3339(t).unwrap_or_else(|| panic!("not a time: {t}"))
}

#[tokio::test]
async fn a_run_apple_slows_down_says_until_when_it_waits() {
    let fake = slow_fake(6, 0);
    // Waits of up to 12 seconds, so even a slow machine sees one.
    let t = TestServer::with_fake_engine(
        &fake,
        |_| {},
        |c| c.max_throttle_wait = Duration::from_secs(12),
    )
    .await;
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
    let mut events = Events::open(&ann, None).await;
    // Apple asks to wait 10 seconds: the run waits, still running, and
    // says until when (the list, and the stream as the wait starts).
    let asked = t.clock().now_ms();
    fake.fail_next(Endpoint::Zones, Fault::Status(503, "THROTTLED", Some(10)));
    sync_now(&ann, &account).await;
    let mut waiting = serde_json::Value::Null;
    let end = tokio::time::Instant::now() + PATIENCE;
    while tokio::time::Instant::now() < end {
        let a = listed(&ann, &account).await;
        if a["sync"]["waitingUntil"].is_string() {
            assert_eq!(a["sync"]["state"], "running");
            waiting = a["sync"]["waitingUntil"].clone();
            break;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    assert!(waiting.is_string(), "the run never said it waits");
    let until = ms_of(&waiting);
    assert!(
        until >= asked + 9_000 && until <= t.clock().now_ms() + 10_500,
        "{until} vs {asked}"
    );
    assert!(
        events.until("\"waitingUntil\":\"", PATIENCE).await,
        "{}",
        events.seen
    );
    // Once the wait is over the run goes on, and the stream says the wait
    // ended.
    let detail = settled(&ann, &account, "ok").await;
    assert!(detail["statusDetail"].is_null() && detail["syncWait"].is_null());
    assert!(events.until("event: sync.finished", PATIENCE).await);
    let after_wait = events
        .seen
        .split("\"waitingUntil\":\"")
        .nth(1)
        .unwrap()
        .to_owned();
    assert!(
        after_wait.contains("\"waitingUntil\":null"),
        "{}",
        events.seen
    );
}

#[tokio::test]
async fn after_apple_stopped_a_run_manual_syncs_wait_as_long_as_it_asked() {
    let fake = slow_fake(4, 0);
    let t = TestServer::with_fake(&fake, |_| {}).await;
    let root = t.setup().await;
    let (ann, _) = t.user(&root, "ann", "user").await;
    let (bob, bob_id) = t.user(&root, "bob", "user").await;
    let account = link_account(
        &t,
        &fake,
        &ann,
        "ann@example.invalid",
        PW,
        json!({"firstRun": "none", "viewerIds": [bob_id.to_string()]}),
    )
    .await;
    // Apple keeps asking to slow down (without a wait, five times, so the
    // test is quick), and the sixth time asks for ten minutes: the run
    // stops.
    for _ in 0..5 {
        fake.fail_next(Endpoint::Zones, Fault::Status(503, "THROTTLED", Some(0)));
    }
    fake.fail_next(Endpoint::Zones, Fault::Status(503, "THROTTLED", Some(600)));
    sync_now(&ann, &account).await;
    let detail = settled(&ann, &account, "error").await;
    assert_eq!(detail["statusDetail"]["code"], "sync.throttled");
    // The detail carries it once (the summary's, flattened).
    let raw = ann.get(&format!("/api/v1/accounts/{account}")).await.text;
    assert_eq!(raw.matches("\"statusDetail\"").count(), 1, "{raw}");

    // The list says why and until when, to the owner and the viewer alike,
    // and to the administrators managing it.
    let mut rows = vec![listed(&ann, &account).await, listed(&bob, &account).await];
    let r = root.get("/api/v1/accounts?scope=manage").await;
    rows.extend(
        r.body["items"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|a| a["id"] == account.as_str())
            .cloned(),
    );
    assert_eq!(rows.len(), 3, "{}", r.text);
    for a in rows {
        assert_eq!(a["status"], "error");
        assert_eq!(a["statusDetail"]["code"], "sync.throttled");
        assert_eq!(a["statusDetail"]["args"]["retryAfterSeconds"], 600);
        assert_eq!(a["syncWait"]["fromApple"], true);
        assert_eq!(
            ms_of(&a["syncWait"]["until"]),
            ms_of(&a["statusSince"]) + 600_000
        );
    }
    let until = listed(&ann, &account).await["syncWait"]["until"].clone();

    // Manual syncs, dry runs and retries are refused and reach nothing.
    let validated = fake.count(Endpoint::Validate);
    let listed_zones = fake.count(Endpoint::Zones);
    let path = format!("/api/v1/accounts/{account}");
    let r = ann.post_empty(&format!("{path}/sync")).await;
    assert_eq!((r.status, r.code()), (429, "sync.too_soon"), "{}", r.text);
    assert_eq!(r.body["args"]["retryAt"], until);
    assert!(
        r.body["args"]["minutes"] == 10 || r.body["args"]["minutes"] == 9,
        "{}",
        r.text
    );
    let left = r.body["args"]["retryAfterSeconds"].as_u64().unwrap();
    // (A slow machine may take a while between the run's end and the request.)
    assert!((540..=600).contains(&left), "{left}");
    assert_eq!(r.header("retry-after"), Some(left.to_string().as_str()));
    assert!(
        r.body["message"]
            .as_str()
            .unwrap()
            .starts_with("Apple asked to slow down. Wait {minutes} minutes"),
        "{}",
        r.text
    );
    let r = ann
        .post(&format!("{path}/sync"), json!({"dryRun": true}))
        .await;
    assert_eq!((r.status, r.code()), (429, "sync.too_soon"), "{}", r.text);
    let r = ann
        .post(&format!("{path}/failures/retry"), json!({"ids": null}))
        .await;
    assert_eq!((r.status, r.code()), (429, "sync.too_soon"), "{}", r.text);
    let r = root.post_empty(&format!("{path}/sync")).await;
    assert_eq!((r.status, r.code()), (429, "sync.too_soon"), "{}", r.text);
    // A viewer may not start one at all.
    let r = bob.post_empty(&format!("{path}/sync")).await;
    assert_eq!(r.status, 403, "{}", r.text);
    assert_eq!(fake.count(Endpoint::Validate), validated);
    assert_eq!(fake.count(Endpoint::Zones), listed_zones);

    // In its last minute it is still refused, in a minute.
    t.advance(Duration::from_secs(9 * 60));
    let r = ann.post_empty(&format!("{path}/sync")).await;
    assert_eq!((r.status, r.code()), (429, "sync.too_soon"), "{}", r.text);
    assert_eq!(r.body["args"]["minutes"], 1);
    assert!(
        r.body["message"]
            .as_str()
            .unwrap()
            .contains("Wait {minutes} minute before"),
        "{}",
        r.text
    );

    // Once it has passed: no wait, the reason stays, and a sync may start.
    t.advance(Duration::from_secs(61));
    let a = listed(&ann, &account).await;
    assert!(a["syncWait"].is_null(), "{a}");
    assert_eq!(a["statusDetail"]["code"], "sync.throttled");
    sync_now(&ann, &account).await;
    let detail = settled(&ann, &account, "ok").await;
    assert!(detail["statusDetail"].is_null() && detail["syncWait"].is_null());
}

#[tokio::test]
async fn without_a_time_from_apple_manual_syncs_wait_fifteen_minutes() {
    let fake = slow_fake(2, 0);
    fake.drive_sample();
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
    // Apple slows down the check of the session, naming no time: the run
    // stops at once.
    fake.apple(|i| i.fail_next(AuthStep::Validate, AuthFault::Status(503)));
    sync_now(&ann, &account).await;
    settled(&ann, &account, "error").await;
    let a = listed(&ann, &account).await;
    assert_eq!(a["statusDetail"]["code"], "sync.throttled");
    assert!(
        a["statusDetail"]["args"]["retryAfterSeconds"].is_null(),
        "{a}"
    );
    assert_eq!(a["syncWait"]["fromApple"], false);
    assert_eq!(
        ms_of(&a["syncWait"]["until"]),
        ms_of(&a["statusSince"]) + 15 * 60_000
    );
    let path = format!("/api/v1/accounts/{account}");
    let r = ann.post_empty(&format!("{path}/sync")).await;
    assert_eq!((r.status, r.code()), (429, "sync.too_soon"), "{}", r.text);
    assert!(
        r.body["args"]["minutes"] == 15 || r.body["args"]["minutes"] == 14,
        "{}",
        r.text
    );
    // Turning the files on asks for a run now: it is left to the schedule.
    let validated = fake.apple_stats("ann@example.invalid").validations;
    let folder = t.photos().join("ann-files");
    let r = ann
        .put(
            &format!("{path}/files"),
            json!({"enabled": true, "folder": folder.display().to_string(), "startSync": true}),
        )
        .await;
    assert_eq!(r.status, 200, "{}", r.text);
    tokio::time::sleep(Duration::from_millis(300)).await;
    let a = listed(&ann, &account).await;
    assert!(a["sync"].is_null() && a["syncWait"].is_object(), "{a}");
    assert_eq!(
        fake.apple_stats("ann@example.invalid").validations,
        validated
    );
    t.advance(Duration::from_secs(15 * 60 + 1));
    assert!(listed(&ann, &account).await["syncWait"].is_null());
    sync_now(&ann, &account).await;
    settled(&ann, &account, "ok").await;
}

#[tokio::test]
async fn other_errors_and_turned_off_accounts_have_no_wait() {
    let fake = slow_fake(2, 0);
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
    // An unexpected answer from Apple: an error, but no wait.
    fake.apple(|i| i.fail_next(AuthStep::Validate, AuthFault::Status(500)));
    sync_now(&ann, &account).await;
    settled(&ann, &account, "error").await;
    let a = listed(&ann, &account).await;
    assert_eq!(a["statusDetail"]["code"], "sync.icloud_error");
    assert!(a["syncWait"].is_null());
    // Throttled, then turned off: neither the reason nor the wait shows.
    fake.apple(|i| i.fail_next(AuthStep::Validate, AuthFault::Throttled(300)));
    sync_now(&ann, &account).await;
    settled(&ann, &account, "error").await;
    assert!(listed(&ann, &account).await["syncWait"].is_object());
    let r = root
        .patch(
            &format!("/api/v1/accounts/{account}"),
            json!({"enabled": false}),
        )
        .await;
    assert_eq!(r.status, 200, "{}", r.text);
    let a = listed(&ann, &account).await;
    assert_eq!(a["status"], "disabled");
    assert!(
        a["statusDetail"].is_null() && a["syncWait"].is_null(),
        "{a}"
    );
    let r = ann
        .post_empty(&format!("/api/v1/accounts/{account}/sync"))
        .await;
    assert_eq!(
        (r.status, r.code()),
        (409, "account.disabled"),
        "{}",
        r.text
    );
}
