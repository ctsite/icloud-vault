//! The backup of iCloud Drive in the catalog: records taken in, laid out
//! and downloaded, who sees the files (and who sees only the photos), the
//! files' trash, and the `file.*` events. Every name here is made up.

mod common;

use common::*;
use icv_catalog::*;
use serde_json::json;

fn folder(doc: &str, parent: &str, name: &str) -> DriveChange {
    DriveChange::Folder {
        doc: doc.into(),
        parent: Some(parent.into()),
        restore_parent: None,
        name: Some(name.into()),
        birth_ms: Some(T0),
        tag: Some("t1".into()),
        count_bytes: None,
        count_files: None,
    }
}

fn file(doc: &str, parent: &str, name: &str, ext: &str, tag: &str, size: i64) -> [DriveChange; 2] {
    [
        DriveChange::Structure {
            doc: doc.into(),
            parent: Some(parent.into()),
            restore_parent: None,
            name: Some(name.into()),
            extension: Some(ext.into()),
            birth_ms: Some(T0),
            mtime_ms: Some(T0),
            opened_ms: None,
            tag: Some(format!("s{tag}")),
        },
        DriveChange::Content {
            doc: doc.into(),
            size: Some(size),
            mtime_ms: Some(T0),
            checksum: Some(format!("AQ{tag}")),
            thumb_checksum: None,
            thumb_size: None,
            extension: Some(ext.into()),
            tag: Some(format!("c{tag}")),
        },
    ]
}

struct Drive {
    w: World,
    zone: DriveZoneId,
}

/// Account A's drive: Docs/Report.pdf and Notes.txt at the top, laid out
/// and downloaded.
fn drive() -> Drive {
    let w = world();
    let actor = Actor::user(w.alice);
    w.cat
        .writer()
        .unwrap()
        .set_files_settings(
            &actor,
            w.acc_a,
            &FilesUpdate {
                enabled: true,
                dir: Some("/icloud/alpha-files"),
                options: None,
            },
            T0,
        )
        .unwrap();
    let zone = w
        .cat
        .writer()
        .unwrap()
        .upsert_drive_zone(
            w.acc_a,
            CkDatabase::Private,
            CLOUD_DOCS_ZONE,
            None,
            true,
            T0,
        )
        .unwrap();
    let mut changes = vec![
        DriveChange::Folder {
            doc: "root".into(),
            parent: None,
            restore_parent: None,
            name: Some(String::new()),
            birth_ms: None,
            tag: Some("r".into()),
            count_bytes: None,
            count_files: None,
        },
        folder("D1", "root", "Docs"),
    ];
    changes.extend(file("F1", "D1", "Report", "pdf", "1", 300));
    changes.extend(file("F2", "root", "Notes", "txt", "2", 20));
    let mut wr = w.cat.writer().unwrap();
    let generation = wr.begin_drive_listing(zone, T0).unwrap();
    let stats = wr
        .apply_drive_changes(
            zone,
            &DriveBatch {
                changes: &changes,
                token: Some("tok-1"),
                enumeration: Some(generation),
                complete: true,
            },
            None,
            T0,
        )
        .unwrap();
    assert_eq!(stats.added, 3, "{stats:?}");
    drop(wr);
    lay_out(&w.cat, w.acc_a);
    let mut wr = w.cat.writer().unwrap();
    for t in w
        .cat
        .reader()
        .unwrap()
        .drive_download_queue(w.acc_a, T0, 100)
        .unwrap()
    {
        wr.record_drive_download(
            w.acc_a,
            &DriveDownloaded {
                item: t.item,
                content_tag: t.content_tag.as_deref(),
                size: t.size.unwrap(),
                checksum: t.checksum.as_deref(),
                mtime_ms: t.mtime_ms,
                local_path: &t.local_path,
                sha256: &[1, 2, 3],
                checksum_ok: Some(true),
                previous_path: None,
                keep_days: 30,
            },
            None,
            T0,
        )
        .unwrap();
    }
    drop(wr);
    Drive { w, zone }
}

