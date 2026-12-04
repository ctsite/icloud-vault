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

#[test]
fn zones_that_come_with_shared_albums_are_left_alone() {
    let h = Harness::new();
    h.fake.add_photos(0, 5);
    let zone = h.fake.shared_collection_zone();
    let r = h.sync(SyncMode::Auto);
    assert_eq!(r.status, RunStatus::Succeeded, "{:?}", r.error);
    // Only the photo library is a library; nothing asks about the other zone.
    assert_eq!(r.libraries.len(), 1);
    assert_eq!(r.totals().assets_new, 5);
    assert_eq!(h.fake.collection_requests(), 0);
    let libs = h.catalog().reader().unwrap().libraries(h.account).unwrap();
    assert_eq!(libs.len(), 1);
    assert_ne!(libs[0].zone_name, zone);
    h.check_invariants();

    // The next run, from the tokens, still leaves it alone.
    h.fake.add_photos(100, 1);
    let r = h.sync(SyncMode::Auto);
    assert_eq!(r.status, RunStatus::Succeeded, "{:?}", r.error);
    assert_eq!(r.totals().assets_new, 1);
    assert_eq!(h.fake.collection_requests(), 0);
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
    // Four items left iCloud; they stay in the library (the NAS is the
    // vault), with their iCloud state recorded.
    assert_eq!(r.totals().assets_trashed + r.totals().assets_gone, 4);
    assert_eq!(r.deletions, icv_engine::DeletionReport::default());
    assert_eq!(
        area_of(&h, &a[2]),
        Some((IcloudState::Present, Area::Hidden))
    );
    assert_eq!(
        area_of(&h, &a[3]),
        Some((IcloudState::RecentlyDeleted, Area::Library))
    );
    assert_eq!(area_of(&h, &a[5]), Some((IcloudState::Gone, Area::Library)));
    assert_eq!(area_of(&h, &a[6]), Some((IcloudState::Gone, Area::Library)));
    // Their files stay.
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
    // No longer in iCloud; still in the library.
    assert_eq!(r.totals().assets_gone, 1, "{:?}", r.totals());
    assert_eq!(area_of(&h, &a[4]), Some((IcloudState::Gone, Area::Library)));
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

#[test]
fn dry_runs_and_interrupted_runs_leave_the_account_state_alone() {
    use icv_catalog::AccountStatus;
    let h = Harness::new();
    h.fake.add_photos(0, 30);
    let account = |h: &Harness| {
        h.catalog()
            .reader()
            .unwrap()
            .account(h.account)
            .unwrap()
            .unwrap()
    };
    // A dry run of a new account: still new, never a success.
    let r = h.sync(SyncMode::DryRun);
    assert_eq!(r.status, RunStatus::Succeeded, "{:?}", r.error);
    let a = account(&h);
    assert_eq!((a.status, a.last_success_at), (AccountStatus::New, None));
    // Killed half-way: after the restart it no longer shows as syncing.
    h.sync_killed_at(|p| matches!(p, icv_engine::hooks::HookPoint::PageApplied { pages: 1 }));
    assert_eq!(account(&h).status, AccountStatus::Syncing);
    let rt = runtime();
    let _engine = h.engine_with(h.config(), &rt);
    let a = account(&h);
    assert_ne!(a.status, AccountStatus::Syncing);
    assert_eq!(a.last_success_at, None);
    // A real sync, then a dry run: the success stays the real one's.
    let r = h.sync(SyncMode::Auto);
    assert_eq!(r.status, RunStatus::Succeeded, "{:?}", r.error);
    let before = account(&h);
    assert_eq!(before.status, AccountStatus::Ok);
    pause(5);
    let r = h.sync(SyncMode::DryRun);
    assert_eq!(r.status, RunStatus::Succeeded, "{:?}", r.error);
    let after = account(&h);
    assert_eq!(after.status, AccountStatus::Ok);
    assert_eq!(after.last_success_at, before.last_success_at);
}

#[test]
fn the_scheduler_leaves_accounts_that_need_a_person() {
    use icv_catalog::AccountStatus;
    let h = Harness::new();
    h.fake.add_photos(0, 2);
    let rt = runtime();
    let engine = h.engine_with(h.config(), &rt);
    let scheduler = icv_engine::Scheduler::new(engine);
    // Never synced: due now.
    let due = rt.block_on(scheduler.due()).unwrap();
    assert!(due.contains_key(&h.account));
    // A dry run does not count as the last run.
    h.sync(SyncMode::DryRun);
    let due = rt.block_on(scheduler.due()).unwrap();
    assert!(due[&h.account] <= icv_catalog::time::now_ms());
    // Waiting for a person to sign in: not scheduled.
    h.catalog()
        .writer()
        .unwrap()
        .set_account_status(h.account, AccountStatus::NeedsReauth, Some("sign in"), 0)
        .unwrap();
    let due = rt.block_on(scheduler.due()).unwrap();
    assert!(!due.contains_key(&h.account));
}

#[test]
fn a_new_item_on_purged_content_is_backed_up_again() {
    use icv_catalog::Actor;
    use icv_engine::PurgeSelection;
    let h = Harness::new();
    let bytes = content("public.heic", 4000, 9);
    let first = h
        .fake
        .add_content(1, "IMG_0009.HEIC", "public.heic", bytes.clone(), false);
    let r = h.sync(SyncMode::Auto);
    assert_eq!(r.status, RunStatus::Succeeded, "{:?}", r.error);
    let cat = h.catalog();
    let lib = cat.reader().unwrap().libraries(h.account).unwrap()[0].id;
    let id = cat.reader().unwrap().record_states(lib, &[&first]).unwrap()[0]
        .asset
        .unwrap();
    let rt = runtime();
    let engine = h.engine_with(h.config(), &rt);
    rt.block_on(engine.trash(&Actor::system(), h.account, vec![id]))
        .unwrap();
    rt.block_on(engine.purge(&Actor::system(), h.account, PurgeSelection::All))
        .unwrap();
    assert_eq!(h.files_in_backup(), 0);
    // The same file imported again: a new item on the same master.
    let again = h
        .fake
        .add_content(2, "IMG_0009.HEIC", "public.heic", bytes, false);
    let r = h.sync(SyncMode::Auto);
    assert_eq!(r.status, RunStatus::Succeeded, "{:?}", r.error);
    assert_eq!(h.files_in_backup(), 1, "{:?}", r.totals());
    assert!(
        cat.reader()
            .unwrap()
            .record_states(lib, &[&first])
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        cat.reader()
            .unwrap()
            .record_states(lib, &[&again])
            .unwrap()
            .len(),
        1
    );
    // A full listing keeps the purged item out and the new one in.
    let r = h.sync(SyncMode::Full);
    assert_eq!(r.downloads.files, 0);
    assert_eq!(h.files_in_backup(), 1);
    h.check_invariants();
}

#[test]
fn photos_hidden_when_first_seen_are_backed_up_too() {
    let h = Harness::new();
    let a = h.fake.add_photos(0, 3);
    h.fake.hide(&a[0], true);
    let r = h.sync(SyncMode::Auto);
    assert_eq!(r.status, RunStatus::Succeeded, "{:?}", r.error);
    assert_eq!(h.files_in_backup(), 3);
    h.check_invariants();
}

/// The cache is shared by every account: the end of one account's run
/// leaves another account's downloads under way alone (it used to delete
/// their partial files, so they failed with "no such file").
#[test]
fn a_run_leaves_other_accounts_partial_downloads_alone() {
    use icv_catalog::{
        Actor, ApplyStats, ChangeBatch, CkDatabase, Destination, FileKind, LibraryKind,
        MasterRecord, NewAccount, Realm, RecordChange, RemoteFile, ZoneInput,
    };
    let h = Harness::new();
    h.fake.add_photos(0, 2);
    let cat = h.catalog();
    // A second account with a file of its own in the cache.
    let other = cat
        .writer()
        .unwrap()
        .create_unowned_account(
            &Actor::system(),
            &NewAccount {
                display_name: "Other",
                apple_id: "other@example.invalid",
                realm: Realm::Global,
                folder: icv_catalog::AccountFolder::Photos(
                    h.dir.path().join("photos/other").to_str().unwrap(),
                ),
                layout_template: icv_engine::DEFAULT_TEMPLATE,
                schedule: serde_json::json!({}),
                filters: serde_json::json!({}),
                options: serde_json::json!({}),
                save_password: false,
            },
            0,
        )
        .unwrap();
    let library = cat
        .writer()
        .unwrap()
        .upsert_library(
            other,
            &ZoneInput {
                database: CkDatabase::Private,
                zone_name: "PrimarySync",
                zone_owner: Some("_o"),
                zone_type: Some("REGULAR_CUSTOM_ZONE"),
                kind: LibraryKind::Primary,
            },
            0,
        )
        .unwrap();
    let _: ApplyStats = cat
        .writer()
        .unwrap()
        .apply_changes(
            &ChangeBatch {
                library,
                changes: &[RecordChange::Master(Box::new(MasterRecord {
                    record_name: "m-other".into(),
                    filename: Some("O.HEIC".into()),
                    files: vec![RemoteFile {
                        kind: FileKind::Thumb,
                        destination: Destination::Cache,
                        wanted: true,
                        uti: Some("public.jpeg".into()),
                        width: Some(320),
                        height: Some(240),
                        size: Some(10),
                        fingerprint: Some("fp".into()),
                        checksum: Some("AQ==".into()),
                    }],
                    ..MasterRecord::default()
                }))],
                sync_token: None,
                run: None,
                extract_version: 1,
                enumeration: None,
            },
            0,
        )
        .unwrap();
    let conn = rusqlite::Connection::open(&h.catalog_path).unwrap();
    let theirs: i64 = conn
        .query_row(
            "SELECT id FROM asset_files WHERE account_id = ?1",
            [other.get()],
            |r| r.get(0),
        )
        .unwrap();
    let partial = h.cache.join(".icloud-vault/partial");
    std::fs::create_dir_all(&partial).unwrap();
    let in_flight = partial.join(format!("{theirs}.part"));
    std::fs::write(&in_flight, b"half a thumbnail").unwrap();
    let orphan = partial.join("999999.part");
    std::fs::write(&orphan, b"left over").unwrap();
    let r = h.sync(SyncMode::Auto);
    assert_eq!(r.status, RunStatus::Succeeded, "{:?}", r.error);
    assert!(
        in_flight.exists(),
        "another account's download is left alone"
    );
    assert!(!orphan.exists(), "a partial file of no download is removed");
}

/// The place, by its English label, and the version of the place data
/// that looked for it, of each item by its file name.
fn places(h: &Harness) -> Vec<(String, Option<String>, Option<i64>)> {
    let conn = rusqlite::Connection::open(&h.catalog_path).unwrap();
    conn.prepare(
        "SELECT m.filename, p.short_en, a.place_version FROM assets a
         JOIN masters m ON m.library_id = a.library_id AND m.record_name = a.master_record
         LEFT JOIN places p ON p.id = a.place_id ORDER BY m.filename",
    )
    .unwrap()
    .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
    .unwrap()
    .collect::<rusqlite::Result<_>>()
    .unwrap()
}

#[test]
fn items_are_named_by_where_they_were_taken_as_they_arrive() {
    let h = Harness::new();
    let version = Some(icv_engine::places::BuiltInPlaces::data_version());
    // Taipei 101, the sea 100 km east of Taiwan, and no location.
    let mut taipei = NewItem::photo(1);
    taipei.location = Some((25.0340, 121.5645));
    let a = h.fake.add(1, taipei);
    let mut sea = NewItem::photo(2);
    sea.location = Some((23.5, 122.5));
    h.fake.add(2, sea);
    h.fake.add_photos(3, 1);
    let r = h.sync(SyncMode::Auto);
    assert_eq!(r.status, RunStatus::Succeeded, "{:?}", r.error);
    assert_eq!(
        places(&h),
        [
            (
                "IMG_0001.HEIC".to_owned(),
                Some("Xinyi District, Taipei City".to_owned()),
                version
            ),
            ("IMG_0002.HEIC".to_owned(), None, version),
            ("IMG_0003.HEIC".to_owned(), None, None),
        ]
    );
    // Moved to Kiyomizu-dera: named again; a favourite keeps its place.
    h.fake.locate(&a, Some((34.9949, 135.7850)));
    let r = h.sync(SyncMode::Auto);
    assert_eq!(r.status, RunStatus::Succeeded, "{:?}", r.error);
    assert_eq!(places(&h)[0].1.as_deref(), Some("Kyoto"));
    h.fake.favorite(&a, true);
    h.sync(SyncMode::Auto);
    assert_eq!(places(&h)[0].1.as_deref(), Some("Kyoto"));
    // Its location forgotten: no place.
    h.fake.locate(&a, None);
    h.sync(SyncMode::Auto);
    assert_eq!(places(&h)[0], ("IMG_0001.HEIC".to_owned(), None, None));
    h.check_invariants();
}

/// The items showing a person, by their file names: through the faces of
/// the person and of anyone merged into them.
fn showing(h: &Harness, person: &str) -> Vec<String> {
    let conn = rusqlite::Connection::open(&h.catalog_path).unwrap();
    conn.prepare(
        "SELECT DISTINCT m.filename FROM asset_faces f
         JOIN people p ON p.library_id = f.library_id AND p.record_name = f.person_record
         JOIN assets a ON a.id = f.asset_id
         JOIN masters m ON m.library_id = a.library_id AND m.record_name = a.master_record
         WHERE p.canonical = ?1 ORDER BY m.filename",
    )
    .unwrap()
    .query_map([person], |r| r.get(0))
    .unwrap()
    .collect::<rusqlite::Result<_>>()
    .unwrap()
}

/// The items the search finds by a word in the people's names.
fn found_by_name(h: &Harness, word: &str) -> Vec<String> {
    let conn = rusqlite::Connection::open(&h.catalog_path).unwrap();
    conn.prepare(
        "SELECT m.filename FROM assets a
         JOIN masters m ON m.library_id = a.library_id AND m.record_name = a.master_record
         WHERE a.id IN (SELECT rowid FROM assets_fts WHERE assets_fts MATCH ?1)
         ORDER BY m.filename",
    )
    .unwrap()
    .query_map([format!("people:\"{word}\"*")], |r| r.get(0))
    .unwrap()
    .collect::<rusqlite::Result<_>>()
    .unwrap()
}

#[test]
fn people_arrive_with_their_names_their_merges_and_their_avatars() {
    let h = Harness::new();
    let alex = h.fake.person(1, Some("Alex Example"));
    let nobody = h.fake.person(2, None);
    let robin = h.fake.person(3, Some("Robin Example"));
    let photos = h.fake.add_photos(1, 3);
    h.fake.set_faces(
        &photos[0],
        Some((
            &[
                (Some(&alex), 0.3, 0.6, 0.1),
                (Some(&nobody), 0.7, 0.4, 0.05),
            ],
            "UNADJUSTED",
        )),
    );
    h.fake.set_faces(
        &photos[1],
        Some((&[(Some(&robin), 0.5, 0.5, 0.1)], "UNADJUSTED")),
    );
    h.fake.set_faces(&photos[2], Some((&[], "UNADJUSTED")));
    let jpeg = content("public.jpeg", 1500, 41);
    h.fake.face_crop(1, &alex, jpeg.clone());
    h.fake
        .face_crop(2, &nobody, content("public.jpeg", 900, 42));
    let r = h.sync(SyncMode::Auto);
    assert_eq!(r.status, RunStatus::Succeeded, "{:?}", r.error);
    assert_eq!(showing(&h, &alex), ["IMG_0001.HEIC"]);
    assert_eq!(found_by_name(&h, "alex"), ["IMG_0001.HEIC"]);
    assert_eq!(found_by_name(&h, "robin"), ["IMG_0002.HEIC"]);
    let conn = rusqlite::Connection::open(&h.catalog_path).unwrap();
    // The avatar of the named person is in the cache; the unnamed one's is not fetched.
    let images: Vec<(String, Option<String>)> = conn
        .prepare(
            "SELECT p.full_name, c.image_path FROM face_crops c
             JOIN people p ON p.record_name = c.person_record ORDER BY c.id",
        )
        .unwrap()
        .query_map([], |r| {
            Ok((
                r.get::<_, Option<String>>(0)?.unwrap_or_default(),
                r.get(1)?,
            ))
        })
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap();
    assert_eq!(images.len(), 2);
    assert_eq!(images[0].0, "Alex Example");
    let path = images[0].1.clone().expect("the avatar was fetched");
    assert_eq!(std::fs::read(h.cache.join(&path)).unwrap(), jpeg);
    assert_eq!(images[1].1, None);
    // Contact details are not kept.
    let contacts: i64 = conn
        .query_row(
            "SELECT count(*) FROM raw_records WHERE record LIKE '%contactDescriptor%'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(contacts, 0);
    h.check_invariants();

    // Robin is merged into Alex: their photo is Alex's, under Alex's name.
    h.fake.merge_person(&robin, &alex);
    let r = h.sync(SyncMode::Auto);
    assert_eq!(r.status, RunStatus::Succeeded, "{:?}", r.error);
    assert_eq!(showing(&h, &alex), ["IMG_0001.HEIC", "IMG_0002.HEIC"]);
    assert_eq!(
        found_by_name(&h, "alex"),
        ["IMG_0001.HEIC", "IMG_0002.HEIC"]
    );
    assert!(found_by_name(&h, "robin").is_empty());

    // As a catalog of the version before people: no faces, no merges, rows
    // of the older parsing. Reading the kept records again brings them back
    // without asking iCloud.
    conn.execute_batch(
        "DELETE FROM asset_faces;
         UPDATE assets SET extract_version = 1, faces_version = NULL, faces_fingerprint = NULL;
         UPDATE people SET merge_target = NULL, canonical = record_name, extract_version = 1;
         UPDATE face_crops SET extract_version = 1;
         DELETE FROM assets_fts;
         UPDATE libraries SET reread_version = 0, reread_after = NULL;",
    )
    .unwrap();
    let cat = h.catalog();
    let asset_ids: Vec<i64> = conn
        .prepare("SELECT id FROM assets")
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap();
    drop(conn);
    // The search text without names, as an older version left it.
    for id in asset_ids {
        let conn = rusqlite::Connection::open(&h.catalog_path).unwrap();
        conn.execute(
            "INSERT INTO assets_fts (rowid, title, description, keywords, filename, albums,
                 places, annotations, people) VALUES (?1, '', '', '', '', '', '', '', '')",
            [id],
        )
        .unwrap();
    }
    assert!(found_by_name(&h, "alex").is_empty());
    let lookups = h.fake.count(Endpoint::Lookup);
    let mut steps = 0;
    loop {
        let step = cat
            .writer()
            .unwrap()
            .reread_records(
                icv_engine::mapping::EXTRACT_VERSION,
                icv_catalog::REREAD_BATCH,
                0,
                &icv_engine::mapping::reparse,
            )
            .unwrap();
        if !step.more {
            break;
        }
        steps += 1;
        assert!(steps < 10);
    }
    assert_eq!(h.fake.count(Endpoint::Lookup), lookups);
    assert_eq!(showing(&h, &alex), ["IMG_0001.HEIC", "IMG_0002.HEIC"]);
    assert_eq!(
        found_by_name(&h, "alex"),
        ["IMG_0001.HEIC", "IMG_0002.HEIC"]
    );
    h.check_invariants();
}
