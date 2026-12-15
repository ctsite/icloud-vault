//! Checking the vault's files again, as a sync does at its end, measured
//! on a synthetic catalog of 100,000 backup files: the statements each
//! connection runs, how long another writer waits meanwhile, and the time
//! of a batch of 1, 100 and 500 files, and of one whose first file is a
//! video over the byte budget. Slow, so ignored by default; run it in
//! release mode:
//!
//! ```sh
//! cargo test --release -p icv-engine --test recheck_perf -- --ignored --nocapture
//! ```

mod common;

use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use common::*;
use icv_catalog::{
    AlbumRecord, AssetRecord, Catalog, CatalogOptions, ChangeBatch, CkDatabase, Destination,
    FileKind, LibraryKind, MasterRecord, MediaKind, MembershipRecord, RecordChange, RemoteFile,
    StatementCounts, StatementTally, ZoneInput,
};
use icv_engine::{Engine, FileSessionStore};
use sha2::{Digest, Sha256};

const FILES: usize = 100_000;
const ALBUMS: usize = 200;
/// The size of each file the measurement writes to disk.
const FILE_BYTES: usize = 64 << 10;
/// The big video of the budget case, and the budget it is over.
const BIG_BYTES: usize = 64 << 20;
const BIG_BUDGET: u64 = 32 << 20;
/// Confirmed before this (all of them).
const BEFORE: i64 = 1_000_000;

fn remote(kind: FileKind, destination: Destination, checksum: String) -> RemoteFile {
    RemoteFile {
        kind,
        destination,
        wanted: true,
        uti: Some("public.heic".into()),
        width: Some(4032),
        height: Some(3024),
        size: Some(i64::try_from(FILE_BYTES).unwrap()),
        fingerprint: Some(format!("fp-{checksum}")),
        checksum: Some(checksum),
    }
}

/// 100,000 items in one library of the harness's account, each with an
/// original (backup) and a thumbnail (cache); 30% of them in one of 200
/// albums.
fn fill(cat: &Catalog, account: icv_catalog::AccountId) {
    let library = cat
        .writer()
        .unwrap()
        .upsert_library(
            account,
            &ZoneInput {
                database: CkDatabase::Private,
                zone_name: "PrimarySync",
                zone_owner: Some("_owner"),
                zone_type: Some("REGULAR_CUSTOM_ZONE"),
                kind: LibraryKind::Primary,
            },
            0,
        )
        .unwrap();
    let apply = |changes: &[RecordChange]| {
        cat.writer()
            .unwrap()
            .apply_changes(
                &ChangeBatch {
                    library,
                    changes,
                    sync_token: Some("token"),
                    run: None,
                    extract_version: 1,
                    enumeration: None,
                },
                0,
            )
            .unwrap();
    };
    let mut changes = Vec::with_capacity(1000);
    for k in 0..ALBUMS {
        changes.push(RecordChange::Album(AlbumRecord {
            record_name: format!("album-{k}"),
            name: Some(format!("Album {k}")),
            kind: Some(0),
            position: Some(i64::try_from(k).unwrap()),
            ..AlbumRecord::default()
        }));
    }
    for i in 0..FILES {
        let name = format!("a{i:06}");
        let taken = 1_600_000_000_000 - i64::try_from(i).unwrap() * 9_600_000;
        changes.push(RecordChange::Asset(Box::new(AssetRecord {
            record_name: name.clone(),
            change_tag: Some("t1".into()),
            master_record: Some(format!("m-{name}")),
            taken_at: Some(taken),
            added_at: Some(taken),
            tz_offset: Some(0),
            media_kind: if i % 12 == 0 {
                MediaKind::Video
            } else {
                MediaKind::Photo
            },
            width: Some(4032),
            height: Some(3024),
            ..AssetRecord::default()
        })));
        changes.push(RecordChange::Master(Box::new(MasterRecord {
            record_name: format!("m-{name}"),
            change_tag: Some("t1".into()),
            filename: Some(format!("IMG_{i:06}.HEIC")),
            item_type: Some("public.heic".into()),
            width: Some(4032),
            height: Some(3024),
            files: vec![
                remote(FileKind::Original, Destination::Backup, format!("o-{name}")),
                remote(FileKind::Thumb, Destination::Cache, format!("t-{name}")),
            ],
            ..MasterRecord::default()
        })));
        if i % 10 < 3 {
            let album = i % ALBUMS;
            changes.push(RecordChange::Membership(MembershipRecord {
                record_name: format!("{name}-IN-album-{album}"),
                album_record: format!("album-{album}"),
                asset_record: name.clone(),
                position: Some(i64::try_from(i).unwrap()),
                ..MembershipRecord::default()
            }));
        }
        if changes.len() >= 1000 {
            apply(&changes);
            changes.clear();
        }
    }
    apply(&changes);
}