/// The engine's layout, simply: every item in the tree, paths from names.
fn lay_out(cat: &Catalog, account: AccountId) {
    let rows = cat.reader().unwrap().drive_tree(account).unwrap();
    let by_doc: std::collections::HashMap<String, &DriveTreeRow> =
        rows.iter().map(|r| (r.doc.clone(), r)).collect();
    let path = |r: &DriveTreeRow| -> Option<String> {
        if r.doc == "root" {
            return None;
        }
        let mut parts = vec![r.display_name()];
        let mut at = r.parent_doc.clone();
        while let Some(p) = at {
            if p == "root" {
                break;
            }
            let pr = by_doc[&p];
            parts.push(pr.display_name());
            at = pr.parent_doc.clone();
        }
        parts.reverse();
        Some(parts.join("/"))
    };
    let layout: Vec<DriveLayout> = rows
        .iter()
        .map(|r| {
            let p = path(r);
            DriveLayout {
                item: r.id,
                moved_from: r.local_path.clone().filter(|old| p.as_ref() != Some(old)),
                local_path: p,
                in_tree: true,
                selected: true,
                search_path: String::new(),
                icloud: None,
            }
        })
        .collect();
    cat.writer()
        .unwrap()
        .apply_drive_layout(account, &layout, None, T0)
        .unwrap();
}

fn root_of(cat: &Catalog, v: &Viewer) -> DriveItemId {
    cat.reader().unwrap().drive_locations(v).unwrap()[0]
        .root
        .unwrap()
}

#[test]
fn owners_and_viewers_with_files_see_them_others_do_not() {
    let d = drive();
    let w = &d.w;
    let r = w.cat.reader().unwrap();
    let alice = viewer(&w.cat, w.alice);
    let locs = r.drive_locations(&alice).unwrap();
    assert_eq!(locs.len(), 1);
    assert_eq!(locs[0].files, 2);
    let root = locs[0].root.unwrap();
    let page = r
        .drive_folder(&alice, root, DriveSort::Name, false, 0, 50)
        .unwrap()
        .unwrap();
    let names: Vec<&str> = page.items.iter().map(|(e, _)| e.name.as_str()).collect();
    assert_eq!(names, ["Docs", "Notes.txt"], "folders first");
    assert_eq!(page.items[0].1, 1, "Docs holds one item");
    let docs = page.items[0].0.id;

    // Bob views account A's photos only: no files.
    w.cat
        .writer()
        .unwrap()
        .grant_access(
            &Actor::user(w.alice),
            w.acc_a,
            w.bob,
            AccessRole::Viewer,
            T0,
        )
        .unwrap();
    let bob = viewer(&w.cat, w.bob);
    assert!(r.visible_accounts(&bob).unwrap().contains(&w.acc_a));
    // His own (account B, not turned on) is listed; A's drive is not.
    let bob_drives = r.drive_locations(&bob).unwrap();
    assert!(bob_drives.iter().all(|l| l.account != w.acc_a));
    assert!(
        bob_drives
            .iter()
            .any(|l| l.account == w.acc_b && !l.config.enabled)
    );
    assert!(
        r.drive_folder(&bob, docs, DriveSort::Name, false, 0, 50)
            .unwrap()
            .is_none()
    );
    assert!(r.drive_detail(&bob, docs).unwrap().is_none());
    assert_eq!(
        r.drive_search(&bob, "Report", None, 0, 10).unwrap().total,
        0
    );
    // The administrator without a grant: nothing.
    let admin = viewer(&w.cat, w.admin);
    assert!(r.drive_locations(&admin).unwrap().is_empty());
    assert!(r.drive_detail(&admin, docs).unwrap().is_none());
    // Nor the super administrator.
    let root_user = viewer(&w.cat, w.root);
    assert!(r.drive_locations(&root_user).unwrap().is_empty());
    assert!(r.drive_detail(&root_user, docs).unwrap().is_none());

    // Files for Bob, then taken away again.
    w.cat
        .writer()
        .unwrap()
        .set_viewer_files(&Actor::user(w.alice), w.acc_a, w.bob, true, T0)
        .unwrap();
    assert!(r.drive_detail(&bob, docs).unwrap().is_some());
    assert_eq!(r.drive_search(&bob, "rep", None, 0, 10).unwrap().total, 1);
    let grants = r.account_grants(w.acc_a).unwrap();
    assert!(grants.iter().any(|g| g.user == w.bob && g.files));
    w.cat
        .writer()
        .unwrap()
        .set_viewer_files(&Actor::user(w.alice), w.acc_a, w.bob, false, T0)
        .unwrap();
    assert!(r.drive_detail(&bob, docs).unwrap().is_none());
    // Bob cannot give himself the files.
    assert!(matches!(
        w.cat
            .writer()
            .unwrap()
            .set_viewer_files(&Actor::user(w.bob), w.acc_a, w.bob, true, T0),
        Err(Error::Forbidden(_))
    ));
}

