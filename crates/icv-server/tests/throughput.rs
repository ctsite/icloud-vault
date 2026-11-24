//! How fast files leave the server: one large original streamed (whole and
//! as ranges), an archive of it, and many thumbnail requests at once, each
//! checked against the catalog and opened from disk. Slow, so ignored by
//! default; run it optimized (with debug assertions, which the stand-in
//! for iCloud needs):
//!
//! ```sh
//! CARGO_PROFILE_RELEASE_DEBUG_ASSERTIONS=true \
//!   cargo test --release -p icv-server --test throughput -- --ignored --nocapture
//! ```

mod common;

use std::time::{Duration, Instant};

use common::*;
use icv_testkit::{AppleAccount, Fake, NewItem};
use reqwest::Method;
use serde_json::json;

const PW: &str = "apple password 1";
const BIG: usize = 128 * 1024 * 1024;

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "slow: moves a large file several times"]
async fn file_serving_throughput() {
    let fake = Fake::start();
    let mut big = NewItem::photo(1);
    big.filename = "BIG_0001.MOV".into();
    big.uti = "com.apple.quicktime-movie";
    big.size = BIG;
    big.video = true;
    fake.add(1, big);
    icv_testkit::library::populate(&fake, 10, 200);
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
    let r = ann.get("/api/v1/library/assets?limit=500").await;
    let items = r.body["items"].as_array().unwrap().clone();
    let mut big_id = String::new();
    for i in &items {
        if i["kind"] == "video" && i["durationMs"].as_i64().is_some() {
            let id = i["id"].as_str().unwrap();
            let d = ann.get(&format!("/api/v1/assets/{id}")).await;
            if d.body["master"]["filename"] == "BIG_0001.MOV" {
                big_id = id.to_owned();
            }
        }
    }
    assert!(!big_id.is_empty());
    let mb = |n: usize, d: Duration| n as f64 / 1_048_576.0 / d.as_secs_f64();
    // The original, whole.
    for round in 0..3 {
        let start = Instant::now();
        let res = ann
            .request(Method::GET, &format!("/api/v1/assets/{big_id}/original"))
            .send()
            .await
            .unwrap();
        let n = res.bytes().await.unwrap().len();
        assert_eq!(n, BIG);
        println!(
            "original, whole ({} MiB), round {round}: {:.0} MiB/s",
            BIG >> 20,
            mb(n, start.elapsed())
        );
    }
    // Seeking: 64 ranges of 1 MiB.
    let start = Instant::now();
    let mut total = 0;
    for k in 0..64usize {
        let from = (k * 1_999_993) % (BIG - 1_048_576);
        let res = ann
            .request(Method::GET, &format!("/api/v1/assets/{big_id}/original"))
            .header("range", format!("bytes={from}-{}", from + 1_048_575))
            .send()
            .await
            .unwrap();
        assert_eq!(res.status().as_u16(), 206);
        total += res.bytes().await.unwrap().len();
    }
    let d = start.elapsed();
    println!(
        "64 ranges of 1 MiB: {:.1} ms each, {:.0} MiB/s",
        d.as_secs_f64() * 1000.0 / 64.0,
        mb(total, d)
    );
    // The archive of it.
    let start = Instant::now();
    let res = ann
        .request(Method::GET, &format!("/api/v1/assets/{big_id}/archive"))
        .send()
        .await
        .unwrap();
    let n = res.bytes().await.unwrap().len();
    assert!(n > BIG);
    println!("archive of it: {:.0} MiB/s", mb(n, start.elapsed()));
    // Thumbnails: every item's, 16 at a time, three times over.
    let thumbs: Vec<String> = items
        .iter()
        .filter_map(|i| i["thumb"]["url"].as_str().map(|u| format!("{u}?w=240")))
        .collect();
    let start = Instant::now();
    let mut count = 0usize;
    for _ in 0..3 {
        for chunk in thumbs.chunks(16) {
            let futs = chunk.iter().map(|u| {
                let c = ann.clone();
                let u = u.clone();
                async move {
                    let res = c.request(Method::GET, &u).send().await.unwrap();
                    assert_eq!(res.status().as_u16(), 200);
                    res.bytes().await.unwrap().len()
                }
            });
            count += futures_util::future::join_all(futs).await.len();
        }
    }
    let d = start.elapsed();
    println!(
        "thumbnails, 16 at a time: {count} in {:.2} s = {:.0}/s",
        d.as_secs_f64(),
        count as f64 / d.as_secs_f64()
    );
}
