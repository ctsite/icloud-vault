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

fn area_of(h: &Harness, asset: &str) -> Option<(icv_catalog::IcloudState, icv_catalog::Area)> {
    let cat = h.catalog();
    let libs = cat.reader().unwrap().libraries(h.account).unwrap();
    cat.reader()
        .unwrap()
        .record_states(libs[0].id, &[asset])
        .unwrap()
        .into_iter()
        .next()
        .map(|s| (s.icloud_state, s.area.unwrap()))
}

#[test]
fn every_kind_of_change_arrives() {
    use icv_catalog::{Area, IcloudState};
    let h = Harness::new();
    let a = h.fake.add_photos(0, 12);
    let album = h.fake.add_album("Trips");
    h.fake.add_to_album(&a[0], &album);
    let r = h.sync(SyncMode::Auto);
    assert_eq!(r.status, RunStatus::Succeeded, "{:?}", r.error);
    assert_eq!(r.totals().memberships, 1);

    h.fake.favorite(&a[1], true);
    h.fake.hide(&a[2], true);
    h.fake.trash(&a[3]);
    h.fake.trash(&a[4]);
    h.fake.expunge(&a[5]);
    h.fake.purge(&a[6]);
    h.fake.remove_from_album(&a[0], &album);
    h.fake.add_to_album(&a[7], &album);
    let r = h.sync(SyncMode::Auto);
    assert_eq!(r.status, RunStatus::Succeeded, "{:?}", r.error);
    // Four items left the library: below the guard, applied at once.
    assert_eq!(r.deletions.held, 4, "{:?}", r.deletions);
    assert_eq!(r.deletions.released, 4);
    assert_eq!(
        area_of(&h, &a[2]),
        Some((IcloudState::Present, Area::Hidden))
    );
    assert_eq!(
        area_of(&h, &a[3]),
        Some((IcloudState::Trashed, Area::RecentlyDeleted))
    );
    assert_eq!(
        area_of(&h, &a[5]),
        Some((IcloudState::Expunged, Area::DeletedInIcloud))
    );
    assert_eq!(
        area_of(&h, &a[6]),
        Some((IcloudState::Gone, Area::DeletedInIcloud))
    );
    // Their files stay (the default policy keeps them).
    assert_eq!(h.files_in_backup(), 12);
    h.check_invariants();

    // Restored from Recently Deleted: back in the library.
    h.fake.restore(&a[3]);
    let r = h.sync(SyncMode::Auto);
    assert_eq!(r.totals().assets_restored, 1);
    assert_eq!(
        area_of(&h, &a[3]),
        Some((IcloudState::Present, Area::Library))
    );
    // A full listing agrees with the feed: nothing more to do.
    let r = h.sync(SyncMode::Full);
    assert_eq!(r.status, RunStatus::Succeeded, "{:?}", r.error);
    assert_eq!(r.libraries[0].walk, WalkKind::Full);
    let t = r.totals();
    assert_eq!(
        (t.assets_new, t.assets_changed, t.assets_gone),
        (0, 0, 0),
        "{t:?}"
    );
    assert_eq!(r.downloads.files, 0);
    h.check_invariants();
}

#[test]
fn pages_tokens_and_empty_pages() {
    let h = Harness::new();
    {
        let mut s = h.fake.state.lock().unwrap();
        s.page_limit = 7;
        s.empty_page_every = Some(4);
    }
    h.fake.add_photos(0, 40);
    let r = h.sync(SyncMode::Auto);
    assert_eq!(r.status, RunStatus::Succeeded, "{:?}", r.error);
    assert_eq!(r.totals().assets_new, 40);
    assert!(r.libraries[0].pages > 12, "{}", r.libraries[0].pages);
    assert!(
        h.fake
            .counters
            .empty_pages
            .load(std::sync::atomic::Ordering::Relaxed)
            > 0
    );
    h.check_invariants();
}

#[test]
fn a_refused_token_falls_back_to_a_full_listing() {
    let h = Harness::new();
    let a = h.fake.add_photos(0, 10);
    assert_eq!(h.sync(SyncMode::Auto).status, RunStatus::Succeeded);
    h.fake.favorite(&a[0], true);
    h.fake.reject_tokens();
    let r = h.sync(SyncMode::Auto);
    assert_eq!(r.status, RunStatus::Succeeded, "{:?}", r.error);
    assert!(r.libraries[0].token_rejected);
    assert_eq!(r.libraries[0].walk, WalkKind::Full);
    let t = r.totals();
    assert_eq!(
        (t.assets_new, t.assets_changed, t.assets_unchanged),
        (0, 1, 9),
        "{t:?}"
    );
    // And the next run goes on from the new token.
    let r = h.sync(SyncMode::Auto);
    assert_eq!(r.libraries[0].walk, WalkKind::Unchanged);
    assert_eq!(
        h.fake
            .counters
            .empty_tokens
            .load(std::sync::atomic::Ordering::Relaxed),
        0
    );
}

