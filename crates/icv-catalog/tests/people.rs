//! People in photos, from iCloud: faces kept with their items, names found
//! by the search (a substring in Chinese too), the person filter, the
//! suggestions, merges followed, boxes only on the version they were found
//! on, people seen only with their library, the kept records read again on
//! an upgrade, and the face crops fetched as avatars. Every name is made up.

mod common;

use common::*;
use icv_catalog::*;
use rusqlite::Connection;
use serde_json::{Value, json};

const ALEX: &str = "P-ALEX";
const MEI: &str = "P-MEI";
const NOBODY: &str = "P-UNNAMED";
const OLD: &str = "P-OLD";

/// "Chen Meiling", made up, in Chinese characters.
const MEILING: &str = "\u{9673}\u{7f8e}\u{73b2}";

fn person(record: &str, full: Option<&str>, display: Option<&str>) -> RecordChange {
    RecordChange::Person(Box::new(PersonRecord {
        record_name: record.into(),
        change_tag: Some("p1".into()),
        full_name: full.map(str::to_owned),
        display_name: display.map(str::to_owned),
        verified_type: Some(1),
        raw: Some(json!({"recordName": record, "recordType": "CPLPerson"}).to_string()),
        ..PersonRecord::default()
    }))
}

fn face(person: Option<&str>, cx: f64, cy: f64, size: f64) -> FaceRecord {
    FaceRecord {
        person_record: person.map(str::to_owned),
        center_x: Some(cx),
        center_y: Some(cy),
        size: Some(size),
        state: Some(0),
        ..FaceRecord::default()
    }
}

