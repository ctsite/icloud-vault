//! The backup health of an account: the figures of its written files, its
//! photos and shared albums apart; the files a check found missing or
//! damaged, waiting for a download or no longer retrievable; who sees
//! their names; and what confirming one of them again puts back. The last
//! test measures the figures of 100,000 files; it is slow, so ignored by
//! default; run it in release mode:
//!
//! ```sh
//! cargo test --release -p icv-catalog --test health -- --ignored --nocapture
//! ```

mod common;

use std::time::{Duration, Instant};

use common::*;
use icv_catalog::*;
use rusqlite::params;

const NOW: i64 = T0 + 40 * DAY;
/// Confirmed at or after this counts as recently.
const RECENT: i64 = NOW - 30 * DAY;

/// Account A with `n` items, every file written and confirmed at `T0`;
/// account B with one. Returns the ids of A's backup files, in id order.
fn written(n: usize) -> (World, Vec<FileId>) {
    let w = world();
    for i in 0..n {
        apply(
            &w.cat,
            w.lib_a,
            &pair(&format!("a{i:03}"), T0 - DAY, &format!("IMG_{i:03}.HEIC")),
        );
    }
    apply(&w.cat, w.lib_b, &pair("b000", T0 - DAY, "IMG_B.HEIC"));
    download_all(&w.cat, w.acc_a, None);
    download_all(&w.cat, w.acc_b, None);
    let ids = raw(&w)
        .prepare(
            "SELECT id FROM asset_files WHERE account_id = ?1 AND destination = 'backup'
             ORDER BY id",
        )
        .unwrap()
        .query_map([w.acc_a], |r| r.get(0))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap();
    (w, ids)
}

fn raw(w: &World) -> rusqlite::Connection {
    rusqlite::Connection::open(w.cat.path().unwrap()).unwrap()
}

fn set(w: &World, sql: &str, file: FileId, value: impl rusqlite::ToSql) {
    raw(w)
        .execute(
            &format!("UPDATE asset_files SET {sql} = ?2 WHERE id = ?1"),
            params![file, value],
        )
        .unwrap();
}

fn read(w: &World, file: FileId) -> CheckFile {
    w.cat
        .reader()
        .unwrap()
        .files_to_check(None, Some(FileId::new(file.get() - 1)), 1)
        .unwrap()
        .into_iter()
        .find(|f| f.file == file)
        .unwrap()
}

/// Records a check of `file` that found `problem`, at `at`.
fn found(w: &World, file: FileId, problem: Option<CheckProblem>, at: i64) -> CheckRecorded {
    let c = read(w, file);
    w.cat
        .writer()
        .unwrap()
        .record_check(&c, problem, at)
        .unwrap()
}

/// The item of a file leaves iCloud.
fn leaves_icloud(w: &World, file: FileId) {
    set(w, "remote_removed_at", file, T0 + DAY);
}

/// The item of a file goes to the vault's trash.
fn trashed(w: &World, file: FileId) {
    raw(w)
        .execute(
            "UPDATE assets SET area = 2, trashed_at = ?2
             WHERE (library_id, master_record) =
                   (SELECT m.library_id, m.record_name FROM asset_files f
                    JOIN masters m ON m.id = f.master_id WHERE f.id = ?1)",
            params![file, T0],
        )
        .unwrap();
}

fn health(w: &World) -> AccountHealth {
    w.cat
        .reader()
        .unwrap()
        .account_health(w.acc_a, RECENT)
        .unwrap()
}