#[test]
fn reconciliation_finds_what_the_feed_missed() {
    use icv_catalog::{Area, IcloudState};
    let h = Harness::new();
    let a = h.fake.add_photos(0, 10);
    assert_eq!(h.sync(SyncMode::Auto).status, RunStatus::Succeeded);
    // Gone without a trace in the change feed.
    h.fake.vanish(&a[4]);
    h.fake.favorite(&a[0], true);
    let r = h.sync(SyncMode::Auto);
    assert_eq!(r.libraries[0].walk, WalkKind::Incremental);
    assert_eq!(
        area_of(&h, &a[4]),
        Some((IcloudState::Present, Area::Library))
    );
    // The periodic full listing (here: due at once) notices.
    let rt = runtime();
    let mut config = h.config();
    config.reconcile_interval = std::time::Duration::ZERO;
    let engine = h.engine_with(config, &rt);
    let r = rt
        .block_on(engine.sync_account(h.account, icv_engine::SyncRequest::new(SyncMode::Auto)))
        .unwrap();
    assert_eq!(r.libraries[0].walk, WalkKind::Full);
    // Staged as a deletion, then applied (one item is below the guard).
    assert_eq!(r.totals().deletions_held, 1, "{:?}", r.totals());
    assert_eq!(r.deletions.released, 1, "{:?}", r.deletions);
    assert_eq!(
        area_of(&h, &a[4]),
        Some((IcloudState::Gone, Area::DeletedInIcloud))
    );
    h.check_invariants();
}

#[test]
fn a_dry_run_changes_nothing() {
    let h = Harness::new();
    h.fake.add_photos(0, 8);
    let r = h.sync(SyncMode::DryRun);
    assert_eq!(r.status, RunStatus::Succeeded, "{:?}", r.error);
    let p = r.dry_run.unwrap();
    assert_eq!(p.assets_new, 8);
    assert_eq!(p.files_to_download, 16);
    assert!(p.bytes_to_download > 0);
    assert_eq!(p.sample_paths.len(), 5);
    assert!(
        p.sample_paths[0].starts_with("2020/01/01/IMG_"),
        "{:?}",
        p.sample_paths
    );
    assert_eq!(r.downloads.files, 0);
    assert_eq!(h.files_in_backup(), 0);
    let cat = h.catalog();
    let libs = cat.reader().unwrap().libraries(h.account).unwrap();
    assert!(libs[0].sync_token.is_none());
    assert_eq!(
        cat.reader()
            .unwrap()
            .download_counts(h.account)
            .unwrap()
            .pending,
        0
    );
    // The real sync afterwards still does everything.
    let r = h.sync(SyncMode::Auto);
    assert_eq!(r.totals().assets_new, 8);
}

#[test]
fn same_names_get_the_item_id_and_versions_have_their_own_names() {
    let h = Harness::new();
    let mut one = NewItem::photo(1);
    one.filename = "IMG_0001.HEIC".into();
    let mut two = one.clone();
    two.size += 100;
    // Same name, same minute: a collision.
    let a = h.fake.add(1, one);
    let b = h.fake.add(2, two);
    let mut live = NewItem::photo(3);
    live.live = true;
    let c = h.fake.add(3, live);
    h.fake.edit(&c);
    let r = h.sync(SyncMode::Auto);
    assert_eq!(r.status, RunStatus::Succeeded, "{:?}", r.error);
    let names: Vec<String> = walk(&h.backup)
        .into_iter()
        .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
        .collect();
    assert!(names.contains(&"IMG_0001.HEIC".to_owned()), "{names:?}");
    let suffixed = |item: &str| format!("IMG_0001_{}.HEIC", icv_engine::layout::short_id(item));
    assert!(
        names.contains(&suffixed(&a)) || names.contains(&suffixed(&b)),
        "{names:?}"
    );
    assert!(names.contains(&"IMG_0003.MOV".to_owned()), "{names:?}");
    assert!(
        names.contains(&"IMG_0003_edited.JPG".to_owned()),
        "{names:?}"
    );
    h.check_invariants();
}

