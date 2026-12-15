//! Checking written files again: which files a sync takes and in what
//! order, the byte budget, the statements a read costs, and writing a
//! verdict back only for a file that did not change meanwhile.

mod common;

use std::sync::Arc;

use common::*;
use icv_catalog::*;
use rusqlite::params;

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

fn stale(w: &World, before: i64, files: usize, bytes: u64) -> Vec<FileId> {
    w.cat
        .reader()
        .unwrap()
        .stale_backup_files(w.acc_a, before, files, bytes)
        .unwrap()
        .into_iter()
        .map(|f| f.file)
        .collect()
}

/// A file's row, every column.
fn row(w: &World, file: FileId) -> Option<Vec<rusqlite::types::Value>> {
    let conn = raw(w);
    let mut stmt = conn
        .prepare("SELECT * FROM asset_files WHERE id = ?1")
        .unwrap();
    let n = stmt.column_count();
    stmt.query_row([file], |r| (0..n).map(|i| r.get(i)).collect())
        .ok()
}

fn read(w: &World, file: FileId) -> CheckFile {
    w.cat
        .reader()
        .unwrap()
        .files_to_check(Some(w.acc_a), Some(FileId::new(file.get() - 1)), 1)
        .unwrap()
        .into_iter()
        .find(|f| f.file == file)
        .unwrap()
}

#[test]
fn the_least_recently_confirmed_written_backup_files_come_first() {
    let (w, f) = written(8);
    // Never confirmed counts as the oldest; equal times go by id.
    set(&w, "verified_at", f[0], 500);
    set(&w, "verified_at", f[1], 100);
    set(&w, "verified_at", f[2], rusqlite::types::Null);
    set(&w, "verified_at", f[3], 100);
    // Confirmed recently enough.
    set(&w, "verified_at", f[4], 1000);
    // Not written: coming, or of no path.
    set(&w, "verified_at", f[5], rusqlite::types::Null);
    set(&w, "state", f[5], "pending");
    set(&w, "verified_at", f[6], rusqlite::types::Null);
    set(&w, "local_path", f[6], rusqlite::types::Null);
    // Downloaded but not verified at the time counts.
    set(&w, "verified_at", f[7], 700);
    set(&w, "state", f[7], "downloaded");
    // Cache files and other accounts are not taken, even when older.
    raw(&w)
        .execute(
            "UPDATE asset_files SET verified_at = NULL
             WHERE destination = 'cache' OR account_id = ?1",
            [w.acc_b],
        )
        .unwrap();
    assert_eq!(
        stale(&w, 1000, 100, u64::MAX),
        [f[2], f[1], f[3], f[0], f[7]]
    );
    assert_eq!(stale(&w, 1000, 2, u64::MAX), [f[2], f[1]]);
    assert_eq!(stale(&w, 101, 100, u64::MAX), [f[2], f[1], f[3]]);
}

#[test]
fn the_byte_budget_takes_the_first_file_whatever_its_size() {
    let (w, f) = written(5);
    for (i, (at, size)) in [
        (1, Some(300)),
        (2, Some(200)),
        (3, None),
        (4, Some(-5)),
        (5, Some(500)),
    ]
    .into_iter()
    .enumerate()
    {
        set(&w, "verified_at", f[i], at);
        set(&w, "local_size", f[i], size);
    }
    let all = || f.to_vec();
    // The first one, though over the budget.
    assert_eq!(stale(&w, T0, 100, 1), [f[0]]);
    // Until the files before add up to the budget.
    assert_eq!(stale(&w, T0, 100, 300), [f[0]]);
    assert_eq!(stale(&w, T0, 100, 301), [f[0], f[1]]);
    // Unknown and negative sizes count as nothing.
    assert_eq!(stale(&w, T0, 100, 501), all());
    assert_eq!(stale(&w, T0, 100, u64::MAX), all());
    // The count limit too.
    assert_eq!(stale(&w, T0, 2, u64::MAX), [f[0], f[1]]);
    // No budget, nothing (as a limit of no files).
    assert!(stale(&w, T0, 100, 0).is_empty());
}