#[test]
fn tokens_need_drive_read_and_their_creators_sight() {
    let d = drive();
    let w = &d.w;
    let make = |scopes: &[TokenScope], hash: &[u8]| {
        w.cat
            .writer()
            .unwrap()
            .create_api_token(
                &Actor::user(w.root),
                &NewApiToken {
                    name: "t",
                    token_hash: hash,
                    hint: Some("icv_test"),
                    scopes,
                    accounts: &[w.acc_a],
                    namespace: None,
                    expires_at: None,
                },
                T0,
            )
            .unwrap()
    };
    // Alice shares her photos and files with the super administrator.
    let mut wr = w.cat.writer().unwrap();
    wr.grant_access(
        &Actor::user(w.alice),
        w.acc_a,
        w.root,
        AccessRole::Viewer,
        T0,
    )
    .unwrap();
    wr.set_viewer_files(&Actor::user(w.alice), w.acc_a, w.root, true, T0)
        .unwrap();
    drop(wr);
    make(&[TokenScope::CatalogRead, TokenScope::FilesRead], b"h1");
    make(&[TokenScope::DriveRead], b"h2");
    let r = w.cat.reader().unwrap();
    let photos = r.viewer_for_api_token(b"h1").unwrap().unwrap();
    let files = r.viewer_for_api_token(b"h2").unwrap().unwrap();
    assert!(matches!(
        r.drive_locations(&photos),
        Err(Error::Forbidden(_))
    ));
    let locs = r.drive_locations(&files).unwrap();
    assert_eq!(locs.len(), 1);
    assert!(
        r.drive_detail(&files, locs[0].root.unwrap())
            .unwrap()
            .is_some()
    );
    // A token without drive:read pulls no file events; one with it only them.
    let pulled = r.events(&photos, None, 100).unwrap();
    assert!(pulled.iter().all(|e| !is_file_kind(&e.kind)));
    let pulled = r.events(&files, None, 100).unwrap();
    assert!(!pulled.is_empty());
    assert!(pulled.iter().all(|e| is_file_kind(&e.kind)), "{pulled:?}");
    assert_eq!(
        pulled.iter().filter(|e| e.kind == FILE_ADDED).count(),
        2,
        "one file.added per file"
    );
}