#[test]
fn filters_decide_what_is_downloaded() {
    let h = Harness::new();
    let a = h.fake.add_photos(0, 10);
    let album = h.fake.add_album("Keep");
    h.fake.add_to_album(&a[2], &album);
    h.fake.add_to_album(&a[5], &album);
    let cat = h.catalog();
    cat.writer()
        .unwrap()
        .update_account(
            &icv_catalog::Actor::system(),
            h.account,
            &icv_catalog::AccountUpdate {
                filters: Some(serde_json::json!({"albums": ["Keep"]})),
                ..Default::default()
            },
            0,
        )
        .unwrap();
    let r = h.sync(SyncMode::Auto);
    assert_eq!(r.status, RunStatus::Succeeded, "{:?}", r.error);
    // Every item is recorded; only the two in the album are downloaded.
    assert_eq!(r.totals().assets_new, 10);
    assert_eq!(h.files_in_backup(), 2);
    assert_eq!(r.downloads.skipped_by_filter, 16, "{:?}", r.downloads);
    h.check_invariants();
}

#[test]
fn the_scheduler_runs_due_and_requested_syncs() {
    let h = Harness::new();
    h.fake.add_photos(0, 3);
    let rt = runtime();
    let engine = h.engine_with(h.config(), &rt);
    let mut events = engine.subscribe();
    let scheduler = std::sync::Arc::new(icv_engine::Scheduler::new(engine.clone()));
    let shutdown = icv_engine::Cancel::new();
    let s2 = scheduler.clone();
    let stop = shutdown.clone();
    let handle = rt.spawn(async move { s2.run(stop).await });
    // Never synced: due at once.
    let finished = rt.block_on(async {
        loop {
            match events.recv().await.unwrap() {
                icv_engine::EngineEvent::SyncFinished { ok, .. } => break ok,
                _ => continue,
            }
        }
    });
    assert!(finished);
    // Not due again for an hour; asked for, it runs now.
    let due = rt.block_on(scheduler.due()).unwrap();
    assert!(due[&h.account] > icv_catalog::time::now_ms() + 3_000_000);
    h.fake.favorite(&h.fake.add_photos(10, 1)[0], true);
    scheduler.sync_now(h.account);
    let finished = rt.block_on(async {
        loop {
            match events.recv().await.unwrap() {
                icv_engine::EngineEvent::SyncFinished { ok, .. } => break ok,
                _ => continue,
            }
        }
    });
    assert!(finished);
    shutdown.cancel();
    rt.block_on(handle).unwrap().unwrap();
    let runs = h
        .catalog()
        .reader()
        .unwrap()
        .sync_runs(h.account, None, 5)
        .unwrap();
    assert_eq!(runs.len(), 2);
    assert_eq!(runs[0].cause, icv_catalog::RunCause::Manual);
    assert_eq!(runs[1].cause, icv_catalog::RunCause::Schedule);
    h.check_invariants();
}

#[test]
fn recent_and_date_filters() {
    let h = Harness::new();
    // One photo an hour from 2020-01-01 00:00 UTC, an hour ahead locally.
    h.fake.add_photos(0, 30);
    let set = |filters: serde_json::Value| {
        let cat = h.catalog();
        let mut w = cat.writer().unwrap();
        w.update_account(
            &icv_catalog::Actor::system(),
            h.account,
            &icv_catalog::AccountUpdate {
                filters: Some(filters),
                ..Default::default()
            },
            0,
        )
        .unwrap();
        // As the command line does when filters change.
        for k in [
            icv_catalog::FileKind::Original,
            icv_catalog::FileKind::Thumb,
        ] {
            w.set_kind_wanted(h.account, k, true, 0).unwrap();
        }
    };
    set(serde_json::json!({"recent": 3}));
    // Also on the first run: downloads wait until the listing is done.
    let r = h.sync(SyncMode::Auto);
    assert_eq!(h.files_in_backup(), 3, "{:?}", r.downloads);
    // 2020-01-02 local: items 23 to 29 (seven of the thirty).
    set(serde_json::json!({"from": "2020-01-02", "to": "2020-01-02"}));
    h.sync(SyncMode::Auto);
    assert_eq!(h.files_in_backup(), 7);
    set(serde_json::json!({"media": ["video"]}));
    h.sync(SyncMode::Auto);
    assert_eq!(h.files_in_backup(), 7, "no videos: nothing more");
    h.check_invariants();
}
