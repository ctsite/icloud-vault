//! Checking the vault's files again, as a sync does at its end: what a
//! verdict changes, the byte budget, accounts whose folders are moving,
//! files that change while they are checked, the statements a batch
//! costs, and checking again on request the files that can no longer be
//! retrieved from iCloud. `recheck_perf.rs` measures it on a large catalog.

mod common;

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use common::*;
use icv_catalog::{
    Actor, AssetId, Catalog, CatalogOptions, Destination, Downloaded, FileId, Folders,
    FreeSpaceRules, MoveCause, NewFolderMove, Readiness, RunStatus, StatementCounts,
};
use icv_engine::hooks::{HookFuture, HookPoint, Hooks};
use icv_engine::{
    Engine, EngineError, FileSessionStore, SyncMode, SyncReport, SyncRequest, VerifyReport,
};
use icv_testkit::collections::other_user;
use sha2::{Digest, Sha256};

/// Confirmed long ago, and the time the checks below count as recent.
const LONG_AGO: i64 = 1000;
const RECENT: i64 = 2000;

/// `n` photos synced, their backup files (the originals) last confirmed
/// long ago: id and path, in id order.
fn synced(n: u64) -> (Harness, Vec<(FileId, String)>) {
    let h = Harness::new();
    h.fake.add_photos(0, n);
    let r = h.sync(SyncMode::Auto);
    assert_eq!(r.status, RunStatus::Succeeded, "{:?}", r.error);
    let conn = rusqlite::Connection::open(&h.catalog_path).unwrap();
    conn.execute(
        "UPDATE asset_files SET verified_at = ?1 WHERE destination = 'backup'",
        [LONG_AGO],
    )
    .unwrap();
    let files = conn
        .prepare("SELECT id, local_path FROM asset_files WHERE destination = 'backup' ORDER BY id")
        .unwrap()
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
        .unwrap()
        .collect::<rusqlite::Result<Vec<_>>>()
        .unwrap();
    assert_eq!(files.len(), usize::try_from(n).unwrap());
    (h, files)
}

/// A file's row, every column; `None` once it is gone.
fn row_at(catalog: &Path, file: FileId) -> Option<Vec<rusqlite::types::Value>> {
    let conn = rusqlite::Connection::open(catalog).unwrap();
    let mut stmt = conn
        .prepare("SELECT * FROM asset_files WHERE id = ?1")
        .unwrap();
    let n = stmt.column_count();
    stmt.query_row([file], |r| (0..n).map(|i| r.get(i)).collect())
        .ok()
}

