//! The album site's lists against a naive model: random libraries, items
//! and queries, checked for every order (capture, removal, departure from
//! iCloud, an album's own), both directions, pages around items with their
//! exact position, and day and month groups that agree with the pages.

mod common;

use std::collections::HashMap;

use common::*;
use icv_catalog::*;
use rusqlite::Connection;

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

    fn chance(&mut self, percent: u64) -> bool {
        self.next() % 100 < percent
    }
}

/// An asset as the model sees it.
#[derive(Debug, Clone)]
struct Row {
    id: i64,
    library: i64,
    account: i64,
    area: i64,
    hidden: bool,
    sort_key: i64,
    trashed_at: Option<i64>,
    left_at: Option<i64>,
    kind: i64,
    flags: i64,
    favorite: bool,
    in_icloud: bool,
    located: bool,
    place: Option<String>,
}

struct Fixture {
    w: World,
    shared: LibraryId,
    rows: Vec<Row>,
    /// Album id → its members' asset ids, in the album's order.
    albums: Vec<(AlbumId, Vec<i64>)>,
    gone_album: AlbumId,
}

const PLACES: [&str; 4] = ["Lisbon", "Porto", "50% Bay_side", "\u{53f0}\u{5317}"];

fn build(seed: u64, n: usize) -> Fixture {
    let w = world();
    share_with_root(&w);
    name_places(&w.cat, &PLACES);
    let shared = library(&w.cat, w.acc_a, "SharedSync-0001", LibraryKind::Shared);
    let mut g = Lcg(seed);
    let libs = [(w.lib_a, "a"), (w.lib_b, "b"), (shared, "s")];
    let mut by_lib: HashMap<LibraryId, Vec<RecordChange>> = HashMap::new();
    for i in 0..n {
        let (lib, prefix) = libs[usize::try_from(g.below(3)).unwrap()];
        let name = format!("{prefix}{i:05}");
        // Few distinct times: ties within and across libraries, and days
        // before 1970.
        let taken = if g.chance(5) {
            -DAY * 400 + g.below(10) * HOUR
        } else {
            T0 - g.below(40) * DAY / 3 - g.below(4) * HOUR
        };
        let mut a = asset(&name, taken);
        a.tz_offset = Some([0, 8 * 3600, -5 * 3600][usize::try_from(g.below(3)).unwrap()]);
        a.favorite = g.chance(20);
        a.hidden = g.chance(10);
        a.media_kind = if g.chance(25) {
            MediaKind::Video
        } else {
            MediaKind::Photo
        };
        a.flags = MediaFlags(g.below(8) & 0b111);
        // At one of the places, or at a location with no place.
        if g.chance(40) {
            a.location = Some(place_at(usize::try_from(g.below(4)).unwrap()));
        } else if g.chance(30) {
            a.location = Some(Location {
                latitude: 38.7,
                longitude: -9.1,
                altitude: None,
            });
        }
        if g.chance(15) {
            a.title = Some(format!("harbour walk {}", g.below(3)));
        }
        let entry = by_lib.entry(lib).or_default();
        entry.push(RecordChange::Asset(Box::new(a)));
        entry.push(RecordChange::Master(Box::new(master(
            &name,
            &format!("IMG_{i:05}.HEIC"),
        ))));
    }
    for (lib, changes) in &by_lib {
        apply(&w.cat, *lib, changes);
    }
    let path = w.cat.path().unwrap().to_path_buf();
    let conn = Connection::open(&path).unwrap();
    // Some items go to the vault's trash, some leave iCloud.
    let ids: Vec<i64> = conn
        .prepare("SELECT id FROM assets ORDER BY id")
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap();
    for id in &ids {
        if g.chance(25) {
            conn.execute(
                "UPDATE assets SET icloud_state = 2, left_icloud_at = ?2 WHERE id = ?1",
                rusqlite::params![id, T0 + g.below(30) * HOUR * 7],
            )
            .unwrap();
        }
        if g.chance(20) {
            let by = if g.chance(50) {
                Some(w.alice.get())
            } else {
                None
            };
            conn.execute(
                "UPDATE assets SET area = 2, trashed_at = ?2, trashed_by = ?3,
                     trash_reason = 'removed' WHERE id = ?1",
                rusqlite::params![id, T0 + g.below(20) * HOUR * 5, by],
            )
            .unwrap();
        }
    }
    // Albums in library A: one kept in iCloud's order, one deleted in
    // iCloud that still holds what the vault kept.
    let mut changes = Vec::new();
    for k in 0..2 {
        changes.push(RecordChange::Album(AlbumRecord {
            record_name: format!("album-{k}"),
            name: Some(format!("Album {k}")),
            kind: Some(0),
            position: Some(k),
            ..AlbumRecord::default()
        }));
    }
    let records: Vec<String> = conn
        .prepare("SELECT record_name FROM assets WHERE library_id = ?1 ORDER BY id")
        .unwrap()
        .query_map([w.lib_a.get()], |r| r.get(0))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap();
    for (j, record) in records.iter().enumerate() {
        if g.chance(60) {
            let k = g.below(2);
            changes.push(RecordChange::Membership(MembershipRecord {
                record_name: format!("{record}-IN-album-{k}"),
                album_record: format!("album-{k}"),
                asset_record: record.clone(),
                // Hand-arranged: positions unrelated to the dates, with ties.
                position: Some(g.below(50)),
                is_key: j == 0,
                ..MembershipRecord::default()
            }));
        }
    }
    apply(&w.cat, w.lib_a, &changes);
    conn.execute(
        "UPDATE albums SET icloud_state = 2 WHERE record_name = 'album-1'",
        [],
    )
    .unwrap();
    let rows: Vec<Row> = conn
        .prepare(
            "SELECT id, library_id, account_id, area, hidden, sort_key, trashed_at, left_icloud_at,
                    media_kind, flags, favorite, icloud_state, latitude IS NOT NULL,
                    (SELECT short_en FROM places p WHERE p.id = a.place_id)
             FROM assets a",
        )
        .unwrap()
        .query_map([], |r| {
            Ok(Row {
                id: r.get(0)?,
                library: r.get(1)?,
                account: r.get(2)?,
                area: r.get(3)?,
                hidden: r.get(4)?,
                sort_key: r.get(5)?,
                trashed_at: r.get(6)?,
                left_at: r.get(7)?,
                kind: r.get(8)?,
                flags: r.get(9)?,
                favorite: r.get(10)?,
                in_icloud: r.get::<_, i64>(11)? == 0,
                located: r.get(12)?,
                place: r.get(13)?,
            })
        })
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap();
    let mut albums = Vec::new();
    let mut gone_album = None;
    for k in 0..2 {
        let id: AlbumId = conn
            .query_row(
                "SELECT id FROM albums WHERE record_name = ?1",
                [format!("album-{k}")],
                |r| r.get::<_, i64>(0),
            )
            .map(AlbumId::new)
            .unwrap();
        let members: Vec<i64> = conn
            .prepare(
                "SELECT a.id FROM album_members m
                 JOIN assets a ON a.library_id = m.library_id AND a.record_name = m.asset_record
                 WHERE m.album_record = ?1 AND a.area = 0
                 ORDER BY coalesce(m.position, 0), m.id",
            )
            .unwrap()
            .query_map([format!("album-{k}")], |r| r.get(0))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap();
        if k == 1 {
            gone_album = Some(id);
        }
        albums.push((id, members));
    }
    Fixture {
        w,
        shared,
        rows,
        albums,
        gone_album: gone_album.unwrap(),
    }
}

