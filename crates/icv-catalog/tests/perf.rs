//! A synthetic library of 100,000 assets in two accounts, to measure the
//! catalog, and 100,000 notifications, to measure the upgrade that builds
//! their table again. Slow, so ignored by default; run it in release mode:
//!
//! ```sh
//! cargo test --release -p icv-catalog --test perf -- --ignored --nocapture
//! ```

mod common;

use std::time::{Duration, Instant};

use common::*;
use icv_catalog::*;
use serde_json::json;

const ASSETS_PER_ACCOUNT: usize = 50_000;
const ALBUMS_PER_ACCOUNT: usize = 200;
const BATCH: usize = 500;

/// Raw JSON of a plausible size: iCloud records carry about a hundred
/// fields.
fn raw(kind: &str, name: &str, bytes: usize) -> String {
    let mut fields = serde_json::Map::new();
    let mut i = 0;
    while serde_json::to_string(&fields).unwrap().len() < bytes {
        fields.insert(
            format!("field{i:03}"),
            json!({"type": "STRING", "value": format!("{name}-{i}-value")}),
        );
        i += 1;
    }
    json!({"recordName": name, "recordType": kind, "fields": fields}).to_string()
}

fn generate(prefix: &str, i: usize, asset_raw: &str, master_raw: &str) -> [RecordChange; 2] {
    let name = format!("{prefix}{i:06}");
    // About 16 years of photos, newest first, a few per day.
    let taken =
        T0 - i64::try_from(i).unwrap() * (DAY / 9) - i64::try_from(i % 97).unwrap() * 60_000;
    let mut a = asset(&name, taken);
    a.tz_offset = Some(if i.is_multiple_of(3) { 8 * 3600 } else { 0 });
    a.favorite = i.is_multiple_of(50);
    a.media_kind = if i.is_multiple_of(12) {
        MediaKind::Video
    } else {
        MediaKind::Photo
    };
    a.flags = if i.is_multiple_of(400) {
        MediaFlags::PANORAMA
    } else if i.is_multiple_of(5) {
        MediaFlags::LIVE_PHOTO
    } else {
        MediaFlags::empty()
    };
    if i.is_multiple_of(10) {
        a.title = Some(format!("Sunset over the harbour {i}"));
        a.keywords = vec!["holiday".into(), format!("trip{}", i % 40)];
    }
    if i % 1000 == 7 {
        a.description = Some("A rare zeppelin overhead".into());
    }
    // Every 333rd at one place; the rest at none (also with a location).
    if i.is_multiple_of(333) {
        a.location = Some(place_at(0));
    } else if i.is_multiple_of(3) {
        a.location = Some(Location {
            latitude: 25.03,
            longitude: 121.56,
            altitude: None,
        });
    }
    a.raw = Some(asset_raw.replace("NAME", &name));
    let mut m = master(&name, &format!("IMG_{i:06}.HEIC"));
    m.files.push(file(
        FileKind::Medium,
        Destination::Cache,
        &format!("med-{name}"),
    ));
    m.raw = Some(master_raw.replace("NAME", &name));
    [
        RecordChange::Asset(Box::new(a)),
        RecordChange::Master(Box::new(m)),
    ]
}

fn timed<T>(runs: usize, mut f: impl FnMut() -> T) -> (Duration, Duration, T) {
    let start = Instant::now();
    let mut last = f();
    let first = start.elapsed();
    let mut samples = Vec::with_capacity(runs);
    for _ in 0..runs {
        let s = Instant::now();
        last = f();
        samples.push(s.elapsed());
    }
    samples.sort();
    (first, samples[samples.len() / 2], last)
}

