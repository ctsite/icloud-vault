//! The shared albums client against the fake: the album list, counts and
//! ranges of items, an album on another host, downloads with ranges and
//! checksums, expired URLs, the error shapes, and the photo container's
//! `SharedCollection-` zones.

use icv_icloud::photos::records::ResourceKind;
use icv_icloud::photos::{ByteRange, Database, FileChecksum, PhotosError, ZoneId, ZoneKind};
use icv_icloud::shared_albums::{
    AssetCursor, SharedAlbum, SharedAlbumsClient, SharedAlbumsError, SharedItem, Sharing,
};
use icv_icloud::{AuthClient, SessionState};
use icv_testkit::shared_albums::{CALLER_ID, OTHER_HOST_PATH, SampleSharedAlbums};
use icv_testkit::{Endpoint, Fake, Fault};

async fn client(fake: &Fake) -> (AuthClient, SharedAlbumsClient) {
    let mut auth = AuthClient::new(fake.realm(), SessionState::new()).unwrap();
    let login = auth.validate().await.unwrap().unwrap();
    assert!(login.sharedstreams.is_some());
    let shared = auth.shared_albums_client(&login).unwrap();
    (auth, shared)
}

async fn albums(
    fake: &Fake,
    c: &SharedAlbumsClient,
) -> (SampleSharedAlbums, SharedAlbum, SharedAlbum) {
    let sample = fake.shared_albums_sample();
    let list = c.albums().await.unwrap();
    let find = |guid: &str| {
        list.albums
            .iter()
            .find(|a| a.guid == guid)
            .cloned()
            .unwrap()
    };
    let owned = find(&sample.owned);
    let subscribed = find(&sample.subscribed);
    (sample, owned, subscribed)
}

async fn read_all(c: &SharedAlbumsClient, album: &SharedAlbum, page: u64) -> Vec<SharedItem> {
    let total = c.asset_count(album).await.unwrap();
    let mut cursor = AssetCursor::new(total).with_page_size(page);
    let mut all = Vec::new();
    while let Some(p) = c.next_assets(album, &mut cursor).await.unwrap() {
        all.extend(p.items);
    }
    all
}

async fn fetch_all(
    c: &SharedAlbumsClient,
    url: &str,
    range: Option<ByteRange>,
) -> (u16, u64, Vec<u8>) {
    let mut dl = c.download(url, range).await.unwrap();
    let mut out = Vec::new();
    while let Some(chunk) = dl.chunk().await.unwrap() {
        out.extend_from_slice(&chunk);
    }
    (dl.status, dl.offset, out)
}

#[tokio::test]
async fn lists_owned_and_subscribed_albums() {
    let fake = Fake::start();
    let (_auth, c) = client(&fake).await;
    let empty = c.albums().await.unwrap();
    assert!(empty.albums.is_empty());
    assert!(empty.root_ctag.is_some());
    // Not the account's dsid.
    assert_eq!(empty.caller_id.as_deref(), Some(CALLER_ID));

    let (sample, owned, subscribed) = albums(&fake, &c).await;
    fake.shared_album_public(&sample.owned, true);
    let list = c.albums().await.unwrap();
    assert_eq!(list.albums.len(), 2);
    assert_eq!(list.skipped, 0);
    assert_ne!(list.root_ctag, empty.root_ctag);
    assert_eq!(owned.sharing, Sharing::Owned);
    assert_eq!(owned.name.as_deref(), Some("Garden party"));
    assert_eq!(owned.allow_contributions, Some(true));
    assert_eq!(subscribed.sharing, Sharing::Subscribed);
    assert_eq!(subscribed.allow_contributions, Some(false));
    assert_ne!(subscribed.owner_dsid, owned.owner_dsid);
    assert!(subscribed.created_ms.is_some());
    // The subscribed album lives on another host of the service.
    assert!(subscribed.location.contains(&format!("{OTHER_HOST_PATH}/")));
    assert!(!owned.location.contains(&format!("{OTHER_HOST_PATH}/")));
    // Public now: a public URL, and a new change tag.
    let now_public = list.albums.iter().find(|a| a.guid == sample.owned).unwrap();
    assert_eq!(now_public.public, Some(true));
    assert!(now_public.public_url.is_some());
    assert_ne!(now_public.ctag, owned.ctag);
    assert_eq!(fake.count(Endpoint::SharedAlbums), 3);
}

