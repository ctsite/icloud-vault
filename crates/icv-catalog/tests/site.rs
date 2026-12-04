//! The album site's reads beyond the lists: suggestions and filter options
//! come only from the viewer's accounts, an item's view and files, shared
//! libraries, and planning the media of an item asked for again.

mod common;

use common::*;
use icv_catalog::*;
use serde_json::json;

/// Alice's account A and Bob's account B, with keywords, places, cameras
/// and annotations that differ.
fn world_with_metadata() -> (World, Vec<AssetId>, Vec<AssetId>) {
    let w = world();
    share_with_root(&w);
    name_places(&w.cat, &["alpaca bay", "albatross bay"]);
    for (place, lib, prefix, word, camera) in [
        (0, w.lib_a, "a", "alpaca", "Alpha Cam"),
        (1, w.lib_b, "b", "albatross", "Bravo Cam"),
    ] {
        let mut changes = Vec::new();
        for i in 0..6 {
            let name = format!("{prefix}{i}");
            let mut a = asset(&name, T0 - i * HOUR);
            a.keywords = vec![word.to_owned(), format!("{word}-{}", i % 2)];
            a.location = Some(place_at(place));
            changes.push(RecordChange::Asset(Box::new(a)));
            changes.push(RecordChange::Master(Box::new(master(
                &name,
                &format!("IMG_{prefix}{i}.HEIC"),
            ))));
        }
        changes.push(RecordChange::Album(AlbumRecord {
            record_name: format!("{prefix}-album"),
            name: Some(format!("{word} album")),
            kind: Some(0),
            position: Some(1),
            ..AlbumRecord::default()
        }));
        for i in 0..3 {
            changes.push(RecordChange::Membership(MembershipRecord {
                record_name: format!("{prefix}{i}-IN-album"),
                album_record: format!("{prefix}-album"),
                asset_record: format!("{prefix}{i}"),
                position: Some(i),
                ..MembershipRecord::default()
            }));
        }
        apply(&w.cat, lib, &changes);
        let _ = camera;
    }
    let root = viewer(&w.cat, w.root);
    let r = w.cat.reader().unwrap();
    let ids = |acc: AccountId| -> Vec<AssetId> {
        let one = [acc];
        r.list_page(
            &root,
            &ListQuery {
                accounts: Some(&one),
                ..ListQuery::default()
            },
            PageAt::Start,
            100,
        )
        .unwrap()
        .items
        .iter()
        .map(|i| i.summary.id)
        .collect()
    };
    let (a, b) = (ids(w.acc_a), ids(w.acc_b));
    drop(r);
    for (list, camera) in [(&a, "Alpha Cam"), (&b, "Bravo Cam")] {
        for id in list {
            w.cat
                .writer()
                .unwrap()
                .put_exif(
                    *id,
                    &Exif {
                        file: None,
                        camera_make: Some("Maker".into()),
                        camera_model: Some(camera.into()),
                        lens: None,
                        focal_length: None,
                        focal_length_35mm: None,
                        f_number: None,
                        exposure_time: None,
                        iso: None,
                        taken_at: None,
                        tz_offset: None,
                        latitude: None,
                        longitude: None,
                        altitude: None,
                        width: None,
                        height: None,
                        duration_ms: None,
                        video_codec: None,
                        frame_rate: None,
                        extra: None,
                    },
                    T0,
                )
                .unwrap();
        }
    }
    (w, a, b)
}