/// The server's local day of a UTC time, as SQLite's `localtime` sees it.
fn local_day(conn: &Connection, ms: i64) -> String {
    conn.query_row(
        "SELECT date(?1 / 1000, 'unixepoch', 'localtime')",
        [ms],
        |r| r.get(0),
    )
    .unwrap()
}

/// What the model says a query lists, in list order.
fn expected(
    f: &Fixture,
    conn: &Connection,
    q: &ListQuery<'_>,
    visible: &[i64],
    hidden_ok: bool,
) -> Vec<i64> {
    if let (Some(album), ListOrder::Album) = (q.album, q.order) {
        let members = &f.albums.iter().find(|(a, _)| *a == album).unwrap().1;
        return members
            .iter()
            .filter(|id| {
                let r = f.rows.iter().find(|r| r.id == **id).unwrap();
                visible.contains(&r.account)
                    && q.accounts
                        .is_none_or(|a| a.iter().any(|x| x.get() == r.account))
                    && matches(f, conn, q, r, hidden_ok)
            })
            .copied()
            .collect();
    }
    let mut out: Vec<&Row> = f
        .rows
        .iter()
        .filter(|r| visible.contains(&r.account))
        .filter(|r| {
            q.accounts
                .is_none_or(|a| a.iter().any(|x| x.get() == r.account))
        })
        .filter(|r| q.library.is_none_or(|l| l.get() == r.library))
        .filter(|r| matches(f, conn, q, r, hidden_ok))
        .collect();
    let key = |r: &Row| match q.order {
        ListOrder::Removed => r.trashed_at.unwrap(),
        ListOrder::Left => r.left_at.unwrap(),
        _ => r.sort_key,
    };
    out.sort_by_key(|r| std::cmp::Reverse((key(r), r.id)));
    out.into_iter().map(|r| r.id).collect()
}