/// The album site's reads (lists both ways and around an item, groups
/// with places, facets, albums, suggestions, one item's view).
fn album_site(r: &Reader<'_>, v: &Viewer, runs: usize) {
    let all = ListQuery::default();
    let (f, m, page) = timed(runs, || r.list_page(v, &all, PageAt::Start, 120).unwrap());
    println!("site: list first page (120): {} / {}", ms(f), ms(m));
    let (f, m, days) = timed(runs, || {
        r.list_buckets(v, &all, ListGranularity::Day).unwrap()
    });
    println!(
        "site: day groups with places ({}): {} / {}",
        days.buckets.len(),
        ms(f),
        ms(m)
    );
    let (f, m, months) = timed(runs, || {
        r.list_buckets(v, &all, ListGranularity::Month).unwrap()
    });
    println!(
        "site: month groups ({}): {} / {}",
        months.buckets.len(),
        ms(f),
        ms(m)
    );
    // 90% deep, both ways.
    let mut seen = 0;
    let deep = days
        .buckets
        .iter()
        .find(|b| {
            seen += b.count;
            seen >= days.total * 9 / 10
        })
        .unwrap()
        .start;
    let (f, m, p) = timed(runs, || {
        r.list_page(v, &all, PageAt::After(deep), 120).unwrap()
    });
    assert_eq!(p.items.len(), 120);
    println!("site: page 90% deep, after (120): {} / {}", ms(f), ms(m));
    let (f, m, p) = timed(runs, || {
        r.list_page(v, &all, PageAt::Before(deep), 120).unwrap()
    });
    assert_eq!(p.items.len(), 120);
    println!("site: page 90% deep, before (120): {} / {}", ms(f), ms(m));
    let item = p.items[60].summary.id;
    let (f, m, p) = timed(runs, || {
        r.list_page(v, &all, PageAt::Around(item), 120).unwrap()
    });
    assert!(p.offset.unwrap() > days.total / 2);
    println!(
        "site: page around an item 90% deep, with its offset: {} / {}",
        ms(f),
        ms(m)
    );
    let near = page.items[3].summary.id;
    let (f, m, _) = timed(runs, || {
        r.list_page(v, &all, PageAt::Around(near), 1).unwrap()
    });
    println!(
        "site: around an item near the top (limit 1): {} / {}",
        ms(f),
        ms(m)
    );
    let search = ListQuery {
        text: Some("harbour"),
        media: Some(MediaTypes {
            video: true,
            ..MediaTypes::default()
        }),
        ..ListQuery::default()
    };
    let (f, m, _) = timed(runs, || {
        r.list_page(v, &search, PageAt::Start, 120).unwrap()
    });
    println!(
        "site: search with a media type, first page: {} / {}",
        ms(f),
        ms(m)
    );
    let (f, m, _) = timed(runs, || r.list_facets(v, &search).unwrap());
    println!("site: facets of a search: {} / {}", ms(f), ms(m));
    let (f, m, _) = timed(runs, || r.list_facets(v, &all).unwrap());
    println!("site: facets of the timeline: {} / {}", ms(f), ms(m));
    let place = ListQuery {
        place: Some("\u{5317}"),
        ..ListQuery::default()
    };
    let (f, m, _) = timed(runs, || r.list_page(v, &place, PageAt::Start, 120).unwrap());
    println!("site: place filter, first page: {} / {}", ms(f), ms(m));
    let (f, m, albums) = timed(runs, || r.albums(v, &Narrowing::default()).unwrap());
    println!(
        "site: album list with covers and days ({}): {} / {}",
        albums.len(),
        ms(f),
        ms(m)
    );
    let album = ListQuery {
        album: Some(albums[0].id),
        order: ListOrder::Album,
        ..ListQuery::default()
    };
    let (f, m, _) = timed(runs, || r.list_page(v, &album, PageAt::Start, 120).unwrap());
    println!(
        "site: album in its order, first page: {} / {}",
        ms(f),
        ms(m)
    );
    let (f, m, _) = timed(runs, || {
        r.suggestions(v, &Narrowing::default(), "hol").unwrap()
    });
    println!("site: suggestions for \"hol\": {} / {}", ms(f), ms(m));
    let (f, m, _) = timed(runs, || {
        r.suggestions(v, &Narrowing::default(), "trip1").unwrap()
    });
    println!("site: suggestions for \"trip1\": {} / {}", ms(f), ms(m));
    let (f, m, _) = timed(runs, || r.search_options(v, &Narrowing::default()).unwrap());
    println!("site: search options: {} / {}", ms(f), ms(m));
    let (f, m, _) = timed(runs, || r.asset_view(v, item).unwrap().unwrap());
    println!("site: one item's view: {} / {}", ms(f), ms(m));
    let (f, m, _) = timed(runs, || r.media_item(v, item).unwrap().unwrap());
    println!(
        "site: one item's files (each file request): {} / {}",
        ms(f),
        ms(m)
    );
}

