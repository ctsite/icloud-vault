//! Place names from coordinates: named as a sync writes items, again when
//! their coordinates change, in batches for the items an earlier version
//! left without, and again with a new version of the place data; found by
//! the search, the place filter and the suggestions in both languages.

mod common;

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use common::*;
use icv_catalog::*;
use rusqlite::Connection;

/// Taipei City's Xinyi District at `place_at(0)` and Kyoto at
/// `place_at(1)`, with their Chinese names; `version` and a count of the
/// lookups.
struct Places {
    version: i64,
    lookups: AtomicUsize,
    /// A version that names `place_at(0)` with another key.
    renamed: bool,
}

fn name(en: &str, zh: &str) -> Option<PlaceName> {
    Some(PlaceName {
        en: en.into(),
        zh_hant: Some(zh.into()),
    })
}

impl PlaceResolver for Places {
    fn version(&self) -> i64 {
        self.version
    }

    fn resolve(&self, latitude: f64, longitude: f64) -> Option<PlaceInput> {
        self.lookups.fetch_add(1, Ordering::SeqCst);
        if longitude != 0.0 {
            return None;
        }
        if latitude == 0.0 {
            Some(PlaceInput {
                key: if self.renamed { "L7" } else { "L1" }.into(),
                country_code: "TW".into(),
                country: name("Taiwan", "\u{81fa}\u{7063}")?,
                region: name("Taipei City", "\u{81fa}\u{5317}\u{5e02}"),
                locality: name("Xinyi District", "\u{4fe1}\u{7fa9}\u{5340}"),
                aliases: vec!["Xinyi".into()],
            })
        } else if latitude == 1.0 {
            Some(PlaceInput {
                key: "L2".into(),
                country_code: "JP".into(),
                country: name("Japan", "\u{65e5}\u{672c}")?,
                region: name("Kyoto", "\u{4eac}\u{90fd}\u{5e9c}"),
                locality: name("Kyoto", "\u{4eac}\u{90fd}\u{5e02}"),
                aliases: vec!["Ky\u{14d}to Shi".into()],
            })
        } else {
            None
        }
    }
}

fn places(version: i64) -> Arc<Places> {
    Arc::new(Places {
        version,
        lookups: AtomicUsize::new(0),
        renamed: false,
    })
}

fn at(name: &str, taken_at: i64, place: Option<usize>, tag: &str) -> Vec<RecordChange> {
    let mut changes = pair(name, taken_at, &format!("IMG_{name}.HEIC"));
    if let RecordChange::Asset(a) = &mut changes[0] {
        a.change_tag = Some(tag.into());
        a.location = place.map(place_at);
    }
    changes
}

fn sql(w: &World) -> Connection {
    Connection::open(w.dir.path().join("catalog.db")).unwrap()
}

fn events(w: &World) -> i64 {
    sql(w)
        .query_row("SELECT count(*) FROM events", [], |r| r.get(0))
        .unwrap()
}

fn place_of(w: &World, v: &Viewer, id: AssetId) -> Option<PlaceLabel> {
    w.cat.reader().unwrap().asset(v, id).unwrap().unwrap().place
}

