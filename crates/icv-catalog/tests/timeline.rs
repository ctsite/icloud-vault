//! Timeline paging, day and month groups, smart albums, filters and search.

mod common;

use common::*;
use icv_catalog::*;
use serde_json::json;

/// A small deterministic generator, so the tests need no extra crate.
struct Lcg(u64);

impl Lcg {
    fn next(&mut self) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        self.0 >> 33
    }

    fn below(&mut self, n: u64) -> i64 {
        i64::try_from(self.next() % n).unwrap()
    }
}

/// Alice sees three libraries: her own, her shared library, and Bob's
/// (granted). 400 assets with ties, time zones and dates before 1970.
fn many() -> (World, LibraryId) {
    let w = world();
    let shared = library(&w.cat, w.acc_a, "SharedSync-0001", LibraryKind::Shared);
    w.cat
        .writer()
        .unwrap()
        .grant_access(
            &Actor::user(w.bob),
            w.acc_b,
            w.alice,
            AccessRole::Viewer,
            T0,
        )
        .unwrap();
    let mut rng = Lcg(7);
    for (lib, prefix) in [(w.lib_a, "a"), (shared, "s"), (w.lib_b, "b")] {
        let mut changes = Vec::new();
        for i in 0..400 / 3 + 1 {
            let mut a = asset(&format!("{prefix}{i}"), 0);
            // Some share the exact same time; some are before 1970.
            a.taken_at = Some(if i % 10 == 0 {
                T0
            } else if i % 17 == 0 {
                -DAY * rng.below(400) - rng.below(DAY as u64)
            } else {
                T0 - DAY * rng.below(800) - rng.below(DAY as u64)
            });
            a.tz_offset = Some([0, 3600 * 8, -3600 * 5, 3600 * 14][i % 4]);
            a.favorite = i % 9 == 0;
            a.flags = if i % 11 == 0 {
                MediaFlags::PANORAMA
            } else if i % 13 == 0 {
                MediaFlags::LIVE_PHOTO | MediaFlags::SELFIE
            } else {
                MediaFlags::empty()
            };
            a.media_kind = if i % 7 == 0 {
                MediaKind::Video
            } else {
                MediaKind::Photo
            };
            a.location = (i % 2 == 0).then_some(Location {
                latitude: 25.0,
                longitude: 121.5,
                altitude: None,
            });
            changes.push(RecordChange::Asset(Box::new(a)));
        }
        apply(&w.cat, lib, &changes);
    }
    (w, shared)
}

fn all(cat: &Catalog, v: &Viewer, filter: &AssetFilter<'_>) -> Vec<AssetSummary> {
    let r = cat.reader().unwrap();
    let mut out = Vec::new();
    let mut after = None;
    loop {
        let page = r.timeline(v, filter, after, 13).unwrap();
        assert!(page.items.len() <= 13);
        out.extend(page.items);
        match page.next {
            Some(c) => {
                // Cursors survive a trip through a URL.
                after = Cursor::decode(&c.encode());
                assert_eq!(after, Some(c));
            }
            None => break,
        }
    }
    out
}

#[test]
fn pages_merge_libraries_in_order_without_gaps() {
    let (w, _) = many();
    let v = viewer(&w.cat, w.alice);
    let items = all(&w.cat, &v, &AssetFilter::default());
    assert_eq!(items.len(), 3 * (400 / 3 + 1));
    let mut ids: Vec<i64> = items.iter().map(|s| s.id.get()).collect();
    ids.sort_unstable();
    ids.dedup();
    assert_eq!(ids.len(), items.len(), "no duplicates");
    for pair in items.windows(2) {
        let (a, b) = (&pair[0], &pair[1]);
        assert!(
            (a.local_ms, a.id.get()) > (b.local_ms, b.id.get()),
            "newest first, ties by id"
        );
    }
    // One page in one call equals the start of the paged walk.
    let first = w
        .cat
        .reader()
        .unwrap()
        .timeline(&v, &AssetFilter::default(), None, 50)
        .unwrap();
    assert_eq!(
        first.items.iter().map(|s| s.id).collect::<Vec<_>>(),
        items[..50].iter().map(|s| s.id).collect::<Vec<_>>()
    );
}