#[test]
fn removed_folders_go_to_the_trash_whole_and_come_back_whole() {
    let d = drive();
    let w = &d.w;
    let alice = viewer(&w.cat, w.alice);
    let r = w.cat.reader().unwrap();
    let root = root_of(&w.cat, &alice);
    let top = r
        .drive_folder(&alice, root, DriveSort::Name, false, 0, 50)
        .unwrap()
        .unwrap();
    let docs = top.items[0].0.id;
    // Bob (photos only) may not remove; Alice may.
    assert!(matches!(
        w.cat.writer().unwrap().trash_drive_items(
            &Actor::user(w.bob),
            w.acc_a,
            &[docs],
            TrashReason::Removed,
            T0
        ),
        Err(Error::Forbidden(_))
    ));
    let n = w
        .cat
        .writer()
        .unwrap()
        .trash_drive_items(
            &Actor::user(w.alice),
            w.acc_a,
            &[docs],
            TrashReason::Removed,
            T0 + HOUR,
        )
        .unwrap();
    assert_eq!(n, 1);
    let top = r
        .drive_folder(&alice, root, DriveSort::Name, false, 0, 50)
        .unwrap()
        .unwrap();
    assert_eq!(top.total, 1, "Docs left the folder");
    let trash = r.drive_trash(&alice, None, 0, 50).unwrap();
    assert_eq!(trash.total, 1);
    assert_eq!(trash.items[0].nested, 1, "Report went along");
    assert_eq!(trash.items[0].bytes, 300);
    assert_eq!(r.drive_figures(w.acc_a).unwrap().files, 1);

    w.cat
        .writer()
        .unwrap()
        .restore_drive_items(&Actor::user(w.alice), w.acc_a, &[docs], T0 + 2 * HOUR)
        .unwrap();
    assert_eq!(r.drive_trash(&alice, None, 0, 50).unwrap().total, 0);
    assert_eq!(r.drive_figures(w.acc_a).unwrap().files, 2);

    // Remove and clear: rows go, tombstones keep them from coming back.
    w.cat
        .writer()
        .unwrap()
        .trash_drive_items(
            &Actor::user(w.alice),
            w.acc_a,
            &[docs],
            TrashReason::Removed,
            T0 + 3 * HOUR,
        )
        .unwrap();
    let (files, folders) = w
        .cat
        .writer()
        .unwrap()
        .drive_purge_plan(w.acc_a, &[docs])
        .unwrap();
    assert_eq!(files, ["Docs/Report.pdf"]);
    assert_eq!(folders, ["Docs"]);
    let purged = w
        .cat
        .writer()
        .unwrap()
        .purge_drive_items(
            &Actor::user(w.alice),
            w.acc_a,
            &[docs],
            "now",
            T0 + 4 * HOUR,
        )
        .unwrap();
    assert_eq!(purged, 1);
    assert!(r.drive_detail(&alice, docs).unwrap().is_none());
    let again: Vec<DriveChange> = file("F1", "D1", "Report", "pdf", "1", 300).into();
    let stats = w
        .cat
        .writer()
        .unwrap()
        .apply_drive_changes(
            d.zone,
            &DriveBatch {
                changes: &again,
                token: Some("tok-2"),
                enumeration: None,
                complete: false,
            },
            None,
            T0 + 5 * HOUR,
        )
        .unwrap();
    assert_eq!(stats.purged_skipped, 2);
    let audit = w
        .cat
        .reader()
        .unwrap()
        .audit_log(&AuditFilter {
            account: None,
            actions: &[],
            actor: None,
            acting_as: None,
            person: None,
            acting: None,
            since: None,
            before: None,
            limit: 500,
        })
        .unwrap();
    for action in [
        "files.enable",
        "files.trash",
        "files.restore",
        "files.purge",
    ] {
        assert!(audit.iter().any(|a| a.action == action), "{action}");
    }
    let _ = json!(null);
}

#[test]
fn what_leaves_icloud_stays_and_is_listed_once() {
    let d = drive();
    let w = &d.w;
    let alice = viewer(&w.cat, w.alice);
    let r = w.cat.reader().unwrap();
    // Docs (with Report) is deleted in iCloud.
    let gone = [
        DriveChange::Deleted {
            doc: "D1".into(),
            record: DeletedRecord::Folder,
        },
        DriveChange::Deleted {
            doc: "F1".into(),
            record: DeletedRecord::Structure,
        },
    ];
    let stats = w
        .cat
        .writer()
        .unwrap()
        .apply_drive_changes(
            d.zone,
            &DriveBatch {
                changes: &gone,
                token: Some("tok-2"),
                enumeration: None,
                complete: false,
            },
            None,
            T0 + HOUR,
        )
        .unwrap();
    assert_eq!(stats.left_icloud, 2);
    let root = root_of(&w.cat, &alice);
    let top = r
        .drive_folder(&alice, root, DriveSort::Name, false, 0, 50)
        .unwrap()
        .unwrap();
    assert_eq!(top.total, 2, "still in its place");
    let left = r.drive_left_icloud(&alice, None, T0, 0, 50).unwrap();
    assert_eq!(left.total, 1, "the folder is one row");
    assert_eq!(left.items[0].entry.name, "Docs");
    assert_eq!(left.items[0].nested, 1);
    let f = r.drive_figures(w.acc_a).unwrap();
    assert_eq!(f.only_in_vault, 1);
    let events = r.events(&alice, None, 100).unwrap();
    assert_eq!(
        events
            .iter()
            .filter(|e| e.kind == FILE_DELETED_IN_ICLOUD)
            .count(),
        2
    );
}