#[tokio::test]
async fn counts_and_reads_ranges_of_an_album() {
    let fake = Fake::start();
    let (_auth, c) = client(&fake).await;
    let (sample, owned, _) = albums(&fake, &c).await;
    assert_eq!(c.asset_count(&owned).await.unwrap(), 5);

    // `limit` is where the range ends, not how long it is.
    let page = c.assets(&owned, 1, 3).await.unwrap();
    assert_eq!(page.items.len(), 2);
    assert_eq!(page.records, 4);
    assert_eq!(page.unpaired, 0);
    assert_eq!(page.items[0].position, 1);
    assert_eq!(page.items[0].asset.record_name, sample.owned_items[1]);
    assert_eq!(page.items[1].asset.record_name, sample.owned_items[2]);
    // Past the end: cut short; at the end: empty.
    let tail = c.assets(&owned, 3, 100).await.unwrap();
    assert_eq!(tail.items.len(), 2);
    let none = c.assets(&owned, 5, 10).await.unwrap();
    assert!(none.items.is_empty() && none.records == 0);
    // A range that ends before it starts is not sent.
    let before = fake.count(Endpoint::SharedAssets);
    assert!(matches!(
        c.assets(&owned, 4, 2).await,
        Err(SharedAlbumsError::Protocol { .. })
    ));
    assert_eq!(fake.count(Endpoint::SharedAssets), before);

    // The records read as the library's, with what shared albums add.
    let all = read_all(&c, &owned, 2).await;
    assert_eq!(all.len(), 5);
    let positions: Vec<u64> = all.iter().map(|i| i.position).collect();
    assert_eq!(positions, vec![0, 1, 2, 3, 4]);
    let photo = &all[0];
    let master = photo.master_view();
    assert_eq!(master.filename.as_deref(), Some("IMG_0001.JPG"));
    assert!(master.original_creation_date.is_some());
    let original = photo.resource(ResourceKind::Original).unwrap();
    assert_eq!(original.file.size, Some(0));
    let expected = fake.shared_album_item(&sample.owned, &sample.owned_items[0]);
    assert_eq!(
        original.size(),
        Some(fake.file(&expected.original).len() as u64)
    );
    assert_eq!((original.width, original.height), (Some(2048), Some(1536)));
    assert!(photo.resource(ResourceKind::JpegThumb).is_some());
    let c0 = photo.contribution();
    assert_eq!(c0.contributed_by.as_deref(), Some(CALLER_ID));
    assert_eq!(c0.asset_position, Some(0));
    assert!(c0.batch_group.is_some() && c0.like_count.is_some());
    assert_eq!(
        all[1].contribution().contributed_by.as_deref(),
        Some(fake.shared_album_other(&sample.owned).as_str())
    );
    let video = &all[4];
    assert_eq!(video.asset_view().duration_ms, Some(4_000));
    assert_eq!(
        video
            .resource(ResourceKind::Original)
            .unwrap()
            .file_type
            .as_deref(),
        Some("public.mpeg-4")
    );
    assert!(video.resource(ResourceKind::VideoMedium).is_some());
    // An empty album needs no page.
    let empty_album = fake.shared_album("Nothing yet", true, false);
    let list = c.albums().await.unwrap();
    let empty = list.albums.iter().find(|a| a.guid == empty_album).unwrap();
    let before = fake.count(Endpoint::SharedAssets);
    assert!(read_all(&c, empty, 100).await.is_empty());
    assert_eq!(fake.count(Endpoint::SharedAssets), before);
}

#[tokio::test]
async fn reads_an_album_on_another_host_with_the_session() {
    let fake = Fake::start();
    let (auth, c) = client(&fake).await;
    let (sample, _, subscribed) = albums(&fake, &c).await;
    let items = read_all(&c, &subscribed, 2).await;
    let names: Vec<&str> = items.iter().map(|i| i.asset.record_name.as_str()).collect();
    assert_eq!(
        names,
        sample
            .subscribed_items
            .iter()
            .map(String::as_str)
            .collect::<Vec<_>>()
    );
    assert_eq!(fake.count(Endpoint::SharedAssetCount), 1);
    assert_eq!(fake.count(Endpoint::SharedAssets), 2);
    // The cookies came from the session's jar; it still holds them.
    assert!(
        auth.state()
            .cookies
            .iter()
            .any(|c| c.name == "X-APPLE-WEBAUTH-TOKEN")
    );

    // Without the session the service refuses.
    let bare = SharedAlbumsClient::new(
        reqwest::Client::new(),
        &format!("{}/ss", fake.base()),
        "1234567",
        &fake.base(),
        icv_icloud::photos::RequestParams::default(),
    )
    .unwrap();
    let e = bare.asset_count(&subscribed).await.unwrap_err();
    assert!(e.is_session_problem(), "{e:?}");
}