#[test]
fn a_sync_names_new_items_and_both_languages_find_them() {
    let w = world();
    w.cat.set_place_resolver(places(1));
    let v = viewer(&w.cat, w.alice);
    let mut changes = at("x", T0, Some(0), "t1");
    changes.extend(at("y", T0 - DAY, None, "t1"));
    changes.extend(at("z", T0 - 2 * DAY, Some(9), "t1"));
    apply(&w.cat, w.lib_a, &changes);
    let x = asset_id(&w.cat, &v, Area::Library, "x").unwrap();
    let y = asset_id(&w.cat, &v, Area::Library, "y").unwrap();
    let z = asset_id(&w.cat, &v, Area::Library, "z").unwrap();
    let p = place_of(&w, &v, x).unwrap();
    assert_eq!(p.short.en, "Xinyi District, Taipei City");
    assert_eq!(
        p.short.zh_hant.as_deref(),
        Some("\u{81fa}\u{5317}\u{5e02}\u{4fe1}\u{7fa9}\u{5340}")
    );
    assert_eq!(p.full.en, "Xinyi District, Taipei City, Taiwan");
    assert_eq!(p.country, "TW");
    // No location, and a location with no place near.
    assert_eq!(place_of(&w, &v, y), None);
    assert_eq!(place_of(&w, &v, z), None);
    let versions: Vec<Option<i64>> = sql(&w)
        .prepare("SELECT place_version FROM assets ORDER BY record_name")
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap();
    assert_eq!(versions, [Some(1), None, Some(1)]);

    let r = w.cat.reader().unwrap();
    // The search, in English, in Chinese with either way of writing Tai,
    // and by an alias.
    for words in [
        "taipei",
        "xinyi dist",
        "Xinyi",
        "\u{53f0}\u{5317}",
        "\u{81fa}\u{5317}",
        "\u{4fe1}\u{7fa9}",
        "\u{53f0}\u{7063}",
        "taiwan",
    ] {
        let found = r
            .search(
                &v,
                &SearchQuery {
                    text: Some(words),
                    ..SearchQuery::default()
                },
                None,
                50,
            )
            .unwrap();
        assert_eq!(
            found.items.iter().map(|s| s.id).collect::<Vec<_>>(),
            [x],
            "{words}"
        );
    }
    // The place filter: either label, either language, part of a name.
    let filtered = |place: &str| -> Vec<AssetId> {
        r.list_page(
            &v,
            &ListQuery {
                place: Some(place),
                ..ListQuery::default()
            },
            PageAt::Start,
            50,
        )
        .unwrap()
        .items
        .iter()
        .map(|s| s.summary.id)
        .collect()
    };
    for place in [
        "Xinyi District, Taipei City",
        "taipei",
        "\u{81fa}\u{5317}\u{5e02}\u{4fe1}\u{7fa9}\u{5340}",
        "\u{53f0}\u{5317}\u{5e02}\u{4fe1}\u{7fa9}\u{5340}",
        "\u{53f0}\u{5317}",
        "Taiwan",
    ] {
        assert_eq!(filtered(place), [x], "{place}");
    }
    assert!(filtered("Kyoto").is_empty());
    // Suggestions while typing, in either language.
    for typed in ["taip", "\u{53f0}\u{5317}", "\u{4fe1}\u{7fa9}"] {
        let s = r.suggestions(&v, &Narrowing::default(), typed).unwrap();
        assert_eq!(
            s.places
                .iter()
                .map(|(p, n)| (p.short.en.as_str(), *n))
                .collect::<Vec<_>>(),
            [("Xinyi District, Taipei City", 1)],
            "{typed}"
        );
    }
    // The day groups.
    let days = r
        .list_buckets(&v, &ListQuery::default(), ListGranularity::Day)
        .unwrap();
    assert_eq!(
        days.buckets
            .iter()
            .map(|b| b.place.as_ref().map(|p| p.short.en.as_str()))
            .collect::<Vec<_>>(),
        [Some("Xinyi District, Taipei City"), None, None]
    );
}

#[test]
fn new_coordinates_are_named_again_and_the_same_ones_not() {
    let w = world();
    let resolver = places(1);
    w.cat.set_place_resolver(resolver.clone());
    let v = viewer(&w.cat, w.alice);
    apply(&w.cat, w.lib_a, &at("x", T0, Some(0), "t1"));
    let x = asset_id(&w.cat, &v, Area::Library, "x").unwrap();
    assert_eq!(resolver.lookups.load(Ordering::SeqCst), 1);
    // Changed elsewhere (a new change tag), same coordinates: kept, not
    // looked up again.
    let mut changes = at("x", T0, Some(0), "t2");
    if let RecordChange::Asset(a) = &mut changes[0] {
        a.title = Some("Fireworks".into());
    }
    apply(&w.cat, w.lib_a, &changes);
    assert_eq!(resolver.lookups.load(Ordering::SeqCst), 1);
    assert_eq!(place_of(&w, &v, x).unwrap().country, "TW");
    // Moved: named again.
    apply(&w.cat, w.lib_a, &at("x", T0, Some(1), "t3"));
    let p = place_of(&w, &v, x).unwrap();
    assert_eq!(p.short.en, "Kyoto");
    assert_eq!(
        p.short.zh_hant.as_deref(),
        Some("\u{4eac}\u{90fd}\u{5e9c}\u{4eac}\u{90fd}\u{5e02}")
    );
    assert_eq!(p.full.en, "Kyoto, Japan");
    // The alias without the macron's form, and the old place gone from the
    // search.
    let r = w.cat.reader().unwrap();
    let search = |t: &str| {
        r.search(
            &v,
            &SearchQuery {
                text: Some(t),
                ..SearchQuery::default()
            },
            None,
            10,
        )
        .unwrap()
        .items
        .len()
    };
    assert_eq!(search("kyoto"), 1);
    assert_eq!(search("\u{4eac}\u{90fd}"), 1);
    assert_eq!(search("taipei"), 0);
    drop(r);
    // The location removed: no place.
    apply(&w.cat, w.lib_a, &at("x", T0, None, "t4"));
    assert_eq!(place_of(&w, &v, x), None);
}

