//! The NAS is the vault: photos deleted in iCloud stay here with their
//! albums; the vault's own trash, restores, purges and their expiry; the
//! mirror mode and its guard against mass deletion; items gone before they
//! were first seen; originals shared by two items.

mod common;

use common::*;
use icv_catalog::{
    ACCOUNT_DELETIONS_HELD, ASSET_PURGED, ASSET_RESTORED, ASSET_TRASHED, AccessRole, Actor, Area,
    AssetFilter, AssetId, AuditAction, AuditFilter, IcloudState, Narrowing, NewUser, Role,
    RunStatus, TrashReason, VaultMode, VaultPolicy, Viewer,
};
use icv_engine::{PurgeSelection, SyncMode};

fn set_policy(h: &Harness, mode: VaultMode, mirror_after_days: i64, trash_days: i64) {
    h.catalog()
        .writer()
        .unwrap()
        .set_vault_policy(
            &Actor::system(),
            h.account,
            &VaultPolicy {
                mode,
                mirror_after_days,
                trash_days,
            },
            icv_catalog::time::now_ms(),
        )
        .unwrap();
}

/// The super administrator, who owns the harness's account (added without
/// an owner, it is handed to them as the server does).
fn root(h: &Harness) -> Viewer {
    let cat = h.catalog();
    let id = match cat.reader().unwrap().super_admin().unwrap() {
        Some(s) => s.id,
        None => {
            let id = cat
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
                .unwrap();
            cat.writer()
                .unwrap()
                .grant_access(&Actor::system(), h.account, id, AccessRole::Owner, 0)
                .unwrap();
            id
        }
    };
    cat.reader().unwrap().viewer_for_user(id).unwrap().unwrap()
}