#[tokio::test]
async fn downloads_with_ranges_and_checks_the_checksum() {
    let fake = Fake::start();
    let (_auth, c) = client(&fake).await;
    let (sample, owned, _) = albums(&fake, &c).await;
    let page = c.assets(&owned, 4, 5).await.unwrap();
    let video = &page.items[0];
    let original = video.resource(ResourceKind::Original).unwrap();
    let url = original.file.download_url.clone().unwrap();
    let sum: FileChecksum = video.checksum(ResourceKind::Original).unwrap();

    let (status, _, whole) = fetch_all(&c, &url, None).await;
    assert_eq!(status, 200);
    assert_eq!(Some(whole.len() as u64), original.size());
    assert_eq!(sum.matches(&whole), Some(true));
    let expected = fake.shared_album_item(&sample.owned, &sample.owned_items[4]);
    assert_eq!(whole, *fake.file(&expected.original));

    // Resumed half way: the two parts make the file.
    let half = whole.len() as u64 / 2;
    let (status, offset, rest) = fetch_all(&c, &url, Some(ByteRange::from(half))).await;
    assert_eq!((status, offset), (206, half));
    let mut joined = whole[..half as usize].to_vec();
    joined.extend_from_slice(&rest);
    assert_eq!(sum.matches(&joined), Some(true));

    // A damaged copy does not match.
    fake.fail_file(&expected.original, Fault::Corrupt);
    let (_, _, bad) = fetch_all(&c, &url, None).await;
    assert_eq!(sum.matches(&bad), Some(false));
}

#[tokio::test]
async fn an_expired_url_is_replaced_by_reading_the_item_again() {
    let fake = Fake::start();
    let (_auth, c) = client(&fake).await;
    let (sample, owned, _) = albums(&fake, &c).await;
    let mut item = c.assets(&owned, 2, 3).await.unwrap().items.remove(0);
    let first_url = item
        .resource(ResourceKind::Original)
        .unwrap()
        .file
        .download_url
        .unwrap();

    // The host says the URL expired: the page is read again, once.
    let pages = fake.count(Endpoint::SharedAssets);
    fake.fail_next(Endpoint::SharedDownload, Fault::Gone);
    let mut dl = c
        .download_item(&owned, &mut item, ResourceKind::Original, None)
        .await
        .unwrap();
    let mut got = Vec::new();
    while let Some(chunk) = dl.chunk().await.unwrap() {
        got.extend_from_slice(&chunk);
    }
    assert_eq!(
        item.checksum(ResourceKind::Original).unwrap().matches(&got),
        Some(true)
    );
    assert_eq!(fake.count(Endpoint::SharedAssets), pages + 1);
    assert_eq!(fake.count(Endpoint::SharedDownload), 2);
    assert_eq!(item.asset.record_name, sample.owned_items[2]);

    // A URL about to expire is replaced before it is used.
    fake.set_shared_url_ttl(5);
    let mut soon = c.assets(&owned, 0, 1).await.unwrap().items.remove(0);
    fake.set_shared_url_ttl(3 * 3600);
    let (pages, downloads) = (
        fake.count(Endpoint::SharedAssets),
        fake.count(Endpoint::SharedDownload),
    );
    c.download_item(&owned, &mut soon, ResourceKind::JpegThumb, None)
        .await
        .unwrap();
    assert_eq!(fake.count(Endpoint::SharedAssets), pages + 1);
    assert_eq!(fake.count(Endpoint::SharedDownload), downloads + 1);
    assert!(soon.url_expires_at(ResourceKind::JpegThumb).unwrap() > item.fetched_at + 3000);

    // The item moved: it is found by walking the album.
    fake.shared_move_to_front(&sample.owned, &item.asset.record_name);
    fake.fail_next(Endpoint::SharedDownload, Fault::Gone);
    c.download_item(&owned, &mut item, ResourceKind::Original, None)
        .await
        .unwrap();
    assert_eq!(item.position, 0);

    // The owner deleted it: not found.
    fake.shared_remove(&sample.owned, &item.asset.record_name);
    fake.fail_next(Endpoint::SharedDownload, Fault::Gone);
    let e = c
        .download_item(&owned, &mut item, ResourceKind::Original, None)
        .await
        .unwrap_err();
    assert!(matches!(e, SharedAlbumsError::NotFound { .. }), "{e:?}");
    assert!(first_url.contains("e="));
}

