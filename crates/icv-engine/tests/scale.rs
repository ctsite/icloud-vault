//! A library of more than ten thousand items, end to end: a full sync, a
//! run with nothing to do, and an incremental run with every kind of
//! change. `perf_ten_thousand` (ignored by default) measures the speed.

mod common;

use std::time::Instant;

use common::*;
use icv_catalog::{RunCause, RunStatus};
use icv_engine::{SyncMode, SyncRequest, WalkKind};

const ITEMS: u64 = 10_050;

#[test]
fn ten_thousand_items_end_to_end() {
    let h = Harness::new();
    let a = h.fake.add_photos(0, ITEMS);
    let album = h.fake.add_album("Holidays");
    for x in a.iter().take(150) {
        h.fake.add_to_album(x, &album);
    }
    let t0 = Instant::now();
    let r = h.sync(SyncMode::Auto);
    let full = t0.elapsed();
    assert_eq!(r.status, RunStatus::Succeeded, "{:?}", r.error);
    if r.downloads.failed > 0 {
        let failures = h
            .catalog()
            .reader()
            .unwrap()
            .sync_failures(h.account, None, false, 20)
            .unwrap();
        panic!(
            "failed downloads: {:?}\nrecorded: {failures:?}",
            r.downloads.errors
        );
    }
    assert_eq!(r.totals().assets_new, ITEMS);
    assert_eq!(r.totals().memberships, 150);
    assert_eq!(r.downloads.failed, 0, "{:?}", r.downloads);
    assert_eq!(r.downloads.files, 2 * ITEMS, "{:?}", r.downloads);
    assert!(r.libraries[0].pages >= 100);
    h.check_invariants();
    eprintln!(
        "full sync of {ITEMS} items: {:.1} s, {} requests; file system steps tried again: {:?}",
        full.as_secs_f64(),
        r.requests.total,
        icv_engine::fsx::retried()
    );

    // Nothing to do.
    let r = h.sync(SyncMode::Auto);
    assert_eq!(r.libraries[0].walk, WalkKind::Unchanged);
    assert_eq!(r.downloads.files, 0);
    assert!(r.requests.total <= 5, "{:?}", r.requests);

    // Every kind of change at once.
    h.fake.add_photos(ITEMS, 40);
    for x in &a[200..230] {
        h.fake.edit(x);
    }
    for x in &a[300..340] {
        h.fake.favorite(x, true);
    }
    for x in &a[400..420] {
        h.fake.hide(x, true);
    }
    for x in &a[500..530] {
        h.fake.trash(x);
    }
    for x in &a[500..505] {
        h.fake.restore(x);
    }
    for x in &a[600..610] {
        h.fake.expunge(x);
    }
    for x in &a[700..710] {
        h.fake.purge(x);
    }
    for x in &a[..10] {
        h.fake.remove_from_album(x, &album);
    }
    for x in &a[800..820] {
        h.fake.add_to_album(x, &album);
    }
    let r = h.sync(SyncMode::Auto);
    assert_eq!(r.status, RunStatus::Succeeded, "{:?}", r.error);
    assert_eq!(r.libraries[0].walk, WalkKind::Incremental);
    let t = r.totals();
    assert_eq!(t.assets_new, 40, "{t:?}");
    // Edited, favourited, hidden; the deletions are staged, not changes
    // (and those trashed and restored again are as they were).
    assert_eq!(t.assets_changed, 30 + 40 + 20, "{t:?}");
    assert_eq!(t.memberships, 20, "{t:?}");
    // 25 trashed + 10 expunged + 10 deleted for good left iCloud; they
    // stay here.
    assert_eq!(t.assets_trashed + t.assets_gone, 45, "{t:?}");
    assert!(!r.deletions.awaiting_confirmation);
    // New items (original and thumbnail) and the edited versions.
    assert_eq!(r.downloads.files, 80 + 30, "{:?}", r.downloads);
    h.check_invariants();
}

/// Measures a full sync of the large library: listing alone, then the
/// downloads, then the whole with everything (run with `--ignored
/// --nocapture`, in release mode for real numbers).
#[test]
#[ignore = "slow: measures a full sync of a large library"]
fn perf_ten_thousand() {
    let h = Harness::new();
    h.fake.add_photos(0, ITEMS);
    let rt = runtime();
    let mut config = h.config();
    config.fsync = std::env::var("ICV_PERF_FSYNC").is_ok_and(|v| v == "1");
    config.account_concurrency = 8;
    config.global_downloads = 8;
    let engine = h.engine_with(config, &rt);
    let rss0 = rss_kib();

    let t0 = Instant::now();
    let r = rt
        .block_on(engine.sync_account(
            h.account,
            SyncRequest {
                cause: RunCause::Manual,
                mode: SyncMode::Auto,
                download: false,
                cancel: None,
                started_by: None,
            },
        ))
        .unwrap();
    let listing = t0.elapsed();
    let records = r.libraries[0].records;
    let rss1 = rss_kib();

    let t1 = Instant::now();
    let r = rt
        .block_on(engine.sync_account(h.account, SyncRequest::new(SyncMode::Auto)))
        .unwrap();
    let downloading = t1.elapsed();
    let rss2 = rss_kib();
    assert_eq!(r.status, RunStatus::Succeeded, "{:?}", r.error);
    let files = r.downloads.files;
    let bytes = r.downloads.bytes;
    eprintln!("items: {ITEMS}, records listed: {records}");
    eprintln!(
        "listing and catalog: {:.2} s, {:.0} records/s",
        listing.as_secs_f64(),
        records as f64 / listing.as_secs_f64()
    );
    eprintln!(
        "downloads: {files} files, {bytes} bytes in {:.2} s: {:.0} files/s, {:.1} MB/s (fsync {})",
        downloading.as_secs_f64(),
        files as f64 / downloading.as_secs_f64(),
        bytes as f64 / 1e6 / downloading.as_secs_f64(),
        std::env::var("ICV_PERF_FSYNC").unwrap_or_default()
    );
    eprintln!("resident memory (KiB): start {rss0}, after listing {rss1}, after downloads {rss2}");
    h.check_invariants();
}

/// This process's resident memory, from `ps` (KiB).
fn rss_kib() -> u64 {
    std::process::Command::new("ps")
        .args(["-o", "rss=", "-p", &std::process::id().to_string()])
        .output()
        .ok()
        .and_then(|o| String::from_utf8(o.stdout).ok())
        .and_then(|s| s.trim().parse().ok())
        .unwrap_or(0)
}