fn matches(f: &Fixture, conn: &Connection, q: &ListQuery<'_>, r: &Row, hidden_ok: bool) -> bool {
    let area = if q.album.is_some() {
        Area::Library
    } else {
        q.area
    };
    if r.area != area.code() || (r.hidden && !hidden_ok) {
        return false;
    }
    match q.order {
        ListOrder::Removed if r.trashed_at.is_none() => return false,
        ListOrder::Left if r.left_at.is_none() => return false,
        _ => {}
    }
    if let Some(album) = q.album
        && q.order != ListOrder::Album
        && !f
            .albums
            .iter()
            .find(|(a, _)| *a == album)
            .unwrap()
            .1
            .contains(&r.id)
    {
        return false;
    }
    let day_of = |r: &Row| -> String {
        match q.order {
            ListOrder::Removed => local_day(conn, r.trashed_at.unwrap()),
            ListOrder::Left => local_day(conn, r.left_at.unwrap()),
            _ => time::Day::of_local_ms(r.sort_key).to_string(),
        }
    };
    if let Some(from) = q.from
        && day_of(r) < from.to_string()
    {
        return false;
    }
    if let Some(until) = q.until
        && day_of(r) >= until.to_string()
    {
        return false;
    }
    q.kind.is_none_or(|k| k.code() == r.kind)
        && q.flag.is_none_or(|fl| r.flags & fl.0 != 0)
        && q.favorite.is_none_or(|v| v == r.favorite)
        && q.in_icloud.is_none_or(|v| v == r.in_icloud)
        && q.has_location.is_none_or(|v| v == r.located)
        && q.place.is_none_or(|p| {
            r.place
                .as_deref()
                .is_some_and(|x| x.to_lowercase().contains(&p.to_lowercase()))
        })
        && q.media.is_none_or(|m| {
            !(m.photo || m.video || m.live || m.screenshot)
                || (m.photo && r.kind != 2)
                || (m.video && r.kind == 2)
                || (m.live && r.flags & 1 != 0)
                || (m.screenshot && r.flags & 2 != 0)
        })
}