/// How many events of a kind the outbox holds.
fn kinds(h: &Harness, kind: &str) -> usize {
    let v = root(h);
    h.catalog()
        .reader()
        .unwrap()
        .events(&v, None, 10_000)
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

fn id(h: &Harness, asset: &str) -> AssetId {
    let cat = h.catalog();
    let lib = cat.reader().unwrap().libraries(h.account).unwrap()[0].id;
    cat.reader().unwrap().record_states(lib, &[asset]).unwrap()[0]
        .asset
        .unwrap()
}

/// The photos the timeline shows.
fn timeline(h: &Harness) -> usize {
    let v = root(h);
    h.catalog()
        .reader()
        .unwrap()
        .timeline(&v, &AssetFilter::default(), None, 100_000)
        .unwrap()
        .items
        .len()
}

/// Album name → how many photos it shows.
fn albums(h: &Harness) -> Vec<(String, i64)> {
    let v = root(h);
    let mut out: Vec<(String, i64)> = h
        .catalog()
        .reader()
        .unwrap()
        .albums(&v, &Narrowing::default())
        .unwrap()
        .into_iter()
        .map(|a| (a.name.unwrap_or_default(), a.count))
        .collect();
    out.sort();
    out
}

fn ok(h: &Harness, mode: SyncMode) -> icv_engine::SyncReport {
    let r = h.sync(mode);
    assert_eq!(r.status, RunStatus::Succeeded, "{:?}", r.error);
    // Nothing failed on the way either (a file that failed waits for a
    // later run, past what a test sees).
    assert_eq!(r.downloads.failed, 0, "{:?}", r.downloads.errors);
    r
}

#[test]
fn photos_deleted_in_icloud_stay_in_the_vault() {
    let h = Harness::new();
    let a = h.fake.add_photos(0, 100);
    ok(&h, SyncMode::Auto);
    assert_eq!(h.files_in_backup(), 100);
    // Every way an item leaves iCloud.
    h.fake.trash(&a[0]);
    h.fake.expunge(&a[1]);
    h.fake.purge(&a[2]);
    h.fake.vanish(&a[3]);
    // And many at once: no guard in vault mode.
    for x in &a[10..70] {
        h.fake.expunge(x);
    }
    let r = ok(&h, SyncMode::Auto);
    assert!(!r.deletions.awaiting_confirmation, "{:?}", r.deletions);
    assert_eq!(r.deletions.purged, 0);
    assert_eq!(r.totals().assets_trashed + r.totals().assets_gone, 63);
    assert_eq!(kinds(&h, ACCOUNT_DELETIONS_HELD), 0);
    assert_eq!(
        state(&h, &a[0]),
        Some((IcloudState::RecentlyDeleted, Area::Library))
    );
    assert_eq!(state(&h, &a[1]), Some((IcloudState::Gone, Area::Library)));
    assert_eq!(state(&h, &a[2]), Some((IcloudState::Gone, Area::Library)));
    // Only a full listing notices a record that vanished.
    assert_eq!(
        state(&h, &a[3]),
        Some((IcloudState::Present, Area::Library))
    );
    ok(&h, SyncMode::Full);
    assert_eq!(state(&h, &a[3]), Some((IcloudState::Gone, Area::Library)));
    // Nothing left the folders or the timeline.
    assert_eq!(h.files_in_backup(), 100);
    assert_eq!(timeline(&h), 100);
    h.check_invariants();

    // The review: departures of the last days, the latest first.
    let cat = h.catalog();
    let left = cat
        .reader()
        .unwrap()
        .left_icloud_of_account(h.account, 0, 1000)
        .unwrap();
    assert_eq!(left.len(), 64);
    assert_eq!(left[0].0, id(&h, &a[3]), "the last to leave comes first");
    assert!(left.windows(2).all(|w| w[0].2 >= w[1].2));
    // What lives only here, with the bytes of its originals.
    let only = cat
        .reader()
        .unwrap()
        .vault_only_of_account(h.account)
        .unwrap();
    assert_eq!(only.items, 64);
    assert!(only.bytes > 0);

    // Restored in iCloud: back to present; a second run is quiet.
    h.fake.restore(&a[0]);
    let r = ok(&h, SyncMode::Auto);
    assert_eq!(r.totals().assets_restored, 1);
    assert_eq!(
        state(&h, &a[0]),
        Some((IcloudState::Present, Area::Library))
    );
    let only = cat
        .reader()
        .unwrap()
        .vault_only_of_account(h.account)
        .unwrap();
    assert_eq!(only.items, 63);
    let r = ok(&h, SyncMode::Auto);
    assert_eq!(r.downloads.files, 0);
    assert_eq!(r.totals().assets_changed, 0);
    h.check_invariants();
}

#[test]
fn albums_keep_photos_that_left_icloud() {
    let h = Harness::new();
    let a = h.fake.add_photos(0, 6);
    let trip = h.fake.add_album("Trip");
    let home = h.fake.add_album("Home");
    for x in &a[..4] {
        h.fake.add_to_album(x, &trip);
    }
    h.fake.add_to_album(&a[4], &home);
    h.fake.add_to_album(&a[5], &home);
    ok(&h, SyncMode::Auto);
    assert_eq!(albums(&h), [("Home".into(), 2), ("Trip".into(), 4)]);

    // a0 is deleted and Apple drops its relation at once; a1 is deleted
    // and its relation goes later, when it is deleted for good; a2 is only
    // taken out of the album (a real removal).
    h.fake.trash(&a[0]);
    h.fake.remove_from_album(&a[0], &trip);
    h.fake.trash(&a[1]);
    h.fake.remove_from_album(&a[2], &trip);
    let r = ok(&h, SyncMode::Auto);
    assert_eq!(
        (
            r.libraries[0].relations_removed,
            r.libraries[0].albums_removed
        ),
        (1, 0)
    );
    assert_eq!(albums(&h), [("Home".into(), 2), ("Trip".into(), 3)]);
    h.fake.expunge(&a[1]);
    h.fake.remove_from_album(&a[1], &trip);
    ok(&h, SyncMode::Auto);
    assert_eq!(albums(&h), [("Home".into(), 2), ("Trip".into(), 3)]);
    // A full listing does not list the dropped relations: still kept.
    ok(&h, SyncMode::Full);
    assert_eq!(albums(&h), [("Home".into(), 2), ("Trip".into(), 3)]);

    // An album deleted in iCloud whose photos are all still there goes;
    // one that holds photos living only here stays, with those photos.
    h.fake.delete_album(&home, &[&a[4], &a[5]]);
    h.fake.delete_album(&trip, &[&a[3]]);
    let r = ok(&h, SyncMode::Auto);
    assert_eq!(r.libraries[0].albums_removed, 1);
    assert_eq!(albums(&h), [("Trip".into(), 2)]);

    // Once those photos are purged from the vault, the album goes too.
    set_policy(&h, VaultMode::Vault, 0, 0);
    let rt = runtime();
    let engine = h.engine_with(h.config(), &rt);
    let ids = vec![id(&h, &a[0]), id(&h, &a[1])];
    rt.block_on(engine.trash(&Actor::system(), h.account, ids))
        .unwrap();
    assert_eq!(albums(&h), [("Trip".into(), 0)]);
    let r = ok(&h, SyncMode::Auto);
    assert_eq!(r.deletions.purged, 2);
    assert!(albums(&h).is_empty(), "{:?}", albums(&h));
    // An album still in iCloud stays when its photos are purged.
    let kept = h.fake.add_album("Kept");
    h.fake.add_to_album(&a[4], &kept);
    ok(&h, SyncMode::Auto);
    rt.block_on(engine.trash(&Actor::system(), h.account, vec![id(&h, &a[4])]))
        .unwrap();
    rt.block_on(engine.purge(&Actor::system(), h.account, PurgeSelection::All))
        .unwrap();
    assert_eq!(albums(&h), [("Kept".into(), 0)]);
    h.check_invariants();
}

#[test]
fn the_vault_trash() {
    let h = Harness::new();
    let a = h.fake.add_photos(0, 10);
    ok(&h, SyncMode::Auto);
    let rt = runtime();
    let engine = h.engine_with(h.config(), &rt);
    let ids: Vec<AssetId> = a[..4].iter().map(|x| id(&h, x)).collect();
    let n = rt
        .block_on(engine.trash(&Actor::system(), h.account, ids.clone()))
        .unwrap();
    assert_eq!(n, 4);
    // Out of the timeline; the files stay while they are restorable.
    assert_eq!(timeline(&h), 6);
    assert_eq!(h.files_in_backup(), 10);
    assert_eq!(kinds(&h, ASSET_TRASHED), 4);
    let trash = h.catalog().reader().unwrap().trash(h.account, 100).unwrap();
    assert_eq!(trash.len(), 4);
    assert!(trash.iter().all(|t| t.reason == TrashReason::Removed));

    // A change in iCloud (or coming back there) does not take a photo out
    // of the vault's trash.
    h.fake.favorite(&a[0], true);
    h.fake.trash(&a[1]);
    h.fake.restore(&a[1]);
    let r = ok(&h, SyncMode::Auto);
    assert_eq!(r.deletions.purged, 0, "the trash period is not over");
    assert_eq!(state(&h, &a[0]), Some((IcloudState::Present, Area::Trash)));
    assert_eq!(state(&h, &a[1]), Some((IcloudState::Present, Area::Trash)));

    // Restored.
    let n = rt
        .block_on(engine.restore(&Actor::system(), h.account, vec![ids[0]]))
        .unwrap();
    assert_eq!(n, 1);
    assert_eq!(kinds(&h, ASSET_RESTORED), 1);
    assert_eq!(timeline(&h), 7);

    // Purged now, one of them; then the trash emptied.
    let d = rt
        .block_on(engine.purge(
            &Actor::system(),
            h.account,
            PurgeSelection::Assets(vec![ids[1], ids[0]]),
        ))
        .unwrap();
    assert_eq!(d.purged, 1, "only what is in the trash is purged");
    assert_eq!(h.files_in_backup(), 9);
    let d = rt
        .block_on(engine.purge(&Actor::system(), h.account, PurgeSelection::All))
        .unwrap();
    // Each with its original and Apple's thumbnail in the cache.
    assert_eq!((d.purged, d.files_removed), (2, 4));
    assert_eq!(h.files_in_backup(), 7);
    assert_eq!(kinds(&h, ASSET_PURGED), 3);
    let audit = h
        .catalog()
        .reader()
        .unwrap()
        .audit_log(&AuditFilter {
            actions: &[AuditAction::Exact("assets.purge".into())],
            ..AuditFilter::default()
        })
        .unwrap();
    assert_eq!(audit.len(), 2);
    h.check_invariants();

    // A full listing returns the purged items: not taken in again, not
    // downloaded again.
    let r = ok(&h, SyncMode::Full);
    // Three items, each with its master.
    assert_eq!(r.totals().purged_skipped, 6, "{:?}", r.totals());
    assert_eq!(r.downloads.files, 0);
    assert!(state(&h, &a[1]).is_none());
    assert_eq!(timeline(&h), 7);
    h.check_invariants();
}

#[test]
fn the_trash_empties_itself_after_its_period() {
    let h = Harness::new();
    let a = h.fake.add_photos(0, 5);
    ok(&h, SyncMode::Auto);
    let rt = runtime();
    let engine = h.engine_with(h.config(), &rt);
    rt.block_on(engine.trash(&Actor::system(), h.account, vec![id(&h, &a[0])]))
        .unwrap();
    // Thirty days by default: kept.
    let r = ok(&h, SyncMode::Auto);
    assert_eq!(r.deletions.purged, 0);
    // A shorter period: purged by the next run, files and all.
    set_policy(&h, VaultMode::Vault, 0, 0);
    let r = ok(&h, SyncMode::Auto);
    assert_eq!((r.deletions.purged, r.deletions.files_removed), (1, 2));
    assert_eq!(h.files_in_backup(), 4);
    assert!(state(&h, &a[0]).is_none());
    h.check_invariants();
}

#[test]
fn mirror_mode_sends_departures_to_the_trash() {
    let h = Harness::new();
    let a = h.fake.add_photos(0, 20);
    ok(&h, SyncMode::Auto);
    // Some days later: not yet.
    set_policy(&h, VaultMode::Mirror, 3, 30);
    h.fake.trash(&a[0]);
    let r = ok(&h, SyncMode::Auto);
    assert_eq!((r.deletions.due_for_mirror, r.deletions.mirrored), (0, 0));
    assert_eq!(
        state(&h, &a[0]),
        Some((IcloudState::RecentlyDeleted, Area::Library))
    );
    // At once.
    set_policy(&h, VaultMode::Mirror, 0, 30);
    h.fake.expunge(&a[1]);
    let r = ok(&h, SyncMode::Auto);
    assert_eq!(r.deletions.mirrored, 2, "{:?}", r.deletions);
    assert_eq!(
        state(&h, &a[0]),
        Some((IcloudState::RecentlyDeleted, Area::Trash))
    );
    assert_eq!(state(&h, &a[1]), Some((IcloudState::Gone, Area::Trash)));
    let trash = h.catalog().reader().unwrap().trash(h.account, 100).unwrap();
    assert!(trash.iter().all(|t| t.reason == TrashReason::Mirror));
    // Restorable from the vault's trash (and then kept: it is not sent
    // back while nothing changes in iCloud).
    let rt = runtime();
    let engine = h.engine_with(h.config(), &rt);
    rt.block_on(engine.restore(&Actor::system(), h.account, vec![id(&h, &a[1])]))
        .unwrap();
    let r = ok(&h, SyncMode::Auto);
    assert_eq!(r.deletions.mirrored, 0, "{:?}", r.deletions);
    assert_eq!(state(&h, &a[1]), Some((IcloudState::Gone, Area::Library)));
    // Restored in iCloud while in the trash: stays in the trash.
    h.fake.restore(&a[0]);
    ok(&h, SyncMode::Auto);
    assert_eq!(state(&h, &a[0]), Some((IcloudState::Present, Area::Trash)));
    // Its time in the trash over: purged.
    set_policy(&h, VaultMode::Mirror, 0, 0);
    let r = ok(&h, SyncMode::Auto);
    assert_eq!(r.deletions.purged, 1);
    assert_eq!(h.files_in_backup(), 19);
    h.check_invariants();
}

#[test]
fn only_mirror_mode_holds_a_mass_deletion() {
    let h = Harness::new();
    let a = h.fake.add_photos(0, 200);
    ok(&h, SyncMode::Auto);
    set_policy(&h, VaultMode::Mirror, 0, 30);
    for x in &a[..60] {
        h.fake.trash(x);
    }
    let r = ok(&h, SyncMode::Auto);
    assert!(r.deletions.awaiting_confirmation, "{:?}", r.deletions);
    assert_eq!(r.deletions.due_for_mirror, 60);
    assert_eq!(
        state(&h, &a[0]),
        Some((IcloudState::RecentlyDeleted, Area::Library))
    );
    assert_eq!(kinds(&h, ACCOUNT_DELETIONS_HELD), 1);
    let acc = h
        .catalog()
        .reader()
        .unwrap()
        .account(h.account)
        .unwrap()
        .unwrap();
    assert!(acc.deletions_held_at.is_some());
    // More while waiting: they wait too.
    h.fake.trash(&a[60]);
    let r = ok(&h, SyncMode::Auto);
    assert!(r.deletions.awaiting_confirmation);
    assert_eq!(r.deletions.due_for_mirror, 61);
    assert_eq!(kinds(&h, ACCOUNT_DELETIONS_HELD), 1);

    let rt = runtime();
    let engine = h.engine_with(h.config(), &rt);
    let d = rt
        .block_on(engine.confirm_deletions(&Actor::system(), h.account))
        .unwrap();
    assert_eq!(d.mirrored, 61);
    assert_eq!(
        state(&h, &a[0]),
        Some((IcloudState::RecentlyDeleted, Area::Trash))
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
            actions: &[AuditAction::Exact("deletions.confirm".into())],
            ..AuditFilter::default()
        })
        .unwrap();
    assert_eq!(audit.len(), 1);

    // Dismissed: kept for good, not due again.
    for x in &a[61..116] {
        h.fake.expunge(x);
    }
    let r = ok(&h, SyncMode::Auto);
    assert!(r.deletions.awaiting_confirmation, "{:?}", r.deletions);
    let n = rt
        .block_on(engine.dismiss_deletions(&Actor::system(), h.account))
        .unwrap();
    assert_eq!(n, 55);
    let r = ok(&h, SyncMode::Auto);
    assert!(!r.deletions.awaiting_confirmation);
    assert_eq!(r.deletions.due_for_mirror, 0);
    assert_eq!(state(&h, &a[61]), Some((IcloudState::Gone, Area::Library)));
    // Every recorded file is there as recorded (and nothing else), first:
    // a missing one is named.
    h.check_invariants();
    assert_eq!(h.files_in_backup(), 200);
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
    ok(&h, SyncMode::Auto);
    assert_eq!(h.files_in_backup(), 4, "one file for the two items");
    let rt = runtime();
    let engine = h.engine_with(h.config(), &rt);
    // One of them purged: the shared file stays.
    rt.block_on(engine.trash(&Actor::system(), h.account, vec![id(&h, &a)]))
        .unwrap();
    rt.block_on(engine.purge(&Actor::system(), h.account, PurgeSelection::All))
        .unwrap();
    assert_eq!(h.files_in_backup(), 4);
    h.check_invariants();
    // The other too: the file goes.
    rt.block_on(engine.trash(&Actor::system(), h.account, vec![id(&h, &b)]))
        .unwrap();
    let d = rt
        .block_on(engine.purge(&Actor::system(), h.account, PurgeSelection::All))
        .unwrap();
    assert_eq!(d.purged, 1);
    assert_eq!(h.files_in_backup(), 3);
    h.check_invariants();
}