#[test]
fn suggestions_and_options_come_only_from_the_viewers_accounts() {
    let (w, a, _) = world_with_metadata();
    // An annotation with labels on one of Alice's items, by a token.
    let hash = b"tagger-token-hash".to_vec();
    let token = w
        .cat
        .writer()
        .unwrap()
        .create_api_token(
            &Actor::user(w.root),
            &NewApiToken {
                name: "scene tagger",
                token_hash: &hash,
                hint: None,
                scopes: &[TokenScope::CatalogRead, TokenScope::AnnotationsWrite],
                accounts: &[w.acc_a, w.acc_b],
                namespace: Some("scene-tags"),
                expires_at: None,
            },
            T0,
        )
        .unwrap();
    let tv = w
        .cat
        .reader()
        .unwrap()
        .viewer_for_api_token(&hash)
        .unwrap()
        .unwrap();
    w.cat
        .writer()
        .unwrap()
        .put_annotation(
            &tv,
            a[0],
            "scene-tags",
            &json!({"labels": ["alpine meadow", "sky"]}),
            T0,
        )
        .unwrap();
    let _ = token;
    let alice = viewer(&w.cat, w.alice);
    let bob = viewer(&w.cat, w.bob);
    let r = w.cat.reader().unwrap();
    let s = r.suggestions(&alice, &Narrowing::default(), "al").unwrap();
    let names: Vec<_> = s.albums.iter().map(|x| x.name.clone().unwrap()).collect();
    assert_eq!(names, ["alpaca album"]);
    assert_eq!(s.albums[0].count, 3);
    let kw: Vec<_> = s.keywords.iter().map(|(k, _)| k.as_str()).collect();
    assert!(
        kw.contains(&"alpaca") && !kw.iter().any(|k| k.starts_with("albatross")),
        "{kw:?}"
    );
    assert_eq!(s.keywords.iter().find(|(k, _)| k == "alpaca").unwrap().1, 6);
    assert_eq!(
        s.places
            .iter()
            .map(|(p, n)| (p.short.en.as_str(), *n))
            .collect::<Vec<_>>(),
        [("alpaca bay", 6)]
    );
    assert_eq!(s.cameras, [("Alpha Cam".to_owned(), 6)]);
    let cams = r
        .suggestions(&alice, &Narrowing::default(), "alpha c")
        .unwrap();
    assert_eq!(cams.cameras, [("Alpha Cam".to_owned(), 6)]);
    assert_eq!(s.labels.len(), 1);
    assert_eq!(s.labels[0].name, "alpine meadow");
    assert_eq!(s.labels[0].namespace, "scene-tags");
    assert_eq!(s.labels[0].source_name.as_deref(), Some("scene tagger"));
    // Bob's side.
    let s = r.suggestions(&bob, &Narrowing::default(), "al").unwrap();
    let kw: Vec<_> = s.keywords.iter().map(|(k, _)| k.as_str()).collect();
    assert!(kw.iter().all(|k| k.starts_with("albatross")), "{kw:?}");
    assert!(s.labels.is_empty());
    assert!(s.cameras.is_empty(), "only cameras whose words start so");
    let s = r.suggestions(&bob, &Narrowing::default(), "brav").unwrap();
    assert_eq!(s.cameras, [("Bravo Cam".to_owned(), 6)]);
    let s = r
        .suggestions(&alice, &Narrowing::default(), "brav")
        .unwrap();
    assert!(s.cameras.is_empty());
    // Words must start words: "lpaca" finds nothing.
    let s = r
        .suggestions(&alice, &Narrowing::default(), "lpaca")
        .unwrap();
    assert!(s.keywords.is_empty() && s.albums.is_empty() && s.places.is_empty());
    // Odd input is just text.
    let s = r
        .suggestions(&alice, &Narrowing::default(), "\"al* OR NEAR(x)")
        .unwrap();
    assert!(s.keywords.is_empty());
    // Options.
    let o = r.search_options(&alice, &Narrowing::default()).unwrap();
    assert_eq!(o.cameras, [("Alpha Cam".to_owned(), 6)]);
    assert_eq!(o.sources.len(), 1);
    assert_eq!(o.sources[0].name.as_deref(), Some("scene tagger"));
    let o = r.search_options(&bob, &Narrowing::default()).unwrap();
    assert!(o.sources.is_empty());
    // An administrator without a grant: nothing at all.
    let admin = viewer(&w.cat, w.admin);
    let s = r.suggestions(&admin, &Narrowing::default(), "al").unwrap();
    assert!(s.albums.is_empty() && s.keywords.is_empty() && s.cameras.is_empty());
    // The camera and annotation filters of the lists.
    let root = viewer(&w.cat, w.root);
    let count =
        |v: &Viewer, q: &ListQuery<'_>| r.list_buckets(v, q, ListGranularity::None).unwrap().total;
    let camera = ListQuery {
        camera: Some("alpha CAM"),
        ..ListQuery::default()
    };
    assert_eq!(count(&root, &camera), 6);
    assert_eq!(count(&bob, &camera), 0);
    let tagged = ListQuery {
        annotation_namespace: Some("scene-tags"),
        ..ListQuery::default()
    };
    assert_eq!(count(&root, &tagged), 1);
    assert_eq!(count(&alice, &tagged), 1);
    assert_eq!(count(&bob, &tagged), 0);
    let page = r.list_page(&alice, &tagged, PageAt::Start, 10).unwrap();
    assert_eq!(page.items[0].summary.id, a[0]);
    // The view of an item names the token that wrote its annotation.
    let v = r.asset_view(&alice, a[0]).unwrap().unwrap();
    assert_eq!(
        v.annotation_sources.values().next().map(String::as_str),
        Some("scene tagger")
    );
    assert!(r.asset_view(&bob, a[0]).unwrap().is_none());
    assert!(r.media_item(&bob, a[0]).unwrap().is_none());
    assert!(r.vault_items(&bob, &[a[0]]).unwrap()[0].is_none());
    let mine = r.vault_items(&alice, &[a[0]]).unwrap()[0].unwrap();
    assert_eq!(mine.account, w.acc_a);
}

