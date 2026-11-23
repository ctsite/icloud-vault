//! A server that stops dead in the middle of a sync (its runtime dropped,
//! nothing finishes: as when the process is killed) and starts again on
//! the same data: the run shows as interrupted, nothing stays claimed or
//! "syncing", and the sync goes on by itself to the end.

mod common;

use std::time::Duration;

use common::*;
use icv_catalog::{AccountId, RunStatus};
use icv_testkit::{AppleAccount, Fake};
use serde_json::json;

const PW: &str = "apple password 1";

fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(4)
        .enable_all()
        .build()
        .unwrap()
}

/// A daily schedule whose start window begins two hours from now.
fn not_now() -> serde_json::Value {
    let local = icv_catalog::time::now_ms() + icv_engine::scheduler::local_offset_ms();
    let minute = |ms: i64| (ms.div_euclid(60_000)).rem_euclid(1440);
    let hm = |m: i64| format!("{:02}:{:02}", m / 60, m % 60);
    let start = minute(local + 2 * 3_600_000);
    let end = minute(local + 3 * 3_600_000);
    json!({"enabled": true, "everyMinutes": 1440, "cron": null,
           "windows": [{"start": hm(start), "end": hm(end)}]})
}

#[test]
fn a_restart_in_the_middle_of_a_sync_picks_up_cleanly() {
    let fake = Fake::start();
    fake.add_photos(0, 30);
    fake.add_apple_account(AppleAccount::new("ann@example.invalid", PW));
    fake.state.lock().unwrap().download_delay_ms = 100;
    let first = runtime();
    let (mut t, account) = first.block_on(async {
        let t = TestServer::with_fake(&fake, |_| {}).await;
        let root = t.setup().await;
        let (ann, _) = t.user(&root, "ann", "user").await;
        let account = link_account(
            &t,
            &fake,
            &ann,
            "ann@example.invalid",
            PW,
            // Scheduled runs only start in a window that is not now; a
            // run someone started goes on after a restart all the same.
            json!({"firstRun": "none", "schedule": not_now()}),
        )
        .await;
        sync_now(&ann, &account).await;
        // Well into downloading.
        let mut ok = false;
        for _ in 0..400 {
            let p = ann.get(&format!("/api/v1/accounts/{account}")).await.body["sync"].clone();
            if p["stage"] == "downloading" && p["done"].as_u64().unwrap_or(0) >= 5 {
                ok = true;
                break;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        assert!(ok, "the sync never got going");
        (t, account)
    });
    // Dead stop: nothing gets to finish.
    let server = t.server.take();
    drop(server);
    first.shutdown_background();
    let id = AccountId::new(account.parse().unwrap());
    {
        let r = t.catalog.reader().unwrap();
        let runs = r.sync_runs(id, None, 5).unwrap();
        assert_eq!(
            runs[0].status,
            RunStatus::Running,
            "the kill left it running"
        );
    }
    fake.state.lock().unwrap().download_delay_ms = 0;
    let second = runtime();
    second.block_on(async {
        let t = t.restart(&fake, |_| {}).await;
        let ann = t.client();
        ann.sign_in("ann", PASSWORD).await;
        // The run it was in shows as interrupted; a new one goes to the
        // end by itself.
        let mut done = false;
        for _ in 0..400 {
            let runs = t.catalog.reader().unwrap().sync_runs(id, None, 5).unwrap();
            if runs.len() >= 2
                && runs[0].status == RunStatus::Succeeded
                && runs.iter().any(|r| r.status == RunStatus::Interrupted)
            {
                done = true;
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        let runs = t.catalog.reader().unwrap().sync_runs(id, None, 5).unwrap();
        assert!(
            done,
            "{:?}",
            runs.iter().map(|r| (r.status, r.cause)).collect::<Vec<_>>()
        );
        let d = settled(&ann, &account, "ok").await;
        assert_eq!(d["itemCount"], 30);
        let h = ann.get(&format!("/api/v1/accounts/{account}/runs")).await;
        let statuses: Vec<&str> = h.body["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|r| r["status"].as_str().unwrap())
            .collect();
        assert!(statuses.contains(&"interrupted"), "{statuses:?}");
        assert_eq!(
            h.body["items"][1]["error"]["code"], "sync.interrupted",
            "{}",
            h.text
        );
        let counts = t.catalog.reader().unwrap().download_counts(id).unwrap();
        assert_eq!(
            (counts.downloading, counts.pending, counts.failed),
            (0, 0, 0),
            "{counts:?}"
        );
        assert!(
            ann.get(&format!("/api/v1/accounts/{account}/failures"))
                .await
                .body["items"]
                .as_array()
                .unwrap()
                .is_empty()
        );
        // No half-written file is left in the backup folder.
        let mut stack = vec![t.photos().join("ann")];
        while let Some(d) = stack.pop() {
            for e in std::fs::read_dir(&d).unwrap().flatten() {
                let name = e.file_name().to_string_lossy().into_owned();
                assert!(!name.ends_with(".part"), "{}", e.path().display());
                if e.file_type().unwrap().is_dir() && name != ".icloud-vault" {
                    stack.push(e.path());
                }
            }
        }
    });
}