#[test]
fn groups_add_up_and_start_where_they_should() {
    let (w, _) = many();
    let v = viewer(&w.cat, w.alice);
    let items = all(&w.cat, &v, &AssetFilter::default());
    let r = w.cat.reader().unwrap();
    for granularity in [Granularity::Day, Granularity::Month] {
        let buckets = r
            .timeline_buckets(&v, &AssetFilter::default(), granularity)
            .unwrap();
        assert_eq!(
            buckets.iter().map(|b| b.count).sum::<i64>(),
            i64::try_from(items.len()).unwrap()
        );
        let mut offset = 0;
        for b in &buckets {
            let page = r
                .timeline(&v, &AssetFilter::default(), Some(b.start), 1000)
                .unwrap();
            let n = usize::try_from(b.count).unwrap();
            // Paging from the group's start gives exactly its items, which
            // are the next run of the timeline.
            assert_eq!(
                page.items[..n].iter().map(|s| s.id).collect::<Vec<_>>(),
                items[offset..offset + n]
                    .iter()
                    .map(|s| s.id)
                    .collect::<Vec<_>>()
            );
            for s in &page.items[..n] {
                match b.key {
                    BucketKey::Day(d) => assert_eq!(s.day, d),
                    BucketKey::Month(m) => assert_eq!(s.day.month(), m),
                }
            }
            if let Some(after) = page.items.get(n) {
                match b.key {
                    BucketKey::Day(d) => assert!(after.day < d),
                    BucketKey::Month(m) => assert!(after.day.month() < m),
                }
            }
            offset += n;
        }
        assert!(buckets.windows(2).all(|p| match (p[0].key, p[1].key) {
            (BucketKey::Day(a), BucketKey::Day(b)) => a > b,
            (BucketKey::Month(a), BucketKey::Month(b)) => a > b,
            _ => false,
        }));
    }
    // Days before 1970 are grouped correctly too.
    assert!(items.iter().any(|s| s.day.year < 1970));
}

#[test]
fn smart_albums_filters_and_narrowing() {
    let (w, shared) = many();
    let v = viewer(&w.cat, w.alice);
    let items = all(&w.cat, &v, &AssetFilter::default());
    let r = w.cat.reader().unwrap();
    let counts = r.counts(&v, &Narrowing::default()).unwrap();
    let count = |s: SmartAlbum| counts.smart.iter().find(|x| x.0 == s).unwrap().1;
    for smart in SmartAlbum::ALL {
        let filter = AssetFilter {
            smart: Some(*smart),
            ..AssetFilter::default()
        };
        let got = all(&w.cat, &v, &filter);
        let expected = items
            .iter()
            .filter(|s| match smart {
                SmartAlbum::Favorites => s.favorite,
                SmartAlbum::Videos => s.media_kind == MediaKind::Video,
                SmartAlbum::Panoramas => s.flags.contains(MediaFlags::PANORAMA),
                SmartAlbum::LivePhotos => s.flags.contains(MediaFlags::LIVE_PHOTO),
                SmartAlbum::Selfies => s.flags.contains(MediaFlags::SELFIE),
                _ => false,
            })
            .count();
        assert_eq!(got.len(), expected, "{smart:?}");
        assert_eq!(count(*smart), i64::try_from(expected).unwrap(), "{smart:?}");
    }
    // Library kind, account and date range.
    let shared_only = AssetFilter {
        narrowing: Narrowing {
            library_kind: Some(LibraryKind::Shared),
            ..Narrowing::default()
        },
        ..AssetFilter::default()
    };
    let got = all(&w.cat, &v, &shared_only);
    assert!(!got.is_empty() && got.iter().all(|s| s.library == shared));
    let accounts = [w.acc_b];
    let bob_only = AssetFilter {
        narrowing: Narrowing {
            accounts: Some(&accounts),
            ..Narrowing::default()
        },
        ..AssetFilter::default()
    };
    assert!(
        all(&w.cat, &v, &bob_only)
            .iter()
            .all(|s| s.account == w.acc_b)
    );
    let (from, until) = (T0 - 100 * DAY, T0 - 50 * DAY);
    let ranged = all(
        &w.cat,
        &v,
        &AssetFilter {
            from: Some(from),
            until: Some(until),
            has_location: Some(true),
            ..AssetFilter::default()
        },
    );
    let expected = items
        .iter()
        .filter(|s| s.local_ms >= from && s.local_ms < until)
        .filter(|s| r.asset(&v, s.id).unwrap().unwrap().location.is_some())
        .count();
    assert_eq!(ranged.len(), expected);
    assert!(expected > 0);
}