#[tokio::test]
async fn tells_each_kind_of_error() {
    let fake = Fake::start();
    let (_auth, c) = client(&fake).await;
    let (_, owned, subscribed) = albums(&fake, &c).await;

    fake.fail_next(
        Endpoint::SharedAlbums,
        Fault::Status(401, "AUTHENTICATION_FAILED", None),
    );
    let e = c.albums().await.unwrap_err();
    assert!(
        matches!(e, SharedAlbumsError::SessionRejected { status: 401, .. }),
        "{e:?}"
    );

    fake.fail_next(Endpoint::SharedAssetCount, Fault::Misdirected);
    let e = c.asset_count(&owned).await.unwrap_err();
    assert!(
        matches!(e, SharedAlbumsError::SessionRejected { status: 421, .. }),
        "{e:?}"
    );

    fake.fail_next(
        Endpoint::SharedAssets,
        Fault::Status(429, "THROTTLED", Some(30)),
    );
    let e = c.assets(&subscribed, 0, 1).await.unwrap_err();
    assert!(
        matches!(
            e,
            SharedAlbumsError::Throttled {
                retry_after: Some(30),
                ..
            }
        ),
        "{e:?}"
    );
    assert!(e.is_throttling() && !e.is_session_problem());

    fake.fail_next(
        Endpoint::SharedAssets,
        Fault::Status(503, "TRY_AGAIN_LATER", Some(60)),
    );
    let e = c.assets(&owned, 0, 1).await.unwrap_err();
    assert!(
        matches!(
            e,
            SharedAlbumsError::Throttled {
                retry_after: Some(60),
                ..
            }
        ),
        "{e:?}"
    );

    fake.fail_next(Endpoint::SharedAlbums, Fault::ThrottledInBody(15));
    let e = c.albums().await.unwrap_err();
    assert!(
        matches!(
            e,
            SharedAlbumsError::Throttled {
                retry_after: Some(15),
                ..
            }
        ),
        "{e:?}"
    );

    fake.fail_next(Endpoint::SharedAlbums, Fault::WrongPartition);
    let e = c.albums().await.unwrap_err();
    assert!(
        matches!(e, SharedAlbumsError::WrongPartition { host: Some(_), .. }),
        "{e:?}"
    );

    fake.fail_next(
        Endpoint::SharedAssets,
        Fault::Status(500, "INTERNAL_ERROR", None),
    );
    let e = c.assets(&owned, 0, 1).await.unwrap_err();
    assert!(
        matches!(e, SharedAlbumsError::Server { status: 500, .. }),
        "{e:?}"
    );
    assert!(!e.is_session_problem() && !e.is_throttling());

    // Downloads: throttled, and a URL the host does not know.
    let page = c.assets(&owned, 0, 1).await.unwrap();
    let url = page.items[0]
        .resource(ResourceKind::Original)
        .unwrap()
        .file
        .download_url
        .unwrap();
    fake.fail_next(
        Endpoint::SharedDownload,
        Fault::Status(503, "TRY_AGAIN_LATER", Some(9)),
    );
    let e = c.download(&url, None).await.unwrap_err();
    assert!(e.is_throttling(), "{e:?}");
    let e = c
        .download(&format!("{}/ssdl/nothing/x", fake.base()), None)
        .await
        .unwrap_err();
    assert!(e.is_stale_url(), "{e:?}");

    // A deleted album is not found any more.
    fake.shared_delete_album(&owned.guid);
    let e = c.asset_count(&owned).await.unwrap_err();
    assert!(matches!(e, SharedAlbumsError::NotFound { .. }), "{e:?}");
}