fn walk_forward(r: &Reader<'_>, v: &Viewer, q: &ListQuery<'_>, limit: usize) -> Vec<i64> {
    let mut out = Vec::new();
    let mut at = PageAt::Start;
    let mut first = true;
    loop {
        let p = r.list_page(v, q, at, limit).unwrap();
        if first {
            assert!(p.prev.is_none(), "the first page has nothing before it");
            first = false;
        } else {
            assert_eq!(p.prev.is_some(), !p.items.is_empty(), "{q:?}");
        }
        assert!(p.items.len() <= limit);
        out.extend(p.items.iter().map(|i| i.summary.id.get()));
        match p.next {
            Some(c) => {
                assert_eq!(
                    p.items.len(),
                    limit,
                    "a page short of its limit says it is the last"
                );
                at = PageAt::After(c);
            }
            None => break,
        }
    }
    out
}

fn walk_backward(
    r: &Reader<'_>,
    v: &Viewer,
    q: &ListQuery<'_>,
    end: Cursor,
    limit: usize,
) -> Vec<i64> {
    let mut chunks = Vec::new();
    let mut at = PageAt::Before(end);
    loop {
        let p = r.list_page(v, q, at, limit).unwrap();
        assert!(p.items.len() <= limit);
        if at == PageAt::Before(end) {
            assert!(p.next.is_none(), "nothing lies beyond the end");
        } else {
            assert!(p.next.is_some(), "the page before another has a next one");
        }
        chunks.push(
            p.items
                .iter()
                .map(|i| i.summary.id.get())
                .collect::<Vec<_>>(),
        );
        match p.prev {
            Some(c) => at = PageAt::Before(c),
            None => break,
        }
    }
    chunks.into_iter().rev().flatten().collect()
}

fn random_query<'a>(
    g: &mut Lcg,
    f: &Fixture,
    accounts: &'a [AccountId],
    hidden_ok: bool,
) -> ListQuery<'a> {
    let mut q = ListQuery::default();
    match g.below(6) {
        0 => {
            q.area = Area::Trash;
            q.order = if g.chance(70) {
                ListOrder::Removed
            } else {
                ListOrder::Taken
            };
        }
        1 => {
            q.order = ListOrder::Left;
            q.in_icloud = Some(false);
        }
        2 if hidden_ok => q.area = Area::Hidden,
        3 => {
            q.album = Some(f.albums[usize::try_from(g.below(2)).unwrap()].0);
            q.order = if g.chance(70) {
                ListOrder::Album
            } else {
                ListOrder::Taken
            };
        }
        4 => q.library = Some(f.shared),
        _ => {}
    }
    if g.chance(30) {
        q.accounts = Some(&accounts[..usize::try_from(g.below(2)).unwrap() + 1]);
    }
    if g.chance(20) {
        q.kind = Some(if g.chance(50) {
            MediaKind::Video
        } else {
            MediaKind::Photo
        });
    }
    if g.chance(15) {
        q.flag = Some(MediaFlags(1 << g.below(3)));
    }
    if g.chance(15) {
        q.favorite = Some(g.chance(50));
    }
    if g.chance(15) && q.order != ListOrder::Left {
        q.in_icloud = Some(g.chance(50));
    }
    if g.chance(15) {
        q.has_location = Some(g.chance(50));
    }
    if g.chance(15) {
        q.place = Some(["bay_", "LIS", "%", "\u{5317}"][usize::try_from(g.below(4)).unwrap()]);
    }
    if g.chance(15) {
        q.media = Some(MediaTypes {
            photo: g.chance(40),
            video: g.chance(40),
            live: g.chance(40),
            screenshot: g.chance(40),
        });
    }
    if g.chance(20) {
        // A window of days around the data.
        let from = time::Day::of_local_ms(T0 - g.below(12) * DAY);
        q.from = Some(from);
        if g.chance(50) {
            q.until = Some(time::Day::from_number(from.number() + 1 + g.below(6)));
        }
    }
    q
}

