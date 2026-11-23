//! Full and incremental syncs against the fake iCloud.

mod common;

use common::*;
use icv_catalog::RunStatus;
use icv_engine::{SyncMode, WalkKind};

#[test]
fn full_sync_then_nothing_then_changes() {
    let h = Harness::new();
    let assets = h.fake.add_photos(0, 30);
    let r = h.sync(SyncMode::Auto);
    assert_eq!(r.status, RunStatus::Succeeded, "{:?}", r.error);
    assert_eq!(r.libraries.len(), 1);
    assert_eq!(r.libraries[0].walk, WalkKind::Full);
    assert_eq!(r.totals().assets_new, 30);
    assert_eq!(r.downloads.files, 60, "{:?}", r.downloads);
    assert_eq!(r.downloads.checksum_verified, 60);
    assert_eq!(h.files_in_backup(), 30);
    assert_eq!(h.partial_files(), 0);
    h.check_invariants();
    assert_eq!(
        h.fake
            .counters
            .empty_tokens
            .load(std::sync::atomic::Ordering::Relaxed),
        0
    );

    // Nothing changed: the database says so, nothing is listed.
    let r = h.sync(SyncMode::Auto);
    assert_eq!(r.status, RunStatus::Succeeded, "{:?}", r.error);
    assert_eq!(r.libraries[0].walk, WalkKind::Unchanged);
    assert_eq!(r.downloads.files, 0);
    assert_eq!(
        r.requests.by_step.get("changes/zone"),
        None,
        "{:?}",
        r.requests
    );

    // A favourite, an edit and a new photo.
    h.fake.favorite(&assets[0], true);
    h.fake.edit(&assets[1]);
    h.fake.add_photos(100, 1);
    let r = h.sync(SyncMode::Auto);
    assert_eq!(r.status, RunStatus::Succeeded, "{:?}", r.error);
    assert_eq!(r.libraries[0].walk, WalkKind::Incremental);
    let t = r.totals();
    assert_eq!((t.assets_new, t.assets_changed), (1, 2), "{t:?}");
    // The new photo (original, thumbnail) and the edited version.
    assert_eq!(r.downloads.files, 3, "{:?}", r.downloads);
    h.check_invariants();
}