/// Puts every backup file back as written and confirmed long ago, in an
/// order unlike their ids.
fn reset(conn: &rusqlite::Connection, hash: &[u8]) {
    conn.execute(
        "UPDATE asset_files SET state = 'verified', local_path = printf('%02d/%07d.HEIC', id % 97, id),
             local_size = ?1, sha256 = ?2, checksum_ok = 1, downloaded_at = 1,
             verified_at = 1 + (id * 7919) % 100003, last_error = NULL
         WHERE destination = 'backup'",
        rusqlite::params![i64::try_from(FILE_BYTES).unwrap(), hash],
    )
    .unwrap();
}

/// Empties the write-ahead log, so that each run starts alike.
fn checkpoint(conn: &rusqlite::Connection) {
    conn.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()))
        .unwrap();
}

/// The backup files a recheck takes first: id and path.
fn oldest(conn: &rusqlite::Connection, n: usize) -> Vec<(i64, String)> {
    conn.prepare(
        "SELECT id, local_path FROM asset_files WHERE destination = 'backup'
         ORDER BY coalesce(verified_at, 0), id LIMIT ?1",
    )
    .unwrap()
    .query_map([i64::try_from(n).unwrap()], |r| Ok((r.get(0)?, r.get(1)?)))
    .unwrap()
    .collect::<rusqlite::Result<_>>()
    .unwrap()
}

fn write(root: &Path, path: &str, bytes: &[u8]) {
    let p = root.join(path);
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, bytes).unwrap();
}

/// Takes the writing connection now and then while it runs, as other
/// writers do (downloads, the website): how long they wait.
struct Probe {
    stop: Arc<AtomicBool>,
    handle: std::thread::JoinHandle<Waits>,
}

#[derive(Default)]
struct Waits {
    tries: u32,
    /// Those over a millisecond.
    long: u32,
    total: Duration,
    max: Duration,
}

impl Probe {
    fn start(cat: &Catalog) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let (cat, flag) = (cat.clone(), stop.clone());
        let handle = std::thread::spawn(move || {
            let mut w = Waits::default();
            while !flag.load(Ordering::SeqCst) {
                let t = Instant::now();
                drop(cat.writer().unwrap());
                let waited = t.elapsed();
                w.tries += 1;
                w.long += u32::from(waited > Duration::from_millis(1));
                w.total += waited;
                w.max = w.max.max(waited);
                std::thread::sleep(Duration::from_micros(200));
            }
            w
        });
        Self { stop, handle }
    }

    fn finish(self) -> Waits {
        self.stop.store(true, Ordering::SeqCst);
        self.handle.join().unwrap()
    }
}

struct Sample {
    checked: u64,
    statements: StatementTally,
    took: Duration,
    waits: Waits,
}

fn ms(d: Duration) -> String {
    format!("{:.2} ms", d.as_secs_f64() * 1000.0)
}