#[test]
fn every_order_and_direction_agrees_with_the_model() {
    let f = build(0x5eed, 700);
    let path = f.w.cat.path().unwrap().to_path_buf();
    let conn = Connection::open(&path).unwrap();
    let alice = viewer(&f.w.cat, f.w.alice);
    let alice_hidden = session_viewer(&f.w.cat, f.w.alice, b"alice-session", true);
    let root = viewer(&f.w.cat, f.w.root);
    let r = f.w.cat.reader().unwrap();
    let mut g = Lcg(42);
    let accounts = [f.w.acc_a, f.w.acc_b];
    let cases: [(&Viewer, Vec<i64>, bool); 3] = [
        (&alice, vec![f.w.acc_a.get()], false),
        (&alice_hidden, vec![f.w.acc_a.get()], true),
        (&root, vec![f.w.acc_a.get(), f.w.acc_b.get()], false),
    ];
    let mut checked = 0;
    let mut nonempty = 0;
    for round in 0..120 {
        let (v, visible, hidden_ok) = &cases[round % 3];
        let q = random_query(&mut g, &f, &accounts, *hidden_ok);
        // An album of an account the viewer does not see is not found.
        if q.album.is_some() && !visible.contains(&f.w.acc_a.get()) {
            continue;
        }
        let want = expected(&f, &conn, &q, visible, *hidden_ok);
        let limit = usize::try_from(g.below(9) + 1).unwrap();
        let got = walk_forward(&r, v, &q, limit);
        assert_eq!(got, want, "forward, {q:?}, limit {limit}");
        // Backwards from beyond the end.
        let end = if q.order == ListOrder::Album && q.album.is_some() {
            Cursor::decode(&format!("{}.{}", i64::MAX, i64::MAX)).unwrap()
        } else {
            Cursor::decode(&format!("{}.{}", i64::MIN, i64::MIN)).unwrap()
        };
        let back = walk_backward(&r, v, &q, end, limit);
        assert_eq!(back, want, "backward, {q:?}, limit {limit}");
        // Groups: counts add up, and each group's start pages from its
        // first item; before it lie the items of the newer groups.
        for gran in [
            ListGranularity::Day,
            ListGranularity::Month,
            ListGranularity::None,
        ] {
            let b = r.list_buckets(v, &q, gran).unwrap();
            assert_eq!(
                b.total,
                i64::try_from(want.len()).unwrap(),
                "{q:?} {gran:?}"
            );
            assert_eq!(b.buckets.iter().map(|x| x.count).sum::<i64>(), b.total);
            let mut index = 0usize;
            for bucket in &b.buckets {
                let page = r.list_page(v, &q, PageAt::After(bucket.start), 3).unwrap();
                assert_eq!(
                    page.items.first().map(|i| i.summary.id.get()),
                    want.get(index).copied(),
                    "{q:?} {gran:?} bucket {}",
                    bucket.key
                );
                let before = r.list_page(v, &q, PageAt::Before(bucket.start), 2).unwrap();
                assert_eq!(
                    before.items.last().map(|i| i.summary.id.get()),
                    index.checked_sub(1).map(|i| want[i]),
                    "{q:?} {gran:?} before bucket {}",
                    bucket.key
                );
                index += usize::try_from(bucket.count).unwrap();
            }
        }
        // Around items: the page holds the item, says where it starts, and
        // has a previous or next page exactly when there is more.
        for _ in 0..4 {
            if want.is_empty() {
                break;
            }
            let i = usize::try_from(g.below(want.len() as u64)).unwrap();
            let limit = usize::try_from(g.below(7) + 1).unwrap();
            let p = r
                .list_page(v, &q, PageAt::Around(AssetId::new(want[i])), limit)
                .unwrap();
            let ids: Vec<i64> = p.items.iter().map(|x| x.summary.id.get()).collect();
            let off = usize::try_from(p.offset.unwrap()).unwrap();
            assert_eq!(ids, want[off..off + ids.len()], "{q:?} around {i}");
            assert!(ids.contains(&want[i]));
            assert_eq!(p.prev.is_some(), off > 0, "{q:?} around {i}");
            assert_eq!(
                p.next.is_some(),
                off + ids.len() < want.len(),
                "{q:?} around {i}"
            );
            if let Some(c) = p.next {
                let more = r.list_page(v, &q, PageAt::After(c), 1).unwrap();
                assert_eq!(more.items[0].summary.id.get(), want[off + ids.len()]);
            }
        }
        // An item the list does not hold.
        if let Some(outside) = f.rows.iter().find(|x| !want.contains(&x.id)) {
            assert!(matches!(
                r.list_page(v, &q, PageAt::Around(AssetId::new(outside.id)), 5),
                Err(Error::NotFound(_))
            ));
        }
        checked += 1;
        if !want.is_empty() {
            nonempty += 1;
        }
    }
    assert!(checked > 80 && nonempty > 50, "{checked} {nonempty}");
}

