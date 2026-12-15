//! What Apple's servers do when things go wrong: throttling (also inside
//! an HTTP 200), a rejected session, expired URLs, broken transfers and
//! files that do not match their checksum.

mod common;

use std::sync::atomic::Ordering;

use common::*;
use icv_catalog::{AccountStatus, RunStatus};
use icv_engine::{SyncMode, SyncRequest};

fn sync_with(h: &Harness, f: impl FnOnce(&mut icv_engine::EngineConfig)) -> icv_engine::SyncReport {
    let rt = runtime();
    let mut c = h.config();
    f(&mut c);
    let engine = h.engine_with(c, &rt);
    rt.block_on(engine.sync_account(h.account, SyncRequest::new(SyncMode::Auto)))
        .unwrap()
}

#[test]
fn throttling_waits_and_goes_on() {
    let h = Harness::new();
    h.fake.add_photos(0, 6);
    h.fake.fail_next(
        Endpoint::ZoneChanges,
        Fault::Status(503, "THROTTLED", Some(1)),
    );
    h.fake.fail_next(Endpoint::Zones, Fault::ThrottledInBody(1));
    let started = std::time::Instant::now();
    let r = h.sync(SyncMode::Auto);
    assert_eq!(r.status, RunStatus::Succeeded, "{:?}", r.error);
    assert!(started.elapsed() >= std::time::Duration::from_secs(2));
    assert_eq!(r.downloads.files, 12);
    h.check_invariants();
}

#[test]
fn throttling_inside_a_200_page_is_throttling() {
    let h = Harness::new();
    h.fake.add_photos(0, 3);
    h.fake
        .fail_next(Endpoint::ZoneChanges, Fault::ThrottledInBody(1));
    let r = sync_with(&h, |c| c.stop_on_throttle = true);
    assert_eq!(r.status, RunStatus::Failed);
    assert!(
        r.error
            .as_deref()
            .unwrap()
            .starts_with("Apple is throttling"),
        "{:?}",
        r.error
    );
    // The next run starts where nothing was taken in.
    let r = h.sync(SyncMode::Auto);
    assert_eq!(r.status, RunStatus::Succeeded, "{:?}", r.error);
    assert_eq!(r.totals().assets_new, 3);
}

#[test]
fn throttled_downloads_are_given_back_not_failed() {
    let h = Harness::new();
    h.fake.add_photos(0, 4);
    h.fake
        .fail_next(Endpoint::Download, Fault::Status(429, "THROTTLED", None));
    let r = h.sync(SyncMode::Auto);
    assert_eq!(r.status, RunStatus::Succeeded, "{:?}", r.error);
    assert_eq!((r.downloads.files, r.downloads.failed), (8, 0));
    h.check_invariants();
}

#[test]
fn a_rejected_session_is_checked_once() {
    let h = Harness::new();
    h.fake.add_photos(0, 3);
    h.fake.fail_next(Endpoint::ZoneChanges, Fault::Misdirected);
    let r = h.sync(SyncMode::Auto);
    assert_eq!(r.status, RunStatus::Succeeded, "{:?}", r.error);
    assert_eq!(h.fake.count(Endpoint::Validate), 2);

    // Rejected again after the check: the run stops.
    h.fake.add_photos(10, 1);
    h.fake.fail_next(Endpoint::ZoneChanges, Fault::Misdirected);
    h.fake.fail_next(Endpoint::ZoneChanges, Fault::Misdirected);
    let r = h.sync(SyncMode::Auto);
    assert_eq!(r.status, RunStatus::Failed);
    assert!(r.error.unwrap().contains("rejected the session"));
}

#[test]
fn an_ended_session_needs_a_person() {
    let h = Harness::new();
    h.fake.add_photos(0, 2);
    h.fake.state.lock().unwrap().session_valid = false;
    let r = h.sync(SyncMode::Auto);
    assert_eq!(r.status, RunStatus::Failed);
    let acc = h
        .catalog()
        .reader()
        .unwrap()
        .account(h.account)
        .unwrap()
        .unwrap();
    assert_eq!(acc.status, AccountStatus::NeedsReauth);
    // Nothing else was asked of iCloud.
    assert_eq!(h.fake.count(Endpoint::Zones), 0);
    // The session file was written back.
    assert!(h.sessions.join(format!("{}.json", h.account)).exists());
}

#[test]
fn broken_transfers_resume_with_a_range() {
    let h = Harness::new();
    let mut big = NewItem::photo(1);
    big.size = 300_000;
    big.thumb = false;
    h.fake.add(1, big);
    h.fake
        .fail_next(Endpoint::Download, Fault::Truncate(120_000));
    let r = h.sync(SyncMode::Auto);
    assert_eq!(r.status, RunStatus::Succeeded, "{:?}", r.error);
    assert_eq!(r.downloads.files, 1);
    assert_eq!(r.downloads.resumed, 1, "{:?}", r.downloads);
    assert_eq!(h.fake.counters.ranges.load(Ordering::Relaxed), 1);
    assert_eq!(h.partial_files(), 0);
    h.check_invariants();
}

#[test]
fn expired_urls_are_looked_up_again() {
    let h = Harness::new();
    h.fake.add_photos(0, 2);
    h.fake.fail_next(Endpoint::Download, Fault::Gone);
    let r = h.sync(SyncMode::Auto);
    assert_eq!(r.status, RunStatus::Succeeded, "{:?}", r.error);
    assert_eq!(r.downloads.files, 4);
    assert_eq!(h.fake.count(Endpoint::Lookup), 1);
    // URLs that would expire before use are refreshed in batches first.
    h.fake.state.lock().unwrap().url_ttl = 10;
    h.fake.add_photos(10, 3);
    let r = h.sync(SyncMode::Auto);
    assert_eq!(r.downloads.files, 6);
    assert_eq!(
        h.fake.count(Endpoint::Lookup),
        2,
        "one lookup for the batch"
    );
    h.check_invariants();
}

