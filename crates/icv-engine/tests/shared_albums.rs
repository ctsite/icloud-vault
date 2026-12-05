//! Shared albums: both kinds, owned and subscribed, into the account's
//! `shared-albums/` folder and apart from the library; what stays when
//! iCloud removes items or stops sharing an album; following iCloud's
//! deletions with its pauses; the switch; accounts on the older layout;
//! the older kind's short-lived links.

mod common;

use common::*;
use icv_catalog::{AccountUpdate, Actor, LibraryKind, SharedAlbumRow};
use icv_engine::SyncMode;
use icv_testkit::collections::{ME, other_user};
use icv_testkit::shared_albums::{CALLER_ID, ExifFacts};

/// The areas as the catalog stores them.
const LIBRARY: i64 = 0;
const TRASH: i64 = 2;

fn rows(h: &Harness) -> Vec<SharedAlbumRow> {
    h.catalog()
        .reader()
        .unwrap()
        .shared_album_rows(h.account)
        .unwrap()
}

fn row(h: &Harness, key: &str) -> SharedAlbumRow {
    rows(h)
        .into_iter()
        .find(|r| r.key == key)
        .unwrap_or_else(|| panic!("no shared album {key}"))
}

/// (record name, iCloud state, area) of a library's items.
fn items(h: &Harness, library: icv_catalog::LibraryId) -> Vec<(String, i64, i64)> {
    let conn = rusqlite::Connection::open(&h.catalog_path).unwrap();
    conn.prepare(
        "SELECT record_name, icloud_state, area FROM assets WHERE library_id = ?1
         ORDER BY record_name",
    )
    .unwrap()
    .query_map([library], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
    .unwrap()
    .collect::<rusqlite::Result<_>>()
    .unwrap()
}

fn update(h: &Harness, u: AccountUpdate<'_>) {
    h.catalog()
        .writer()
        .unwrap()
        .update_account(&Actor::system(), h.account, &u, icv_catalog::time::now_ms())
        .unwrap();
}

fn shared_file(h: &Harness, folder: &str, name: &str) -> Vec<u8> {
    let path = h
        .root(icv_catalog::Destination::SharedAlbums)
        .join(folder)
        .join(name);
    std::fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

#[test]
fn newer_kind_owned_and_subscribed_albums_are_backed_up_apart() {
    let h = Harness::with_account_folder(Fake::start());
    h.fake.add_photos(0, 1);
    let mine = h.fake.shared_collection("Lisbon", true);
    let a1 = h.fake.collection_photo(&mine, 1, ME, 1);
    let a2 = h.fake.collection_photo(&mine, 2, &other_user(1), 1);
    let theirs = h.fake.shared_collection("Kim's garden", false);
    let a3 = h.fake.collection_photo(&theirs, 3, &other_user(2), 7);

    let report = h.sync(SyncMode::Auto);
    assert_eq!(
        report.status,
        icv_catalog::RunStatus::Succeeded,
        "{report:?}"
    );
    // The library is the library: one primary, no shared album in it.
    assert_eq!(report.libraries.len(), 1);
    assert_eq!(report.totals().assets_new, 1);
    let shared = report.shared_albums.clone().expect("shared albums synced");
    assert_eq!((shared.albums, shared.listed, shared.failed), (2, 2, 0));
    assert_eq!(shared.apply.assets_new, 3);

    let m = row(&h, &mine);
    assert_eq!(m.kind, LibraryKind::SharedCollection);
    assert!(m.owned);
    assert_eq!(m.database, icv_catalog::CkDatabase::Private);
    assert_eq!(m.name.as_deref(), Some("Lisbon"));
    assert_eq!(m.folder.as_deref(), Some("Lisbon"));
    assert_eq!(m.members.len(), 2);
    assert!(m.members.iter().any(|p| p.owner && p.me));
    let t = row(&h, &theirs);
    assert!(!t.owned);
    assert_eq!(t.database, icv_catalog::CkDatabase::Shared);
    assert_eq!(t.folder.as_deref(), Some("Kim's garden"));
    assert!(t.members.iter().any(|p| p.owner && !p.me));

    // The originals, in the album's folder under the account folder.
    assert_eq!(
        shared_file(&h, "Lisbon", "IMG_0001.HEIC"),
        h.fake.collection_original(&mine, &a1)
    );
    assert_eq!(
        shared_file(&h, "Lisbon", "IMG_0002.HEIC"),
        h.fake.collection_original(&mine, &a2)
    );
    assert_eq!(
        shared_file(&h, "Kim's garden", "IMG_0003.HEIC"),
        h.fake.collection_original(&theirs, &a3)
    );
    // Who added each item and in which batch.
    let conn = rusqlite::Connection::open(&h.catalog_path).unwrap();
    let (contributor, batch): (Option<String>, Option<String>) = conn
        .query_row(
            "SELECT s.contributor, s.batch FROM shared_album_items s
             JOIN assets a ON a.id = s.asset_id WHERE a.record_name = ?1",
            [&a2],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(contributor.as_deref(), Some(other_user(1).as_str()));
    assert_eq!(batch.as_deref(), Some("batch-1"));
    // No event and no third party hears of them.
    let events: i64 = conn
        .query_row(
            "SELECT count(*) FROM events e JOIN assets a ON a.id = e.asset_id
             JOIN libraries l ON l.id = a.library_id
             WHERE l.kind IN ('shared_collection', 'shared_stream')",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(events, 0);
    h.check_invariants();

    // Nothing changed: the zones are not read again.
    let before = h.fake.collection_requests();
    let again = h.sync(SyncMode::Auto);
    assert_eq!(again.shared_albums.unwrap().unchanged, 2);
    assert_eq!(h.fake.collection_requests(), before);

    // A rename keeps the folder; a new item goes in it.
    h.fake.collection_rename(&mine, "Lisbon 2024");
    h.fake.collection_photo(&mine, 4, ME, 2);
    h.sync(SyncMode::Auto);
    let m = row(&h, &mine);
    assert_eq!(m.name.as_deref(), Some("Lisbon 2024"));
    assert_eq!(m.folder.as_deref(), Some("Lisbon"));
    shared_file(&h, "Lisbon", "IMG_0004.HEIC");
    h.check_invariants();
}

#[test]
fn older_kind_albums_on_two_hosts_with_their_people() {
    let h = Harness::with_account_folder(Fake::start());
    let mine = h.fake.shared_album("Beach", true, false);
    let guest = h.fake.shared_album_other(&mine);
    let p1 = h.fake.shared_photo(&mine, 1, CALLER_ID);
    h.fake.shared_video(&mine, 2, &guest);
    let theirs = h.fake.shared_album("Party", false, true);
    let owner = h.fake.shared_album_other(&theirs);
    h.fake.shared_photo(&theirs, 3, &owner);

    let report = h.sync(SyncMode::Auto);
    let shared = report.shared_albums.clone().unwrap();
    assert_eq!(
        (shared.albums, shared.listed, shared.failed),
        (2, 2, 0),
        "{shared:?}"
    );
    let m = row(&h, &mine);
    assert_eq!(m.kind, LibraryKind::SharedStream);
    assert!(m.owned);
    assert_eq!(m.folder.as_deref(), Some("Beach"));
    let t = row(&h, &theirs);
    assert!(!t.owned);
    // The people: the owner, the account, a subscriber; one who left is
    // listed but has not accepted.
    let owner_member = t.members.iter().find(|p| p.owner).unwrap();
    assert_eq!(owner_member.id, owner);
    assert_eq!(owner_member.name.as_deref(), Some("Kim Lee"));
    assert!(t.members.iter().any(|p| p.me && !p.owner));
    assert!(t.members.iter().any(|p| !p.accepted));

    let item = h.fake.shared_album_item(&mine, &p1);
    assert_eq!(
        shared_file(&h, "Beach", "IMG_0001.JPG"),
        h.fake.file(&item.original).to_vec()
    );
    shared_file(&h, "Beach", "IMG_0002.MP4");
    shared_file(&h, "Party", "IMG_0003.JPG");
    h.check_invariants();

    // Unchanged albums (their ctag) are not listed again.
    let before = h.fake.count(Endpoint::SharedAssets);
    let again = h.sync(SyncMode::Auto);
    assert_eq!(again.shared_albums.unwrap().unchanged, 2);
    assert_eq!(h.fake.count(Endpoint::SharedAssets), before);
}

#[test]
fn an_item_removed_in_icloud_stays_and_following_sends_later_ones_to_the_trash() {
    let h = Harness::with_account_folder(Fake::start());
    let album = h.fake.shared_album("Beach", true, false);
    let ids: Vec<String> = (1..=6)
        .map(|n| h.fake.shared_photo(&album, n, CALLER_ID))
        .collect();
    h.sync(SyncMode::Auto);
    let lib = row(&h, &album).library;

    // Removed in iCloud: kept, without a mark beyond its iCloud state.
    h.fake.shared_remove(&album, &ids[0]);
    h.sync(SyncMode::Auto);
    let it = items(&h, lib);
    assert_eq!(it.len(), 6);
    let gone = it.iter().find(|i| i.0 == ids[0]).unwrap();
    assert_ne!(gone.1, 0, "it left iCloud");
    assert_eq!(gone.2, LIBRARY);
    shared_file(&h, "Beach", "IMG_0001.JPG");

    // Following from now on: what left before stays, what leaves now goes
    // to the trash.
    update(
        &h,
        AccountUpdate {
            shared_follow: Some(true),
            options: Some(serde_json::json!({
                "mass_deletion": {"min_items": 3, "fraction": 0.4}
            })),
            ..AccountUpdate::default()
        },
    );
    h.fake.shared_remove(&album, &ids[1]);
    let report = h.sync(SyncMode::Auto);
    assert_eq!(
        report.deletions.shared_followed, 1,
        "{:?}",
        report.deletions
    );
    let it = items(&h, lib);
    assert_eq!(it.iter().find(|i| i.0 == ids[0]).unwrap().2, LIBRARY);
    assert_eq!(it.iter().find(|i| i.0 == ids[1]).unwrap().2, TRASH);

    // Many at once: the album waits for a person.
    for id in &ids[2..5] {
        h.fake.shared_remove(&album, id);
    }
    let report = h.sync(SyncMode::Auto);
    assert_eq!(report.deletions.shared_awaiting, 1);
    assert!(row(&h, &album).held_at.is_some());
    let in_library = |h: &Harness| items(h, lib).iter().filter(|i| i.2 == LIBRARY).count();
    assert_eq!(in_library(&h), 5);
    // Confirmed: they go.
    let rt = runtime();
    let engine = h.engine_with(h.config(), &rt);
    let root = root_viewer(&h);
    let moved = rt
        .block_on(engine.confirm_shared_deletions(&Actor::user(root), lib))
        .unwrap();
    assert_eq!(moved, 3);
    assert_eq!(in_library(&h), 2);
    assert!(row(&h, &album).held_at.is_none());
}

#[test]
fn an_album_no_longer_shared_keeps_its_items_and_comes_back() {
    let h = Harness::with_account_folder(Fake::start());
    let zone = h.fake.shared_collection("Lisbon", false);
    h.fake.collection_photo(&zone, 1, &other_user(1), 1);
    let album = h.fake.shared_album("Party", false, true);
    let owner = h.fake.shared_album_other(&album);
    h.fake.shared_photo(&album, 2, &owner);
    h.sync(SyncMode::Auto);

    h.fake.collection_listed(&zone, false);
    h.fake.shared_delete_album(&album);
    let report = h.sync(SyncMode::Auto);
    assert_eq!(report.shared_albums.unwrap().unshared, 2);
    for key in [&zone, &album] {
        let r = row(&h, key);
        assert!(r.unshared_at.is_some(), "{key}");
        let it = items(&h, r.library);
        assert_eq!(it.len(), 1);
        assert_eq!(it[0].2, LIBRARY);
    }
    shared_file(&h, "Lisbon", "IMG_0001.HEIC");
    shared_file(&h, "Party", "IMG_0002.JPG");

    // Following deletions: a whole album that went waits for a person.
    update(
        &h,
        AccountUpdate {
            shared_follow: Some(true),
            ..AccountUpdate::default()
        },
    );
    h.fake.collection_listed(&zone, true);
    h.sync(SyncMode::Auto);
    let r = row(&h, &zone);
    assert!(r.unshared_at.is_none());
    assert_eq!(items(&h, r.library)[0].1, 0, "back in iCloud");
    h.fake.collection_listed(&zone, false);
    let report = h.sync(SyncMode::Auto);
    assert_eq!(
        report.deletions.shared_awaiting, 1,
        "{:?}",
        report.deletions
    );
    let r = row(&h, &zone);
    assert!(r.held_at.is_some());
    assert_eq!(items(&h, r.library)[0].2, LIBRARY);
    h.check_invariants();
}

#[test]
fn the_switch_and_the_older_layout_keep_shared_albums_out() {
    // The older layout: nothing is asked, a reason is given.
    let h = Harness::new();
    h.fake.add_photos(0, 1);
    let zone = h.fake.shared_collection("Lisbon", true);
    h.fake.collection_photo(&zone, 1, ME, 1);
    h.fake.shared_album("Beach", true, false);
    let report = h.sync(SyncMode::Auto);
    assert_eq!(report.status, icv_catalog::RunStatus::Succeeded);
    assert_eq!(
        report.shared_albums.unwrap().blocked.as_deref(),
        Some(icv_engine::shared::NEEDS_ACCOUNT_FOLDER)
    );
    assert!(rows(&h).is_empty());
    assert_eq!(h.fake.collection_requests(), 0);
    assert_eq!(h.fake.count(Endpoint::SharedAlbums), 0);

    // Switched off: nothing either.
    let h = Harness::with_account_folder(Fake::start());
    let zone = h.fake.shared_collection("Lisbon", true);
    h.fake.collection_photo(&zone, 1, ME, 1);
    h.fake.shared_album("Beach", true, false);
    update(
        &h,
        AccountUpdate {
            shared_albums: Some(false),
            ..AccountUpdate::default()
        },
    );
    let report = h.sync(SyncMode::Auto);
    assert!(report.shared_albums.is_none());
    assert!(rows(&h).is_empty());
    assert_eq!(h.fake.collection_requests(), 0);
    assert_eq!(h.fake.count(Endpoint::SharedAlbums), 0);
}

#[test]
fn older_kind_files_wait_for_links_that_still_work() {
    let h = Harness::with_account_folder(Fake::start());
    let album = h.fake.shared_album("Beach", true, false);
    h.fake.shared_photo(&album, 1, CALLER_ID);
    // Links that end too soon are not used.
    h.fake.set_shared_url_ttl(60);
    h.sync(SyncMode::Auto);
    let conn = rusqlite::Connection::open(&h.catalog_path).unwrap();
    let pending = |conn: &rusqlite::Connection| -> i64 {
        conn.query_row(
            "SELECT count(*) FROM asset_files WHERE destination = 'shared_albums'
               AND local_path IS NULL",
            [],
            |r| r.get(0),
        )
        .unwrap()
    };
    assert_eq!(pending(&conn), 1);
    assert_eq!(h.fake.count(Endpoint::SharedDownload), 0);
    // The next listing brings links that work: the album is listed again
    // although it did not change, as it has files to fetch.
    h.fake.set_shared_url_ttl(3 * 3600);
    h.sync(SyncMode::Auto);
    assert_eq!(pending(&conn), 0);
    shared_file(&h, "Beach", "IMG_0001.JPG");
}

#[test]
fn a_listing_that_fails_marks_nothing_as_gone() {
    let h = Harness::with_account_folder(Fake::start());
    let album = h.fake.shared_album("Beach", true, false);
    let first = h.fake.shared_photo(&album, 1, CALLER_ID);
    h.fake.shared_photo(&album, 2, CALLER_ID);
    h.sync(SyncMode::Auto);
    let lib = row(&h, &album).library;

    h.fake.shared_remove(&album, &first);
    h.fake.fail_next(
        Endpoint::SharedAssets,
        Fault::Status(500, "INTERNAL_ERROR", None),
    );
    let report = h.sync(SyncMode::Auto);
    assert_eq!(report.status, icv_catalog::RunStatus::Succeeded);
    assert_eq!(report.shared_albums.unwrap().failed, 1);
    assert!(row(&h, &album).error.is_some());
    assert!(items(&h, lib).iter().all(|i| i.1 == 0), "nothing gone yet");

    let report = h.sync(SyncMode::Auto);
    assert_eq!(report.shared_albums.unwrap().failed, 0);
    assert!(row(&h, &album).error.is_none());
    let gone = items(&h, lib).into_iter().find(|i| i.0 == first).unwrap();
    assert_ne!(gone.1, 0);
}

#[test]
fn a_copy_s_exif_fills_in_the_place_and_the_time_zone() {
    let exif = ExifFacts {
        latitude: 38.7223,
        longitude: -9.1393,
        local: "2024:06:01 18:30:00",
        offset: "+01:00",
    };
    let bytes = icv_testkit::shared_albums::jpeg_with_exif(&exif, 1);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("copy.jpg");
    std::fs::write(&path, &bytes).unwrap();
    let m = icv_media::read_metadata(&path, icv_media::sniff::FileType::Jpeg).unwrap();
    assert_eq!(m.tz_offset, Some(3600));
    assert!((m.latitude.unwrap() - 38.7223).abs() < 1e-3);
    assert!((m.longitude.unwrap() + 9.1393).abs() < 1e-3);
    assert_eq!(m.taken_at, Some(1_717_263_000_000));
}

/// The harness's account handed to a super administrator (as the server
/// does with an account added without an owner).
fn root_viewer(h: &Harness) -> icv_catalog::UserId {
    let cat = h.catalog();
    let id = cat
        .writer()
        .unwrap()
        .create_user(
            &Actor::system(),
            &icv_catalog::NewUser {
                username: "root",
                display_name: "root",
                password_hash: None,
                role: icv_catalog::Role::SuperAdmin,
                locale: None,
                must_change_password: false,
            },
            0,
        )
        .unwrap();
    cat.writer()
        .unwrap()
        .grant_access(
            &Actor::system(),
            h.account,
            id,
            icv_catalog::AccessRole::Owner,
            0,
        )
        .unwrap();
    id
}