#[test]
fn facets_count_the_list_without_its_media_types() {
    let f = build(7, 300);
    let path = f.w.cat.path().unwrap().to_path_buf();
    let conn = Connection::open(&path).unwrap();
    let root = viewer(&f.w.cat, f.w.root);
    let r = f.w.cat.reader().unwrap();
    let visible = vec![f.w.acc_a.get(), f.w.acc_b.get()];
    let q = ListQuery {
        favorite: Some(false),
        media: Some(MediaTypes {
            video: true,
            ..MediaTypes::default()
        }),
        ..ListQuery::default()
    };
    let facets = r.list_facets(&root, &q).unwrap();
    let all = ListQuery {
        media: None,
        ..q.clone()
    };
    let rows: Vec<Row> = expected(&f, &conn, &all, &visible, false)
        .into_iter()
        .map(|id| f.rows.iter().find(|x| x.id == id).unwrap().clone())
        .collect();
    assert_eq!(facets.total, i64::try_from(rows.len()).unwrap());
    let count =
        |p: &dyn Fn(&Row) -> bool| i64::try_from(rows.iter().filter(|x| p(x)).count()).unwrap();
    assert_eq!(facets.video, count(&|x| x.kind == 2));
    assert_eq!(facets.photo, count(&|x| x.kind != 2));
    assert_eq!(facets.live, count(&|x| x.flags & 1 != 0));
    assert_eq!(facets.screenshot, count(&|x| x.flags & 2 != 0));
    // The list itself keeps its media types.
    let videos = r
        .list_buckets(&root, &q, ListGranularity::None)
        .unwrap()
        .total;
    assert_eq!(videos, facets.video);
}