#[test]
fn the_figures_count_written_files_by_what_their_checks_found() {
    let (w, f) = written(9);
    // Confirmed recently, long ago, never. One was downloaded without
    // iCloud's checksum (of a kind not known): confirming it again later
    // does not make it compared with iCloud.
    set(&w, "checksum_ok", f[2], rusqlite::types::Null);
    assert_eq!(found(&w, f[0], None, NOW - DAY), CheckRecorded::Confirmed);
    assert_eq!(found(&w, f[2], None, RECENT), CheckRecorded::Confirmed);
    set(&w, "verified_at", f[3], rusqlite::types::Null);
    set(&w, "state", f[3], "downloaded");
    // Without it too, but damaged while iCloud has it: queued again, so not
    // among those compared with the size only.
    set(&w, "checksum_ok", f[4], rusqlite::types::Null);
    assert_eq!(
        found(&w, f[4], Some(CheckProblem::Hash), T0 + 2 * DAY),
        CheckRecorded::Queued
    );
    // Missing after its item left iCloud.
    leaves_icloud(&w, f[5]);
    assert_eq!(
        found(&w, f[5], Some(CheckProblem::Missing), T0 + 3 * DAY),
        CheckRecorded::Unrecoverable
    );
    // The same, but removed from the vault since: left out.
    leaves_icloud(&w, f[6]);
    found(&w, f[6], Some(CheckProblem::Size), T0 + 4 * DAY);
    trashed(&w, f[6]);
    // Not written: coming, or of no path.
    set(&w, "state", f[7], "pending");
    set(&w, "local_path", f[8], rusqlite::types::Null);
    let h = health(&w);
    assert_eq!(
        h.photos,
        HealthFigures {
            intact: 4,
            never_confirmed: 1,
            recently_confirmed: 2,
            oldest_confirmed: Some(T0),
            size_only: 1,
            awaiting: 1,
            unrecoverable: 1,
            last_found: Some(T0 + 3 * DAY),
        }
    );
    assert_eq!(h.photos.files(), 6);
    assert_eq!(h.photos.not_recently_confirmed(), 2);
    // Some file was never confirmed: no time since which all were.
    assert_eq!(h.photos.confirmed_since(), None);
    // The cache is in no group.
    assert_eq!(h.shared_albums, HealthFigures::default());
    // Once it is, the oldest confirmation.
    set(&w, "verified_at", f[3], NOW);
    assert_eq!(health(&w).photos.confirmed_since(), Some(T0));
    // A trashed item without a problem still counts: the vault holds it.
    trashed(&w, f[0]);
    assert_eq!(health(&w).photos.intact, 4);
    // Every account at once, alike.
    let all = w.cat.reader().unwrap().accounts_health(RECENT).unwrap();
    assert_eq!(all[&w.acc_a], health(&w));
    assert_eq!(all[&w.acc_b].photos.intact, 1);
    assert_eq!(all[&w.acc_b].photos.recently_confirmed, 0);
    // An account without written files has none.
    raw(&w)
        .execute("DELETE FROM asset_files WHERE account_id = ?1", [w.acc_b])
        .unwrap();
    let all = w.cat.reader().unwrap().accounts_health(RECENT).unwrap();
    assert!(!all.contains_key(&w.acc_b));
    assert_eq!(
        w.cat
            .reader()
            .unwrap()
            .account_health(w.acc_b, RECENT)
            .unwrap(),
        AccountHealth::default()
    );
}

#[test]
fn shared_albums_are_a_group_of_their_own() {
    let (w, f) = written(3);
    set(&w, "destination", f[1], "shared_albums");
    set(&w, "destination", f[2], "shared_albums");
    leaves_icloud(&w, f[2]);
    found(&w, f[2], Some(CheckProblem::Hash), T0 + DAY);
    let h = health(&w);
    assert_eq!((h.photos.intact, h.photos.files()), (1, 1));
    assert_eq!(
        (h.shared_albums.intact, h.shared_albums.unrecoverable),
        (1, 1)
    );
    let r = w.cat.reader().unwrap();
    let counts = |g| -> Vec<i64> {
        r.unrecoverable_counts(w.acc_a, g)
            .unwrap()
            .iter()
            .map(|c| c.count)
            .collect()
    };
    assert_eq!(counts(Destination::Backup), [0, 0, 0]);
    assert_eq!(counts(Destination::SharedAlbums), [0, 0, 1]);
    // A sync checks the shared albums' files again too, but not those no
    // longer retrievable: they are checked again on request.
    set(&w, "verified_at", f[1], 1);
    let stale = || -> Vec<FileId> {
        r.stale_backup_files(w.acc_a, RECENT, 10, u64::MAX)
            .unwrap()
            .iter()
            .map(|c| c.file)
            .collect()
    };
    assert_eq!(stale(), [f[1], f[0]]);
    assert_eq!(
        r.unrecoverable_to_check(w.acc_a, 10, u64::MAX)
            .unwrap()
            .0
            .iter()
            .map(|c| c.file)
            .collect::<Vec<_>>(),
        [f[2]]
    );
    // Once confirmed, it is among the others again.
    found(&w, f[2], None, T0 + 2 * DAY);
    assert_eq!(stale(), [f[1], f[0], f[2]]);
}