#[test]
fn search_finds_words_in_every_field_and_any_script() {
    let w = world();
    let v = viewer(&w.cat, w.alice);
    name_places(&w.cat, &["\u{4fe1}\u{7fa9}\u{5340}"]);
    // Han text without spaces: "Taipei 101 at night" and a place name.
    let title = "\u{53f0}\u{5317}101\u{591c}\u{666f}";
    let mut changes = pair("x", T0, "IMG_4021.HEIC");
    if let RecordChange::Asset(a) = &mut changes[0] {
        a.title = Some(title.into());
        a.description = Some("Fireworks over the river".into());
        a.keywords = vec!["Festival".into(), "Caf\u{e9}".into()];
        a.location = Some(place_at(0));
        a.favorite = true;
    }
    changes.extend(pair("y", T0 - DAY, "IMG_4022.MOV"));
    if let RecordChange::Asset(a) = &mut changes[2] {
        a.media_kind = MediaKind::Video;
        a.title = Some("River walk".into());
    }
    apply(&w.cat, w.lib_a, &changes);
    let x = asset_id(&w.cat, &v, Area::Library, "x").unwrap();
    w.cat
        .writer()
        .unwrap()
        .put_exif(
            x,
            &Exif {
                camera_model: Some("Example Phone 12".into()),
                ..Exif::default()
            },
            T0,
        )
        .unwrap();

    let r = w.cat.reader().unwrap();
    let search = |q: SearchQuery<'_>| -> Vec<AssetId> {
        r.search(&v, &q, None, 50)
            .unwrap()
            .items
            .into_iter()
            .map(|s| s.id)
            .collect()
    };
    let text = |t: &'static str| {
        search(SearchQuery {
            text: Some(t),
            ..SearchQuery::default()
        })
    };
    // Words, prefixes, case and accents.
    assert_eq!(text("fireworks"), [x]);
    assert_eq!(text("firew"), [x]);
    assert_eq!(text("festival"), [x]);
    assert_eq!(text("cafe"), [x]);
    assert_eq!(text("img_4021"), [x]);
    assert_eq!(text("river").len(), 2);
    assert_eq!(text("river fireworks"), [x]);
    // Han: any run of characters inside the text, also the place name.
    assert_eq!(text("\u{53f0}\u{5317}"), [x]);
    assert_eq!(text("\u{591c}\u{666f}"), [x]);
    assert_eq!(text("\u{4fe1}\u{7fa9}"), [x]);
    assert!(text("\u{5317}\u{53f0}").is_empty());
    // Input that would be query syntax is just text, and never an error.
    for hostile in [
        "\"",
        "\"\"",
        "*",
        "river*",
        "title:river",
        "NEAR(river walk)",
        "river OR fireworks",
        "-river",
        "(",
        "^river",
        "'; DROP TABLE assets; --",
        "\u{0}",
    ] {
        let _ = text(hostile);
    }
    assert!(text("title:river").is_empty());
    assert_eq!(text("   ").len(), 2, "an empty search lists everything");

    // Structured filters with and without text.
    let only_videos = search(SearchQuery {
        text: Some("river"),
        filter: AssetFilter {
            media_kind: Some(MediaKind::Video),
            ..AssetFilter::default()
        },
        ..SearchQuery::default()
    });
    assert_eq!(only_videos.len(), 1);
    assert_ne!(only_videos[0], x);
    let favs = search(SearchQuery {
        filter: AssetFilter {
            favorite: Some(true),
            ..AssetFilter::default()
        },
        ..SearchQuery::default()
    });
    assert_eq!(favs, [x]);
    let camera = search(SearchQuery {
        camera: Some("example phone 12"),
        ..SearchQuery::default()
    });
    assert_eq!(camera, [x]);
    let dated = search(SearchQuery {
        text: Some("river"),
        filter: AssetFilter {
            from: Some(T0 - HOUR),
            ..AssetFilter::default()
        },
        ..SearchQuery::default()
    });
    assert_eq!(dated, [x]);
}