/// The trash and the review of what left iCloud, with many items in them.
fn trash_and_review(w: &World, v: &Viewer, runs: usize) {
    let r = w.cat.reader().unwrap();
    let page = r
        .list_page(v, &ListQuery::default(), PageAt::Start, 500)
        .unwrap();
    drop(r);
    // 5,000 items of account A go to the trash, at different times.
    let ids: Vec<AssetId> = {
        let r = w.cat.reader().unwrap();
        let q = ListQuery {
            accounts: Some(std::slice::from_ref(&w.acc_a)),
            ..ListQuery::default()
        };
        let mut out = Vec::new();
        let mut at = PageAt::Start;
        while out.len() < 5000 {
            let p = r.list_page(v, &q, at, 500).unwrap();
            out.extend(p.items.iter().map(|i| i.summary.id));
            match p.next {
                Some(c) => at = PageAt::After(c),
                None => break,
            }
        }
        out
    };
    for (k, chunk) in ids.chunks(250).enumerate() {
        w.cat
            .writer()
            .unwrap()
            .trash_assets(
                &Actor::user(w.alice),
                w.acc_a,
                chunk,
                TrashReason::Removed,
                T0 + i64::try_from(k).unwrap() * HOUR,
            )
            .unwrap();
    }
    let r = w.cat.reader().unwrap();
    let trash = ListQuery {
        area: Area::Trash,
        order: ListOrder::Removed,
        ..ListQuery::default()
    };
    let (f, m, p) = timed(runs, || r.list_page(v, &trash, PageAt::Start, 120).unwrap());
    assert_eq!(p.items.len(), 120);
    println!(
        "site: trash (5,000) first page by removal: {} / {}",
        ms(f),
        ms(m)
    );
    let (f, m, b) = timed(runs, || {
        r.list_buckets(v, &trash, ListGranularity::Day).unwrap()
    });
    assert_eq!(b.total, 5000);
    println!("site: trash day groups by removal: {} / {}", ms(f), ms(m));
    let review = ListQuery {
        order: ListOrder::Left,
        in_icloud: Some(false),
        ..ListQuery::default()
    };
    let (f, m, _) = timed(runs, || {
        r.list_page(v, &review, PageAt::Start, 120).unwrap()
    });
    println!(
        "site: left iCloud, first page by departure: {} / {}",
        ms(f),
        ms(m)
    );
    let (f, m, _) = timed(runs, || {
        r.list_buckets(v, &review, ListGranularity::Day).unwrap()
    });
    println!("site: left iCloud, day groups: {} / {}", ms(f), ms(m));
    let _ = page;
}

fn r_grants_empty(w: &World) -> bool {
    w.cat
        .reader()
        .unwrap()
        .user_grants(w.root)
        .unwrap()
        .is_empty()
}

fn ms(d: Duration) -> String {
    format!("{:.2} ms", d.as_secs_f64() * 1000.0)
}

