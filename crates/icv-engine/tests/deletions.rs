//! Deletions in iCloud: the guard against mass deletion, confirming and
//! dismissing, the retention policies, and purges.

mod common;

use common::*;
use icv_catalog::{
    ACCOUNT_DELETIONS_HELD, ASSET_PURGED, Actor, Area, AuditFilter, IcloudState, NewUser,
    Retention, RetentionMode, Role, RunStatus,
};
use icv_engine::{PurgeSelection, SyncMode};

fn set_retention(h: &Harness, mode: RetentionMode, days: Option<i64>) {
    h.catalog()
        .writer()
        .unwrap()
        .set_retention(&Actor::system(), h.account, &Retention { mode, days }, 0)
        .unwrap();
}

/// How many events of a kind the outbox holds (as the super
/// administrator sees them).
fn kinds(h: &Harness, kind: &str) -> usize {
    let cat = h.catalog();
    let root = match cat.reader().unwrap().super_admin().unwrap() {
        Some(s) => s.id,
        None => cat
            .writer()
            .unwrap()
            .create_user(
                &Actor::system(),
                &NewUser {
                    username: "root",
                    display_name: "root",
                    password_hash: None,
                    role: Role::SuperAdmin,
                    locale: None,
                    must_change_password: false,
                },
                0,
            )
            .unwrap(),
    };
    let viewer = cat
        .reader()
        .unwrap()
        .viewer_for_user(root)
        .unwrap()
        .unwrap();
    cat.reader()
        .unwrap()
        .events(&viewer, None, 10_000)
        .unwrap()
        .into_iter()
        .filter(|e| e.kind == kind)
        .count()
}

fn state(h: &Harness, asset: &str) -> Option<(IcloudState, Area)> {
    let cat = h.catalog();
    let lib = cat.reader().unwrap().libraries(h.account).unwrap()[0].id;
    cat.reader()
        .unwrap()
        .record_states(lib, &[asset])
        .unwrap()
        .into_iter()
        .next()
        .map(|s| (s.icloud_state, s.area.unwrap()))
}

#[test]
fn a_mass_deletion_waits_for_confirmation() {
    let h = Harness::new();
    let a = h.fake.add_photos(0, 100);
    assert_eq!(h.sync(SyncMode::Auto).status, RunStatus::Succeeded);
    for x in &a[..60] {
        h.fake.trash(x);
    }
    let r = h.sync(SyncMode::Auto);
    assert_eq!(r.status, RunStatus::Succeeded, "{:?}", r.error);
    assert!(r.deletions.awaiting_confirmation, "{:?}", r.deletions);
    assert_eq!(r.deletions.held, 60);
    // Nothing moved yet.
    assert_eq!(
        state(&h, &a[0]),
        Some((IcloudState::Present, Area::Library))
    );
    let cat = h.catalog();
    let acc = cat.reader().unwrap().account(h.account).unwrap().unwrap();
    assert!(acc.deletions_held_at.is_some());
    // The event is in the outbox; the super administrator is notified.
    assert_eq!(kinds(&h, ACCOUNT_DELETIONS_HELD), 1);

    // More deletions while waiting join the hold.
    h.fake.trash(&a[60]);
    let r = h.sync(SyncMode::Auto);
    assert!(r.deletions.awaiting_confirmation);
    assert_eq!(r.deletions.held, 61);

    let rt = runtime();
    let engine = h.engine_with(h.config(), &rt);
    let d = rt
        .block_on(engine.confirm_deletions(&Actor::system(), h.account))
        .unwrap();
    assert_eq!(d.released, 61);
    assert_eq!(
        state(&h, &a[0]),
        Some((IcloudState::Trashed, Area::RecentlyDeleted))
    );
    let acc = h
        .catalog()
        .reader()
        .unwrap()
        .account(h.account)
        .unwrap()
        .unwrap();
    assert!(acc.deletions_held_at.is_none());
    let audit = h
        .catalog()
        .reader()
        .unwrap()
        .audit_log(&AuditFilter {
            action: Some("deletions.confirm"),
            ..AuditFilter::default()
        })
        .unwrap();
    assert_eq!(audit.len(), 1);
    // The next run is normal again.
    let r = h.sync(SyncMode::Auto);
    assert!(!r.deletions.awaiting_confirmation);
    h.check_invariants();
}