#[test]
fn search_by_annotation_namespace() {
    let w = world();
    apply(&w.cat, w.lib_a, &pair("x", T0, "X.HEIC"));
    apply(&w.cat, w.lib_a, &pair("y", T0, "Y.HEIC"));
    w.cat
        .writer()
        .unwrap()
        .grant_access(
            &Actor::user(w.alice),
            w.acc_a,
            w.admin,
            AccessRole::Viewer,
            T0,
        )
        .unwrap();
    w.cat
        .writer()
        .unwrap()
        .create_api_token(
            &Actor::user(w.admin),
            &NewApiToken {
                name: "faces",
                token_hash: b"faces",
                hint: None,
                scopes: &[TokenScope::CatalogRead, TokenScope::AnnotationsWrite],
                accounts: &[w.acc_a],
                namespace: Some("faces"),
                expires_at: None,
            },
            T0,
        )
        .unwrap();
    let tv = w
        .cat
        .reader()
        .unwrap()
        .viewer_for_api_token(b"faces")
        .unwrap()
        .unwrap();
    let v = viewer(&w.cat, w.alice);
    let x = asset_id(&w.cat, &v, Area::Library, "x").unwrap();
    w.cat
        .writer()
        .unwrap()
        .put_annotation(&tv, x, "faces", &json!({"people": [{"name": "Robin"}]}), T0)
        .unwrap();
    let r = w.cat.reader().unwrap();
    let hits = r
        .search(
            &v,
            &SearchQuery {
                annotation_namespace: Some("faces"),
                ..SearchQuery::default()
            },
            None,
            10,
        )
        .unwrap();
    assert_eq!(hits.items.iter().map(|s| s.id).collect::<Vec<_>>(), [x]);
    let hits = r
        .search(
            &v,
            &SearchQuery {
                text: Some("robin"),
                ..SearchQuery::default()
            },
            None,
            10,
        )
        .unwrap();
    assert_eq!(hits.items.len(), 1);
    drop(r);
    // Deleting it takes the text out of the index.
    assert!(
        w.cat
            .writer()
            .unwrap()
            .delete_annotation(&tv, x, "faces", T0)
            .unwrap()
    );
    let hits = w
        .cat
        .reader()
        .unwrap()
        .search(
            &v,
            &SearchQuery {
                text: Some("robin"),
                ..SearchQuery::default()
            },
            None,
            10,
        )
        .unwrap();
    assert!(hits.items.is_empty());
}

#[test]
fn albums_tree_contents_and_covers() {
    let w = world();
    let mut changes = Vec::new();
    for i in 0..30 {
        changes.extend(pair(&format!("p{i}"), T0 + i * HOUR, &format!("P{i}.HEIC")));
    }
    changes.push(RecordChange::Album(AlbumRecord {
        record_name: "----Root-Folder----".into(),
        kind: Some(3),
        internal: true,
        ..AlbumRecord::default()
    }));
    changes.push(RecordChange::Album(AlbumRecord {
        record_name: "folder".into(),
        name: Some("Trips".into()),
        kind: Some(3),
        parent_record: Some("----Root-Folder----".into()),
        position: Some(1),
        ..AlbumRecord::default()
    }));
    changes.push(RecordChange::Album(AlbumRecord {
        record_name: "album".into(),
        name: Some("Islands".into()),
        kind: Some(0),
        parent_record: Some("folder".into()),
        position: Some(2),
        ..AlbumRecord::default()
    }));
    // Members in reverse position order, the 20th is the cover.
    for i in 0..25 {
        changes.push(RecordChange::Membership(MembershipRecord {
            record_name: format!("p{i}-IN-album"),
            album_record: "album".into(),
            asset_record: format!("p{i}"),
            position: Some(1000 - i),
            is_key: i == 20,
            ..MembershipRecord::default()
        }));
    }
    apply(&w.cat, w.lib_a, &changes);
    let v = viewer(&w.cat, w.alice);
    let r = w.cat.reader().unwrap();
    let albums = r.albums(&v, &Narrowing::default()).unwrap();
    assert_eq!(albums.len(), 2);
    let folder = albums.iter().find(|a| a.is_folder).unwrap();
    let album = albums.iter().find(|a| !a.is_folder).unwrap();
    assert_eq!(folder.parent, None);
    assert_eq!(album.parent, Some(folder.id));
    assert_eq!(album.count, 25);
    let p20 = asset_id(&w.cat, &v, Area::Library, "p20").unwrap();
    assert_eq!(album.cover, Some(p20));
    let mut seen = Vec::new();
    let mut after = None;
    loop {
        let page = r.album_assets(&v, album.id, after, 4).unwrap().unwrap();
        seen.extend(page.items.into_iter().map(|s| s.id));
        match page.next {
            Some(c) => after = Some(c),
            None => break,
        }
    }
    assert_eq!(seen.len(), 25);
    let first = r.asset(&v, seen[0]).unwrap().unwrap();
    assert_eq!(first.record_name, "p24", "album order, not date order");
    let detail = r.asset(&v, p20).unwrap().unwrap();
    assert_eq!(detail.albums.len(), 1);
    assert_eq!(detail.albums[0].name.as_deref(), Some("Islands"));
}
