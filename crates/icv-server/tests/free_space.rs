//! Freeing iCloud space against the real server and the fake iCloud: who
//! may (the owner only, never in mirror mode, never for an account turned
//! off), what can be chosen, the password every time, the countdown and
//! cancelling, batches, busy answers and "try again", stopping, the audit
//! log, notifications and events, a restart, and what other users see of
//! it (nothing).

mod common;

use std::time::Duration;

use common::*;
use icv_testkit::{AppleAccount, Endpoint, Fake, Fault, ItemState, NewItem};
use serde_json::{Value, json};

const PW: &str = "apple password 1";

struct World {
    t: TestServer,
    fake: Fake,
    root: Client,
    ada: Client,
    ann: Client,
    bob: Client,
    cat: Client,
    account: String,
    /// The fake's asset records of the six photos, oldest first.
    photos: Vec<String>,
}

fn quick(o: &mut icv_server::state::ServerOptions, countdown_ms: u64, batch: usize) {
    waits(o, countdown_ms, batch, Duration::from_millis(50));
}

fn waits(
    o: &mut icv_server::state::ServerOptions,
    countdown_ms: u64,
    batch: usize,
    busy: Duration,
) {
    o.free_space.countdown = Duration::from_millis(countdown_ms);
    o.free_space.batch_size = batch;
    o.free_space.busy_waits = [busy, busy * 2];
}

/// Ann owns an account of six photos and a Live Photo; Bob views it; Ada
/// is an administrator, Cat a user who sees nothing of it.
async fn world(countdown_ms: u64, batch: usize) -> World {
    world_with(countdown_ms, batch, Duration::from_millis(50)).await
}

async fn world_with(countdown_ms: u64, batch: usize, busy: Duration) -> World {
    let fake = Fake::start();
    let photos = fake.add_photos(0, 6);
    let mut live = NewItem::photo(40);
    live.live = true;
    fake.add(40, live);
    fake.add_apple_account(AppleAccount::new("ann@example.invalid", PW));
    let t = TestServer::with_fake(&fake, |o| waits(o, countdown_ms, batch, busy)).await;
    let root = t.setup().await;
    let (ada, _) = t.user(&root, "ada", "admin").await;
    let (ann, _) = t.user(&root, "ann", "user").await;
    let r = ann
        .patch("/api/v1/me", json!({"displayName": "Ann Lin"}))
        .await;
    assert_eq!(r.status, 200, "{}", r.text);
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
        fake,
        root,
        ada,
        ann,
        bob,
        cat,
        account,
        photos,
    }
}

fn path(w: &World, rest: &str) -> String {
    format!("/api/v1/accounts/{}/free-space/{rest}", w.account)
}