#[test]
fn reading_a_batch_is_one_query_however_many_files_it_has() {
    let (w, f) = written(30);
    raw(&w)
        .execute(
            "UPDATE asset_files SET verified_at = 1 WHERE destination = 'backup'",
            [],
        )
        .unwrap();
    let counts = Arc::new(StatementCounts::default());
    let cat = Catalog::open_with(
        w.cat.path().unwrap(),
        CatalogOptions {
            statements: Some(counts.clone()),
            ..CatalogOptions::default()
        },
    )
    .unwrap();
    let r = cat.reader().unwrap();
    let mut seen = Vec::new();
    for (files, bytes) in [(1, u64::MAX), (10, u64::MAX), (30, u64::MAX), (30, 1)] {
        let before = counts.tally();
        let got = r.stale_backup_files(w.acc_a, T0, files, bytes).unwrap();
        let used = counts.tally().since(&before);
        seen.push(got.len());
        // BEGIN, the query, COMMIT; nothing on the writer.
        assert_eq!((used.reader, used.writer), (3, 0), "{files} files");
    }
    assert_eq!(seen, [1, 10, 30, 1]);
    // The same for each page of a full check.
    let mut after = None;
    let mut pages = 0;
    loop {
        let before = counts.tally();
        let page = r.files_to_check(Some(w.acc_a), after, 7).unwrap();
        assert_eq!(counts.tally().since(&before).reader, 3);
        let Some(last) = page.last() else {
            break;
        };
        after = Some(last.file);
        pages += 1;
    }
    // Thirty backup files and thirty thumbnails.
    assert_eq!(pages, 9);
    assert_eq!(f.len(), 30);
}

#[test]
fn a_full_check_reads_every_written_file_of_any_kind_and_state() {
    let (w, f) = written(3);
    // A file coming again keeps its earlier copy, still checked.
    set(&w, "state", f[1], "pending");
    set(&w, "local_path", f[2], rusqlite::types::Null);
    let r = w.cat.reader().unwrap();
    let mine: Vec<CheckFile> = r.files_to_check(Some(w.acc_a), None, 100).unwrap();
    let ids: Vec<FileId> = mine.iter().map(|c| c.file).collect();
    assert!(ids.windows(2).all(|p| p[0] < p[1]), "{ids:?}");
    // Three thumbnails, two backup files.
    assert_eq!(mine.len(), 5);
    assert!(!ids.contains(&f[2]));
    let pending = mine.iter().find(|c| c.file == f[1]).unwrap();
    assert_eq!(pending.state, FileState::Pending);
    assert_eq!(pending.destination, Destination::Backup);
    assert_eq!(pending.sha256.as_deref(), Some(&[7u8; 32][..]));
    assert_eq!(pending.size, Some(1_000_000));
    assert_eq!(pending.downloaded_at, Some(T0));
    // All accounts.
    assert_eq!(r.files_to_check(None, None, 100).unwrap().len(), 7);
}