/// An item showing `faces`, found on its original.
fn with_faces(name: &str, taken_at: i64, faces: Vec<FaceRecord>) -> Vec<RecordChange> {
    let mut changes = pair(name, taken_at, &format!("IMG_{name}.HEIC"));
    if let RecordChange::Asset(a) = &mut changes[0] {
        a.faces = faces;
        a.faces_version = Some(15);
        a.faces_fingerprint = Some("UNADJUSTED".into());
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

fn list(w: &World, v: &Viewer, q: &ListQuery<'_>) -> Vec<AssetId> {
    w.cat
        .reader()
        .unwrap()
        .list_page(v, q, PageAt::Start, 100)
        .unwrap()
        .items
        .iter()
        .map(|s| s.summary.id)
        .collect()
}

fn found(w: &World, v: &Viewer, words: &str) -> Vec<AssetId> {
    list(
        w,
        v,
        &ListQuery {
            text: Some(words),
            ..ListQuery::default()
        },
    )
}

fn person_id(w: &World, record: &str) -> PersonId {
    PersonId::new(
        sql(w)
            .query_row(
                "SELECT id FROM people WHERE record_name = ?1",
                [record],
                |r| r.get(0),
            )
            .unwrap(),
    )
}

fn showing(w: &World, v: &Viewer, person: PersonId, area: Area) -> Vec<AssetId> {
    list(
        w,
        v,
        &ListQuery {
            area,
            person: Some(person),
            ..ListQuery::default()
        },
    )
}

/// Alex (named, with a display name) and an unnamed person in `x`, Meiling
/// in `y`, nobody in `none`, Alex in the hidden `h`.
fn family(w: &World) -> (AssetId, AssetId, AssetId) {
    let mut changes = vec![
        person(ALEX, Some("Alex Example"), Some("Lexi")),
        person(MEI, Some(MEILING), None),
        person(NOBODY, None, None),
    ];
    changes.extend(with_faces(
        "x",
        T0,
        vec![
            face(Some(ALEX), 0.25, 0.75, 0.1),
            face(Some(NOBODY), 0.7, 0.5, 0.05),
        ],
    ));
    changes.extend(with_faces(
        "y",
        T0 - HOUR,
        vec![face(Some(MEI), 0.5, 0.5, 0.2)],
    ));
    changes.extend(with_faces("none", T0 - 2 * HOUR, Vec::new()));
    let mut hidden = with_faces("h", T0 - 3 * HOUR, vec![face(Some(ALEX), 0.5, 0.5, 0.1)]);
    if let RecordChange::Asset(a) = &mut hidden[0] {
        a.hidden = true;
    }
    changes.extend(hidden);
    apply(&w.cat, w.lib_a, &changes);
    let v = viewer(&w.cat, w.alice);
    let unlocked = session_viewer(&w.cat, w.alice, b"alice-session-token-family-000001", true);
    (
        asset_id(&w.cat, &v, Area::Library, "x").unwrap(),
        asset_id(&w.cat, &v, Area::Library, "y").unwrap(),
        asset_id(&w.cat, &unlocked, Area::Hidden, "h").unwrap(),
    )
}

#[test]
fn names_find_the_photos_showing_them_and_the_filter_keeps_them() {
    let w = world();
    let (x, y, h) = family(&w);
    let v = viewer(&w.cat, w.alice);
    // Any form of the name, as the start of a word; Chinese as any run of it.
    for words in ["alex", "Exam", "lexi", "alex example"] {
        assert_eq!(found(&w, &v, words), [x], "{words}");
    }
    for words in [MEILING, "\u{7f8e}\u{73b2}", "\u{7f8e}"] {
        assert_eq!(found(&w, &v, words), [y], "{words}");
    }
    // An unnamed person is not searched by anything of theirs.
    assert!(found(&w, &v, NOBODY).is_empty());
    assert!(found(&w, &v, "unnamed").is_empty());
    // The filter: the library shows x; the hidden photo only in the hidden area.
    let alex = person_id(&w, ALEX);
    assert_eq!(showing(&w, &v, alex, Area::Library), [x]);
    let unlocked = session_viewer(&w.cat, w.alice, b"alice-session-token-0123456789ab", true);
    assert_eq!(showing(&w, &unlocked, alex, Area::Hidden), [h]);
    assert_eq!(showing(&w, &v, person_id(&w, MEI), Area::Library), [y]);
    // The suggestions: named people whose name a word starts, with their
    // count of the library area (the hidden photo left out), never the
    // unnamed one.
    let r = w.cat.reader().unwrap();
    for typed in ["al", "lex", "exa"] {
        let s = r.suggestions(&v, &Narrowing::default(), typed).unwrap();
        assert_eq!(
            s.people
                .iter()
                .map(|p| (p.name.as_str(), p.count))
                .collect::<Vec<_>>(),
            [("Alex Example", 1)],
            "{typed}"
        );
    }
    let s = r
        .suggestions(&v, &Narrowing::default(), "\u{7f8e}")
        .unwrap();
    assert_eq!(s.people.len(), 1);
    assert_eq!(s.people[0].name, MEILING);
    assert_eq!(s.people[0].id, person_id(&w, MEI));
    assert!(
        r.suggestions(&v, &Narrowing::default(), "p-un")
            .unwrap()
            .people
            .is_empty()
    );
    // Everyone named and shown, the most shown first.
    let all = r.people_shown(&v, &Narrowing::default()).unwrap();
    assert_eq!(all.len(), 2);
    // The detail: the named people, with where their faces are.
    let d = r.asset(&v, x).unwrap().unwrap();
    assert_eq!(d.people.len(), 1);
    assert_eq!(d.people[0].name, "Alex Example");
    assert_eq!(d.people[0].person, alex);
    let b = d.people[0].face.unwrap();
    // 4032 × 3024: a square of 0.1 of the width, from the bottom-left.
    assert!((b.width - 0.1).abs() < 1e-9);
    assert!((b.height - 0.1 * 4032.0 / 3024.0).abs() < 1e-9);
    assert!((b.x - 0.2).abs() < 1e-9);
    assert!((b.y + b.height / 2.0 - 0.25).abs() < 1e-9);
}

#[test]
fn renames_merges_and_late_people_change_what_is_found() {
    let w = world();
    let (x, _, _) = family(&w);
    let v = viewer(&w.cat, w.alice);
    // A rename: the old name no longer finds the photo.
    apply(&w.cat, w.lib_a, &[person(ALEX, Some("Sam Example"), None)]);
    assert!(found(&w, &v, "alex").is_empty());
    assert!(found(&w, &v, "lexi").is_empty());
    assert_eq!(found(&w, &v, "sam"), [x]);
    // A person merged into Sam: their photo is Sam's, under Sam's name,
    // and they are not suggested themselves.
    let mut changes = vec![RecordChange::Person(Box::new(PersonRecord {
        record_name: OLD.into(),
        change_tag: Some("p1".into()),
        full_name: Some("Old Name".into()),
        verified_type: Some(-2),
        merge_target: Some(ALEX.into()),
        ..PersonRecord::default()
    }))];
    changes.extend(with_faces(
        "w",
        T0 - DAY,
        vec![face(Some(OLD), 0.5, 0.5, 0.1)],
    ));
    apply(&w.cat, w.lib_a, &changes);
    let w_id = asset_id(&w.cat, &v, Area::Library, "w").unwrap();
    let sam = person_id(&w, ALEX);
    assert_eq!(showing(&w, &v, sam, Area::Library), [x, w_id]);
    let mut by_sam = found(&w, &v, "sam");
    by_sam.sort();
    let mut both = vec![x, w_id];
    both.sort();
    assert_eq!(by_sam, both);
    assert!(found(&w, &v, "old").is_empty());
    let r = w.cat.reader().unwrap();
    let s = r.suggestions(&v, &Narrowing::default(), "o").unwrap();
    assert!(s.people.is_empty());
    let s = r.suggestions(&v, &Narrowing::default(), "sam").unwrap();
    assert_eq!(s.people[0].count, 2);
    let d = r.asset(&v, w_id).unwrap().unwrap();
    assert_eq!(d.people[0].name, "Sam Example");
    assert_eq!(d.people[0].person, sam);
    drop(r);
    // A person who arrives after the photos showing them.
    apply(
        &w.cat,
        w.lib_a,
        &with_faces(
            "late",
            T0 - 2 * DAY,
            vec![face(Some("P-LATE"), 0.5, 0.5, 0.1)],
        ),
    );
    assert!(found(&w, &v, "robin").is_empty());
    apply(
        &w.cat,
        w.lib_a,
        &[person("P-LATE", Some("Robin Example"), None)],
    );
    let late = asset_id(&w.cat, &v, Area::Library, "late").unwrap();
    assert_eq!(found(&w, &v, "robin"), [late]);
    // Gone from iCloud: the name goes with them.
    apply(
        &w.cat,
        w.lib_a,
        &[RecordChange::Gone {
            record_name: "P-LATE".into(),
        }],
    );
    assert!(found(&w, &v, "robin").is_empty());
    // A photo's faces change with its record: Sam is no longer in x.
    let mut again = with_faces("x", T0, Vec::new());
    if let RecordChange::Asset(a) = &mut again[0] {
        a.change_tag = Some("t2".into());
    }
    apply(&w.cat, w.lib_a, &again[..1]);
    assert_eq!(found(&w, &v, "sam"), [w_id]);
}

#[test]
fn people_are_seen_only_by_those_who_see_their_library() {
    let w = world();
    share_with_root(&w);
    let (x, _, _) = family(&w);
    let alex = person_id(&w, ALEX);
    // Bob does not see account A: no suggestion, no photos by the filter
    // or by the name, no person, no avatar.
    let bob = viewer(&w.cat, w.bob);
    let r = w.cat.reader().unwrap();
    assert!(
        r.suggestions(&bob, &Narrowing::default(), "alex")
            .unwrap()
            .people
            .is_empty()
    );
    assert!(
        r.people_shown(&bob, &Narrowing::default())
            .unwrap()
            .is_empty()
    );
    assert!(r.person(&bob, alex).unwrap().is_none());
    assert!(r.person_avatar(&bob, alex).unwrap().is_none());
    assert!(r.asset(&bob, x).unwrap().is_none());
    drop(r);
    assert!(showing(&w, &bob, alex, Area::Library).is_empty());
    assert!(found(&w, &bob, "alex").is_empty());
    // The super administrator sees everyone; Alice her own.
    let root = viewer(&w.cat, w.root);
    let r = w.cat.reader().unwrap();
    assert_eq!(r.person(&root, alex).unwrap().unwrap().name, "Alex Example");
    assert_eq!(
        r.person(&viewer(&w.cat, w.alice), alex)
            .unwrap()
            .unwrap()
            .count,
        1
    );
    // Narrowed to account B, the super administrator is suggested nobody of A.
    let only_b = [w.acc_b];
    let narrowed = Narrowing {
        accounts: Some(&only_b),
        ..Narrowing::default()
    };
    assert!(
        r.suggestions(&root, &narrowed, "alex")
            .unwrap()
            .people
            .is_empty()
    );
}

#[test]
fn a_person_only_in_hidden_photos_is_kept_from_those_who_may_not_see_them() {
    let w = world();
    let mut changes = vec![person("P-SECRET", Some("Jamie Example"), None)];
    let mut hidden = with_faces("h", T0, vec![face(Some("P-SECRET"), 0.5, 0.5, 0.1)]);
    if let RecordChange::Asset(a) = &mut hidden[0] {
        a.hidden = true;
    }
    changes.extend(hidden);
    apply(&w.cat, w.lib_a, &changes);
    let secret = person_id(&w, "P-SECRET");
    let v = viewer(&w.cat, w.alice);
    let r = w.cat.reader().unwrap();
    assert!(
        r.suggestions(&v, &Narrowing::default(), "jamie")
            .unwrap()
            .people
            .is_empty()
    );
    assert!(r.person(&v, secret).unwrap().is_none());
    drop(r);
    let unlocked = session_viewer(&w.cat, w.alice, b"alice-session-token-hidden-000001", true);
    assert!(
        w.cat
            .reader()
            .unwrap()
            .person(&unlocked, secret)
            .unwrap()
            .is_some()
    );
}

#[test]
fn boxes_are_drawn_only_on_the_version_they_were_found_on() {
    let w = world();
    let mut changes = vec![person(ALEX, Some("Alex Example"), None)];
    let alex = || vec![face(Some(ALEX), 0.5, 0.5, 0.1)];
    // Found on the original, now edited (and cropped square).
    let mut edited = with_faces("edited", T0, alex());
    if let RecordChange::Asset(a) = &mut edited[0] {
        a.adjustment = Some(json!({"type": "com.apple.photo"}));
        a.adjustments_fingerprint = Some("EDIT-1".into());
        a.width = Some(3000);
        a.height = Some(3000);
    }
    // Found on the current edit.
    let mut current = with_faces("current", T0 - HOUR, alex());
    if let RecordChange::Asset(a) = &mut current[0] {
        a.adjustment = Some(json!({"type": "com.apple.photo"}));
        a.adjustments_fingerprint = Some("EDIT-2".into());
        a.faces_fingerprint = Some("EDIT-2".into());
    }
    // Found on an edit since replaced.
    let mut replaced = with_faces("replaced", T0 - 2 * HOUR, alex());
    if let RecordChange::Asset(a) = &mut replaced[0] {
        a.adjustment = Some(json!({"type": "com.apple.photo"}));
        a.adjustments_fingerprint = Some("EDIT-4".into());
        a.faces_fingerprint = Some("EDIT-3".into());
    }
    // Not said, an edit that kept the shape: the boxes still fit.
    let mut unsaid = with_faces("unsaid", T0 - 3 * HOUR, alex());
    if let RecordChange::Asset(a) = &mut unsaid[0] {
        a.adjustment = Some(json!({"type": "com.apple.photo"}));
        a.faces_fingerprint = None;
    }
    // Turned a quarter (orientation 6): laid out on the upright picture.
    let mut turned = with_faces(
        "turned",
        T0 - 4 * HOUR,
        vec![face(Some(ALEX), 0.25, 0.75, 0.1)],
    );
    if let RecordChange::Asset(a) = &mut turned[0] {
        a.orientation = Some(6);
    }
    for c in [edited, current, replaced, unsaid, turned] {
        changes.extend(c);
    }
    apply(&w.cat, w.lib_a, &changes);
    let v = viewer(&w.cat, w.alice);
    let r = w.cat.reader().unwrap();
    let face_of = |name: &str| {
        let id = asset_id(&w.cat, &v, Area::Library, name).unwrap();
        let d = r.asset(&v, id).unwrap().unwrap();
        // The person is listed whether or not a box fits.
        assert_eq!(d.people.len(), 1, "{name}");
        d.people[0].face
    };
    assert_eq!(face_of("edited"), None);
    assert!(face_of("current").is_some());
    assert_eq!(face_of("replaced"), None);
    assert!(face_of("unsaid").is_some());
    // Upright it is 3024 × 4032: the square is 0.1 of the height tall.
    let b = face_of("turned").unwrap();
    assert!((b.height - 0.1).abs() < 1e-9);
    assert!((b.width - 0.1 * 4032.0 / 3024.0).abs() < 1e-9);
    assert!((b.x + b.width / 2.0 - 0.25).abs() < 1e-9);
    assert!((b.y + b.height / 2.0 - 0.25).abs() < 1e-9);
}

/// What a newer parsing makes of a kept record: the made-up records of
/// these tests carry their faces as `testFaces` (person record names) and a
/// merge as `testMerge`.
fn reparse(raw: &RawRecord) -> Option<RecordChange> {
    let v: Value = serde_json::from_str(&raw.record).ok()?;
    match raw.record_type.as_deref()? {
        "CPLAsset" => {
            let faces = v["testFaces"]
                .as_array()?
                .iter()
                .map(|p| face(p.as_str(), 0.5, 0.5, 0.1))
                .collect();
            Some(RecordChange::Asset(Box::new(AssetRecord {
                record_name: raw.record_name.clone(),
                change_tag: raw.change_tag.clone(),
                faces,
                faces_fingerprint: Some("UNADJUSTED".into()),
                ..AssetRecord::default()
            })))
        }
        "CPLPerson" => Some(RecordChange::Person(Box::new(PersonRecord {
            record_name: raw.record_name.clone(),
            change_tag: raw.change_tag.clone(),
            full_name: v["testName"].as_str().map(str::to_owned),
            merge_target: v["testMerge"].as_str().map(str::to_owned),
            ..PersonRecord::default()
        }))),
        _ => None,
    }
}

#[test]
fn an_upgrade_reads_the_kept_records_again_for_their_faces() {
    let w = world();
    // Written by a version that knew no faces: the records carry them all
    // the same, in the library, hidden, in iCloud's Recently Deleted and
    // in the vault's trash.
    let mut changes = Vec::new();
    for (i, name) in ["a0", "a1", "hidden", "deleted", "trashed"]
        .iter()
        .enumerate()
    {
        let mut c = pair(
            name,
            T0 - i64::try_from(i).unwrap() * HOUR,
            &format!("IMG_{name}.HEIC"),
        );
        if let RecordChange::Asset(a) = &mut c[0] {
            a.raw = Some(
                json!({"recordName": name, "recordType": "CPLAsset", "testFaces": [ALEX]})
                    .to_string(),
            );
            a.hidden = *name == "hidden";
            a.trashed = *name == "deleted";
        }
        changes.extend(c);
    }
    let mut old = person(ALEX, Some("Alex Example"), None);
    if let RecordChange::Person(p) = &mut old {
        p.raw = Some(
            json!({"recordName": ALEX, "recordType": "CPLPerson", "testName": "Alex Example"})
                .to_string(),
        );
    }
    changes.push(old);
    changes.push(RecordChange::Person(Box::new(PersonRecord {
        record_name: OLD.into(),
        change_tag: Some("p1".into()),
        full_name: Some("Old Name".into()),
        raw: Some(
            json!({"recordName": OLD, "recordType": "CPLPerson", "testName": "Old Name",
                   "testMerge": ALEX})
            .to_string(),
        ),
        ..PersonRecord::default()
    })));
    apply(&w.cat, w.lib_a, &changes);
    // Another account, read in its turn.
    let mut b = pair("b0", T0, "IMG_b0.HEIC");
    if let RecordChange::Asset(a) = &mut b[0] {
        a.raw = Some(
            json!({"recordName": "b0", "recordType": "CPLAsset", "testFaces": ["P-B"]}).to_string(),
        );
    }
    b.push(person("P-B", Some("Bea Example"), None));
    apply(&w.cat, w.lib_b, &b);
    let v = viewer(&w.cat, w.alice);
    let trashed = asset_id(&w.cat, &v, Area::Library, "trashed").unwrap();
    w.cat
        .writer()
        .unwrap()
        .trash_assets(
            &Actor::user(w.alice),
            w.acc_a,
            &[trashed],
            TrashReason::Removed,
            T0,
        )
        .unwrap();
    assert!(found(&w, &v, "alex").is_empty());
    let before = events(&w);

    let mut steps = Vec::new();
    let mut accounts = Vec::new();
    loop {
        let step = w
            .cat
            .writer()
            .unwrap()
            .reread_records(2, 3, T0, &reparse)
            .unwrap();
        if step == Reread::default() {
            break;
        }
        steps.push(step.records);
        accounts.extend(step.accounts);
        assert!(steps.len() < 20, "the pass does not end");
    }
    // Library A: 7 records (5 items, 2 people) in steps of 3; then B (2).
    assert_eq!(steps, [3, 3, 1, 2]);
    accounts.sort();
    accounts.dedup();
    assert_eq!(accounts, [w.acc_a, w.acc_b]);
    // Every item got its faces, wherever it is, with no event sent.
    assert_eq!(events(&w), before);
    let faces: i64 = sql(&w)
        .query_row("SELECT count(*) FROM asset_faces", [], |r| r.get(0))
        .unwrap();
    assert_eq!(faces, 6);
    // In the library: both items, and the one in iCloud's Recently Deleted
    // (the vault keeps it there).
    assert_eq!(found(&w, &v, "alex").len(), 3);
    let unlocked = session_viewer(&w.cat, w.alice, b"alice-session-token-upgrade-00001", true);
    let alex = person_id(&w, ALEX);
    assert_eq!(showing(&w, &unlocked, alex, Area::Hidden).len(), 1);
    assert_eq!(showing(&w, &v, alex, Area::Trash), [trashed]);
    // The merge was read too: Old stands for Alex.
    let canonical: String = sql(&w)
        .query_row(
            "SELECT canonical FROM people WHERE record_name = ?1",
            [OLD],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(canonical, ALEX);
    // Done: nothing is read twice, and rows are of the newer parsing.
    assert_eq!(
        w.cat
            .writer()
            .unwrap()
            .reread_records(2, 3, T0, &reparse)
            .unwrap(),
        Reread::default()
    );
    for table in ["assets", "masters", "people"] {
        let older: i64 = sql(&w)
            .query_row(
                &format!("SELECT count(*) FROM {table} WHERE extract_version < 2"),
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(older, 0, "{table}");
    }
    // A catalog written by the newer parsing has nothing to read again.
    assert_eq!(
        w.cat
            .writer()
            .unwrap()
            .reread_records(1, 3, T0, &reparse)
            .unwrap(),
        Reread::default()
    );
}

#[test]
fn face_crops_of_named_people_are_fetched_as_avatars() {
    let w = world();
    share_with_root(&w);
    let crop = |record: &str, person: &str, fp: &str, rejected: Option<&str>| {
        RecordChange::FaceCrop(FaceCropRecord {
            record_name: record.into(),
            change_tag: Some("c1".into()),
            person_record: Some(person.into()),
            crop_type: Some(5),
            rejected_person: rejected.map(str::to_owned),
            image_size: Some(20_000),
            image_fingerprint: Some(fp.into()),
            image_checksum: Some("AbCd".into()),
            raw: None,
        })
    };
    let (x, _, _) = family(&w);
    apply(
        &w.cat,
        w.lib_a,
        &[
            crop("C-ALEX", ALEX, "f1", None),
            crop("C-NOBODY", NOBODY, "f2", None),
            crop("C-NOT-ALEX", ALEX, "f3", Some(ALEX)),
        ],
    );
    let due = |now: i64| {
        w.cat
            .writer()
            .unwrap()
            .face_crops_due(w.acc_a, now, 10)
            .unwrap()
            .into_iter()
            .map(|c| c.record_name)
            .collect::<Vec<_>>()
    };
    // Only the crop of a named person, not one of a face said not to be them.
    assert_eq!(due(T0), ["C-ALEX"]);
    let id: i64 = sql(&w)
        .query_row(
            "SELECT id FROM face_crops WHERE record_name = 'C-ALEX'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    let v = viewer(&w.cat, w.alice);
    let alex = person_id(&w, ALEX);
    assert!(
        w.cat
            .reader()
            .unwrap()
            .person_avatar(&v, alex)
            .unwrap()
            .is_none()
    );
    // A failure is tried again later; five give up until the image changes.
    w.cat
        .writer()
        .unwrap()
        .face_crop_failed(id, T0 + HOUR)
        .unwrap();
    assert!(due(T0).is_empty());
    assert_eq!(due(T0 + HOUR), ["C-ALEX"]);
    for _ in 0..4 {
        w.cat.writer().unwrap().face_crop_failed(id, T0).unwrap();
    }
    assert!(due(T0 + DAY).is_empty());
    apply(&w.cat, w.lib_a, &[crop("C-ALEX", ALEX, "f1-new", None)]);
    assert_eq!(due(T0), ["C-ALEX"]);
    w.cat
        .writer()
        .unwrap()
        .face_crop_fetched(id, "icloud/1/faces/1.jpg", "0011aabb", T0)
        .unwrap();
    assert!(due(T0).is_empty());
    let r = w.cat.reader().unwrap();
    let avatar = r.person_avatar(&v, alex).unwrap().unwrap();
    assert_eq!(avatar.path, "icloud/1/faces/1.jpg");
    assert_eq!(avatar.version, "0011aabb");
    // The detail, the suggestions and the person carry its version.
    let d = r.asset(&v, x).unwrap().unwrap();
    assert_eq!(d.people[0].avatar.as_deref(), Some("0011aabb"));
    let s = r.suggestions(&v, &Narrowing::default(), "alex").unwrap();
    assert_eq!(s.people[0].avatar.as_deref(), Some("0011aabb"));
    drop(r);
    // A token reads the people with catalog:read; their faces, as the
    // photos' renditions, need files:read too.
    let token = |hash: &[u8], scopes: &[TokenScope]| {
        w.cat
            .writer()
            .unwrap()
            .create_api_token(
                &Actor::user(w.root),
                &NewApiToken {
                    name: "people reader",
                    token_hash: hash,
                    hint: None,
                    scopes,
                    accounts: &[w.acc_a],
                    namespace: None,
                    expires_at: None,
                },
                T0,
            )
            .unwrap();
        w.cat
            .reader()
            .unwrap()
            .viewer_for_api_token(hash)
            .unwrap()
            .unwrap()
    };
    let catalog_only = token(b"people-catalog-only", &[TokenScope::CatalogRead]);
    let r = w.cat.reader().unwrap();
    assert_eq!(
        r.person(&catalog_only, alex).unwrap().unwrap().name,
        "Alex Example"
    );
    assert!(matches!(
        r.person_avatar(&catalog_only, alex),
        Err(Error::Forbidden(_))
    ));
    drop(r);
    let with_files = token(
        b"people-with-files",
        &[TokenScope::CatalogRead, TokenScope::FilesRead],
    );
    assert!(
        w.cat
            .reader()
            .unwrap()
            .person_avatar(&with_files, alex)
            .unwrap()
            .is_some()
    );
}