#[test]
#[ignore = "slow: builds a catalog of 100,000 backup files"]
fn recheck_on_a_hundred_thousand_files() {
    let h = Harness::new();
    let t = Instant::now();
    fill(&h.catalog(), h.account);
    println!(
        "catalog of {FILES} items: {:.1} s",
        t.elapsed().as_secs_f64()
    );
    let conn = rusqlite::Connection::open(&h.catalog_path).unwrap();
    let small = vec![7u8; FILE_BYTES];
    let small_hash = Sha256::digest(&small).to_vec();
    reset(&conn, &small_hash);
    let n: i64 = conn
        .query_row(
            "SELECT count(*) FROM asset_files WHERE destination = 'backup'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(n, i64::try_from(FILES).unwrap());
    // On disk: the files the batches take, and a big video further on.
    let first = oldest(&conn, 1000);
    for (_, path) in &first[..500] {
        write(&h.backup, path, &small);
    }
    let (big_id, big_path) = first[999].clone();
    let big = vec![9u8; BIG_BYTES];
    let big_hash = Sha256::digest(&big).to_vec();
    write(&h.backup, &big_path, &big);

    let counts = Arc::new(StatementCounts::default());
    let cat = Catalog::open_with(
        &h.catalog_path,
        CatalogOptions {
            statements: Some(counts.clone()),
            ..CatalogOptions::default()
        },
    )
    .unwrap();
    let rt = runtime();
    let store = FileSessionStore::new(&h.sessions).unwrap();
    let engine = Engine::new(cat.clone(), h.config(), Arc::new(store), None);
    let run = |files: usize, bytes: u64| -> Sample {
        let before = counts.tally();
        let probe = Probe::start(&cat);
        let t = Instant::now();
        let r = rt
            .block_on(engine.recheck_stale(h.account, BEFORE, files, bytes))
            .unwrap();
        let took = t.elapsed();
        let waits = probe.finish();
        assert_eq!(r.ok, r.checked, "{r:?}");
        Sample {
            checked: r.checked,
            statements: counts.tally().since(&before),
            took,
            waits,
        }
    };
    let scenarios: [(&str, usize, u64, bool); 4] = [
        ("1 file", 1, 8 << 30, false),
        ("100 files", 100, 8 << 30, false),
        ("500 files", 500, 8 << 30, false),
        (
            "500 files, the first a video over the budget",
            500,
            BIG_BUDGET,
            true,
        ),
    ];
    println!(
        "files of {} KiB; the video {} MiB against a budget of {} MiB; median of 5 runs after one; \
         SQLite's own time is counted in whole milliseconds per statement",
        FILE_BYTES >> 10,
        BIG_BYTES >> 20,
        BIG_BUDGET >> 20
    );
    for (label, files, bytes, big_first) in scenarios {
        let mut samples = Vec::new();
        for _ in 0..6 {
            reset(&conn, &small_hash);
            if big_first {
                conn.execute(
                    "UPDATE asset_files SET verified_at = 0, local_size = ?2, sha256 = ?3
                     WHERE id = ?1",
                    rusqlite::params![big_id, i64::try_from(BIG_BYTES).unwrap(), big_hash],
                )
                .unwrap();
            }
            checkpoint(&conn);
            samples.push(run(files, bytes));
        }
        samples.remove(0);
        samples.sort_by_key(|s| s.took);
        let s = &samples[samples.len() / 2];
        let worst = samples.iter().map(|s| s.waits.max).max().unwrap();
        println!(
            "{label}: checked {}; statements: writer {} ({}), reader {} ({}); total {}; \
             another writer waited {} at most, {} in all, {} of {} tries over 1 ms \
             (at most {} in any run)",
            s.checked,
            s.statements.writer,
            ms(s.statements.writer_time),
            s.statements.reader,
            ms(s.statements.reader_time),
            ms(s.took),
            ms(s.waits.max),
            ms(s.waits.total),
            s.waits.long,
            s.waits.tries,
            ms(worst),
        );
    }
}