#[test]
fn the_backfill_names_items_in_batches_without_events() {
    let w = world();
    share_with_root(&w);
    let v = viewer(&w.cat, w.alice);
    // Written by a version without places: hidden, trashed and in another
    // account too.
    let mut changes = Vec::new();
    for i in 0..4 {
        changes.extend(at(&format!("a{i}"), T0 - i * HOUR, Some(0), "t1"));
    }
    if let RecordChange::Asset(a) = &mut changes[2] {
        a.hidden = true;
    }
    changes.extend(at("none", T0 - DAY, None, "t1"));
    apply(&w.cat, w.lib_a, &changes);
    apply(&w.cat, w.lib_b, &at("b0", T0, Some(1), "t1"));
    let a0 = asset_id(&w.cat, &v, Area::Library, "a0").unwrap();
    w.cat
        .writer()
        .unwrap()
        .trash_assets(
            &Actor::user(w.alice),
            w.acc_a,
            &[a0],
            TrashReason::Removed,
            T0,
        )
        .unwrap();
    // Nothing to do without a resolver.
    assert_eq!(
        w.cat.writer().unwrap().fill_places(2).unwrap(),
        PlaceFill::default()
    );
    let before = events(&w);
    w.cat.set_place_resolver(places(1));
    let mut filled = Vec::new();
    let mut accounts = Vec::new();
    loop {
        let f = w.cat.writer().unwrap().fill_places(2).unwrap();
        filled.push(f.filled);
        accounts.extend(f.accounts);
        if !f.more {
            break;
        }
    }
    assert_eq!(filled, [2, 2, 1]);
    accounts.sort();
    accounts.dedup();
    assert_eq!(accounts, [w.acc_a, w.acc_b]);
    // Done: nothing more, and no asset.updated.
    assert_eq!(w.cat.writer().unwrap().fill_places(2).unwrap().filled, 0);
    assert_eq!(events(&w), before);
    let named: i64 = sql(&w)
        .query_row(
            "SELECT count(*) FROM assets WHERE place_id IS NOT NULL AND place_version = 1",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(named, 5);
    let r = w.cat.reader().unwrap();
    let root = viewer(&w.cat, w.root);
    let s = r.suggestions(&root, &Narrowing::default(), "kyo").unwrap();
    assert_eq!(s.places.len(), 1);
    assert_eq!(s.places[0].0.full.en, "Kyoto, Japan");
}

#[test]
fn a_new_version_names_every_item_again_and_drops_unused_places() {
    let w = world();
    w.cat.set_place_resolver(places(1));
    let mut changes = at("x", T0, Some(0), "t1");
    changes.extend(at("sea", T0 - DAY, Some(9), "t1"));
    apply(&w.cat, w.lib_a, &changes);
    let keys = |w: &World| -> Vec<String> {
        sql(w)
            .prepare("SELECT key FROM places ORDER BY key")
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap()
    };
    assert_eq!(keys(&w), ["L1"]);
    // Version 2 knows the place by another key.
    let v2 = Arc::new(Places {
        version: 2,
        lookups: AtomicUsize::new(0),
        renamed: true,
    });
    w.cat.set_place_resolver(v2.clone());
    let f = w.cat.writer().unwrap().fill_places(10).unwrap();
    assert_eq!((f.filled, f.more), (2, false));
    assert_eq!(v2.lookups.load(Ordering::SeqCst), 2);
    assert_eq!(keys(&w), ["L7"]);
    // The item at sea is not looked up again.
    assert_eq!(w.cat.writer().unwrap().fill_places(10).unwrap().filled, 0);
    assert_eq!(v2.lookups.load(Ordering::SeqCst), 2);
}
