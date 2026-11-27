//! The iCloud Drive client against the fake: walking the folders,
//! downloading with ranges and checksums, the error shapes, and following
//! the drive's CloudKit zones with sync tokens.

use std::collections::HashMap;

use icv_icloud::drive::{
    DriveClient, DriveError, DriveRecord, DriveRecordsClient, FolderRequest, ItemKind, ROOT_ID,
    RecordKind, TRASH_ID, TreeWalk,
};
use icv_icloud::photos::{ByteRange, Database, Record, SyncToken, ZoneCursor, ZoneId};
use icv_icloud::{AuthClient, SessionState};
use icv_testkit::{Endpoint, Fake, Fault, content};

async fn clients(fake: &Fake) -> (DriveClient, DriveRecordsClient) {
    let mut auth = AuthClient::new(fake.realm(), SessionState::new()).unwrap();
    let login = auth.validate().await.unwrap().unwrap();
    let drive = auth.drive_client(&login).unwrap();
    let records = auth.drive_records_client(&login).unwrap();
    (drive, records)
}

/// A drive with a nested folder, a file at each level and an app library.
struct Tree {
    trips: String,
    rome: String,
    notes: String,
    photo: String,
    sheet: String,
    pages: String,
}

fn tree(fake: &Fake) -> Tree {
    let trips = fake.drive_folder(ROOT_ID, "Trips");
    let rome = fake.drive_folder(&trips, "Rome");
    let notes = fake.drive_file(
        ROOT_ID,
        "Notes",
        Some("txt"),
        b"remember the milk\n".to_vec(),
    );
    let photo = fake.drive_file(
        &rome,
        "Caf\u{e9}",
        Some("jpg"),
        content("public.jpeg", 50_000, 7),
    );
    fake.drive_thumbnail(&photo, content("public.jpeg", 900, 8));
    let pages = fake.drive_app("com.apple.Pages", "Pages");
    let sheet = fake.drive_file(
        &pages,
        "Plan",
        Some("pages"),
        content("public.data", 3000, 9),
    );
    Tree {
        trips,
        rome,
        notes,
        photo,
        sheet,
        pages,
    }
}

async fn walk_all(drive: &DriveClient, walk: &mut TreeWalk) -> Vec<icv_icloud::drive::Walked> {
    let mut all = Vec::new();
    while let Some(page) = drive.next_folders(walk).await.unwrap() {
        all.extend(page.items);
    }
    all
}

#[tokio::test]
async fn walks_the_drive_and_its_app_libraries() {
    let fake = Fake::start();
    let t = tree(&fake);
    let (drive, _) = clients(&fake).await;

    let mut walk = TreeWalk::new([FolderRequest::new(ROOT_ID)]).with_batch(2);
    let items = walk_all(&drive, &mut walk).await;
    // root; then Trips and the Pages library in one request; then Rome.
    assert_eq!(walk.requests(), 3);
    assert_eq!(fake.count(Endpoint::DriveFolders), 3);
    let by_id: HashMap<&str, &icv_icloud::drive::Walked> = items
        .iter()
        .map(|w| (w.item.drivewsid.as_str(), w))
        .collect();
    assert_eq!(items.len(), 6);
    assert_eq!(by_id[t.pages.as_str()].item.kind, ItemKind::AppLibrary);
    assert_eq!(by_id[t.trips.as_str()].item.kind, ItemKind::Folder);
    let photo = &by_id[t.photo.as_str()];
    assert_eq!(photo.depth, 3);
    assert_eq!(photo.listed_in, t.rome);
    assert_eq!(photo.item.file_name(), "Caf\u{e9}.jpg");
    assert_eq!(photo.item.size, Some(50_000));
    assert_eq!(
        photo.item.etag.as_deref(),
        Some(fake.drive_etag(&t.photo).as_str())
    );
    let sheet = &by_id[t.sheet.as_str()];
    assert_eq!(sheet.item.zone_name().as_deref(), Some("com.apple.Pages"));
    assert_eq!(sheet.listed_in, t.pages);

    // Recently Deleted answers under another id; an unknown folder without one.
    let l = drive
        .folders(&[
            FolderRequest::new(TRASH_ID),
            FolderRequest::new("FOLDER::com.apple.CloudDocs::00000000-0000-4000-8000-000000000000"),
        ])
        .await
        .unwrap();
    assert!(l[0].found());
    assert_eq!(l[0].folder.drivewsid, "TRASH_ROOT");
    assert!(!l[1].found());
    assert_eq!(l[1].folder.status.as_deref(), Some("ID_INVALID"));

    // The app libraries, also from their own request.
    let libs = drive.app_libraries().await.unwrap();
    assert_eq!(libs.len(), 1);
    assert_eq!(libs[0].drivewsid, t.pages);

    // Details come back in Apple's order, without the unknown ones.
    let details = drive
        .details(&[
            &t.notes,
            "FILE::com.apple.CloudDocs::00000000-0000-4000-8000-000000000000",
            &t.trips,
        ])
        .await
        .unwrap();
    assert_eq!(details.len(), 2);
}