async fn run_until(c: &Client, id: &str, done: impl Fn(&Value) -> bool) -> Value {
    let end = tokio::time::Instant::now() + PATIENCE;
    let mut last = Value::Null;
    while tokio::time::Instant::now() < end {
        let r = c.get(&format!("/api/v1/free-space/runs/{id}")).await;
        assert_eq!(r.status, 200, "{}", r.text);
        last = r.body;
        if done(&last) {
            return last;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("the run never got there: {last}");
}

fn ended(v: &Value) -> bool {
    v["state"] == "finished" || v["state"] == "cancelled"
}

async fn start(w: &World, selection: Value, count: i64) -> Resp {
    w.ann
        .post(
            &path(w, "runs"),
            json!({"selection": selection, "count": count, "password": PASSWORD}),
        )
        .await
}

fn all() -> Value {
    json!({"criteria": {"taken": "range"}, "exclude": []})
}

#[tokio::test]
async fn only_the_owner_frees_space_and_only_what_is_safely_backed_up() {
    let w = world(10_000, 200).await;
    let r = w.ann.get("/api/v1/free-space/limits").await;
    assert_eq!(r.status, 200, "{}", r.text);
    assert_eq!(r.body["maxPerRun"], 10_000);
    assert_eq!(r.body["batchSize"], 200);
    assert_eq!(r.body["recheckDays"], 60);
    assert_eq!(r.body["sharedLibrary"], false);
    assert_eq!(
        w.t.client().get("/api/v1/free-space/limits").await.status,
        401
    );

    // The owner sees the choice: six photos; the Live Photo is not offered.
    let r = w.ann.get(&path(&w, "candidates?taken=range")).await;
    assert_eq!(r.status, 200, "{}", r.text);
    assert_eq!(r.body["matching"]["count"], 6, "{}", r.text);
    assert_eq!(r.body["blocked"]["unsupported"], 1);
    assert_eq!(r.body["blocked"]["notDownloaded"], 0);
    assert_eq!(r.body["items"].as_array().unwrap().len(), 6);
    assert!(
        r.body["items"][0]["fileName"]
            .as_str()
            .unwrap()
            .starts_with("IMG_")
    );
    assert!(r.body["matching"]["bytes"].as_i64().unwrap() > 0);
    // Taken a year ago or more: all of them (2020).
    let r = w.ann.get(&path(&w, "candidates")).await;
    assert_eq!(r.body["criteria"]["taken"], "year");
    assert_eq!(r.body["matching"]["count"], 6);
    assert!(r.body["takenBefore"].is_string());
    // Pages.
    let r = w.ann.get(&path(&w, "candidates?taken=range&limit=4")).await;
    assert_eq!(r.body["items"].as_array().unwrap().len(), 4);
    let next = r.body["next"].as_str().unwrap().to_owned();
    let r = w
        .ann
        .get(&path(
            &w,
            &format!("candidates?taken=range&limit=4&cursor={next}"),
        ))
        .await;
    assert_eq!(r.body["items"].as_array().unwrap().len(), 2);
    assert!(r.body["next"].is_null());
    // Videos only: none; a range that ends before it begins.
    let r = w.ann.get(&path(&w, "candidates?kind=videos")).await;
    assert_eq!(r.body["matching"]["count"], 0);
    let r = w
        .ann
        .get(&path(
            &w,
            "candidates?taken=range&from=2021-01-02&to=2021-01-01",
        ))
        .await;
    assert_eq!(r.status, 422);
    assert_eq!(r.body["fields"]["to"]["code"], "free_space.range_invalid");

    // Not the owner: the viewer, an administrator, the super administrator.
    for c in [&w.bob, &w.ada, &w.root] {
        let r = c.get(&path(&w, "candidates")).await;
        assert_eq!(
            (r.status, r.code()),
            (403, "free_space.not_owner"),
            "{}",
            r.text
        );
        assert_eq!(r.body["args"]["owner"], "Ann Lin");
        let r = c
            .post(&path(&w, "dry-run"), json!({"selection": all()}))
            .await;
        assert_eq!(r.status, 403);
        let r = c
            .post(
                &path(&w, "runs"),
                json!({"selection": all(), "count": 6, "password": PASSWORD}),
            )
            .await;
        assert_eq!((r.status, r.code()), (403, "free_space.not_owner"));
    }
    // Someone who does not see the account: not found.
    let r = w.cat.get(&path(&w, "candidates")).await;
    assert_eq!((r.status, r.code()), (404, "not_found"));
    // The account says so.
    let r = w.ann.get(&format!("/api/v1/accounts/{}", w.account)).await;
    assert_eq!(r.body["freeSpace"]["allowed"], true);
    let r = w.bob.get(&format!("/api/v1/accounts/{}", w.account)).await;
    assert_eq!(
        r.body["freeSpace"]["reason"]["code"],
        "free_space.not_owner"
    );

    // Never in mirror mode.
    let acct = format!("/api/v1/accounts/{}", w.account);
    let r = w
        .ann
        .patch(
            &acct,
            json!({"policy": {"mode": "mirror", "mirrorAfterDays": 7, "trashDays": 30}, "confirmMirror": true}),
        )
        .await;
    assert_eq!(r.status, 200, "{}", r.text);
    assert_eq!(
        r.body["freeSpace"]["reason"]["code"],
        "free_space.mirror_mode"
    );
    let r = w.ann.get(&path(&w, "candidates")).await;
    assert_eq!((r.status, r.code()), (409, "free_space.mirror_mode"));
    let r = start(&w, all(), 6).await;
    assert_eq!((r.status, r.code()), (409, "free_space.mirror_mode"));
    let r = w
        .ann
        .patch(
            &acct,
            json!({"policy": {"mode": "vault", "mirrorAfterDays": 7, "trashDays": 30}}),
        )
        .await;
    assert_eq!(r.status, 200, "{}", r.text);
    // Never for an account turned off.
    let r = w.root.patch(&acct, json!({"enabled": false})).await;
    assert_eq!(r.status, 200, "{}", r.text);
    let r = w.ann.get(&path(&w, "candidates")).await;
    assert_eq!((r.status, r.code()), (409, "free_space.account_disabled"));
    let r = w.root.patch(&acct, json!({"enabled": true})).await;
    assert_eq!(r.status, 200, "{}", r.text);

    assert_eq!(w.fake.forbidden_writes(), 0);
    assert_eq!(w.fake.moved(), 0);
}

#[tokio::test]
async fn a_run_counts_down_then_moves_its_batches() {
    let w = world(300, 2).await;
    let mut events = Events::open(&w.ann, None).await;
    let mut bob_events = Events::open(&w.bob, None).await;
    // The dry run.
    let r = w
        .ann
        .post(&path(&w, "dry-run"), json!({"selection": all()}))
        .await;
    assert_eq!(r.status, 200, "{}", r.text);
    assert_eq!(r.body["count"], 6);
    assert_eq!(r.body["batches"], 3);
    assert_eq!(r.body["byYear"][0]["year"], 2020);
    // Leaving one out.
    let first = w.ann.get(&path(&w, "candidates?taken=range")).await.body["items"][0]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let some = json!({"criteria": {"taken": "range"}, "exclude": [first]});
    let r = w
        .ann
        .post(&path(&w, "dry-run"), json!({"selection": some}))
        .await;
    assert_eq!(r.body["count"], 5);
    // Nothing to move; too many is checked like it.
    let r = w
        .ann
        .post(
            &path(&w, "dry-run"),
            json!({"selection": {"criteria": {"kind": "videos"}}}),
        )
        .await;
    assert_eq!((r.status, r.code()), (422, "free_space.empty"));

    // The password, every time: a wrong one counts and is audited.
    let r = w
        .ann
        .post(
            &path(&w, "runs"),
            json!({"selection": all(), "count": 6, "password": "wrong"}),
        )
        .await;
    assert_eq!(r.status, 422, "{}", r.text);
    assert_eq!(
        r.body["fields"]["password"]["code"],
        "auth.password_incorrect"
    );
    let audit = w
        .root
        .get("/api/v1/audit?action=auth.password_confirm_failed")
        .await;
    assert_eq!(audit.body["items"].as_array().unwrap().len(), 1);
    let r = w
        .ann
        .post(&path(&w, "runs"), json!({"selection": all(), "count": 6}))
        .await;
    assert_eq!(r.status, 422);
    // The number typed must be the number of the choice now.
    let r = start(&w, all(), 5).await;
    assert_eq!((r.status, r.code()), (409, "free_space.count_mismatch"));
    assert_eq!(r.body["args"]["count"], 6);

    let r = start(&w, all(), 6).await;
    assert_eq!(r.status, 201, "{}", r.text);
    let run = r.body["id"].as_str().unwrap().to_owned();
    assert_eq!(r.body["state"], "countdown");
    assert_eq!(r.body["total"], 6);
    assert_eq!(r.body["batches"].as_array().unwrap().len(), 3);
    assert_eq!(r.body["startedBy"]["displayName"], "Ann Lin");
    // One run at a time; and no mirror mode meanwhile.
    let r = start(&w, all(), 6).await;
    assert_eq!((r.status, r.code()), (409, "free_space.run_active"));
    let r = w
        .ann
        .patch(
            &format!("/api/v1/accounts/{}", w.account),
            json!({"policy": {"mode": "mirror", "mirrorAfterDays": 7, "trashDays": 30}, "confirmMirror": true}),
        )
        .await;
    assert_eq!((r.status, r.code()), (409, "account.freeing_space"));
    // Stopping is for after the countdown.
    let r = w
        .ann
        .post_empty(&format!("/api/v1/free-space/runs/{run}/stop"))
        .await;
    assert_eq!((r.status, r.code()), (409, "free_space.counting_down"));
    // Nobody else sees the run.
    for c in [&w.bob, &w.ada, &w.root] {
        let r = c.get(&format!("/api/v1/free-space/runs/{run}")).await;
        assert_eq!(r.status, 404);
        for action in ["stop", "cancel", "dismiss"] {
            let r = c
                .post_empty(&format!("/api/v1/free-space/runs/{run}/{action}"))
                .await;
            assert_eq!(r.status, 404, "{action}");
        }
        let r = c.get("/api/v1/free-space/runs").await;
        assert_eq!(r.body["items"].as_array().unwrap().len(), 0);
    }
    assert_eq!(w.fake.moved(), 0, "nothing moves during the countdown");

    let done = run_until(&w.ann, &run, ended).await;
    assert_eq!(done["state"], "finished", "{done}");
    assert_eq!(done["outcome"], "done", "{done}");
    assert_eq!(done["moved"], 6);
    assert!(done["clearsAt"].is_string());
    assert!(done["notMoved"].as_array().unwrap().is_empty());
    for b in done["batches"].as_array().unwrap() {
        assert_eq!(b["state"], "done", "{done}");
        assert_eq!(b["attempts"], 1);
    }
    for p in &w.photos {
        assert_eq!(w.fake.item(p).state, ItemState::Trashed);
    }
    assert_eq!(w.fake.forbidden_writes(), 0);
    assert_eq!(w.fake.modify_requests().len(), 3);
    // They leave the choice, and count as only in the vault.
    let r = w.ann.get(&path(&w, "candidates?taken=range")).await;
    assert_eq!(r.body["matching"]["count"], 0);
    let r = w.ann.get(&format!("/api/v1/accounts/{}", w.account)).await;
    assert_eq!(r.body["vault"]["onlyInVaultCount"], 6, "{}", r.text);
    // Still in the vault's lists.
    let r = w.ann.get("/api/v1/library/assets?limit=50").await;
    assert_eq!(r.body["items"].as_array().unwrap().len(), 7, "{}", r.text);
    // The audit log.
    let audit = w.root.get("/api/v1/audit?action=free_space.run").await;
    let e = &audit.body["items"][0];
    assert_eq!(
        e["message"],
        "{actor} freed iCloud storage: {count} photos from {account}."
    );
    assert_eq!(e["args"]["count"], 6);
    assert_eq!(e["args"]["account"], "ann's iCloud");
    assert_eq!(e["detail"]["assets"].as_array().unwrap().len(), 6);
    assert_eq!(e["detail"]["runId"], run.as_str());
    // The owner's notification and events.
    let n = w.ann.get("/api/v1/notifications").await;
    assert!(n.text.contains("free_space.finished"), "{}", n.text);
    assert!(events.until("event: free_space.finished", PATIENCE).await);
    assert!(events.seen.contains("event: free_space.progress"));
    bob_events.settle().await;
    assert!(
        !bob_events.seen.contains("free_space."),
        "{}",
        bob_events.seen
    );
    // Listed, and dismissed.
    let r = w
        .ann
        .get(&format!("/api/v1/free-space/runs?account={}", w.account))
        .await;
    assert_eq!(r.body["items"][0]["id"], run.as_str());
    let r = w
        .ann
        .post_empty(&format!("/api/v1/free-space/runs/{run}/dismiss"))
        .await;
    assert_eq!(r.status, 204);
    let r = w.ann.get(&format!("/api/v1/free-space/runs/{run}")).await;
    assert_eq!(r.body["dismissed"], true);
    let r = w
        .ann
        .post_empty(&format!("/api/v1/free-space/runs/{run}/stop"))
        .await;
    assert_eq!((r.status, r.code()), (409, "free_space.not_running"));
    let r = w
        .ann
        .post_empty(&format!("/api/v1/free-space/runs/{run}/cancel"))
        .await;
    assert_eq!((r.status, r.code()), (409, "free_space.started"));
    // A sync agrees with what was recorded.
    sync_now(&w.ann, &w.account).await;
    settled(&w.ann, &w.account, "ok").await;
    let r = w.ann.get(&format!("/api/v1/accounts/{}", w.account)).await;
    assert_eq!(r.body["vault"]["onlyInVaultCount"], 6, "{}", r.text);
}

#[tokio::test]
async fn cancelling_stopping_busy_answers_and_trying_again() {
    let w = world(60_000, 2).await;
    // Cancelled during the countdown: nothing moves.
    let r = start(&w, all(), 6).await;
    assert_eq!(r.status, 201, "{}", r.text);
    let run = r.body["id"].as_str().unwrap().to_owned();
    let r = w
        .ann
        .post_empty(&format!("/api/v1/free-space/runs/{run}/cancel"))
        .await;
    assert_eq!(r.status, 200, "{}", r.text);
    assert_eq!(r.body["state"], "cancelled");
    let audit = w.root.get("/api/v1/audit?action=free_space.cancel").await;
    assert_eq!(
        audit.body["items"][0]["message"],
        "{actor} cancelled freeing iCloud storage for {account} before anything moved."
    );
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(w.fake.moved(), 0);
    assert!(w.fake.modify_requests().is_empty());
}

#[tokio::test]
async fn busy_answers_end_a_run_and_the_rest_is_tried_again() {
    let w = world(100, 2).await;
    // The second batch stays busy: three busy answers.
    w.fake.refuse_record(&w.photos[2], Some("TRY_AGAIN_LATER"));
    w.fake.refuse_record(&w.photos[3], Some("TRY_AGAIN_LATER"));
    let r = start(&w, all(), 6).await;
    assert_eq!(r.status, 201, "{}", r.text);
    let run = r.body["id"].as_str().unwrap().to_owned();
    let done = run_until(&w.ann, &run, ended).await;
    assert_eq!(done["outcome"], "partial", "{done}");
    assert_eq!(done["moved"], 2, "{done}");
    let b = done["batches"].as_array().unwrap();
    assert_eq!(b[0]["state"], "done");
    assert_eq!(b[1]["state"], "busy", "{done}");
    assert_eq!(b[1]["attempts"], 3);
    assert_eq!(b[2]["state"], "skipped");
    let busy = &done["notMoved"][0];
    assert_eq!(busy["reason"], "busy", "{done}");
    assert_eq!(busy["count"], 4);
    assert_eq!(busy["retryable"], true);
    assert_eq!(busy["batch"], 2);
    let n = w.ann.get("/api/v1/notifications").await;
    assert!(n.text.contains("free_space.partial"), "{}", n.text);
    // Try the rest again: four, now that iCloud answers.
    w.fake.refuse_record(&w.photos[2], None);
    w.fake.refuse_record(&w.photos[3], None);
    let retry = json!({"retryOf": run});
    let r = w
        .ann
        .post(&path(&w, "dry-run"), json!({"selection": retry}))
        .await;
    assert_eq!(r.body["count"], 4, "{}", r.text);
    let r = start(&w, retry.clone(), 4).await;
    assert_eq!(r.status, 201, "{}", r.text);
    assert_eq!(r.body["retryOf"], run.as_str());
    let again = r.body["id"].as_str().unwrap().to_owned();
    let done = run_until(&w.ann, &again, ended).await;
    assert_eq!(done["outcome"], "done", "{done}");
    assert_eq!(done["moved"], 4);
    // Nothing is left to try again from either.
    let r = start(&w, json!({"retryOf": again}), 1).await;
    assert_eq!((r.status, r.code()), (409, "free_space.retry_nothing"));
    let r = start(&w, json!({"retryOf": run}), 4).await;
    assert_eq!((r.status, r.code()), (409, "free_space.retry_nothing"));
    // Someone else's run, or one that does not exist: not found.
    let r = start(&w, json!({"retryOf": "999999"}), 1).await;
    assert_eq!(r.status, 404);
    assert_eq!(w.fake.forbidden_writes(), 0);
    assert_eq!(w.fake.moved(), 6);
}

#[tokio::test]
async fn a_stop_while_waiting_on_a_busy_batch_ends_the_run_at_once() {
    let w = world(100, 2).await;
    w.fake
        .fail_next(Endpoint::Modify, Fault::Status(503, "THROTTLED", Some(5)));
    let r = start(&w, all(), 6).await;
    let run = r.body["id"].as_str().unwrap().to_owned();
    // Waiting to send the first batch again (5 s, as iCloud asked).
    let v = run_until(&w.ann, &run, |v| v["batches"][0]["state"] == "retrying").await;
    assert!(v["batches"][0]["retryAt"].is_string(), "{v}");
    let r = w
        .ann
        .post_empty(&format!("/api/v1/free-space/runs/{run}/stop"))
        .await;
    assert_eq!(r.status, 200, "{}", r.text);
    assert_eq!(r.body["stopRequested"], true);
    let done = run_until(&w.ann, &run, ended).await;
    assert_eq!(done["outcome"], "partial", "{done}");
    assert_eq!(done["moved"], 0);
    assert_eq!(done["notMoved"][0]["reason"], "stopped", "{done}");
    assert_eq!(done["notMoved"][0]["count"], 6);
    assert_eq!(w.fake.moved(), 0);
}

#[tokio::test]
async fn a_restart_ends_runs_without_sending_more() {
    let w = world(60_000, 2).await;
    let r = start(&w, all(), 6).await;
    let run = r.body["id"].as_str().unwrap().to_owned();
    let World { mut t, fake, .. } = w;
    t.stop().await;
    let t = t.restart(&fake, |o| quick(o, 60_000, 2)).await;
    let ann = t.client();
    ann.sign_in("ann", PASSWORD).await;
    let r = ann.get(&format!("/api/v1/free-space/runs/{run}")).await;
    assert_eq!(r.status, 200, "{}", r.text);
    assert_eq!(r.body["state"], "cancelled", "{}", r.text);
    assert_eq!(fake.moved(), 0);
    assert!(fake.modify_requests().is_empty());
}

#[tokio::test]
async fn items_of_other_accounts_never_join_a_choice() {
    let w = world(100, 200).await;
    // Bob links an account of his own (the same fake library).
    w.fake
        .add_apple_account(AppleAccount::new("bob@example.invalid", PW));
    let bobs = link_account(&w.t, &w.fake, &w.bob, "bob@example.invalid", PW, json!({})).await;
    settled(&w.bob, &bobs, "ok").await;
    let theirs: Vec<String> = w
        .bob
        .get(&format!(
            "/api/v1/accounts/{bobs}/free-space/candidates?taken=range"
        ))
        .await
        .body["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["id"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(theirs.len(), 6);
    // Excluding ids of another account changes nothing; Ann cannot use
    // Bob's account, nor Bob Ann's.
    let r = w
        .ann
        .post(
            &path(&w, "dry-run"),
            json!({"selection": {"criteria": {"taken": "range"}, "exclude": theirs}}),
        )
        .await;
    assert_eq!(r.body["count"], 6, "{}", r.text);
    let r = w
        .ann
        .get(&format!("/api/v1/accounts/{bobs}/free-space/candidates"))
        .await;
    assert_eq!(r.status, 404);
    let r = w
        .bob
        .post(
            &path(&w, "runs"),
            json!({"selection": all(), "count": 6, "password": PASSWORD}),
        )
        .await;
    assert_eq!((r.status, r.code()), (403, "free_space.not_owner"));
    // Ann's run moves only her account's items; Bob's candidates are his.
    let r = start(&w, all(), 6).await;
    let run = r.body["id"].as_str().unwrap().to_owned();
    let done = run_until(&w.ann, &run, ended).await;
    assert_eq!(done["moved"], 6, "{done}");
    // A run's id under Bob's name is not found for him.
    let r = w.bob.get(&format!("/api/v1/free-space/runs/{run}")).await;
    assert_eq!(r.status, 404);
    let r = w
        .bob
        .post(
            &format!("/api/v1/accounts/{bobs}/free-space/dry-run"),
            json!({"selection": {"retryOf": run}}),
        )
        .await;
    assert_eq!(r.status, 404);
}

#[tokio::test]
async fn a_run_stopped_by_a_restart_is_finished_by_trying_again() {
    // A busy batch waits half a minute before it is sent again.
    let w = world_with(100, 2, Duration::from_secs(30)).await;
    w.fake.refuse_record(&w.photos[2], Some("TRY_AGAIN_LATER"));
    w.fake.refuse_record(&w.photos[3], Some("TRY_AGAIN_LATER"));
    let r = start(&w, all(), 6).await;
    let run = r.body["id"].as_str().unwrap().to_owned();
    run_until(&w.ann, &run, |v| v["batches"][1]["state"] == "retrying").await;
    // The service stops while the second batch waits: the run ends there.
    let World {
        mut t,
        fake,
        photos,
        ..
    } = w;
    t.stop().await;
    let t = t.restart(&fake, |o| quick(o, 100, 2)).await;
    let ann = t.client();
    ann.sign_in("ann", PASSWORD).await;
    let done = ann
        .get(&format!("/api/v1/free-space/runs/{run}"))
        .await
        .body;
    assert_eq!(done["state"], "finished", "{done}");
    assert_eq!(done["outcome"], "partial", "{done}");
    assert_eq!(done["moved"], 2);
    assert_eq!(done["notMoved"][0]["reason"], "stopped", "{done}");
    assert_eq!(done["notMoved"][0]["count"], 4);
    assert_eq!(done["notMoved"][0]["batch"], 1);
    assert_eq!(fake.moved(), 2);
    // Trying again moves the rest.
    fake.refuse_record(&photos[2], None);
    fake.refuse_record(&photos[3], None);
    let account = done["account"]["id"].as_str().unwrap().to_owned();
    let r = ann
        .post(
            &format!("/api/v1/accounts/{account}/free-space/runs"),
            json!({"selection": {"retryOf": run}, "count": 4, "password": PASSWORD}),
        )
        .await;
    assert_eq!(r.status, 201, "{}", r.text);
    let again = r.body["id"].as_str().unwrap().to_owned();
    let done = run_until(&ann, &again, ended).await;
    assert_eq!(done["outcome"], "done", "{done}");
    assert_eq!(done["moved"], 4);
    assert_eq!(fake.moved(), 6);
    assert_eq!(fake.forbidden_writes(), 0);
}

#[tokio::test]
async fn a_new_owner_ends_the_run_before_its_next_batch() {
    // The first batch stays busy for a while; meanwhile Bob becomes the owner.
    let w = world_with(100, 2, Duration::from_millis(500)).await;
    w.fake.refuse_record(&w.photos[0], Some("TRY_AGAIN_LATER"));
    w.fake.refuse_record(&w.photos[1], Some("TRY_AGAIN_LATER"));
    let r = start(&w, all(), 6).await;
    let run = r.body["id"].as_str().unwrap().to_owned();
    run_until(&w.ann, &run, |v| v["batches"][0]["state"] == "retrying").await;
    w.fake.refuse_record(&w.photos[0], None);
    w.fake.refuse_record(&w.photos[1], None);
    let bob = my_id(&w.bob).await;
    let r = w
        .root
        .put(
            &format!("/api/v1/accounts/{}/owner", w.account),
            json!({"userId": bob}),
        )
        .await;
    assert_eq!(r.status, 200, "{}", r.text);
    let done = run_until(&w.ann, &run, ended).await;
    // The batch in flight finishes; nothing after it is sent.
    assert!(done["moved"].as_i64().unwrap() <= 2, "{done}");
    assert_eq!(done["outcome"], "partial", "{done}");
    assert!(w.fake.moved() <= 2);
}