/// The bytes of account A's files of iCloud Drive: what the catalog
/// keeps (checked against the files it records), and the sum of the daily
/// figures.
fn drive_bytes(w: &World) -> (i64, i64) {
    let r = w.cat.reader().unwrap();
    let usage = r
        .storage_usage(false)
        .unwrap()
        .get(&w.acc_a)
        .map_or(0, |u| u.bytes.drive);
    let counted: i64 = rusqlite::Connection::open(w.cat.path().unwrap())
        .unwrap()
        .query_row(
            "SELECT coalesce(sum(local_size), 0) FROM drive_files
             WHERE account_id = ?1 AND local_path IS NOT NULL",
            [w.acc_a],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(usage, counted);
    let ledger = r
        .storage_days(0)
        .unwrap()
        .iter()
        .filter(|d| d.account == w.acc_a && d.kind == StorageKind::Drive)
        .map(StorageDay::net)
        .sum();
    (usage, ledger)
}

#[test]
fn the_daily_figures_follow_new_contents_and_earlier_ones_dropped() {
    let d = drive();
    let w = &d.w;
    assert_eq!(drive_bytes(w), (320, 320));
    // New contents: Report's earlier one is kept, Notes' replaced.
    let mut changes: Vec<DriveChange> = file("F1", "D1", "Report", "pdf", "3", 400).into();
    changes.extend(file("F2", "root", "Notes", "txt", "4", 30));
    w.cat
        .writer()
        .unwrap()
        .apply_drive_changes(
            d.zone,
            &DriveBatch {
                changes: &changes,
                token: Some("tok-2"),
                enumeration: None,
                complete: false,
            },
            None,
            T0 + HOUR,
        )
        .unwrap();
    let queue = w
        .cat
        .reader()
        .unwrap()
        .drive_download_queue(w.acc_a, T0 + HOUR, 100)
        .unwrap();
    assert_eq!(queue.len(), 2);
    let mut wr = w.cat.writer().unwrap();
    for t in queue {
        let keep = t.local_path.ends_with(".pdf");
        wr.record_drive_download(
            w.acc_a,
            &DriveDownloaded {
                item: t.item,
                content_tag: t.content_tag.as_deref(),
                size: t.size.unwrap(),
                checksum: t.checksum.as_deref(),
                mtime_ms: t.mtime_ms,
                local_path: &t.local_path,
                sha256: &[4, 5, 6],
                checksum_ok: Some(true),
                previous_path: keep.then_some(".versions/Report.pdf"),
                keep_days: 30,
            },
            None,
            T0 + HOUR,
        )
        .unwrap();
    }
    drop(wr);
    assert_eq!(drive_bytes(w), (300 + 400 + 30, 730));
    // The earlier content past its keeping time is dropped.
    let mut wr = w.cat.writer().unwrap();
    let due = wr.drive_versions_due(w.acc_a, T0 + 40 * DAY).unwrap();
    assert_eq!(due.len(), 1);
    let ids: Vec<DriveFileId> = due.into_iter().map(|(id, _)| id).collect();
    wr.drop_drive_files(&ids).unwrap();
    drop(wr);
    assert_eq!(drive_bytes(w), (430, 430));
}