#[test]
fn a_checksum_mismatch_is_not_kept() {
    let h = Harness::new();
    let a = h.fake.add_photos(0, 3);
    let key = h.fake.item(&a[1]).original;
    h.fake.fail_file(&key, Fault::Corrupt);
    let r = sync_with(&h, |c| c.retry.base_delay_ms = 0);
    assert_eq!(r.status, RunStatus::Succeeded, "{:?}", r.error);
    assert_eq!((r.downloads.files, r.downloads.failed), (5, 1));
    assert_eq!(h.files_in_backup(), 2);
    h.check_invariants();
    let failures = h
        .catalog()
        .reader()
        .unwrap()
        .sync_failures(h.account, None, true, 10)
        .unwrap();
    assert_eq!(
        failures.len(),
        1,
        "tried once in the run: not again before it ends"
    );
    assert!(failures[0].error.contains("checksum"));
    // Fixed in iCloud: a run after its retry time gets it.
    h.fake.clear_file_faults();
    pause(1100);
    let r = sync_with(&h, |c| c.retry.base_delay_ms = 0);
    assert_eq!(r.downloads.files, 1);
    assert_eq!(h.files_in_backup(), 3);
    h.check_invariants();
}

#[test]
fn unknown_checksum_types_are_not_failures() {
    let h = Harness::new();
    h.fake.state.lock().unwrap().checksum_type = 0x81;
    h.fake.add_photos(0, 2);
    let r = h.sync(SyncMode::Auto);
    assert_eq!(r.status, RunStatus::Succeeded, "{:?}", r.error);
    assert_eq!(r.downloads.files, 4);
    assert_eq!(r.downloads.failed, 0);
    assert_eq!(r.downloads.checksum_unknown, 4, "{:?}", r.downloads);
    assert_eq!(r.downloads.checksum_verified, 0);
    // The backup health counts the written files compared with the size
    // only.
    let f = h
        .catalog()
        .reader()
        .unwrap()
        .account_health(h.account, 0)
        .unwrap()
        .photos;
    assert!(f.intact > 0);
    assert_eq!(f.size_only, f.intact);
    h.check_invariants();
}

#[test]
fn a_run_that_stops_itself_does_not_stop_others() {
    let h = Harness::new();
    h.fake.add_photos(0, 2);
    h.fake
        .fail_next(Endpoint::ZoneChanges, Fault::ThrottledInBody(1));
    let rt = runtime();
    let mut c = h.config();
    c.stop_on_throttle = true;
    let engine = h.engine_with(c, &rt);
    let shared = icv_engine::Cancel::new();
    let mut req = SyncRequest::new(SyncMode::Auto);
    req.cancel = Some(shared.clone());
    let r = rt.block_on(engine.sync_account(h.account, req)).unwrap();
    assert_eq!(r.status, RunStatus::Failed);
    assert!(!shared.is_cancelled(), "the caller's token is untouched");
    // And the caller's token still stops a run.
    shared.cancel();
    let mut req = SyncRequest::new(SyncMode::Auto);
    req.cancel = Some(shared);
    let r = rt.block_on(engine.sync_account(h.account, req)).unwrap();
    assert_eq!(r.status, RunStatus::Cancelled, "{:?}", r.error);
}

#[test]
fn a_transfer_that_breaks_after_the_last_byte_is_not_asked_again() {
    let h = Harness::new();
    let mut big = NewItem::photo(1);
    big.size = 300_000;
    big.thumb = false;
    h.fake.add(1, big);
    // All bytes arrive, then the connection breaks.
    h.fake
        .fail_next(Endpoint::Download, Fault::Truncate(300_000));
    let r = h.sync(SyncMode::Auto);
    assert_eq!(r.status, RunStatus::Succeeded, "{:?}", r.error);
    assert_eq!(
        (r.downloads.files, r.downloads.failed),
        (1, 0),
        "{:?}",
        r.downloads
    );
    assert_eq!(
        h.fake.count(Endpoint::Download),
        1,
        "nothing left to ask for"
    );
    assert_eq!(h.partial_files(), 0);
    h.check_invariants();
}

#[test]
fn files_claimed_before_a_failed_lookup_go_back_at_once() {
    let h = Harness::new();
    h.fake.add_photos(0, 3);
    // URLs too short-lived to use: the downloader looks them up first,
    // and Apple refuses.
    h.fake.state.lock().unwrap().url_ttl = 10;
    h.fake
        .fail_next(Endpoint::Lookup, Fault::Status(403, "ACCESS_DENIED", None));
    let r = h.sync(SyncMode::Auto);
    assert_eq!(r.status, RunStatus::Failed, "{r:?}");
    // Nothing stays reserved until its lease runs out.
    let counts = h
        .catalog()
        .reader()
        .unwrap()
        .download_counts(h.account)
        .unwrap();
    assert_eq!(counts.downloading, 0, "{counts:?}");
    assert_eq!(counts.pending, 6, "{counts:?}");
    // The next run downloads them.
    let r = h.sync(SyncMode::Auto);
    assert_eq!(r.status, RunStatus::Succeeded, "{:?}", r.error);
    assert_eq!(r.downloads.files, 6);
    h.check_invariants();
}