#[test]
fn items_gone_before_they_were_seen_are_not_taken_in() {
    let h = Harness::new();
    let a = h.fake.add_photos(0, 5);
    h.fake.expunge(&a[0]);
    h.fake.trash(&a[1]);
    h.fake.purge(&a[2]);
    let r = ok(&h, SyncMode::Auto);
    // The expunged one creates no asset; the one in Recently Deleted is
    // taken in (it can come back); the purged one was never known.
    assert_eq!(r.totals().assets_skipped_gone, 1, "{:?}", r.totals());
    assert!(state(&h, &a[0]).is_none());
    assert!(state(&h, &a[2]).is_none());
    assert_eq!(
        state(&h, &a[1]),
        Some((IcloudState::RecentlyDeleted, Area::Library))
    );
    assert_eq!(h.files_in_backup(), 3);
    // A full listing lists it again: still not taken in.
    let r = ok(&h, SyncMode::Full);
    assert_eq!(r.downloads.files, 0);
    assert!(state(&h, &a[0]).is_none());
    h.check_invariants();
}

#[test]
fn mirror_mode_follows_only_what_leaves_after_it_is_on() {
    let h = Harness::new();
    let a = h.fake.add_photos(0, 10);
    ok(&h, SyncMode::Auto);
    // Left iCloud while the account was a vault: stays when mirror mode
    // is turned on.
    h.fake.expunge(&a[0]);
    ok(&h, SyncMode::Auto);
    set_policy(&h, VaultMode::Mirror, 0, 30);
    let r = ok(&h, SyncMode::Auto);
    assert_eq!((r.deletions.due_for_mirror, r.deletions.mirrored), (0, 0));
    assert_eq!(state(&h, &a[0]), Some((IcloudState::Gone, Area::Library)));
    // Leaving now: followed.
    h.fake.expunge(&a[1]);
    let r = ok(&h, SyncMode::Auto);
    assert_eq!(r.deletions.mirrored, 1);
    assert_eq!(state(&h, &a[1]), Some((IcloudState::Gone, Area::Trash)));
    // Changing the days keeps the moment it was turned on.
    set_policy(&h, VaultMode::Mirror, 1, 30);
    set_policy(&h, VaultMode::Mirror, 0, 30);
    let r = ok(&h, SyncMode::Auto);
    assert_eq!(r.deletions.due_for_mirror, 0);
}