#[tokio::test]
async fn shared_collection_zones_are_not_libraries() {
    let fake = Fake::start();
    let zone = fake.shared_collection_zone();
    let mut auth = AuthClient::new(fake.realm(), SessionState::new()).unwrap();
    let login = auth.validate().await.unwrap().unwrap();
    let photos = auth.photos_client(&login).unwrap();
    let zones = photos.list_zones(Database::Private).await.unwrap();
    let kinds: Vec<ZoneKind> = zones.iter().map(|z| z.zone_id.kind()).collect();
    assert_eq!(
        kinds,
        vec![ZoneKind::PrimaryLibrary, ZoneKind::SharedCollection]
    );
    let collection = &zones[1].zone_id;
    assert_eq!(collection.zone_name, zone);
    assert!(!collection.is_library());
    let changed = photos
        .database_changes(Database::Private, None)
        .await
        .unwrap();
    assert!(changed.zones.iter().any(|z| z.zone_id.zone_name == zone));
    assert_eq!(fake.collection_requests(), 0);

    // Library queries fail there, as other clients report.
    let e = photos
        .query(
            Database::Private,
            &icv_icloud::photos::wire::QueryRequest::new(
                collection.clone(),
                "CPLAlbumByPositionLive",
            ),
        )
        .await
        .unwrap_err();
    assert!(
        matches!(e, PhotosError::Server { status: 400, ref reason, .. } if reason.as_deref() == Some("Index has invalid data")),
        "{e:?}"
    );
    let page = photos
        .zone_changes(
            Database::Private,
            icv_icloud::photos::wire::ZoneChangesQuery {
                zone_id: ZoneId::named(zone.clone()),
                sync_token: None,
                results_limit: Some(200),
                desired_keys: None,
            },
        )
        .await
        .unwrap();
    // Its records: the share and the album's own records, no items yet.
    let mut types: Vec<&str> = page
        .records
        .iter()
        .filter_map(|r| r.record_type.as_deref())
        .collect();
    types.sort_unstable();
    assert_eq!(types, vec!["CPLLibraryInfo", "CPLPost", "cloudkit.share"]);
    assert!(!page.more_coming);
    assert_eq!(fake.collection_requests(), 2);

    // A member sees the same kind of zone in its shared database.
    let theirs = fake.shared_collection("From Kim", false);
    let shared = photos.list_zones(Database::Shared).await.unwrap();
    assert_eq!(shared.len(), 1);
    assert_eq!(shared[0].zone_id.zone_name, theirs);
    assert_ne!(
        shared[0].zone_id.owner_record_name.as_deref(),
        Some(icv_testkit::collections::ME)
    );
    let private = photos.list_zones(Database::Private).await.unwrap();
    assert!(private.iter().all(|z| z.zone_id.zone_name != theirs));
}

#[tokio::test]
async fn album_view_and_changes_tell_the_people_and_what_changed() {
    let fake = Fake::start();
    let (_auth, c) = client(&fake).await;
    let (sample, _, _) = albums(&fake, &c).await;
    let list = c.albums().await.unwrap();

    let view = c
        .album_view_json(&[sample.subscribed.as_str()])
        .await
        .unwrap();
    assert_eq!(view["callerId"], CALLER_ID);
    let albums = view["albums"].as_array().unwrap();
    assert_eq!(albums.len(), 1);
    let people = albums[0]["sharinginfo"].as_array().unwrap();
    let kinds: Vec<&str> = people
        .iter()
        .map(|p| p["sharingtype"].as_str().unwrap())
        .collect();
    assert_eq!(kinds, vec!["owned", "subscribed", "subscribed", "unshared"]);
    // The caller is among them, by its `callerId`; ids are 64 hex digits.
    assert!(people.iter().any(|p| p["personid"] == CALLER_ID));
    assert!(people.iter().all(|p| {
        let id = p["personid"].as_str().unwrap();
        id.len() == 64 && id.bytes().all(|b| b.is_ascii_hexdigit())
    }));
    // The owner of a subscribed album added its items.
    let items = read_all(
        &c,
        &list
            .albums
            .iter()
            .find(|a| a.guid == sample.subscribed)
            .unwrap()
            .clone(),
        10,
    )
    .await;
    let owner = people.iter().find(|p| p["sharingtype"] == "owned").unwrap();
    assert!(
        items
            .iter()
            .all(|i| i.contribution().contributed_by.as_deref() == owner["personid"].as_str())
    );

    // Changes since a root change tag name the albums that changed since.
    let all = c.changes_json(None).await.unwrap();
    assert_eq!(all["albums"].as_array().unwrap().len(), 2);
    assert_eq!(all["albumstatechanges"].as_array().unwrap().len(), 2);
    let root = all["rootctag"].as_str().unwrap().to_owned();
    let none = c.changes_json(Some(&root)).await.unwrap();
    assert!(none["albumstatechanges"].as_array().unwrap().is_empty());
    fake.shared_photo(&sample.owned, 9, CALLER_ID);
    let one = c.changes_json(Some(&root)).await.unwrap();
    assert_eq!(one["albumstatechanges"], serde_json::json!([sample.owned]));
    assert!(one["sharinginfochanges"].as_array().unwrap().is_empty());
}