#[test]
fn a_verdict_is_recorded_by_the_rules_of_a_check() {
    let (w, f) = written(4);
    let now = T0 + DAY;
    // A match confirms the file now; one only downloaded too.
    set(&w, "state", f[1], "downloaded");
    set(&w, "last_error", f[0], "verification: hash");
    for file in [f[0], f[1]] {
        let c = read(&w, file);
        let got = w
            .cat
            .writer()
            .unwrap()
            .record_check(&c, true, None, now)
            .unwrap();
        assert_eq!(got, CheckRecorded::Confirmed);
        let (state, at, error): (String, Option<i64>, Option<String>) = raw(&w)
            .query_row(
                "SELECT state, verified_at, last_error FROM asset_files WHERE id = ?1",
                [file],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .unwrap();
        assert_eq!((state.as_str(), at, error), ("verified", Some(now), None));
    }
    // A mismatch queues it again while iCloud has it.
    set(&w, "attempts", f[2], 3);
    let c = read(&w, f[2]);
    let got = w
        .cat
        .writer()
        .unwrap()
        .record_check(&c, false, Some("verification: hash"), now)
        .unwrap();
    assert_eq!(got, CheckRecorded::Queued);
    let (state, at, error, attempts): (String, Option<i64>, Option<String>, i64) = raw(&w)
        .query_row(
            "SELECT state, verified_at, last_error, attempts FROM asset_files WHERE id = ?1",
            [f[2]],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .unwrap();
    assert_eq!(
        (state.as_str(), at, error.as_deref(), attempts),
        ("pending", None, Some("verification: hash"), 0)
    );
    // Not when iCloud no longer has it: noted, kept.
    set(&w, "remote_removed_at", f[3], T0);
    let c = read(&w, f[3]);
    let got = w
        .cat
        .writer()
        .unwrap()
        .record_check(&c, false, Some("verification: missing"), now)
        .unwrap();
    assert_eq!(got, CheckRecorded::Unrecoverable);
    let (state, at, error): (String, Option<i64>, Option<String>) = raw(&w)
        .query_row(
            "SELECT state, verified_at, last_error FROM asset_files WHERE id = ?1",
            [f[3]],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .unwrap();
    assert_eq!(
        (state.as_str(), at, error.as_deref()),
        (
            "verified",
            None,
            Some("verification: missing; no longer in iCloud")
        )
    );
}

#[test]
fn a_file_without_a_recorded_hash_or_size_can_be_confirmed() {
    let (w, f) = written(1);
    set(&w, "sha256", f[0], rusqlite::types::Null);
    set(&w, "local_size", f[0], rusqlite::types::Null);
    set(&w, "downloaded_at", f[0], rusqlite::types::Null);
    let c = read(&w, f[0]);
    assert_eq!(
        (c.sha256.as_ref(), c.size, c.downloaded_at),
        (None, None, None)
    );
    let got = w
        .cat
        .writer()
        .unwrap()
        .record_check(&c, true, None, T0 + 1)
        .unwrap();
    assert_eq!(got, CheckRecorded::Confirmed);
    assert!(stale(&w, T0 + 1, 10, u64::MAX).is_empty());
}

#[test]
fn a_verdict_about_a_file_that_changed_since_it_was_read_is_dropped() {
    type Change = Box<dyn Fn(&World, FileId)>;
    let changes: Vec<(&str, Change)> = vec![
        (
            "written again",
            Box::new(|w, file| {
                w.cat
                    .writer()
                    .unwrap()
                    .complete_download(
                        file,
                        &Downloaded {
                            local_path: &read(w, file).local_path,
                            size: 1_000_000,
                            sha256: &[7u8; 32],
                            checksum_ok: Some(true),
                            verified: true,
                        },
                        None,
                        T0 + 5,
                    )
                    .unwrap();
            }),
        ),
        (
            "moved",
            Box::new(|w, file| {
                w.cat
                    .writer()
                    .unwrap()
                    .move_local_file(file, "elsewhere/IMG.HEIC", T0 + 5)
                    .unwrap();
            }),
        ),
        (
            "queued again",
            Box::new(|w, file| {
                w.cat
                    .writer()
                    .unwrap()
                    .record_verification(file, false, Some("verification: missing"), T0 + 5)
                    .unwrap();
            }),
        ),
        (
            "of another size",
            Box::new(|w, file| set(w, "local_size", file, 5)),
        ),
        (
            "of another hash",
            Box::new(|w, file| set(w, "sha256", file, vec![8u8; 32])),
        ),
        (
            "removed",
            Box::new(|w, file| {
                raw(w)
                    .execute("DELETE FROM asset_files WHERE id = ?1", [file])
                    .unwrap();
            }),
        ),
    ];
    for (what, change) in changes {
        for ok in [true, false] {
            let (w, f) = written(1);
            let c = read(&w, f[0]);
            change(&w, f[0]);
            let after = row(&w, f[0]);
            let got = w
                .cat
                .writer()
                .unwrap()
                .record_check(&c, ok, (!ok).then_some("verification: hash"), T0 + DAY)
                .unwrap();
            assert_eq!(got, CheckRecorded::Changed, "{what}, ok: {ok}");
            assert_eq!(row(&w, f[0]), after, "{what}, ok: {ok}");
        }
    }
}

#[test]
fn a_match_confirms_only_a_written_file() {
    let (w, f) = written(1);
    // A copy kept while iCloud's new version is coming.
    set(&w, "state", f[0], "pending");
    let c = read(&w, f[0]);
    let before = row(&w, f[0]);
    let got = w
        .cat
        .writer()
        .unwrap()
        .record_check(&c, true, None, T0 + DAY)
        .unwrap();
    assert_eq!(got, CheckRecorded::Changed);
    assert_eq!(row(&w, f[0]), before);
}