#[test]
fn a_hold_with_nothing_left_to_wait_for_ends() {
    let h = Harness::new();
    let a = h.fake.add_photos(0, 100);
    ok(&h, SyncMode::Auto);
    set_policy(&h, VaultMode::Mirror, 0, 30);
    for x in &a[..60] {
        h.fake.trash(x);
    }
    let r = ok(&h, SyncMode::Auto);
    assert!(r.deletions.awaiting_confirmation);
    // All of them restored in iCloud: nothing is due, the hold ends.
    for x in &a[..60] {
        h.fake.restore(x);
    }
    let r = ok(&h, SyncMode::Auto);
    assert!(!r.deletions.awaiting_confirmation, "{:?}", r.deletions);
    let acc = h
        .catalog()
        .reader()
        .unwrap()
        .account(h.account)
        .unwrap()
        .unwrap();
    assert!(acc.deletions_held_at.is_none());
    // Back to vault mode also ends one.
    for x in &a[..60] {
        h.fake.trash(x);
    }
    assert!(ok(&h, SyncMode::Auto).deletions.awaiting_confirmation);
    set_policy(&h, VaultMode::Vault, 0, 30);
    let acc = h
        .catalog()
        .reader()
        .unwrap()
        .account(h.account)
        .unwrap()
        .unwrap();
    assert!(acc.deletions_held_at.is_none());
    assert!(!ok(&h, SyncMode::Auto).deletions.awaiting_confirmation);
}