#[test]
fn a_problem_stays_until_the_file_is_confirmed_or_written_again() {
    let (w, f) = written(3);
    // Found first as missing, then as damaged: the kind follows, the time
    // it was found stays.
    leaves_icloud(&w, f[0]);
    found(&w, f[0], Some(CheckProblem::Missing), T0 + DAY);
    found(&w, f[0], Some(CheckProblem::Hash), T0 + 2 * DAY);
    let problem = |file: FileId| -> (Option<String>, Option<i64>) {
        raw(&w)
            .query_row(
                "SELECT check_problem, check_failed_at FROM asset_files WHERE id = ?1",
                [file],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap()
    };
    assert_eq!(problem(f[0]), (Some("hash".into()), Some(T0 + DAY)));
    // Put back from a backup of the NAS: confirmed, out of the list.
    assert_eq!(
        found(&w, f[0], None, T0 + 3 * DAY),
        CheckRecorded::Confirmed
    );
    assert_eq!(problem(f[0]), (None, None));
    // Downloaded without iCloud's checksum, queued again, then downloaded
    // anew, matching it this time.
    set(&w, "checksum_ok", f[1], rusqlite::types::Null);
    assert_eq!(health(&w).photos.size_only, 1);
    found(&w, f[1], Some(CheckProblem::Size), T0 + DAY);
    let h = health(&w).photos;
    assert_eq!((h.awaiting, h.size_only), (1, 0));
    let task = w
        .cat
        .writer()
        .unwrap()
        .claim_downloads(w.acc_a, 10, 60_000, T0 + 2 * DAY)
        .unwrap()
        .into_iter()
        .find(|t| t.file == f[1])
        .unwrap();
    w.cat
        .writer()
        .unwrap()
        .complete_download(
            task.file,
            &Downloaded {
                local_path: "2023/11/new",
                size: 1_000_000,
                sha256: &[8u8; 32],
                checksum_ok: Some(true),
                verified: true,
            },
            None,
            T0 + 2 * DAY,
        )
        .unwrap();
    assert_eq!(problem(f[1]), (None, None));
    let h = health(&w).photos;
    assert_eq!(
        (h.intact, h.awaiting, h.unrecoverable, h.size_only),
        (3, 0, 0, 0)
    );
}

#[test]
fn a_file_queued_again_that_matches_after_all_is_put_back() {
    let (w, f) = written(2);
    // Missing while iCloud had it: queued, half downloaded, failed once,
    // then its item left iCloud.
    found(&w, f[0], Some(CheckProblem::Missing), T0 + DAY);
    raw(&w)
        .execute_batch(&format!(
            "UPDATE asset_files SET state = 'removed', attempts = 2, partial_path = 'tmp/x',
                 partial_bytes = 10, remote_removed_at = {t}
             WHERE id = {id};
             INSERT INTO sync_failures (account_id, file_id, stage, error, retryable,
                 created_at)
             VALUES ({acc}, {id}, 'download', 'http 500', 1, {t});",
            t = T0 + 2 * DAY,
            id = f[0].get(),
            acc = w.acc_a.get()
        ))
        .unwrap();
    assert_eq!(health(&w).photos.unrecoverable, 1);
    // The file came back from a backup of the NAS.
    assert_eq!(
        found(&w, f[0], None, T0 + 3 * DAY),
        CheckRecorded::Confirmed
    );
    let row: (String, Option<i64>, i64, Option<String>, Option<String>) = raw(&w)
        .query_row(
            "SELECT state, verified_at, attempts, partial_path, check_problem
             FROM asset_files WHERE id = ?1",
            [f[0]],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
        )
        .unwrap();
    assert_eq!(row, ("verified".into(), Some(T0 + 3 * DAY), 0, None, None));
    let open: i64 = raw(&w)
        .query_row(
            "SELECT count(*) FROM sync_failures WHERE file_id = ?1 AND resolved_at IS NULL",
            [f[0]],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(open, 0);
    let h = health(&w).photos;
    assert_eq!((h.intact, h.unrecoverable), (2, 0));
}

#[test]
fn the_list_of_files_no_longer_retrievable_follows_the_viewer() {
    let (w, f) = written(5);
    for (i, file) in f.iter().enumerate().take(4) {
        leaves_icloud(&w, *file);
        let problem = [
            CheckProblem::Missing,
            CheckProblem::Hash,
            CheckProblem::Size,
            CheckProblem::Missing,
        ][i];
        found(
            &w,
            *file,
            Some(problem),
            T0 + i64::try_from(i).unwrap() * DAY,
        );
    }
    // Waiting for a download: not in the list.
    found(&w, f[4], Some(CheckProblem::Hash), T0);
    // One is a video, one is hidden.
    raw(&w)
        .execute_batch(&format!(
            "UPDATE assets SET media_kind = 2 WHERE record_name = 'a000';
             UPDATE assets SET area = 1, hidden = 1 WHERE record_name = 'a001';
             UPDATE accounts SET backup_dir = '/icloud/alpha/photos' WHERE id = {}",
            w.acc_a.get()
        ))
        .unwrap();
    let r = w.cat.reader().unwrap();
    let alice = viewer(&w.cat, w.alice);
    let page = r
        .unrecoverable_files(&alice, w.acc_a, Destination::Backup, 0, 100)
        .unwrap()
        .unwrap();
    // The most recently found first.
    let files: Vec<FileId> = page.items.iter().map(|i| i.file).collect();
    assert_eq!(files, [f[3], f[2], f[1], f[0]]);
    assert_eq!(page.next, None);
    let first = &page.items[0];
    assert_eq!(first.problem, CheckProblem::Missing);
    assert_eq!(first.found_at, T0 + 3 * DAY);
    assert_eq!(first.filename.as_deref(), Some("IMG_003.HEIC"));
    assert_eq!(first.local_path.as_deref(), Some("2023/11/m-a003-original"));
    assert_eq!(first.taken_at, Some(T0 - DAY));
    assert_eq!(first.size, Some(1_000_000));
    assert!(first.asset.is_some() && !first.hidden);
    assert_eq!(page.items[3].media_kind, MediaKind::Video);
    // The hidden one keeps its place but shows nothing of itself.
    let hidden = &page.items[2];
    assert!(hidden.hidden);
    assert_eq!(hidden.asset, None);
    assert_eq!(
        (
            &hidden.filename,
            &hidden.local_path,
            hidden.taken_at,
            &hidden.thumb
        ),
        (&None, &None, None, &None)
    );
    // Until the password is confirmed again.
    let opened = session_viewer(&w.cat, w.alice, b"alice-elevated", true);
    let page = r
        .unrecoverable_files(&opened, w.acc_a, Destination::Backup, 0, 100)
        .unwrap()
        .unwrap();
    assert_eq!(page.items[2].filename.as_deref(), Some("IMG_001.HEIC"));
    // Pages.
    let p1 = r
        .unrecoverable_files(&alice, w.acc_a, Destination::Backup, 0, 3)
        .unwrap()
        .unwrap();
    assert_eq!((p1.items.len(), p1.next), (3, Some(3)));
    let p2 = r
        .unrecoverable_files(&alice, w.acc_a, Destination::Backup, 3, 3)
        .unwrap()
        .unwrap();
    assert_eq!(p2.items.iter().map(|i| i.file).collect::<Vec<_>>(), [f[0]]);
    assert_eq!(p2.next, None);
    // Those who do not see the account's photos get nothing.
    for who in [w.bob, w.admin, w.root] {
        assert_eq!(
            r.unrecoverable_files(&viewer(&w.cat, who), w.acc_a, Destination::Backup, 0, 100)
                .unwrap(),
            None
        );
    }
    // The figures by kind, for those who see only the status.
    let counts = r
        .unrecoverable_counts(w.acc_a, Destination::Backup)
        .unwrap();
    assert_eq!(
        counts
            .iter()
            .map(|c| (c.problem, c.count, c.photos, c.videos, c.last_found))
            .collect::<Vec<_>>(),
        [
            (CheckProblem::Missing, 2, 1, 1, Some(T0 + 3 * DAY)),
            (CheckProblem::Size, 1, 1, 0, Some(T0 + 2 * DAY)),
            (CheckProblem::Hash, 1, 1, 0, Some(T0 + DAY)),
        ]
    );
}

#[test]
fn a_lost_file_whose_item_comes_back_is_checked_by_the_syncs_again() {
    let (w, f) = written(2);
    set(&w, "verified_at", f[1], 1);
    leaves_icloud(&w, f[0]);
    found(&w, f[0], Some(CheckProblem::Hash), T0 + DAY);
    let r = w.cat.reader().unwrap();
    let stale = || -> Vec<FileId> {
        r.stale_backup_files(w.acc_a, RECENT, 10, u64::MAX)
            .unwrap()
            .iter()
            .map(|c| c.file)
            .collect()
    };
    // No longer retrievable: checked again on request only.
    assert_eq!(stale(), [f[1]]);
    // Its item is in iCloud again (a sync saw it): it waits for a
    // download, and the next sync's checks take it, first.
    set(&w, "remote_removed_at", f[0], rusqlite::types::Null);
    assert_eq!(health(&w).photos.awaiting, 1);
    assert_eq!(stale(), [f[0], f[1]]);
    assert_eq!(
        found(&w, f[0], Some(CheckProblem::Hash), T0 + 2 * DAY),
        CheckRecorded::Queued
    );
}

/// A sync sees a new version of the original of item `a{i}` in iCloud at
/// `at`.
fn new_version(w: &World, i: usize, at: i64) {
    let name = format!("a{i:03}");
    let mut m = master(&name, &format!("IMG_{i:03}.HEIC"));
    m.change_tag = Some(format!("t-{at}"));
    m.files[0] = file(
        FileKind::Original,
        Destination::Backup,
        &format!("orig-{name}-{at}"),
    );
    w.cat
        .writer()
        .unwrap()
        .apply_changes(
            &ChangeBatch {
                library: w.lib_a,
                changes: &[RecordChange::Master(Box::new(m))],
                sync_token: None,
                run: None,
                extract_version: 1,
                enumeration: None,
            },
            at,
        )
        .unwrap();
}

/// State, iCloud's checksum and the problem of a file.
fn file_row(w: &World, file: FileId) -> (String, Option<String>, Option<String>) {
    raw(w)
        .query_row(
            "SELECT state, checksum, check_problem FROM asset_files WHERE id = ?1",
            [file],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .unwrap()
}

fn queued(w: &World, at: i64) -> Vec<FileId> {
    w.cat
        .writer()
        .unwrap()
        .claim_downloads(w.acc_a, 50, 60_000, at)
        .unwrap()
        .iter()
        .map(|t| t.file)
        .collect()
}

#[test]
fn a_copy_older_than_icloud_s_version_is_not_put_back() {
    let (w, f) = written(4);
    // Found missing while iCloud has it: queued again. The next sync sees
    // a new version in iCloud; then the old copy is back, as written.
    assert_eq!(
        found(&w, f[0], Some(CheckProblem::Missing), T0 + DAY),
        CheckRecorded::Queued
    );
    // A check that read the file before the new version came: nothing is
    // recorded.
    let before = read(&w, f[0]);
    assert!(!before.outdated);
    new_version(&w, 0, T0 + 2 * DAY);
    let waiting = (
        "pending".to_owned(),
        Some(format!("orig-a000-{}", T0 + 2 * DAY)),
        Some("missing".to_owned()),
    );
    assert_eq!(file_row(&w, f[0]), waiting);
    assert_eq!(
        w.cat
            .writer()
            .unwrap()
            .record_check(&before, None, T0 + 3 * DAY)
            .unwrap(),
        CheckRecorded::Changed
    );
    // Nor for one that reads it now.
    assert!(read(&w, f[0]).outdated);
    assert_eq!(found(&w, f[0], None, T0 + 3 * DAY), CheckRecorded::Changed);
    assert_eq!(file_row(&w, f[0]), waiting);

    // Found missing after its item left iCloud; the item comes back with a
    // new version.
    leaves_icloud(&w, f[1]);
    assert_eq!(
        found(&w, f[1], Some(CheckProblem::Missing), T0 + DAY),
        CheckRecorded::Unrecoverable
    );
    new_version(&w, 1, T0 + 2 * DAY);
    assert_eq!(file_row(&w, f[1]).0, "pending");
    assert_eq!(found(&w, f[1], None, T0 + 3 * DAY), CheckRecorded::Changed);

    // A new version first, then the old copy found missing, then back.
    new_version(&w, 2, T0 + DAY);
    assert_eq!(
        found(&w, f[2], Some(CheckProblem::Missing), T0 + 2 * DAY),
        CheckRecorded::Queued
    );
    assert_eq!(found(&w, f[2], None, T0 + 3 * DAY), CheckRecorded::Changed);

    // All three wait for their new version, which is downloaded.
    let h = health(&w).photos;
    assert_eq!(
        (h.intact, h.awaiting, h.unrecoverable, h.size_only),
        (1, 3, 0, 0)
    );
    let mut due = queued(&w, T0 + 3 * DAY);
    due.sort();
    assert_eq!(due, [f[0], f[1], f[2]]);
    for (i, file) in due.into_iter().enumerate() {
        w.cat
            .writer()
            .unwrap()
            .complete_download(
                file,
                &Downloaded {
                    local_path: &format!("2023/11/new-{i}"),
                    size: 1_000_000,
                    sha256: &[9u8; 32],
                    checksum_ok: Some(true),
                    verified: true,
                },
                None,
                T0 + 4 * DAY,
            )
            .unwrap();
        assert!(!read(&w, file).outdated);
    }
    let h = health(&w).photos;
    assert_eq!(
        (h.intact, h.awaiting, h.unrecoverable, h.size_only),
        (4, 0, 0, 0)
    );
    // Written anew, a later problem can be put right by the copy again.
    found(&w, f[0], Some(CheckProblem::Hash), T0 + 5 * DAY);
    assert_eq!(
        found(&w, f[0], None, T0 + 6 * DAY),
        CheckRecorded::Confirmed
    );
}

#[test]
fn a_copy_older_than_icloud_s_lost_version_stays_lost() {
    let (w, f) = written(2);
    found(&w, f[0], Some(CheckProblem::Missing), T0 + DAY);
    new_version(&w, 0, T0 + 2 * DAY);
    // Deleted in iCloud before the new version was downloaded.
    w.cat
        .writer()
        .unwrap()
        .apply_changes(
            &ChangeBatch {
                library: w.lib_a,
                changes: &[
                    RecordChange::Gone {
                        record_name: "a000".into(),
                    },
                    RecordChange::Gone {
                        record_name: "m-a000".into(),
                    },
                ],
                sync_token: None,
                run: None,
                extract_version: 1,
                enumeration: None,
            },
            T0 + 3 * DAY,
        )
        .unwrap();
    assert_eq!(file_row(&w, f[0]).0, "removed");
    let h = health(&w).photos;
    assert_eq!((h.intact, h.awaiting, h.unrecoverable), (1, 0, 1));
    // Checked again on request, the copy found as written stays lost:
    // what the vault lacks is the newer version.
    let r = w.cat.reader().unwrap();
    let (files, total) = r.unrecoverable_to_check(w.acc_a, 10, u64::MAX).unwrap();
    assert_eq!(total, 1);
    assert!(files[0].outdated);
    assert_eq!(found(&w, f[0], None, T0 + 4 * DAY), CheckRecorded::Changed);
    assert_eq!(health(&w).photos.unrecoverable, 1);
    let alice = viewer(&w.cat, w.alice);
    let page = r
        .unrecoverable_files(&alice, w.acc_a, Destination::Backup, 0, 10)
        .unwrap()
        .unwrap();
    assert_eq!(
        page.items.iter().map(|i| i.file).collect::<Vec<_>>(),
        [f[0]]
    );
    // Without a new version, the copy put back is confirmed.
    leaves_icloud(&w, f[1]);
    found(&w, f[1], Some(CheckProblem::Missing), T0 + DAY);
    assert_eq!(
        found(&w, f[1], None, T0 + 4 * DAY),
        CheckRecorded::Confirmed
    );
}

#[test]
fn a_skipped_file_with_a_problem_counts_once_its_item_is_gone() {
    let (w, f) = written(2);
    // Queued again, then the account no longer wants originals: left to
    // its filters while the item is in iCloud.
    found(&w, f[0], Some(CheckProblem::Missing), T0 + DAY);
    w.cat
        .writer()
        .unwrap()
        .set_kind_wanted(w.acc_a, FileKind::Original, false, T0 + DAY)
        .unwrap();
    assert_eq!(file_row(&w, f[0]).0, "skipped");
    let h = health(&w).photos;
    assert_eq!((h.files(), h.awaiting, h.unrecoverable), (1, 0, 0));
    assert_eq!(found(&w, f[0], None, T0 + 2 * DAY), CheckRecorded::Changed);
    // Its item is deleted in iCloud (nothing of it is wanted then): lost,
    // listed, and checked again on request.
    leaves_icloud(&w, f[0]);
    let h = health(&w).photos;
    assert_eq!((h.files(), h.unrecoverable), (2, 1));
    let r = w.cat.reader().unwrap();
    let (files, _) = r.unrecoverable_to_check(w.acc_a, 10, u64::MAX).unwrap();
    assert_eq!(files.iter().map(|c| c.file).collect::<Vec<_>>(), [f[0]]);
    // Put back as it was: confirmed.
    assert_eq!(
        found(&w, f[0], None, T0 + 3 * DAY),
        CheckRecorded::Confirmed
    );
    assert_eq!(file_row(&w, f[0]).0, "verified");
    let h = health(&w).photos;
    assert_eq!((h.intact, h.unrecoverable), (2, 0));
}

#[test]
fn files_to_check_again_are_the_longest_known_within_the_limits() {
    let (w, f) = written(4);
    for (i, file) in f.iter().enumerate() {
        leaves_icloud(&w, *file);
        // Found in the reverse order of their ids.
        found(
            &w,
            *file,
            Some(CheckProblem::Missing),
            T0 + (4 - i64::try_from(i).unwrap()) * DAY,
        );
    }
    // Back in iCloud and being downloaded: not taken.
    set(&w, "remote_removed_at", f[0], rusqlite::types::Null);
    set(&w, "state", f[0], "downloading");
    let r = w.cat.reader().unwrap();
    let ids = |files: Vec<CheckFile>| -> Vec<FileId> { files.iter().map(|c| c.file).collect() };
    let (files, total) = r.unrecoverable_to_check(w.acc_a, 10, u64::MAX).unwrap();
    assert_eq!((ids(files), total), (vec![f[3], f[2], f[1]], 3));
    let (files, total) = r.unrecoverable_to_check(w.acc_a, 2, u64::MAX).unwrap();
    assert_eq!((ids(files), total), (vec![f[3], f[2]], 3));
    // The first whatever its size, then within the bytes.
    let (files, _) = r.unrecoverable_to_check(w.acc_a, 10, 1).unwrap();
    assert_eq!(ids(files), [f[3]]);
    let (files, _) = r.unrecoverable_to_check(w.acc_a, 10, 1_000_001).unwrap();
    assert_eq!(ids(files), [f[3], f[2]]);
    let (files, _) = r.unrecoverable_to_check(w.acc_a, 10, 0).unwrap();
    assert!(files.is_empty());
    // Each with what was found.
    let (files, _) = r.unrecoverable_to_check(w.acc_a, 1, u64::MAX).unwrap();
    assert_eq!(files[0].problem, Some(CheckProblem::Missing));
}

/// Adds `n` items of the account of `library` straight to the tables, each
/// with a written original (confirmed at times spread over 100 days; one in
/// 50 downloaded without iCloud's checksum) and two renditions in the
/// cache.
fn bulk(w: &World, library: LibraryId, account: AccountId, n: usize) {
    raw(w)
        .execute_batch(&format!(
            "BEGIN;
             WITH RECURSIVE k(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM k WHERE i < {n})
             INSERT INTO masters (library_id, account_id, record_name, first_seen_at,
                 updated_at)
             SELECT {library}, {account}, 'bulk-' || i, 0, 0 FROM k;
             INSERT INTO assets (library_id, account_id, record_name, master_record, sort_key,
                 area, media_kind, first_seen_at, updated_at)
             SELECT library_id, account_id, 'item-' || id, record_name, id, 0,
                    CASE WHEN id % 12 = 0 THEN 2 ELSE 1 END, 0, 0
             FROM masters WHERE account_id = {account} AND record_name LIKE 'bulk-%';
             INSERT INTO asset_files (account_id, library_id, master_id, kind, destination,
                 state, local_path, local_size, sha256, checksum_ok, downloaded_at,
                 verified_at, created_at, updated_at)
             SELECT account_id, library_id, id, 'original', 'backup', 'verified',
                    printf('%02d/%07d.HEIC', id % 97, id), 3000000, randomblob(32),
                    CASE WHEN id % 50 = 0 THEN NULL ELSE 1 END, 1,
                    {T0} - (id * 7919) % 100 * {DAY}, 0, 0
             FROM masters WHERE account_id = {account} AND record_name LIKE 'bulk-%';
             INSERT INTO asset_files (account_id, library_id, master_id, kind, destination,
                 state, local_path, local_size, sha256, checksum_ok, downloaded_at,
                 verified_at, created_at, updated_at)
             SELECT m.account_id, m.library_id, m.id, k.kind, 'cache', 'verified',
                    printf('c/%07d-%s.jpg', m.id, k.kind), 30000, randomblob(32), 1, 1, 1, 0, 0
             FROM masters m, (SELECT 'thumb' AS kind UNION ALL SELECT 'medium') k
             WHERE m.account_id = {account} AND m.record_name LIKE 'bulk-%';
             COMMIT;
             ANALYZE;",
            library = library.get(),
            account = account.get(),
        ))
        .unwrap();
}

/// The median and the slowest of `runs` runs of `f`.
fn time(runs: usize, mut f: impl FnMut()) -> (Duration, Duration) {
    let mut took: Vec<Duration> = (0..runs)
        .map(|_| {
            let t = Instant::now();
            f();
            t.elapsed()
        })
        .collect();
    took.sort();
    (took[runs / 2], took[runs - 1])
}

#[test]
#[ignore = "slow: builds a catalog of 150,000 written files"]
fn the_figures_of_a_hundred_thousand_files() {
    let w = world();
    let built = Instant::now();
    bulk(&w, w.lib_a, w.acc_a, 100_000);
    bulk(&w, w.lib_b, w.acc_b, 50_000);
    // A few hundred problems: queued again, and no longer in iCloud.
    raw(&w)
        .execute_batch(&format!(
            "UPDATE asset_files SET check_problem = 'hash', check_failed_at = {T0},
                 verified_at = NULL, state = CASE WHEN id % 2 = 0 THEN 'pending' ELSE state END,
                 remote_removed_at = CASE WHEN id % 2 = 1 THEN {T0} END
             WHERE destination = 'backup' AND id % 331 = 0;"
        ))
        .unwrap();
    eprintln!("built in {:?}", built.elapsed());
    let r = w.cat.reader().unwrap();
    let h = r.account_health(w.acc_a, T0 - 30 * DAY).unwrap();
    eprintln!("{h:?}");
    assert_eq!(h.photos.files(), 100_000);
    assert!(h.photos.awaiting > 0 && h.photos.unrecoverable > 0);
    assert!(h.photos.size_only > 0 && h.photos.size_only < h.photos.intact / 40);
    let (median, max) = time(21, || {
        r.account_health(w.acc_a, T0 - 30 * DAY).unwrap();
    });
    eprintln!("one account of 100,000 files: median {median:?}, slowest {max:?}");
    let (all_median, all_max) = time(21, || {
        r.accounts_health(T0 - 30 * DAY).unwrap();
    });
    eprintln!("every account (150,000 files): median {all_median:?}, slowest {all_max:?}");
    let (list_median, _) = time(21, || {
        r.unrecoverable_counts(w.acc_a, Destination::Backup)
            .unwrap();
    });
    eprintln!("the files no longer retrievable by kind: median {list_median:?}");
    assert!(median < Duration::from_millis(100), "{median:?}");
    assert!(all_median < Duration::from_millis(100), "{all_median:?}");
    // A lost disk checked with `verify`: a tenth, then every file, with a
    // problem, a third of them no longer in iCloud, a few in the trash.
    for every in [10, 1] {
        raw(&w)
            .execute_batch(&format!(
                "UPDATE asset_files SET check_problem = 'missing', check_failed_at = {T0},
                     verified_at = NULL,
                     remote_removed_at = CASE WHEN id % 3 = 1 THEN {T0} END
                 WHERE destination = 'backup' AND account_id = {a} AND id % {every} = 0;
                 UPDATE assets SET area = 2 WHERE account_id = {a} AND id % 97 = 0;",
                a = w.acc_a.get()
            ))
            .unwrap();
        let h = r.account_health(w.acc_a, T0 - 30 * DAY).unwrap();
        assert_eq!(h.photos.files(), 100_000 - trashed_lost(&w));
        let (median, max) = time(11, || {
            r.account_health(w.acc_a, T0 - 30 * DAY).unwrap();
        });
        let (all, _) = time(11, || {
            r.accounts_health(T0 - 30 * DAY).unwrap();
        });
        let (counts, _) = time(11, || {
            r.unrecoverable_counts(w.acc_a, Destination::Backup)
                .unwrap();
        });
        eprintln!(
            "with a problem in 1 of every {every} files ({} waiting, {} lost): one account \
             median {median:?}, slowest {max:?}; every account {all:?}; by kind {counts:?}",
            h.photos.awaiting, h.photos.unrecoverable
        );
    }
}

/// Files with a problem whose item is in the trash: out of the figures.
fn trashed_lost(w: &World) -> i64 {
    raw(w)
        .query_row(
            "SELECT count(*) FROM asset_files f JOIN masters m ON m.id = f.master_id
             JOIN assets a ON a.library_id = m.library_id AND a.master_record = m.record_name
             WHERE f.account_id = ?1 AND f.destination = 'backup'
               AND f.check_problem IS NOT NULL AND a.area = 2",
            [w.acc_a],
            |r| r.get(0),
        )
        .unwrap()
}

/// Written files none of which was ever confirmed (kept from before
/// confirmations were recorded): none confirmed recently, none in error.
#[test]
fn a_group_never_confirmed_counts_none_as_recent() {
    let (w, ids) = written(3);
    for f in &ids {
        set(&w, "verified_at", *f, None::<i64>);
    }
    let h = health(&w);
    assert_eq!(h.photos.intact, 3);
    assert_eq!(h.photos.never_confirmed, 3);
    assert_eq!(h.photos.recently_confirmed, 0);
    assert_eq!(h.photos.oldest_confirmed, None);
}