#[tokio::test]
async fn walks_again_only_where_something_changed() {
    let fake = Fake::start();
    let t = tree(&fake);
    let (drive, _) = clients(&fake).await;
    let mut walk = TreeWalk::new([FolderRequest::new(ROOT_ID)]);
    let first = walk_all(&drive, &mut walk).await;
    let known: HashMap<String, String> = first
        .iter()
        .filter(|w| w.item.is_folder())
        .map(|w| (w.item.drivewsid.clone(), w.item.etag.clone().unwrap()))
        .collect();

    // Nothing changed: the root's children are all known.
    let mut walk = TreeWalk::new([FolderRequest::new(ROOT_ID)]).skipping_unchanged(known.clone());
    let again = walk_all(&drive, &mut walk).await;
    assert_eq!(walk.requests(), 1);
    assert!(
        again
            .iter()
            .filter(|w| w.item.is_folder())
            .all(|w| w.unchanged)
    );

    // An edit two levels down changes the etags on the way up (guessed in
    // the fake, see its notes), so only that branch is listed again.
    fake.drive_edit(&t.photo, content("public.jpeg", 60_000, 11));
    let mut walk = TreeWalk::new([FolderRequest::new(ROOT_ID)]).skipping_unchanged(known);
    let again = walk_all(&drive, &mut walk).await;
    assert_eq!(walk.requests(), 3, "root, Trips and Rome");
    let photo = again.iter().find(|w| w.item.drivewsid == t.photo).unwrap();
    assert_eq!(photo.item.size, Some(60_000));
    let (s, c) = photo.item.etag_parts().unwrap();
    let old = first.iter().find(|w| w.item.drivewsid == t.photo).unwrap();
    let (s0, c0) = old.item.etag_parts().unwrap();
    assert_eq!(s, s0, "the structure did not change");
    assert_ne!(c, c0, "the content did");
    assert!(
        again
            .iter()
            .any(|w| w.item.drivewsid == t.pages && w.unchanged)
    );
}

#[tokio::test]
async fn downloads_with_ranges_and_checks_the_signature() {
    let fake = Fake::start();
    let t = tree(&fake);
    let (drive, _) = clients(&fake).await;
    let item = drive.details(&[&t.photo]).await.unwrap().remove(0);
    let token = drive.token_for(&item).await.unwrap();
    let data = token.content().unwrap();
    let expected = fake.drive_content(&t.photo);

    // Break off after 20,000 bytes, then resume from there.
    fake.fail_next(Endpoint::DriveDownload, Fault::Truncate(20_000));
    let mut got = Vec::new();
    let mut dl = drive.download(&data.url, None).await.unwrap();
    while let Ok(Some(chunk)) = dl.chunk().await {
        got.extend_from_slice(&chunk);
    }
    assert_eq!(got.len(), 20_000);
    let mut dl = drive
        .download(&data.url, Some(ByteRange::from(got.len() as u64)))
        .await
        .unwrap();
    assert_eq!(
        (dl.status, dl.offset, dl.total_size),
        (206, 20_000, Some(50_000))
    );
    while let Some(chunk) = dl.chunk().await.unwrap() {
        got.extend_from_slice(&chunk);
    }
    assert_eq!(got, expected);
    assert_eq!(data.checksum().unwrap().matches(&got), Some(true));

    // A part in the middle.
    let mut dl = drive
        .download(
            &data.url,
            Some(ByteRange {
                start: 100,
                end: Some(199),
            }),
        )
        .await
        .unwrap();
    let mut part = Vec::new();
    while let Some(chunk) = dl.chunk().await.unwrap() {
        part.extend_from_slice(&chunk);
    }
    assert_eq!(part, expected[100..200]);

    // The preview is a file of its own.
    let thumb = token.thumbnail.as_ref().unwrap();
    let mut dl = drive.download(&thumb.url, None).await.unwrap();
    let mut bytes = Vec::new();
    while let Some(chunk) = dl.chunk().await.unwrap() {
        bytes.extend_from_slice(&chunk);
    }
    assert_eq!(thumb.checksum().unwrap().matches(&bytes), Some(true));

    // An expired URL.
    fake.fail_next(Endpoint::DriveDownload, Fault::Gone);
    assert!(matches!(
        drive.download(&data.url, None).await,
        Err(DriveError::UrlExpired)
    ));
    // Files in an app library come from the library's zone.
    let sheet = drive.details(&[&t.sheet]).await.unwrap().remove(0);
    let token = drive.token_for(&sheet).await.unwrap();
    assert!(token.data.is_some() && token.thumbnail.is_none());
}