#[test]
fn albums_and_libraries_outside_the_scope_are_not_found() {
    let f = build(11, 200);
    let bob = viewer(&f.w.cat, f.w.bob);
    let alice = viewer(&f.w.cat, f.w.alice);
    let r = f.w.cat.reader().unwrap();
    for q in [
        ListQuery {
            album: Some(f.albums[0].0),
            ..ListQuery::default()
        },
        ListQuery {
            album: Some(f.albums[0].0),
            order: ListOrder::Album,
            ..ListQuery::default()
        },
        ListQuery {
            library: Some(f.shared),
            ..ListQuery::default()
        },
        ListQuery {
            album: Some(AlbumId::new(999_999)),
            ..ListQuery::default()
        },
    ] {
        assert!(
            matches!(
                r.list_page(&bob, &q, PageAt::Start, 10),
                Err(Error::NotFound(_))
            ),
            "{q:?}"
        );
        assert!(matches!(
            r.list_buckets(&bob, &q, ListGranularity::Day),
            Err(Error::NotFound(_))
        ));
        assert!(matches!(r.list_facets(&bob, &q), Err(Error::NotFound(_))));
    }
    // The album deleted in iCloud still lists what the vault kept of it.
    let gone = ListQuery {
        album: Some(f.gone_album),
        order: ListOrder::Album,
        ..ListQuery::default()
    };
    let members = &f.albums.iter().find(|(a, _)| *a == f.gone_album).unwrap().1;
    assert!(!members.is_empty());
    let got: Vec<i64> = r
        .list_page(&alice, &gone, PageAt::Start, 500)
        .unwrap()
        .items
        .iter()
        .map(|i| i.summary.id.get())
        .collect();
    let hidden: Vec<i64> = f.rows.iter().filter(|x| x.hidden).map(|x| x.id).collect();
    let want: Vec<i64> = members
        .iter()
        .filter(|id| !hidden.contains(id))
        .copied()
        .collect();
    assert_eq!(got, want);
    // Accounts the viewer does not see match nothing (no error).
    let other = [f.w.acc_b];
    let q = ListQuery {
        accounts: Some(&other),
        ..ListQuery::default()
    };
    assert!(
        r.list_page(&alice, &q, PageAt::Start, 10)
            .unwrap()
            .items
            .is_empty()
    );
    // The hidden area is locked without a confirmed password.
    let q = ListQuery {
        area: Area::Hidden,
        ..ListQuery::default()
    };
    assert!(matches!(
        r.list_page(&alice, &q, PageAt::Start, 10),
        Err(Error::HiddenLocked)
    ));
}

#[test]
fn trash_items_say_who_removed_them_and_when_they_go() {
    let f = build(3, 200);
    let root = viewer(&f.w.cat, f.w.root);
    let r = f.w.cat.reader().unwrap();
    let q = ListQuery {
        area: Area::Trash,
        order: ListOrder::Removed,
        ..ListQuery::default()
    };
    let page = r.list_page(&root, &q, PageAt::Start, 500).unwrap();
    assert!(!page.items.is_empty());
    for item in &page.items {
        let row = f
            .rows
            .iter()
            .find(|x| x.id == item.summary.id.get())
            .unwrap();
        assert_eq!(item.trashed_at, row.trashed_at);
        assert_eq!(item.purge_at, row.trashed_at.map(|t| t + 30 * DAY));
        assert_eq!(item.left_icloud_at, row.left_at);
    }
    assert!(page.items.iter().any(|i| i.trashed_by == Some(f.w.alice)));
    assert!(page.items.iter().any(|i| i.trashed_by.is_none()));
    // Outside the trash, nothing of it shows.
    let lib = r
        .list_page(&root, &ListQuery::default(), PageAt::Start, 500)
        .unwrap();
    assert!(
        lib.items
            .iter()
            .all(|i| i.trashed_at.is_none() && i.purge_at.is_none())
    );
}

#[test]
fn day_groups_of_the_capture_order_name_the_most_common_place() {
    let f = build(5, 400);
    let root = viewer(&f.w.cat, f.w.root);
    let r = f.w.cat.reader().unwrap();
    let b = r
        .list_buckets(&root, &ListQuery::default(), ListGranularity::Day)
        .unwrap();
    let mut seen = 0;
    for bucket in &b.buckets {
        let mut counts: HashMap<&str, i64> = HashMap::new();
        for row in f.rows.iter().filter(|x| {
            x.area == 0 && !x.hidden && time::Day::of_local_ms(x.sort_key).to_string() == bucket.key
        }) {
            if let Some(p) = &row.place {
                *counts.entry(p.as_str()).or_default() += 1;
            }
        }
        let best = counts
            .iter()
            .max_by(|a, b| a.1.cmp(b.1).then(b.0.cmp(a.0)))
            .map(|(p, _)| (*p).to_owned());
        assert_eq!(
            bucket.place.as_ref().map(|p| p.short.en.clone()),
            best,
            "{}",
            bucket.key
        );
        if best.is_some() {
            seen += 1;
        }
    }
    assert!(seen > 3);
}