#[test]
#[ignore = "slow: builds a 100,000-asset catalog"]
fn hundred_thousand_assets() {
    let w = world();
    name_places(&w.cat, &["\u{53f0}\u{5317}\u{5e02}"]);
    let asset_raw = raw("CPLAsset", "NAME", 1500);
    let master_raw = raw("CPLMaster", "NAME", 1500);
    println!(
        "raw JSON per record: asset {} bytes, master {} bytes",
        asset_raw.len(),
        master_raw.len()
    );

    // Bulk load: assets and masters, then albums and memberships.
    let mut records = 0usize;
    let load = Instant::now();
    for (lib, prefix) in [(w.lib_a, "a"), (w.lib_b, "b")] {
        let mut changes = Vec::with_capacity(BATCH * 2);
        for i in 0..ASSETS_PER_ACCOUNT {
            changes.extend(generate(prefix, i, &asset_raw, &master_raw));
            if changes.len() >= BATCH * 2 {
                records += changes.len();
                apply_with(&w.cat, lib, &changes, Some("token"), None);
                changes.clear();
            }
        }
        records += changes.len();
        apply_with(&w.cat, lib, &changes, Some("token"), None);
    }
    let asset_load = load.elapsed();
    let album_load = Instant::now();
    let mut album_records = 0usize;
    for (lib, prefix) in [(w.lib_a, "a"), (w.lib_b, "b")] {
        let mut changes = Vec::new();
        for k in 0..ALBUMS_PER_ACCOUNT {
            changes.push(RecordChange::Album(AlbumRecord {
                record_name: format!("{prefix}-album-{k}"),
                name: Some(format!("Album {k}")),
                kind: Some(0),
                position: Some(i64::try_from(k).unwrap()),
                ..AlbumRecord::default()
            }));
        }
        // 30% of the assets are in an album.
        for i in (0..ASSETS_PER_ACCOUNT).filter(|i| i % 10 < 3) {
            let album = i % ALBUMS_PER_ACCOUNT;
            changes.push(RecordChange::Membership(MembershipRecord {
                record_name: format!("{prefix}{i:06}-IN-{prefix}-album-{album}"),
                album_record: format!("{prefix}-album-{album}"),
                asset_record: format!("{prefix}{i:06}"),
                position: Some(i64::try_from(i).unwrap()),
                is_key: i < ALBUMS_PER_ACCOUNT,
                ..MembershipRecord::default()
            }));
            if changes.len() >= BATCH * 2 {
                album_records += changes.len();
                apply(&w.cat, lib, &changes);
                changes.clear();
            }
        }
        album_records += changes.len();
        apply(&w.cat, lib, &changes);
    }
    let album_load = album_load.elapsed();
    let per_sec = |n: usize, d: Duration| f64::from(u32::try_from(n).unwrap()) / d.as_secs_f64();
    println!(
        "bulk upsert: {records} asset+master records in {:.1} s = {:.0} records/s",
        asset_load.as_secs_f64(),
        per_sec(records, asset_load)
    );
    println!(
        "bulk upsert: {album_records} album+membership records in {:.1} s = {:.0} records/s",
        album_load.as_secs_f64(),
        per_sec(album_records, album_load)
    );

    // An incremental pass over unchanged records (same change tags).
    let again = Instant::now();
    let mut changes = Vec::with_capacity(BATCH * 2);
    let mut unchanged = 0usize;
    for i in 0..ASSETS_PER_ACCOUNT {
        changes.extend(generate("a", i, &asset_raw, &master_raw));
        if changes.len() >= BATCH * 2 {
            unchanged += changes.len();
            apply(&w.cat, w.lib_a, &changes);
            changes.clear();
        }
    }
    let again = again.elapsed();
    println!(
        "unchanged re-sync: {unchanged} records in {:.1} s = {:.0} records/s",
        again.as_secs_f64(),
        per_sec(unchanged, again)
    );

    {
        let mut wr = w.cat.writer().unwrap();
        wr.optimize().unwrap();
        wr.checkpoint().unwrap();
    }
    let size = std::fs::metadata(w.cat.path().unwrap()).unwrap().len();
    println!(
        "database size: {:.1} MiB ({} bytes)",
        size as f64 / 1048576.0,
        size
    );
    for (name, bytes) in w
        .cat
        .reader()
        .unwrap()
        .storage_stats()
        .unwrap()
        .iter()
        .take(12)
    {
        println!("  {name}: {:.1} MiB", *bytes as f64 / 1048576.0);
    }

    // Downloads: claim and complete 5,000 files.
    let dl = Instant::now();
    let mut done = 0;
    while done < 5000 {
        let tasks = w
            .cat
            .writer()
            .unwrap()
            .claim_downloads(w.acc_a, 100, 60_000, T0)
            .unwrap();
        for t in tasks {
            w.cat
                .writer()
                .unwrap()
                .complete_download(
                    t.file,
                    &Downloaded {
                        local_path: "x",
                        size: 1,
                        sha256: &[0; 32],
                        checksum_ok: Some(true),
                        verified: true,
                    },
                    None,
                    T0,
                )
                .unwrap();
            done += 1;
        }
    }
    let dl = dl.elapsed();
    println!(
        "downloads: claim + complete {done} files (one transaction each) in {:.2} s = {:.0} files/s",
        dl.as_secs_f64(),
        per_sec(done, dl)
    );

    // Reads, through the scoped API.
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
    let both = viewer(&w.cat, w.alice);
    let one = viewer(&w.cat, w.bob);
    // The super administrator: every library, without a single grant.
    let root = viewer(&w.cat, w.root);
    assert!(r_grants_empty(&w));
    let r = w.cat.reader().unwrap();
    let runs = 25;
    let all = AssetFilter::default();
    for (label, v) in [
        ("2 accounts through a grant", &both),
        ("1 account", &one),
        ("all accounts as the super administrator, no grants", &root),
    ] {
        println!("-- viewer sees {label} (first run / median of {runs})");
        let (f, m, page) = timed(runs, || r.timeline(v, &all, None, 100).unwrap());
        println!("timeline first page (100): {} / {}", ms(f), ms(m));
        // A cursor 90% deep.
        let buckets = r.timeline_buckets(v, &all, Granularity::Month).unwrap();
        let total: i64 = buckets.iter().map(|b| b.count).sum();
        let mut seen = 0;
        let deep = buckets
            .iter()
            .find(|b| {
                seen += b.count;
                seen >= total * 9 / 10
            })
            .unwrap()
            .start;
        let (f, m, deep_page) = timed(runs, || r.timeline(v, &all, Some(deep), 100).unwrap());
        assert_eq!(deep_page.items.len(), 100);
        println!("timeline page 90% deep (100): {} / {}", ms(f), ms(m));
        let next = page.next.unwrap();
        let (f, m, _) = timed(runs, || r.timeline(v, &all, Some(next), 100).unwrap());
        println!("timeline second page (100): {} / {}", ms(f), ms(m));
        let (f, m, months) = timed(runs, || {
            r.timeline_buckets(v, &all, Granularity::Month).unwrap()
        });
        println!("month buckets ({}): {} / {}", months.len(), ms(f), ms(m));
        let (f, m, days) = timed(runs, || {
            r.timeline_buckets(v, &all, Granularity::Day).unwrap()
        });
        println!("day buckets ({}): {} / {}", days.len(), ms(f), ms(m));
        let (f, m, albums) = timed(runs, || r.albums(v, &Narrowing::default()).unwrap());
        println!(
            "album list with counts and covers ({}): {} / {}",
            albums.len(),
            ms(f),
            ms(m)
        );
        let album = albums[0].id;
        let (f, m, _) = timed(runs, || {
            r.album_assets(v, album, None, 100).unwrap().unwrap()
        });
        println!("album contents first page (100): {} / {}", ms(f), ms(m));
        let pano = AssetFilter {
            smart: Some(SmartAlbum::Panoramas),
            ..AssetFilter::default()
        };
        let (f, m, p) = timed(runs, || r.timeline(v, &pano, None, 100).unwrap());
        println!(
            "smart album, rare (panoramas, {} items): {} / {}",
            p.items.len(),
            ms(f),
            ms(m)
        );
        let favs = AssetFilter {
            smart: Some(SmartAlbum::Favorites),
            ..AssetFilter::default()
        };
        let (f, m, _) = timed(runs, || r.timeline(v, &favs, None, 100).unwrap());
        println!("smart album, favourites first page: {} / {}", ms(f), ms(m));
        let (f, m, _) = timed(runs, || r.counts(v, &Narrowing::default()).unwrap());
        println!("area and smart album counts: {} / {}", ms(f), ms(m));
        for (what, text) in [
            ("common word", "harbour"),
            ("rare word", "zeppelin"),
            ("prefix", "holi"),
            ("Han characters", "\u{53f0}\u{5317}"),
            ("two words", "sunset trip1"),
        ] {
            let q = SearchQuery {
                text: Some(text),
                ..SearchQuery::default()
            };
            let (f, m, hits) = timed(runs, || r.search(v, &q, None, 100).unwrap());
            println!(
                "search, {what} ({} on page 1): {} / {}",
                hits.items.len(),
                ms(f),
                ms(m)
            );
        }
        let id = page.items[0].id;
        let (f, m, _) = timed(runs, || r.asset(v, id).unwrap().unwrap());
        println!("single asset with everything: {} / {}", ms(f), ms(m));
        album_site(&r, v, runs);
    }
    drop(r);

    // The places of a catalog an earlier version made: every item with a
    // location named again, in the background's batches.
    let due = {
        let conn = rusqlite::Connection::open(w.dir.path().join("catalog.db")).unwrap();
        conn.execute_batch("UPDATE assets SET place_id = NULL, place_version = NULL")
            .unwrap();
        conn.query_row(
            "SELECT count(*) FROM assets WHERE latitude IS NOT NULL",
            [],
            |r| r.get::<_, i64>(0),
        )
        .unwrap()
    };
    let start = Instant::now();
    let (mut batches, mut slowest) = (0, Duration::ZERO);
    loop {
        let one = Instant::now();
        let f = w.cat.writer().unwrap().fill_places(FILL_BATCH).unwrap();
        slowest = slowest.max(one.elapsed());
        batches += 1;
        if !f.more {
            break;
        }
    }
    println!(
        "places: {due} items named again in {batches} batches of {FILL_BATCH}: {} (slowest batch {})",
        ms(start.elapsed()),
        ms(slowest)
    );

    // The vault: 30% of account A's photos leave iCloud (a third of them
    // with an album relation Apple drops), and stay.
    let leave = Instant::now();
    let mut changes = Vec::new();
    let mut left = 0usize;
    for i in (0..ASSETS_PER_ACCOUNT).filter(|i| (2..5).contains(&(i % 10))) {
        changes.push(RecordChange::Gone {
            record_name: format!("a{i:06}"),
        });
        if i % 10 == 2 {
            let album = i % ALBUMS_PER_ACCOUNT;
            changes.push(RecordChange::Gone {
                record_name: format!("a{i:06}-IN-a-album-{album}"),
            });
        }
        left += 1;
        if changes.len() >= BATCH * 2 {
            apply(&w.cat, w.lib_a, &changes);
            changes.clear();
        }
    }
    apply(&w.cat, w.lib_a, &changes);
    let leave = leave.elapsed();
    println!(
        "{left} photos leave iCloud: {:.1} s = {:.0} photos/s",
        leave.as_secs_f64(),
        per_sec(left, leave)
    );
    let settle = Instant::now();
    let (relations, albums) = w
        .cat
        .writer()
        .unwrap()
        .settle_relations(w.lib_a, T0)
        .unwrap();
    println!(
        "end of run, dropped relations judged: {relations} removed, {albums} albums in {} ms",
        settle.elapsed().as_millis()
    );
    assert_eq!(relations, 0, "the photos left iCloud: their relations stay");
    let r = w.cat.reader().unwrap();
    for (label, v) in [("2 accounts", &both), ("super administrator", &root)] {
        println!("-- vault views, viewer sees {label}");
        let (f, m, page) = timed(runs, || r.timeline(v, &all, None, 100).unwrap());
        assert_eq!(page.items.len(), 100);
        println!("timeline first page (100): {} / {}", ms(f), ms(m));
        let only = AssetFilter {
            in_icloud: Some(false),
            ..AssetFilter::default()
        };
        let (f, m, p) = timed(runs, || r.timeline(v, &only, None, 100).unwrap());
        assert_eq!(p.items.len(), 100);
        println!("only in the vault, first page (100): {} / {}", ms(f), ms(m));
        let now = T0 + 86_400_000;
        let (f, m, p) = timed(runs, || r.left_icloud(v, 30, None, 100, now).unwrap());
        assert_eq!(p.items.len(), 100);
        println!(
            "left iCloud in 30 days, first page (100): {} / {}",
            ms(f),
            ms(m)
        );
        let (f, m, figures) = timed(runs, || r.vault_only(v).unwrap());
        let items: i64 = figures.iter().map(|o| o.items).sum();
        assert_eq!(items, i64::try_from(left).unwrap());
        println!(
            "photos only in the vault, per account ({items}): {} / {}",
            ms(f),
            ms(m)
        );
        let (f, m, _) = timed(runs, || r.counts(v, &Narrowing::default()).unwrap());
        println!("area counts: {} / {}", ms(f), ms(m));
    }
    drop(r);
    trash_and_review(&w, &both, runs);
}