#[tokio::test]
async fn reports_errors_as_apple_shapes_them() {
    let fake = Fake::start();
    let _t = tree(&fake);
    let (drive, records) = clients(&fake).await;
    assert!(matches!(
        drive
            .download_token(
                "com.apple.CloudDocs",
                "00000000-0000-4000-8000-000000000000",
                None
            )
            .await,
        Err(DriveError::NotFound { .. })
    ));
    assert!(matches!(
        drive.folders(&[FolderRequest::new("not-an-id")]).await,
        Err(DriveError::Server { status: 400, .. })
    ));
    fake.fail_next(
        Endpoint::DriveFolders,
        Fault::Status(503, "THROTTLED", Some(7)),
    );
    let e = drive
        .folders(&[FolderRequest::new(ROOT_ID)])
        .await
        .unwrap_err();
    assert!(e.is_throttling(), "{e}");
    fake.fail_next(Endpoint::DriveDetails, Fault::Misdirected);
    let e = drive.details(&[ROOT_ID]).await.unwrap_err();
    assert!(e.is_session_problem(), "{e}");
    fake.fail_next(Endpoint::DriveZoneChanges, Fault::ThrottledInBody(3));
    let mut cursor = ZoneCursor::new(ZoneId::named("com.apple.CloudDocs"), None);
    let e = records
        .next_changes(Database::Private, &mut cursor)
        .await
        .unwrap_err();
    assert!(e.is_throttling(), "{e}");
}

async fn follow(
    records: &DriveRecordsClient,
    zone: &str,
    token: Option<SyncToken>,
) -> (Vec<Record>, SyncToken) {
    let mut cursor = ZoneCursor::new(ZoneId::named(zone), token).with_results_limit(3);
    let mut all = Vec::new();
    while let Some(page) = records
        .next_changes(Database::Private, &mut cursor)
        .await
        .unwrap()
    {
        all.extend(page);
    }
    (all, cursor.token().cloned().unwrap())
}