fn file_state(h: &Harness, file: FileId) -> (String, Option<i64>, Option<String>) {
    rusqlite::Connection::open(&h.catalog_path)
        .unwrap()
        .query_row(
            "SELECT state, verified_at, last_error FROM asset_files WHERE id = ?1",
            [file],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .unwrap()
}

fn damage(h: &Harness, path: &str) {
    let p = h.backup.join(path);
    let mut bytes = std::fs::read(&p).unwrap();
    bytes[0] ^= 0xFF;
    std::fs::write(&p, bytes).unwrap();
}

fn recheck(h: &Harness, engine: &Engine, files: usize, bytes: u64) -> VerifyReport {
    runtime()
        .block_on(engine.recheck_stale(h.account, RECENT, files, bytes))
        .unwrap()
}

/// The item a file is the original of.
fn asset_of(h: &Harness, file: FileId) -> AssetId {
    rusqlite::Connection::open(&h.catalog_path)
        .unwrap()
        .query_row(
            "SELECT a.id FROM asset_files f JOIN masters m ON m.id = f.master_id
             JOIN assets a ON a.library_id = m.library_id AND a.master_record = m.record_name
             WHERE f.id = ?1",
            [file],
            |r| r.get(0),
        )
        .unwrap()
}

#[test]
fn damaged_and_missing_files_are_queued_and_those_gone_from_icloud_noted() {
    let h = Harness::new();
    let a = h.fake.add_photos(0, 4);
    assert_eq!(h.sync(SyncMode::Auto).status, RunStatus::Succeeded);
    h.fake.expunge(&a[0]);
    assert_eq!(h.sync(SyncMode::Auto).status, RunStatus::Succeeded);
    let conn = rusqlite::Connection::open(&h.catalog_path).unwrap();
    conn.execute(
        "UPDATE asset_files SET verified_at = ?1 WHERE destination = 'backup'",
        [LONG_AGO],
    )
    .unwrap();
    let files: Vec<(FileId, String)> = conn
        .prepare("SELECT id, local_path FROM asset_files WHERE destination = 'backup' ORDER BY id")
        .unwrap()
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap();
    // IMG_0000 is no longer in iCloud.
    let by_name = |n: &str| files.iter().find(|f| f.1.ends_with(n)).unwrap().clone();
    let (gone, gone_path) = by_name("IMG_0000.HEIC");
    let (hurt, hurt_path) = by_name("IMG_0001.HEIC");
    let (lost, lost_path) = by_name("IMG_0002.HEIC");
    let (fine, _) = by_name("IMG_0003.HEIC");
    damage(&h, &gone_path);
    damage(&h, &hurt_path);
    std::fs::remove_file(h.backup.join(&lost_path)).unwrap();
    let rt = runtime();
    let engine = h.engine_with(h.config(), &rt);
    let r = recheck(&h, &engine, 100, u64::MAX);
    assert_eq!(
        (r.checked, r.ok, r.wrong_hash, r.missing, r.changed),
        (4, 1, 2, 1, 0),
        "{r:?}"
    );
    assert_eq!((r.requeued, r.unrecoverable), (2, 1), "{r:?}");
    let (state, at, error) = file_state(&h, hurt);
    assert_eq!(
        (state.as_str(), at, error.as_deref()),
        ("pending", None, Some("verification: hash"))
    );
    let (state, at, error) = file_state(&h, lost);
    assert_eq!(
        (state.as_str(), at, error.as_deref()),
        ("pending", None, Some("verification: missing"))
    );
    let (state, at, error) = file_state(&h, gone);
    assert_eq!(
        (state.as_str(), at, error.as_deref()),
        (
            "verified",
            None,
            Some("verification: hash; no longer in iCloud")
        )
    );
    let (state, at, error) = file_state(&h, fine);
    assert_eq!((state.as_str(), error), ("verified", None));
    assert!(at.unwrap() > RECENT);
    // The next sync downloads the two again; the other stays as it is.
    let s = h.sync(SyncMode::Auto);
    assert_eq!(s.downloads.files, 2, "{:?}", s.downloads);
    assert_eq!(file_state(&h, hurt).0, "verified");
    assert_eq!(file_state(&h, lost).0, "verified");
}

#[test]
fn a_recheck_keeps_what_freeing_space_relies_on() {
    let (h, files) = synced(3);
    let assets: Vec<AssetId> = files.iter().map(|f| asset_of(&h, f.0)).collect();
    let readiness = |h: &Harness| -> Vec<Readiness> {
        let items = h
            .catalog()
            .reader()
            .unwrap()
            .free_space_items_by_id(
                h.account,
                &assets,
                FreeSpaceRules {
                    checked_since: RECENT,
                },
            )
            .unwrap();
        assets
            .iter()
            .map(|a| items.iter().find(|i| i.asset == *a).unwrap().readiness)
            .collect()
    };
    assert_eq!(readiness(&h), [Readiness::NotRechecked; 3]);
    damage(&h, &files[1].1);
    let rt = runtime();
    let engine = h.engine_with(h.config(), &rt);
    let r = recheck(&h, &engine, 100, u64::MAX);
    assert_eq!((r.ok, r.requeued), (2, 1), "{r:?}");
    assert_eq!(
        readiness(&h),
        [Readiness::Ready, Readiness::VerifyFailed, Readiness::Ready]
    );
}

#[test]
fn a_batch_stops_at_its_byte_budget_but_always_checks_its_first_file() {
    let (h, files) = synced(4);
    let rt = runtime();
    let engine = h.engine_with(h.config(), &rt);
    let confirmed = |h: &Harness| -> Vec<bool> {
        files
            .iter()
            .map(|f| file_state(h, f.0).1 != Some(LONG_AGO))
            .collect()
    };
    // Smaller than any file: the first one all the same.
    let r = recheck(&h, &engine, 100, 1);
    assert_eq!((r.checked, r.ok), (1, 1), "{r:?}");
    assert_eq!(confirmed(&h), [true, false, false, false]);
    // Just over the second one: it and the third.
    let size = std::fs::metadata(h.backup.join(&files[1].1)).unwrap().len();
    let r = recheck(&h, &engine, 100, size + 1);
    assert_eq!(r.checked, 2, "{r:?}");
    assert_eq!(confirmed(&h), [true, true, true, false]);
    // No budget, nothing.
    let r = recheck(&h, &engine, 100, 0);
    assert_eq!(r.checked, 0, "{r:?}");
    assert_eq!(confirmed(&h), [true, true, true, false]);
}

#[test]
fn a_batch_reads_its_files_in_one_go_and_writes_one_verdict_at_a_time() {
    let (h, _) = synced(6);
    let counts = Arc::new(StatementCounts::default());
    let cat = Catalog::open_with(
        &h.catalog_path,
        CatalogOptions {
            statements: Some(counts.clone()),
            ..CatalogOptions::default()
        },
    )
    .unwrap();
    let store = FileSessionStore::new(&h.sessions).unwrap();
    let engine = Engine::new(cat, h.config(), Arc::new(store), None);
    let conn = rusqlite::Connection::open(&h.catalog_path).unwrap();
    let mut reads = Vec::new();
    for n in [1, 2, 6] {
        conn.execute(
            "UPDATE asset_files SET verified_at = ?1 WHERE destination = 'backup'",
            [LONG_AGO],
        )
        .unwrap();
        let before = counts.tally();
        let r = recheck(&h, &engine, n, u64::MAX);
        let used = counts.tally().since(&before);
        assert_eq!(r.ok, u64::try_from(n).unwrap(), "{r:?}");
        // BEGIN IMMEDIATE, the UPDATE, COMMIT for each.
        assert_eq!(used.writer, 3 * r.ok, "{n} files");
        reads.push(used.reader);
    }
    assert!(reads.iter().all(|r| *r == reads[0]), "{reads:?}");
}

#[test]
fn an_account_whose_folders_are_moving_is_not_checked() {
    let (h, files) = synced(2);
    damage(&h, &files[0].1);
    let cat = h.catalog();
    let to = h.dir.path().join("icloud").join("elsewhere");
    let m = cat
        .writer()
        .unwrap()
        .request_folder_move(
            &Actor::system(),
            &NewFolderMove {
                account: h.account,
                cause: MoveCause::Upgrade,
                to: Folders::of_base(to.to_str().unwrap()),
                to_custom: false,
                plan_seq: 0,
                plan_group: 0,
                not_before: 0,
                owner_before: None,
                owner_after: None,
            },
            0,
        )
        .unwrap();
    cat.writer().unwrap().start_folder_move(m, 0).unwrap();
    let rt = runtime();
    let engine = h.engine_with(h.config(), &rt);
    let r = recheck(&h, &engine, 100, u64::MAX);
    assert_eq!(r, VerifyReport::default());
    let v = rt.block_on(engine.verify(Some(h.account), false)).unwrap();
    assert_eq!(v, VerifyReport::default());
    for (f, _) in &files {
        assert_eq!(
            file_state(&h, *f),
            ("verified".into(), Some(LONG_AGO), None)
        );
    }
}

/// Changes a file once it has been checked and before its verdict is
/// written, and keeps its row as the change left it.
struct Meddle {
    file: FileId,
    catalog: PathBuf,
    change: Box<dyn Fn() + Send + Sync>,
    after: Mutex<Option<Option<Vec<rusqlite::types::Value>>>>,
}

impl Hooks for Meddle {
    fn at(&self, point: HookPoint) -> Option<HookFuture> {
        if point
            == (HookPoint::Checked {
                file: self.file.get(),
            })
        {
            (self.change)();
            *self.after.lock().unwrap() = Some(row_at(&self.catalog, self.file));
        }
        None
    }
}

#[test]
fn a_file_that_changes_while_it_is_checked_keeps_what_changed_it() {
    type Change = fn(&Catalog, &Path, FileId, &str, &[u8]);
    let changes: [(&str, Change); 4] = [
        ("written again", |cat, root, file, path, good| {
            std::fs::write(root.join(path), good).unwrap();
            cat.writer()
                .unwrap()
                .complete_download(
                    file,
                    &Downloaded {
                        local_path: path,
                        size: i64::try_from(good.len()).unwrap(),
                        sha256: &Sha256::digest(good),
                        checksum_ok: Some(true),
                        verified: true,
                    },
                    None,
                    icv_catalog::time::now_ms(),
                )
                .unwrap();
        }),
        ("moved", |cat, root, file, path, _| {
            let to = format!("moved/{path}");
            std::fs::create_dir_all(root.join(&to).parent().unwrap()).unwrap();
            std::fs::rename(root.join(path), root.join(&to)).unwrap();
            cat.writer()
                .unwrap()
                .move_local_file(file, &to, icv_catalog::time::now_ms())
                .unwrap();
        }),
        ("queued again", |cat, _, file, _, _| {
            cat.writer()
                .unwrap()
                .record_verification(
                    file,
                    Some(icv_catalog::CheckProblem::Missing),
                    icv_catalog::time::now_ms(),
                )
                .unwrap();
        }),
        ("removed", |cat, root, file, path, _| {
            std::fs::remove_file(root.join(path)).unwrap();
            let p = cat.path().unwrap().to_owned();
            rusqlite::Connection::open(p)
                .unwrap()
                .execute("DELETE FROM asset_files WHERE id = ?1", [file])
                .unwrap();
        }),
    ];
    for (what, change) in changes {
        // Damaged (the verdict would queue it again), or intact (the
        // verdict would confirm it).
        for damaged in [true, false] {
            let (h, files) = synced(2);
            let (file, path) = files[0].clone();
            let good = std::fs::read(h.backup.join(&path)).unwrap();
            if damaged {
                damage(&h, &path);
            }
            let cat = h.catalog();
            let root = h.backup.clone();
            let meddle = Arc::new(Meddle {
                file,
                catalog: h.catalog_path.clone(),
                change: Box::new(move || change(&cat, &root, file, &path, &good)),
                after: Mutex::new(None),
            });
            let mut config = h.config();
            config.hooks = Some(meddle.clone());
            let rt = runtime();
            let engine = h.engine_with(config, &rt);
            let r = recheck(&h, &engine, 1, u64::MAX);
            let label = format!("{what}, damaged: {damaged}");
            assert_eq!(
                r,
                VerifyReport {
                    checked: 1,
                    changed: 1,
                    ..VerifyReport::default()
                },
                "{label}"
            );
            let after = meddle.after.lock().unwrap().clone();
            assert!(after.is_some(), "{label}: the change never ran");
            assert_eq!(Some(row_at(&h.catalog_path, file)), after, "{label}");
        }
    }
}

#[test]
fn a_full_check_counts_a_kept_copy_of_a_file_coming_again_without_recording_it() {
    let (h, files) = synced(2);
    // iCloud has a new version: the file is queued, its copy stays.
    rusqlite::Connection::open(&h.catalog_path)
        .unwrap()
        .execute(
            "UPDATE asset_files SET state = 'pending' WHERE id = ?1",
            [files[0].0],
        )
        .unwrap();
    let before = row_at(&h.catalog_path, files[0].0);
    let rt = runtime();
    let engine = h.engine_with(h.config(), &rt);
    let r = rt.block_on(engine.verify(Some(h.account), false)).unwrap();
    assert_eq!((r.checked, r.ok, r.changed), (4, 4, 0), "{r:?}");
    assert_eq!(row_at(&h.catalog_path, files[0].0), before);
    // Damaged, it is queued as before.
    damage(&h, &files[0].1);
    let r = rt.block_on(engine.verify(Some(h.account), false)).unwrap();
    assert_eq!((r.wrong_hash, r.requeued), (1, 1), "{r:?}");
}

#[test]
fn a_file_whose_item_goes_to_the_trash_while_it_is_checked_gets_its_verdict() {
    // Moving an item to the vault's trash leaves its files as they are
    // (until it is purged, which removes them): a verdict about one is
    // still true, as for an item already in the trash when the batch was
    // read.
    let (h, files) = synced(2);
    let items: Vec<AssetId> = files.iter().map(|f| asset_of(&h, f.0)).collect();
    for (_, path) in &files {
        damage(&h, path);
    }
    let trash = |cat: &Catalog, h: &Harness, item: AssetId| {
        let n = cat
            .writer()
            .unwrap()
            .trash_assets(
                &Actor::system(),
                h.account,
                &[item],
                icv_catalog::TrashReason::Removed,
                icv_catalog::time::now_ms(),
            )
            .unwrap();
        assert_eq!(n, 1);
    };
    trash(&h.catalog(), &h, items[1]);
    let cat = h.catalog();
    let (account, first) = (h.account, items[0]);
    let meddle = Arc::new(Meddle {
        file: files[0].0,
        catalog: h.catalog_path.clone(),
        change: Box::new(move || {
            let n = cat
                .writer()
                .unwrap()
                .trash_assets(
                    &Actor::system(),
                    account,
                    &[first],
                    icv_catalog::TrashReason::Removed,
                    icv_catalog::time::now_ms(),
                )
                .unwrap();
            assert_eq!(n, 1);
        }),
        after: Mutex::new(None),
    });
    let mut config = h.config();
    config.hooks = Some(meddle.clone());
    let rt = runtime();
    let engine = h.engine_with(config, &rt);
    let r = recheck(&h, &engine, 100, u64::MAX);
    assert!(
        meddle.after.lock().unwrap().is_some(),
        "the change never ran"
    );
    assert_eq!(
        (r.checked, r.wrong_hash, r.requeued, r.changed),
        (2, 2, 2, 0),
        "{r:?}"
    );
    for (f, _) in &files {
        assert_eq!(file_state(&h, *f).0, "pending");
    }
}

#[test]
fn files_no_longer_in_icloud_are_checked_again_on_request() {
    let h = Harness::new();
    let a = h.fake.add_photos(0, 3);
    assert_eq!(h.sync(SyncMode::Auto).status, RunStatus::Succeeded);
    h.fake.expunge(&a[0]);
    h.fake.expunge(&a[1]);
    assert_eq!(h.sync(SyncMode::Auto).status, RunStatus::Succeeded);
    let conn = rusqlite::Connection::open(&h.catalog_path).unwrap();
    conn.execute(
        "UPDATE asset_files SET verified_at = ?1 WHERE destination = 'backup'",
        [LONG_AGO],
    )
    .unwrap();
    let files: Vec<(FileId, String)> = conn
        .prepare("SELECT id, local_path FROM asset_files WHERE destination = 'backup' ORDER BY id")
        .unwrap()
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap();
    let by_name = |n: &str| files.iter().find(|f| f.1.ends_with(n)).unwrap().clone();
    let (hurt, hurt_path) = by_name("IMG_0000.HEIC");
    let (lost, lost_path) = by_name("IMG_0001.HEIC");
    let good = std::fs::read(h.backup.join(&hurt_path)).unwrap();
    damage(&h, &hurt_path);
    std::fs::remove_file(h.backup.join(&lost_path)).unwrap();
    let rt = runtime();
    let engine = h.engine_with(h.config(), &rt);
    let r = recheck(&h, &engine, 100, u64::MAX);
    assert_eq!(r.unrecoverable, 2, "{r:?}");
    let health = |h: &Harness| {
        h.catalog()
            .reader()
            .unwrap()
            .account_health(h.account, RECENT)
            .unwrap()
            .photos
    };
    assert_eq!(health(&h).unrecoverable, 2);
    // Refused while other work holds the account.
    let hold = engine.hold(h.account).unwrap();
    assert!(matches!(
        rt.block_on(engine.recheck_unrecoverable(h.account, 100, u64::MAX)),
        Err(EngineError::Busy)
    ));
    drop(hold);
    // Within the limits: the longest known first, the rest remain.
    let r = rt
        .block_on(engine.recheck_unrecoverable(h.account, 1, u64::MAX))
        .unwrap();
    assert_eq!((r.report.checked, r.remaining), (1, 1), "{r:?}");
    // One is put back from a backup of the NAS: it leaves the list; the
    // other is still missing and stays.
    std::fs::write(h.backup.join(&hurt_path), &good).unwrap();
    let r = rt
        .block_on(engine.recheck_unrecoverable(h.account, 100, u64::MAX))
        .unwrap();
    assert_eq!(
        (
            r.report.checked,
            r.report.ok,
            r.report.missing,
            r.report.unrecoverable
        ),
        (2, 1, 1, 1),
        "{r:?}"
    );
    assert_eq!(r.remaining, 0);
    let (state, at, error) = file_state(&h, hurt);
    assert_eq!((state.as_str(), error), ("verified", None));
    assert!(at.is_some_and(|t| t > RECENT));
    assert_eq!(
        file_state(&h, lost).2.as_deref(),
        Some("verification: missing; no longer in iCloud")
    );
    let f = health(&h);
    assert_eq!((f.unrecoverable, f.intact), (1, 2));
    // Its item is back in iCloud (a sync saw it): the next sync's checks
    // take it again and queue it.
    conn.execute_batch(&format!(
        "UPDATE asset_files SET remote_removed_at = NULL WHERE id = {id};
         UPDATE masters SET icloud_state = 0
         WHERE id = (SELECT master_id FROM asset_files WHERE id = {id});",
        id = lost.get()
    ))
    .unwrap();
    let r = recheck(&h, &engine, 100, u64::MAX);
    assert_eq!((r.checked, r.missing, r.requeued), (1, 1, 1), "{r:?}");
    assert_eq!(file_state(&h, lost).0, "pending");
}

#[test]
fn the_shared_albums_files_are_checked_again_and_kept_apart() {
    let h = Harness::with_account_folder(Fake::start());
    h.fake.add_photos(0, 1);
    let zone = h.fake.shared_collection("Lisbon", false);
    h.fake.collection_photo(&zone, 1, &other_user(1), 1);
    h.fake.collection_photo(&zone, 2, &other_user(1), 1);
    assert_eq!(h.sync(SyncMode::Auto).status, RunStatus::Succeeded);
    let conn = rusqlite::Connection::open(&h.catalog_path).unwrap();
    let age = || {
        conn.execute(
            "UPDATE asset_files SET verified_at = ?1
             WHERE destination IN ('backup', 'shared_albums')",
            [LONG_AGO],
        )
        .unwrap()
    };
    assert_eq!(age(), 3);
    let rt = runtime();
    let engine = h.engine_with(h.config(), &rt);
    // Found where they were written, all of them.
    let r = recheck(&h, &engine, 100, u64::MAX);
    assert_eq!((r.checked, r.ok, r.missing), (3, 3, 0), "{r:?}");
    let health = || {
        h.catalog()
            .reader()
            .unwrap()
            .account_health(h.account, RECENT)
            .unwrap()
    };
    let f = health();
    assert_eq!((f.photos.intact, f.photos.recently_confirmed), (1, 1));
    assert_eq!(
        (f.shared_albums.intact, f.shared_albums.recently_confirmed),
        (2, 2)
    );
    // Both downloaded against iCloud's checksums.
    assert_eq!((f.photos.size_only, f.shared_albums.size_only), (0, 0));
    // No longer shared: a damaged file of the album cannot be retrieved.
    h.fake.collection_listed(&zone, false);
    assert_eq!(h.sync(SyncMode::Auto).status, RunStatus::Succeeded);
    let dir = h.root(Destination::SharedAlbums).join("Lisbon");
    let path = dir.join("IMG_0001.HEIC");
    let mut bytes = std::fs::read(&path).unwrap();
    bytes[0] ^= 0xFF;
    std::fs::write(&path, bytes).unwrap();
    age();
    let r = recheck(&h, &engine, 100, u64::MAX);
    assert_eq!((r.wrong_hash, r.unrecoverable), (1, 1), "{r:?}");
    let f = health();
    assert_eq!(
        (f.shared_albums.unrecoverable, f.shared_albums.intact),
        (1, 1)
    );
    assert_eq!((f.photos.unrecoverable, f.photos.awaiting), (0, 0));
}

#[test]
fn checking_again_on_request_waits_for_moving_folders() {
    let (h, files) = synced(1);
    let cat = h.catalog();
    cat.writer()
        .unwrap()
        .record_verification(
            files[0].0,
            Some(icv_catalog::CheckProblem::Missing),
            icv_catalog::time::now_ms(),
        )
        .unwrap();
    let to = h.dir.path().join("icloud").join("elsewhere");
    let m = cat
        .writer()
        .unwrap()
        .request_folder_move(
            &Actor::system(),
            &NewFolderMove {
                account: h.account,
                cause: MoveCause::Upgrade,
                to: Folders::of_base(to.to_str().unwrap()),
                to_custom: false,
                plan_seq: 0,
                plan_group: 0,
                not_before: 0,
                owner_before: None,
                owner_after: None,
            },
            0,
        )
        .unwrap();
    cat.writer().unwrap().start_folder_move(m, 0).unwrap();
    let rt = runtime();
    let engine = h.engine_with(h.config(), &rt);
    assert!(matches!(
        rt.block_on(engine.recheck_unrecoverable(h.account, 100, u64::MAX)),
        Err(EngineError::FolderMoving)
    ));
}

/// A sync whose failed downloads are due again at once.
fn sync_now(h: &Harness) -> SyncReport {
    let rt = runtime();
    let mut c = h.config();
    c.retry.base_delay_ms = 0;
    let engine = h.engine_with(c, &rt);
    rt.block_on(engine.sync_account(h.account, SyncRequest::new(SyncMode::Auto)))
        .unwrap()
}

/// State, whether the download matched iCloud's checksum, and the problem
/// of a file.
fn check_row(h: &Harness, file: FileId) -> (String, Option<bool>, Option<String>) {
    rusqlite::Connection::open(&h.catalog_path)
        .unwrap()
        .query_row(
            "SELECT state, checksum_ok, check_problem FROM asset_files WHERE id = ?1",
            [file],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .unwrap()
}

/// The backup files of a synced account by name: id and path.
fn backup_files(h: &Harness) -> Vec<(FileId, String)> {
    rusqlite::Connection::open(&h.catalog_path)
        .unwrap()
        .prepare("SELECT id, local_path FROM asset_files WHERE destination = 'backup' ORDER BY id")
        .unwrap()
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap()
}

#[test]
fn a_check_does_not_put_back_a_copy_older_than_icloud_s_version() {
    let h = Harness::new();
    let a = h.fake.add_photos(0, 3);
    assert_eq!(h.sync(SyncMode::Auto).status, RunStatus::Succeeded);
    let files = backup_files(&h);
    let by_name = |n: &str| files.iter().find(|f| f.1.ends_with(n)).unwrap().clone();
    let (kept, kept_path) = by_name("IMG_0000.HEIC");
    let (lost, lost_path) = by_name("IMG_0001.HEIC");
    let (fine, _) = by_name("IMG_0002.HEIC");
    let rt = runtime();
    let engine = h.engine_with(h.config(), &rt);
    let verify = || rt.block_on(engine.verify(Some(h.account), false)).unwrap();
    let health = || {
        h.catalog()
            .reader()
            .unwrap()
            .account_health(h.account, RECENT)
            .unwrap()
            .photos
    };
    // 1. Found missing while iCloud has them: queued again.
    let old: Vec<Vec<u8>> = [&kept_path, &lost_path]
        .iter()
        .map(|p| std::fs::read(h.backup.join(p)).unwrap())
        .collect();
    for p in [&kept_path, &lost_path] {
        std::fs::remove_file(h.backup.join(p)).unwrap();
    }
    let v = verify();
    assert_eq!((v.missing, v.requeued), (2, 2), "{v:?}");
    // 2. iCloud has new versions; their downloads fail for now.
    let mut keys = Vec::new();
    for item in &a[..2] {
        h.fake.replace_original(item);
        let key = h.fake.item(item).original;
        h.fake.fail_file(&key, Fault::Corrupt);
        keys.push(key);
    }
    let r = sync_now(&h);
    assert_eq!(r.status, RunStatus::Succeeded, "{:?}", r.error);
    assert_eq!(
        (r.downloads.files, r.downloads.failed),
        (0, 2),
        "{:?}",
        r.downloads
    );
    // 3. The old copies are back on the disk, as they were written.
    for (p, bytes) in [&kept_path, &lost_path].iter().zip(&old) {
        std::fs::write(h.backup.join(p), bytes).unwrap();
    }
    let rows = |h: &Harness| [kept, lost].map(|f| row_at(&h.catalog_path, f));
    let before = rows(&h);
    // 4. `verify` finds them as written, and puts neither back.
    let v = verify();
    assert_eq!(
        (v.outdated, v.changed, v.requeued, v.unrecoverable),
        (2, 0, 0, 0),
        "{v:?}"
    );
    assert_eq!(v.ok + v.outdated, v.checked, "{v:?}");
    assert_eq!(rows(&h), before);
    // Nor does a sync's check: it reads written files only.
    rusqlite::Connection::open(&h.catalog_path)
        .unwrap()
        .execute(
            "UPDATE asset_files SET verified_at = ?1 WHERE id = ?2",
            rusqlite::params![LONG_AGO, fine],
        )
        .unwrap();
    let r = recheck(&h, &engine, 100, u64::MAX);
    assert_eq!((r.checked, r.ok), (1, 1), "{r:?}");
    assert_eq!(rows(&h), before);
    let f = health();
    assert_eq!(
        (f.intact, f.awaiting, f.unrecoverable, f.size_only),
        (1, 2, 0, 0)
    );
    // One of them leaves iCloud before its new version is downloaded:
    // checked again on request, its old copy does not take its place.
    h.fake.expunge(&a[1]);
    assert_eq!(sync_now(&h).status, RunStatus::Succeeded);
    let r = rt
        .block_on(engine.recheck_unrecoverable(h.account, 100, u64::MAX))
        .unwrap();
    assert_eq!(
        (r.report.checked, r.report.outdated, r.remaining),
        (1, 1, 0),
        "{r:?}"
    );
    assert_eq!(r.report.ok, 0);
    let f = health();
    assert_eq!((f.awaiting, f.unrecoverable), (1, 1));
    // 5. The other one's new version is downloaded once iCloud gives it.
    h.fake.clear_file_faults();
    pause(1100);
    let r = sync_now(&h);
    assert_eq!(r.downloads.files, 1, "{:?}", r.downloads);
    assert_eq!(check_row(&h, kept), ("verified".into(), Some(true), None));
    let path: String = rusqlite::Connection::open(&h.catalog_path)
        .unwrap()
        .query_row(
            "SELECT local_path FROM asset_files WHERE id = ?1",
            [kept],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(
        std::fs::read(h.backup.join(path)).unwrap(),
        *h.fake.file(&keys[0])
    );
    let f = health();
    assert_eq!(
        (f.intact, f.awaiting, f.unrecoverable, f.size_only),
        (2, 0, 1, 0)
    );
    assert_eq!(check_row(&h, lost).2.as_deref(), Some("missing"));
}

#[test]
fn a_file_lost_then_back_in_icloud_with_a_new_version_is_not_put_back() {
    let h = Harness::new();
    let a = h.fake.add_photos(0, 1);
    assert_eq!(h.sync(SyncMode::Auto).status, RunStatus::Succeeded);
    let (file, path) = backup_files(&h).remove(0);
    let rt = runtime();
    let engine = h.engine_with(h.config(), &rt);
    let verify = || rt.block_on(engine.verify(Some(h.account), false)).unwrap();
    // Found missing after its item left iCloud: it cannot be downloaded.
    let old = std::fs::read(h.backup.join(&path)).unwrap();
    h.fake.expunge(&a[0]);
    assert_eq!(sync_now(&h).status, RunStatus::Succeeded);
    std::fs::remove_file(h.backup.join(&path)).unwrap();
    let v = verify();
    assert_eq!((v.missing, v.unrecoverable), (1, 1), "{v:?}");
    // The item is back, with a new version whose download fails for now.
    h.fake.restore(&a[0]);
    h.fake.replace_original(&a[0]);
    let key = h.fake.item(&a[0]).original;
    h.fake.fail_file(&key, Fault::Corrupt);
    let r = sync_now(&h);
    assert_eq!(r.downloads.failed, 1, "{:?}", r.downloads);
    // The old copy is back: `verify` does not put it back.
    std::fs::write(h.backup.join(&path), &old).unwrap();
    let before = row_at(&h.catalog_path, file);
    let v = verify();
    assert_eq!(
        (v.outdated, v.changed, v.unrecoverable, v.missing),
        (1, 0, 0, 0),
        "{v:?}"
    );
    assert_eq!(row_at(&h.catalog_path, file), before);
    assert_eq!(check_row(&h, file).2.as_deref(), Some("missing"));
    h.fake.clear_file_faults();
    pause(1100);
    assert_eq!(sync_now(&h).downloads.files, 1);
    assert_eq!(check_row(&h, file), ("verified".into(), Some(true), None));
}

#[test]
fn a_file_queued_again_whose_item_is_deleted_is_lost_until_put_back() {
    let h = Harness::new();
    let a = h.fake.add_photos(0, 1);
    assert_eq!(h.sync(SyncMode::Auto).status, RunStatus::Succeeded);
    let (file, path) = backup_files(&h).remove(0);
    let rt = runtime();
    let engine = h.engine_with(h.config(), &rt);
    let health = || {
        h.catalog()
            .reader()
            .unwrap()
            .account_health(h.account, RECENT)
            .unwrap()
            .photos
    };
    // Found missing while iCloud has it; its download fails for now, and
    // then the item is deleted in iCloud.
    let old = std::fs::read(h.backup.join(&path)).unwrap();
    std::fs::remove_file(h.backup.join(&path)).unwrap();
    let v = rt.block_on(engine.verify(Some(h.account), false)).unwrap();
    assert_eq!(v.requeued, 1, "{v:?}");
    h.fake
        .fail_file(&h.fake.item(&a[0]).original, Fault::Corrupt);
    assert_eq!(sync_now(&h).downloads.failed, 1);
    h.fake.expunge(&a[0]);
    assert_eq!(sync_now(&h).status, RunStatus::Succeeded);
    assert_eq!(check_row(&h, file).0, "skipped");
    let f = health();
    assert_eq!((f.files(), f.awaiting, f.unrecoverable), (1, 0, 1));
    // Put back from a backup of the NAS, and checked again on request.
    std::fs::write(h.backup.join(&path), &old).unwrap();
    let r = rt
        .block_on(engine.recheck_unrecoverable(h.account, 100, u64::MAX))
        .unwrap();
    assert_eq!((r.report.checked, r.report.ok), (1, 1), "{r:?}");
    assert_eq!(check_row(&h, file), ("verified".into(), Some(true), None));
    let f = health();
    assert_eq!((f.intact, f.unrecoverable), (1, 0));
}

#[test]
fn a_quick_check_does_not_put_back_a_file_with_a_problem() {
    let h = Harness::new();
    let a = h.fake.add_photos(0, 2);
    assert_eq!(h.sync(SyncMode::Auto).status, RunStatus::Succeeded);
    let files = backup_files(&h);
    let by_name = |n: &str| files.iter().find(|f| f.1.ends_with(n)).unwrap().clone();
    let (queued, queued_path) = by_name("IMG_0000.HEIC");
    let (lost, lost_path) = by_name("IMG_0001.HEIC");
    // One item leaves iCloud; both files are damaged, keeping their size.
    h.fake.expunge(&a[1]);
    assert_eq!(sync_now(&h).status, RunStatus::Succeeded);
    damage(&h, &queued_path);
    damage(&h, &lost_path);
    let rt = runtime();
    let engine = h.engine_with(h.config(), &rt);
    let v = rt.block_on(engine.verify(Some(h.account), false)).unwrap();
    assert_eq!(
        (v.wrong_hash, v.requeued, v.unrecoverable),
        (2, 1, 1),
        "{v:?}"
    );
    // The download fails for now.
    h.fake
        .fail_file(&h.fake.item(&a[0]).original, Fault::Corrupt);
    assert_eq!(sync_now(&h).downloads.failed, 1);
    // A check of the sizes only reads those two in full: neither is put
    // back.
    let v = rt.block_on(engine.verify(Some(h.account), true)).unwrap();
    assert_eq!(
        (v.wrong_hash, v.ok, v.size_matched),
        (2, 0, v.checked - 2),
        "{v:?}"
    );
    assert_ne!(check_row(&h, queued).0, "verified");
    assert_eq!(check_row(&h, queued).2.as_deref(), Some("hash"));
    assert_eq!(
        check_row(&h, lost),
        ("verified".into(), Some(true), Some("hash".into()))
    );
    let f = h
        .catalog()
        .reader()
        .unwrap()
        .account_health(h.account, RECENT)
        .unwrap()
        .photos;
    assert_eq!((f.awaiting, f.unrecoverable), (1, 1));
    // Nor is its item offered for freeing iCloud space.
    let item = asset_of(&h, queued);
    let items = h
        .catalog()
        .reader()
        .unwrap()
        .free_space_items_by_id(
            h.account,
            &[item],
            FreeSpaceRules {
                checked_since: RECENT,
            },
        )
        .unwrap();
    assert_ne!(items[0].readiness, Readiness::Ready);
}

#[test]
fn a_quick_check_confirms_nothing_it_only_measured() {
    let (h, files) = synced(3);
    // The second one was written and never confirmed (its download could
    // not be compared with iCloud's checksum, say).
    rusqlite::Connection::open(&h.catalog_path)
        .unwrap()
        .execute(
            "UPDATE asset_files SET state = 'downloaded', verified_at = NULL WHERE id = ?1",
            [files[1].0],
        )
        .unwrap();
    let assets: Vec<AssetId> = files.iter().map(|f| asset_of(&h, f.0)).collect();
    let readiness = |h: &Harness| -> Vec<Readiness> {
        let items = h
            .catalog()
            .reader()
            .unwrap()
            .free_space_items_by_id(
                h.account,
                &assets,
                FreeSpaceRules {
                    checked_since: RECENT,
                },
            )
            .unwrap();
        assets
            .iter()
            .map(|a| items.iter().find(|i| i.asset == *a).unwrap().readiness)
            .collect()
    };
    let health = |h: &Harness| {
        h.catalog()
            .reader()
            .unwrap()
            .account_health(h.account, RECENT)
            .unwrap()
    };
    let rows = |h: &Harness| -> Vec<_> {
        files
            .iter()
            .map(|f| row_at(&h.catalog_path, f.0).unwrap())
            .collect()
    };
    let (rows_before, health_before) = (rows(&h), health(&h));
    assert_eq!(
        readiness(&h),
        [
            Readiness::NotRechecked,
            Readiness::NotDownloaded,
            Readiness::NotRechecked
        ]
    );
    assert_eq!(health_before.photos.never_confirmed, 1);
    let rt = runtime();
    let engine = h.engine_with(h.config(), &rt);
    let v = rt.block_on(engine.verify(Some(h.account), true)).unwrap();
    assert_eq!((v.ok, v.size_matched), (0, v.checked), "{v:?}");
    assert!(v.size_matched >= 3, "{v:?}");
    // Nothing recorded: not the time of the last confirmation, not the
    // state, so neither the backup health nor freeing iCloud space counts
    // the files as checked.
    assert_eq!(rows(&h), rows_before);
    assert_eq!(health(&h), health_before);
    assert_eq!(
        readiness(&h),
        [
            Readiness::NotRechecked,
            Readiness::NotDownloaded,
            Readiness::NotRechecked
        ]
    );
    // A missing file is still found and recorded.
    std::fs::remove_file(h.backup.join(&files[2].1)).unwrap();
    let v = rt.block_on(engine.verify(Some(h.account), true)).unwrap();
    assert_eq!((v.missing, v.requeued), (1, 1), "{v:?}");
    assert_eq!(file_state(&h, files[2].0).0, "pending");
    // Reading them in full is what confirms them.
    let v = rt.block_on(engine.verify(Some(h.account), false)).unwrap();
    assert_eq!(v.size_matched, 0, "{v:?}");
    assert_eq!(
        readiness(&h)[..2],
        [Readiness::Ready, Readiness::Ready],
        "{v:?}"
    );
}