#[test]
#[ignore = "slow: upgrades a catalog of 100,000 notifications"]
fn hundred_thousand_notifications_upgraded() {
    use icv_catalog::migrations::{MIGRATIONS, migrate};
    const N: i64 = 100_000;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("icloud-vault.db");
    let mut conn = rusqlite::Connection::open(&path).unwrap();
    conn.pragma_update(None, "journal_mode", "WAL").unwrap();
    conn.pragma_update(None, "foreign_keys", true).unwrap();
    let rebuild = MIGRATIONS
        .iter()
        .position(|m| m.name == "notification_ids")
        .unwrap();
    migrate(&mut conn, &MIGRATIONS[..rebuild], None).unwrap();
    // Two people told of an account's problems, each notice sent through a
    // channel; a third of them read.
    conn.execute_batch(&format!(
        "BEGIN;
         INSERT INTO users (id, username, display_name, role, created_at, updated_at)
         VALUES (1, 'root', 'Root', 'super_admin', 0, 0), (2, 'ann', 'Ann', 'user', 0, 0);
         INSERT INTO accounts (id, display_name, apple_id, backup_dir, layout_template,
             created_at, updated_at)
         VALUES (1, 'A', 'a@example.invalid', '/a', '{{yyyy}}/{{filename}}', 0, 0);
         INSERT INTO notification_channels (id, kind, name, config, key_id, created_at,
             updated_at)
         VALUES (1, 'ntfy', 'Phones', zeroblob(200), 'k1', 0, 0);
         WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < {N})
         INSERT INTO notifications (id, user_id, kind, severity, account_id, payload,
             created_at, read_at)
         SELECT i, 1 + i % 2, 'account.needs_reauth', 'error', 1,
                json_object('title', '{{account}} needs sign-in',
                            'body', 'Apple''s sign-in expired and syncing is paused. '
                                    || 'The code will go to {{owner}}''s trusted devices.',
                            'args', json_object('account', 'A', 'owner', 'ann', 'run', i)),
                {T0} + i * 60000, CASE WHEN i % 3 = 0 THEN {T0} + i * 60000 + 1000 END
         FROM n;
         INSERT INTO notification_deliveries (notification_id, channel_id, user_id, status,
             created_at)
         SELECT id, 1, user_id, 'sent', created_at FROM notifications;
         INSERT INTO server_state (key, value, updated_at)
         VALUES ('notify.cursor', '{N}', 0);
         COMMIT;"
    ))
    .unwrap();
    conn.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()))
        .unwrap();
    let size = std::fs::metadata(&path).unwrap().len();
    let start = Instant::now();
    migrate(&mut conn, MIGRATIONS, None).unwrap();
    let took = start.elapsed();
    println!(
        "upgrade: {N} notifications built again and their {N} deliveries checked \
         ({:.1} MB) in {}",
        f64::from(u32::try_from(size).unwrap()) / 1e6,
        ms(took)
    );
    let count = |sql: &str| -> i64 { conn.query_row(sql, [], |r| r.get(0)).unwrap() };
    assert_eq!(count("SELECT count(*) FROM notifications"), N);
    assert_eq!(count("SELECT count(*) FROM notification_deliveries"), N);
    conn.execute(
        "INSERT INTO notifications (user_id, kind, created_at) VALUES (1, 'x', 0)",
        [],
    )
    .unwrap();
    assert_eq!(conn.last_insert_rowid(), N + 1);
}