#[test]
fn shared_libraries_list_their_counts_and_newest_items() {
    let w = world();
    let shared = library(&w.cat, w.acc_a, "SharedSync-0001", LibraryKind::Shared);
    let mut changes = Vec::new();
    for i in 0..7 {
        changes.extend(pair(&format!("s{i}"), T0 - i * HOUR, &format!("S{i}.HEIC")));
    }
    apply(&w.cat, shared, &changes);
    let alice = viewer(&w.cat, w.alice);
    let bob = viewer(&w.cat, w.bob);
    let r = w.cat.reader().unwrap();
    let libs = r.shared_libraries(&alice, &Narrowing::default()).unwrap();
    assert_eq!(libs.len(), 1);
    assert_eq!(libs[0].id, shared);
    assert_eq!(libs[0].count, 7);
    assert_eq!(libs[0].covers.len(), 5);
    assert!(
        r.shared_libraries(&bob, &Narrowing::default())
            .unwrap()
            .is_empty()
    );
}

#[test]
fn an_item_asked_for_is_planned_again_only_when_nothing_was_tried() {
    let w = world();
    apply(&w.cat, w.lib_a, &pair("x", T0, "X.HEIC"));
    apply(&w.cat, w.lib_a, &pair("y", T0 - HOUR, "Y.HEIC"));
    let alice = viewer(&w.cat, w.alice);
    let r = w.cat.reader().unwrap();
    let ids: Vec<AssetId> = r
        .list_page(&alice, &ListQuery::default(), PageAt::Start, 10)
        .unwrap()
        .items
        .iter()
        .map(|i| i.summary.id)
        .collect();
    drop(r);
    let mut wr = w.cat.writer().unwrap();
    for id in &ids {
        wr.mark_media_planned(*id, T0).unwrap();
    }
    // A job was tried for the second item.
    wr.enqueue_job(
        &NewJob {
            kind: "media.still",
            account: Some(w.acc_a),
            asset: Some(ids[1]),
            payload: json!({}),
            priority: 0,
            run_after: T0,
            max_attempts: 1,
            dedupe_key: None,
        },
        T0,
    )
    .unwrap();
    assert_eq!(wr.replan_media_if_untried(&ids, T0).unwrap(), 1);
    let due = wr.assets_due_for_media(w.acc_a, None, 10).unwrap();
    assert_eq!(due, [ids[0]]);
    // Already due: nothing more.
    assert_eq!(wr.replan_media_if_untried(&ids, T0).unwrap(), 0);
}

#[test]
fn planning_beside_a_download_leaves_the_item_due() {
    let w = world();
    apply(&w.cat, w.lib_a, &pair("x", T0, "X.HEIC"));
    let mut wr = w.cat.writer().unwrap();
    let x = wr.assets_due_for_media(w.acc_a, None, 10).unwrap()[0];
    // Nothing written yet: not due beside a sync.
    assert!(
        wr.assets_with_files_due_for_media(w.acc_a, None, 10)
            .unwrap()
            .is_empty()
    );
    let before = wr.media_inputs(x).unwrap().unwrap().files;
    drop(wr);
    // The files land between reading them and marking the plan (their
    // time says nothing: a download takes it before it gets the catalog).
    download_all(&w.cat, w.acc_a, None);
    let mut wr = w.cat.writer().unwrap();
    assert_eq!(
        wr.assets_with_files_due_for_media(w.acc_a, None, 10)
            .unwrap(),
        [x]
    );
    assert!(!wr.mark_media_planned_as_read(x, &before, T0 - 5).unwrap());
    assert_eq!(wr.assets_due_for_media(w.acc_a, None, 10).unwrap(), [x]);
    // Read after: planned.
    let after = wr.media_inputs(x).unwrap().unwrap().files;
    assert!(wr.mark_media_planned_as_read(x, &after, T0 + 5).unwrap());
    assert!(
        wr.assets_due_for_media(w.acc_a, None, 10)
            .unwrap()
            .is_empty()
    );
}

#[test]
fn a_file_that_stops_coming_makes_its_item_due() {
    let w = world();
    apply(&w.cat, w.lib_a, &pair("x", T0, "X.HEIC"));
    let mut wr = w.cat.writer().unwrap();
    let x = wr.assets_due_for_media(w.acc_a, None, 10).unwrap()[0];
    let files = wr.media_inputs(x).unwrap().unwrap().files;
    assert!(wr.mark_media_planned_as_read(x, &files, T0).unwrap());
    // The thumbnail fails for good: planned again, without it.
    let thumb = files
        .iter()
        .find(|f| f.kind == FileKind::Thumb)
        .unwrap()
        .file;
    let policy = RetryPolicy {
        max_attempts: 1,
        base_delay_ms: 1,
        max_delay_ms: 1,
    };
    wr.claim_downloads(w.acc_a, 10, 60_000, T0).unwrap();
    assert_eq!(
        wr.fail_download(thumb, "gone", false, &policy, None, T0)
            .unwrap(),
        FileState::Failed
    );
    assert_eq!(wr.assets_due_for_media(w.acc_a, None, 10).unwrap(), [x]);
}