#[test]
fn the_trash_empties_without_a_sync() {
    let h = Harness::new();
    let a = h.fake.add_photos(0, 3);
    ok(&h, SyncMode::Auto);
    let rt = runtime();
    let engine = h.engine_with(h.config(), &rt);
    rt.block_on(engine.trash(&Actor::system(), h.account, vec![id(&h, &a[0])]))
        .unwrap();
    // The account cannot sync (it needs a person to sign in) and its
    // trash period is over.
    h.catalog()
        .writer()
        .unwrap()
        .set_account_status(
            h.account,
            icv_catalog::AccountStatus::NeedsReauth,
            Some("sign in"),
            0,
        )
        .unwrap();
    set_policy(&h, VaultMode::Vault, 0, 0);
    let d = rt.block_on(engine.expire_trash(h.account)).unwrap();
    assert_eq!(d.purged, 1);
    assert_eq!(h.files_in_backup(), 2);
    h.check_invariants();
}

#[test]
fn damaged_files_of_photos_gone_from_icloud_are_reported_not_queued() {
    let h = Harness::new();
    let a = h.fake.add_photos(0, 2);
    ok(&h, SyncMode::Auto);
    h.fake.expunge(&a[0]);
    ok(&h, SyncMode::Auto);
    // Both originals damaged on the disk.
    for p in walk(&h.backup) {
        if !p.to_string_lossy().contains("/.icloud-vault/") {
            std::fs::write(&p, b"damaged").unwrap();
        }
    }
    let rt = runtime();
    let engine = h.engine_with(h.config(), &rt);
    let r = rt.block_on(engine.verify(Some(h.account), false)).unwrap();
    assert_eq!(r.wrong_size, 2, "{r:?}");
    // The one still in iCloud is downloaded again; the other cannot be.
    assert_eq!((r.requeued, r.unrecoverable), (1, 1), "{r:?}");
    let r = ok(&h, SyncMode::Auto);
    assert_eq!(r.downloads.files, 1);
    assert_eq!(r.downloads.failed, 0);
}