#[test]
fn dismissed_deletions_keep_their_copies() {
    let h = Harness::new();
    let a = h.fake.add_photos(0, 60);
    assert_eq!(h.sync(SyncMode::Auto).status, RunStatus::Succeeded);
    set_retention(&h, RetentionMode::Mirror, None);
    for x in &a[..55] {
        h.fake.expunge(x);
    }
    let r = h.sync(SyncMode::Auto);
    assert!(r.deletions.awaiting_confirmation, "{:?}", r.deletions);
    assert_eq!(r.deletions.purged, 0, "nothing is purged while waiting");
    let rt = runtime();
    let engine = h.engine_with(h.config(), &rt);
    let d = rt
        .block_on(engine.dismiss_deletions(&Actor::system(), h.account))
        .unwrap();
    assert_eq!((d.released, d.purged), (55, 0));
    assert_eq!(
        state(&h, &a[0]),
        Some((IcloudState::Expunged, Area::DeletedInIcloud))
    );
    // Mirror mode, but these were kept by the owner.
    let r = h.sync(SyncMode::Auto);
    assert_eq!(r.deletions.purged, 0);
    assert_eq!(h.files_in_backup(), 60);
    // A manual purge still can.
    let d = rt
        .block_on(engine.purge(&Actor::system(), h.account, PurgeSelection::All))
        .unwrap();
    assert_eq!(d.purged, 55);
    assert_eq!(h.files_in_backup(), 5);
    assert_eq!(kinds(&h, ASSET_PURGED), 55);
    h.check_invariants();
}

#[test]
fn a_shared_original_goes_with_the_last_item_that_uses_it() {
    let h = Harness::new();
    // Two items of the same file: one master.
    let bytes = content("public.heic", 5000, 77);
    let a = h
        .fake
        .add_content(1, "IMG_0001.HEIC", "public.heic", bytes.clone(), false);
    let b = h
        .fake
        .add_content(2, "IMG_0001.HEIC", "public.heic", bytes, false);
    h.fake.add_photos(10, 3);
    assert_eq!(h.sync(SyncMode::Auto).status, RunStatus::Succeeded);
    assert_eq!(h.files_in_backup(), 4, "one file for the two items");
    set_retention(&h, RetentionMode::Mirror, None);
    // One of them deleted: the shared file stays.
    h.fake.expunge(&a);
    h.sync(SyncMode::Auto);
    assert_eq!(h.files_in_backup(), 4);
    h.check_invariants();
    // Both deleted (here in one purge): the file goes too.
    h.fake.restore(&a);
    h.sync(SyncMode::Auto);
    h.fake.expunge(&a);
    h.fake.expunge(&b);
    let r = h.sync(SyncMode::Auto);
    assert_eq!(r.deletions.purged, 2, "{:?}", r.deletions);
    assert_eq!(h.files_in_backup(), 3);
    h.check_invariants();
}

#[test]
fn retention_keep_mirror_and_never_recently_deleted() {
    let h = Harness::new();
    let a = h.fake.add_photos(0, 10);
    assert_eq!(h.sync(SyncMode::Auto).status, RunStatus::Succeeded);

    // Keep (the default): deleted for good, the copy stays.
    h.fake.expunge(&a[0]);
    let r = h.sync(SyncMode::Auto);
    assert_eq!((r.deletions.released, r.deletions.purged), (1, 0));
    assert_eq!(h.files_in_backup(), 10);

    // Purge after 30 days: not yet.
    set_retention(&h, RetentionMode::PurgeAfter, Some(30));
    let r = h.sync(SyncMode::Auto);
    assert_eq!(r.deletions.purged, 0);

    // Mirror: gone at once; Recently Deleted is never purged.
    set_retention(&h, RetentionMode::Mirror, None);
    h.fake.trash(&a[1]);
    let r = h.sync(SyncMode::Auto);
    assert_eq!(r.deletions.purged, 1, "{:?}", r.deletions);
    assert_eq!(h.files_in_backup(), 9);
    assert!(state(&h, &a[0]).is_none());
    assert_eq!(
        state(&h, &a[1]),
        Some((IcloudState::Trashed, Area::RecentlyDeleted))
    );
    h.check_invariants();

    // A full listing returns the deleted records again: not brought back,
    // not downloaded again.
    let r = h.sync(SyncMode::Full);
    assert_eq!(r.status, RunStatus::Succeeded, "{:?}", r.error);
    assert_eq!(r.totals().purged_skipped, 2, "{:?}", r.totals());
    assert_eq!(r.downloads.files, 0);
    assert!(state(&h, &a[0]).is_none());
    h.check_invariants();
}

#[test]
fn items_first_seen_deleted_are_not_downloaded() {
    let h = Harness::new();
    let a = h.fake.add_photos(0, 5);
    h.fake.expunge(&a[0]);
    h.fake.trash(&a[1]);
    h.fake.purge(&a[2]);
    let r = h.sync(SyncMode::Auto);
    assert_eq!(r.status, RunStatus::Succeeded, "{:?}", r.error);
    // The expunged one holds nothing and is dropped; the one in Recently
    // Deleted is kept (it can come back); the purged one was never known.
    assert_eq!(r.deletions.dropped_without_files, 1, "{:?}", r.deletions);
    assert_eq!(h.files_in_backup(), 3);
    assert_eq!(
        state(&h, &a[1]),
        Some((IcloudState::Trashed, Area::RecentlyDeleted))
    );
    h.check_invariants();
}