#[tokio::test]
async fn follows_the_drive_s_cloudkit_zones() {
    let fake = Fake::start();
    let t = tree(&fake);
    let (_, records) = clients(&fake).await;

    let zones = records.list_zones(Database::Private).await.unwrap();
    let names: Vec<&str> = zones.iter().map(|z| z.zone_id.zone_name.as_str()).collect();
    assert_eq!(names, ["com.apple.CloudDocs", "com.apple.Pages"]);
    assert!(
        records
            .list_zones(Database::Shared)
            .await
            .unwrap()
            .is_empty()
    );
    let db = records
        .database_changes(Database::Private, None)
        .await
        .unwrap();
    assert_eq!(db.zones.len(), 2);
    let db_token = db.sync_token.unwrap();

    // From the start, with empty pages on the way.
    fake.state.lock().unwrap().drive.empty_page_every = Some(2);
    let (all, token) = follow(&records, "com.apple.CloudDocs", None).await;
    let parsed: Vec<DriveRecord> = all.iter().filter_map(DriveRecord::parse).collect();
    assert_eq!(parsed.len(), all.len());
    let count = |k: RecordKind| parsed.iter().filter(|r| r.kind == k).count();
    // root, Trips, Rome; two files with two records each.
    assert_eq!(count(RecordKind::Directory), 3);
    assert_eq!(count(RecordKind::Structure), 2);
    assert_eq!(count(RecordKind::Content), 2);
    let doc = &t.photo[t.photo.len() - 36..];
    let structure = parsed
        .iter()
        .find(|r| r.kind == RecordKind::Structure && r.doc == doc)
        .unwrap();
    let body = parsed
        .iter()
        .find(|r| r.kind == RecordKind::Content && r.doc == doc)
        .unwrap();
    assert_eq!(structure.file_name().as_deref(), Some("Caf\u{e9}.jpg"));
    assert_eq!(
        structure.parent.as_deref(),
        Some(&t.rome[t.rome.len() - 36..])
    );
    assert_eq!(
        icv_icloud::drive::records::file_etag(
            structure.change_tag.as_deref().unwrap(),
            body.change_tag.as_deref().unwrap()
        ),
        fake.drive_etag(&t.photo)
    );
    assert_eq!(structure.drivewsid("com.apple.CloudDocs"), t.photo);
    let asset = body.content.as_ref().unwrap();
    assert_eq!(asset.size, Some(50_000));
    let mut dl = records
        .download(asset.url.as_deref().unwrap(), None)
        .await
        .unwrap();
    let mut bytes = Vec::new();
    while let Some(chunk) = dl.chunk().await.unwrap() {
        bytes.extend_from_slice(&chunk);
    }
    assert_eq!(asset.file_checksum().unwrap().matches(&bytes), Some(true));
    let rome = parsed
        .iter()
        .find(|r| r.kind == RecordKind::Directory && t.rome.ends_with(&r.doc))
        .unwrap();
    assert_eq!(rome.total_files(), Some(1));
    assert_eq!(rome.total_bytes(), Some(50_900));

    // Nothing new.
    let (none, token) = follow(&records, "com.apple.CloudDocs", Some(token)).await;
    assert!(none.is_empty());

    // An edit, a rename and a deletion; the Pages zone stays quiet.
    fake.state.lock().unwrap().drive.empty_page_every = None;
    fake.drive_edit(&t.photo, content("public.jpeg", 51_000, 12));
    fake.drive_rename(&t.trips, "Travel");
    fake.drive_delete(&t.notes);
    let db = records
        .database_changes(Database::Private, Some(&db_token))
        .await
        .unwrap();
    let changed: Vec<&str> = db
        .zones
        .iter()
        .map(|z| z.zone_id.zone_name.as_str())
        .collect();
    assert_eq!(changed, ["com.apple.CloudDocs"]);
    let (delta, _) = follow(&records, "com.apple.CloudDocs", Some(token.clone())).await;
    let delta: Vec<DriveRecord> = delta.iter().filter_map(DriveRecord::parse).collect();
    let notes_doc = &t.notes[t.notes.len() - 36..];
    assert!(
        delta
            .iter()
            .any(|r| r.kind == RecordKind::Content && r.doc == doc && !r.deleted)
    );
    assert!(
        !delta
            .iter()
            .any(|r| r.kind == RecordKind::Structure && r.doc == doc),
        "an edit leaves the structure alone"
    );
    assert!(delta.iter().any(|r| r.kind == RecordKind::Directory
        && t.trips.ends_with(&r.doc)
        && r.name.as_deref() == Some("Travel")));
    let gone: Vec<&DriveRecord> = delta.iter().filter(|r| r.deleted).collect();
    assert_eq!(gone.len(), 2);
    assert!(gone.iter().all(|r| r.doc == notes_doc));

    // A lookup for a fresh URL.
    let looked = records
        .lookup(
            Database::Private,
            &ZoneId::named("com.apple.CloudDocs"),
            &[
                &RecordKind::Content.record_name(doc),
                &RecordKind::Content.record_name(notes_doc),
            ],
        )
        .await
        .unwrap();
    assert!(looked[0].server_error_code.is_none());
    assert_eq!(looked[1].server_error_code.as_deref(), Some("NOT_FOUND"));

    // Stale tokens are refused as such.
    fake.drive_reject_tokens();
    let mut cursor = ZoneCursor::new(ZoneId::named("com.apple.CloudDocs"), Some(token));
    assert!(matches!(
        records.next_changes(Database::Private, &mut cursor).await,
        Err(DriveError::InvalidSyncToken { .. })
    ));
    assert_eq!(
        fake.count(Endpoint::ZoneChanges),
        0,
        "photo counters untouched"
    );
}

#[tokio::test]
async fn the_sample_drive_walks_whole() {
    let fake = Fake::start();
    let sample = fake.drive_sample();
    let (drive, records) = clients(&fake).await;
    let mut walk = TreeWalk::new([FolderRequest::new(ROOT_ID)]).with_batch(4);
    let items = walk_all(&drive, &mut walk).await;
    let files: Vec<_> = items
        .iter()
        .filter(|w| w.item.kind == ItemKind::File)
        .collect();
    assert_eq!(files.len(), sample.files.len());
    let names: Vec<String> = files.iter().map(|w| w.item.file_name()).collect();
    // Both forms of the accented name arrive as they were written.
    assert!(names.contains(&"Caf\u{e9}.jpg".to_owned()));
    assert!(names.contains(&"Cafe\u{301} 2.jpg".to_owned()));
    assert!(names.contains(&"README".to_owned()));
    let empty = files.iter().find(|w| w.item.size == Some(0)).unwrap();
    assert_eq!(empty.item.file_name(), "Empty.txt");
    // An empty file has a token, but its URL cannot be downloaded; its
    // checksum is that of no bytes.
    let token = drive.token_for(&empty.item).await.unwrap();
    let data = token.content().unwrap();
    assert_eq!(data.checksum().unwrap().matches(b""), Some(true));
    assert!(matches!(
        drive.download(&data.url, None).await,
        Err(DriveError::Server { status: 400, .. })
    ));
    assert_eq!(
        items
            .iter()
            .filter(|w| w.item.kind == ItemKind::AppLibrary)
            .count(),
        2
    );
    let zones = records.list_zones(Database::Private).await.unwrap();
    assert_eq!(zones.len(), 3);
}