#[test]
fn photos_only_here_count_a_shared_original_once() {
    let h = Harness::new();
    let bytes = content("public.heic", 5000, 3);
    let a = h
        .fake
        .add_content(1, "IMG_0003.HEIC", "public.heic", bytes.clone(), false);
    let b = h
        .fake
        .add_content(2, "IMG_0003.HEIC", "public.heic", bytes, false);
    ok(&h, SyncMode::Auto);
    h.fake.expunge(&a);
    h.fake.expunge(&b);
    ok(&h, SyncMode::Auto);
    let only = h
        .catalog()
        .reader()
        .unwrap()
        .vault_only_of_account(h.account)
        .unwrap();
    assert_eq!((only.items, only.bytes), (2, 5000));
}

#[test]
fn the_scheduler_empties_the_trash_of_accounts_that_do_not_sync() {
    let h = Harness::new();
    let a = h.fake.add_photos(0, 3);
    ok(&h, SyncMode::Auto);
    let rt = runtime();
    let engine = h.engine_with(h.config(), &rt);
    rt.block_on(engine.trash(&Actor::system(), h.account, vec![id(&h, &a[0])]))
        .unwrap();
    set_policy(&h, VaultMode::Vault, 0, 0);
    h.catalog()
        .writer()
        .unwrap()
        .set_account_status(
            h.account,
            icv_catalog::AccountStatus::NeedsReauth,
            Some("sign in"),
            0,
        )
        .unwrap();
    let scheduler = std::sync::Arc::new(icv_engine::Scheduler::new(engine));
    let shutdown = icv_engine::Cancel::new();
    let task = {
        let (s, c) = (scheduler.clone(), shutdown.clone());
        rt.spawn(async move { s.run(c).await })
    };
    let empty = || {
        h.catalog()
            .reader()
            .unwrap()
            .trash(h.account, 10)
            .unwrap()
            .is_empty()
    };
    for _ in 0..500 {
        if empty() {
            break;
        }
        pause(10);
    }
    shutdown.cancel();
    rt.block_on(task).unwrap().unwrap();
    assert!(empty(), "purged without a sync");
    assert_eq!(h.files_in_backup(), 2);
    h.check_invariants();
}
