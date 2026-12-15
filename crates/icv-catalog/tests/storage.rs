//! What the vault's files take, by account and kind, and the daily figures
//! the triggers keep: whatever writes, replaces or removes a file, a
//! kind's daily figures add up to what its files take. Every name here is
//! made up.

mod common;

use common::*;
use icv_catalog::time::{DAY_MS, now_ms};
use icv_catalog::*;
use rusqlite::params;

fn raw(w: &World) -> rusqlite::Connection {
    rusqlite::Connection::open(w.cat.path().unwrap()).unwrap()
}

fn ids(w: &World, sql: &str, account: AccountId) -> Vec<i64> {
    raw(w)
        .prepare(sql)
        .unwrap()
        .query_map([account], |r| r.get(0))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap()
}

/// The sum of the daily figures of each account and kind.
fn ledger(w: &World) -> Vec<(AccountId, StorageKind, i64)> {
    let mut sums: std::collections::BTreeMap<(i64, &str), i64> = Default::default();
    for d in w.cat.reader().unwrap().storage_days(0).unwrap() {
        *sums.entry((d.account.get(), d.kind.as_str())).or_default() += d.net();
    }
    sums.into_iter()
        .filter(|(_, v)| *v != 0)
        .map(|((a, k), v)| (AccountId::new(a), StorageKind::parse(k).unwrap(), v))
        .collect()
}

/// What the files take, in the shape of [`ledger`].
fn usage(w: &World) -> Vec<(AccountId, StorageKind, i64)> {
    let mut out = Vec::new();
    let mut usage: Vec<_> = w
        .cat
        .reader()
        .unwrap()
        .storage_usage(true)
        .unwrap()
        .into_iter()
        .collect();
    usage.sort_by_key(|(a, _)| a.get());
    for (a, u) in usage {
        let mut kinds: Vec<_> = StorageKind::ALL.to_vec();
        kinds.sort_by_key(|k| k.as_str());
        for k in kinds {
            if u.get(k) != 0 {
                out.push((a, k, u.get(k)));
            }
        }
    }
    out
}

/// What the files the catalog records take, added up from them, in the
/// shape of [`ledger`]: what [`usage`] keeps must stay the same.
fn counted(w: &World) -> Vec<(AccountId, StorageKind, i64)> {
    let db = raw(w);
    let mut stmt = db
        .prepare(
            "SELECT account_id, kind, sum(bytes) FROM (
                 SELECT account_id,
                        CASE destination WHEN 'backup' THEN 'originals'
                             WHEN 'shared_albums' THEN 'shared_albums' ELSE 'cache' END AS kind,
                        coalesce(local_size, 0) AS bytes
                 FROM asset_files WHERE local_path IS NOT NULL
                 UNION ALL
                 SELECT account_id, 'cache', coalesce(size, 0) FROM derivatives
                 WHERE source = 'local' AND path IS NOT NULL
                 UNION ALL
                 SELECT account_id, 'drive', coalesce(local_size, 0) FROM drive_files
                 WHERE local_path IS NOT NULL)
             GROUP BY account_id, kind HAVING sum(bytes) <> 0
             ORDER BY account_id, kind",
        )
        .unwrap();
    stmt.query_map([], |r| {
        Ok((
            AccountId::new(r.get(0)?),
            StorageKind::parse(&r.get::<_, String>(1)?).unwrap(),
            r.get(2)?,
        ))
    })
    .unwrap()
    .collect::<rusqlite::Result<_>>()
    .unwrap()
}

fn derivative(w: &World, asset: i64, purpose: Purpose, hash: &str, size: i64) {
    w.cat
        .writer()
        .unwrap()
        .put_derivative(
            AssetId::new(asset),
            &DerivativeInput {
                purpose,
                source: DerivativeSource::Local,
                file: None,
                path: Some(&format!("derivatives/{asset}-{}.webp", purpose.as_str())),
                format: Some("webp"),
                width: Some(512),
                height: Some(384),
                size: Some(size),
                content_hash: Some(hash),
                state: DerivativeState::Ready,
                error: None,
            },
            T0,
        )
        .unwrap();
}

#[test]
fn the_daily_figures_add_up_to_what_the_files_take() {
    let w = world();
    for i in 0..4 {
        apply(
            &w.cat,
            w.lib_a,
            &pair(&format!("a{i}"), T0 - DAY, &format!("IMG_{i}.HEIC")),
        );
    }
    apply(&w.cat, w.lib_b, &pair("b0", T0 - DAY, "IMG_B.HEIC"));
    download_all(&w.cat, w.acc_a, None);
    download_all(&w.cat, w.acc_b, None);
    // Four originals and four thumbnails of 1 MB each; one of each for B.
    assert_eq!(
        usage(&w),
        vec![
            (w.acc_a, StorageKind::Cache, 4_000_000),
            (w.acc_a, StorageKind::Originals, 4_000_000),
            (w.acc_b, StorageKind::Cache, 1_000_000),
            (w.acc_b, StorageKind::Originals, 1_000_000),
        ]
    );
    assert_eq!(ledger(&w), usage(&w));
    assert_eq!(usage(&w), counted(&w));
    let today = now_ms() / DAY_MS;
    let days = w.cat.reader().unwrap().storage_days(today - 1).unwrap();
    assert!(
        days.iter().all(|d| d.day == today && d.removed == 0),
        "{days:?}"
    );

    let assets = ids(
        &w,
        "SELECT id FROM assets WHERE account_id = ?1 ORDER BY id",
        w.acc_a,
    );
    let originals = ids(
        &w,
        "SELECT id FROM asset_files WHERE account_id = ?1 AND destination = 'backup'
         ORDER BY id",
        w.acc_a,
    );
    // A new download replaces a file: the old size goes, the new comes.
    w.cat
        .writer()
        .unwrap()
        .complete_download(
            FileId::new(originals[0]),
            &Downloaded {
                local_path: "2023/11/a0-original",
                size: 1_500_000,
                sha256: &[8u8; 32],
                checksum_ok: Some(true),
                verified: true,
            },
            None,
            T0,
        )
        .unwrap();
    // A file that only moves changes nothing.
    raw(&w)
        .execute(
            "UPDATE asset_files SET local_path = 'elsewhere/a1.HEIC' WHERE id = ?1",
            [originals[1]],
        )
        .unwrap();
    // Derivatives: made, made again (another size), and removed.
    derivative(&w, assets[0], Purpose::Preview, "p1", 200_000);
    derivative(&w, assets[0], Purpose::Preview, "p2", 250_000);
    derivative(&w, assets[1], Purpose::Preview, "p3", 100_000);
    derivative(&w, assets[2], Purpose::Preview, "p4", 70_000);
    let gone = w
        .cat
        .writer()
        .unwrap()
        .remove_derivative(
            AssetId::new(assets[1]),
            Purpose::Preview,
            DerivativeSource::Local,
        )
        .unwrap();
    assert!(gone.is_some());
    assert_eq!(ledger(&w), usage(&w));
    assert_eq!(usage(&w), counted(&w));
    let a = w.cat.reader().unwrap().storage_usage(true).unwrap()[&w.acc_a];
    assert_eq!(a.bytes.originals, 4_500_000);
    assert_eq!(a.bytes.cache, 4_000_000 + 250_000 + 70_000);
    assert_eq!(a.trash.total(), 0);

    // In the trash: the item's original, thumbnail and derivative.
    let alice = Actor::user(w.alice);
    w.cat
        .writer()
        .unwrap()
        .trash_assets(
            &alice,
            w.acc_a,
            &[AssetId::new(assets[2])],
            TrashReason::Removed,
            T0,
        )
        .unwrap();
    let a = w.cat.reader().unwrap().storage_usage(true).unwrap()[&w.acc_a];
    assert_eq!(a.trash.total(), 2_000_000 + 70_000);
    assert_eq!((a.trash.originals, a.trash.cache), (1_000_000, 1_070_000));
    assert_eq!(ledger(&w), usage(&w));
    assert_eq!(usage(&w), counted(&w));
    // Purged: its files are no longer counted, removed today.
    w.cat
        .writer()
        .unwrap()
        .purge_assets(&alice, w.acc_a, &[AssetId::new(assets[2])], "manual", T0)
        .unwrap();
    let a = w.cat.reader().unwrap().storage_usage(true).unwrap()[&w.acc_a];
    assert_eq!((a.bytes.originals, a.trash.total()), (3_500_000, 0));
    assert_eq!(a.bytes.cache, 3_000_000 + 250_000);
    assert_eq!(ledger(&w), usage(&w));
    assert_eq!(usage(&w), counted(&w));
    let removed: i64 = w
        .cat
        .reader()
        .unwrap()
        .storage_days(today)
        .unwrap()
        .iter()
        .filter(|d| d.account == w.acc_a && d.kind == StorageKind::Originals)
        .map(|d| d.removed)
        .sum();
    // The replaced original and the purged one.
    assert_eq!(removed, 2_000_000);

    // A deleted account's daily figures go with it; the others stay.
    w.cat
        .writer()
        .unwrap()
        .delete_account(&Actor::user(w.admin), w.acc_b, T0)
        .unwrap();
    assert!(ledger(&w).iter().all(|(a, _, _)| *a == w.acc_a));
    assert_eq!(ledger(&w), usage(&w));
    assert_eq!(usage(&w), counted(&w));

    // Pruning drops the days before the one given.
    let n = w.cat.writer().unwrap().prune_storage_days(today).unwrap();
    assert_eq!(n, 0);
    let n = w
        .cat
        .writer()
        .unwrap()
        .prune_storage_days(today + 1)
        .unwrap();
    assert!(n > 0);
    assert!(ledger(&w).is_empty());
    // What the files take is not a sum of the days: it stays.
    assert!(!usage(&w).is_empty());
    assert_eq!(usage(&w), counted(&w));
}

#[test]
fn an_original_shared_with_an_item_outside_the_trash_is_not_counted_in_it() {
    let w = world();
    // Two items of one original (an edit kept as another item, say).
    let mut changes = pair("x", T0 - DAY, "IMG_X.HEIC");
    let mut twin = asset("y", T0 - DAY);
    twin.master_record = Some("m-x".into());
    changes.push(RecordChange::Asset(Box::new(twin)));
    apply(&w.cat, w.lib_a, &changes);
    download_all(&w.cat, w.acc_a, None);
    let assets = ids(
        &w,
        "SELECT id FROM assets WHERE account_id = ?1 ORDER BY id",
        w.acc_a,
    );
    assert_eq!(assets.len(), 2);
    let alice = Actor::user(w.alice);
    w.cat
        .writer()
        .unwrap()
        .trash_assets(
            &alice,
            w.acc_a,
            &[AssetId::new(assets[0])],
            TrashReason::Removed,
            T0,
        )
        .unwrap();
    let a = w.cat.reader().unwrap().storage_usage(true).unwrap()[&w.acc_a];
    assert_eq!(a.trash.total(), 0);
    w.cat
        .writer()
        .unwrap()
        .trash_assets(
            &alice,
            w.acc_a,
            &[AssetId::new(assets[1])],
            TrashReason::Removed,
            T0,
        )
        .unwrap();
    let a = w.cat.reader().unwrap().storage_usage(true).unwrap()[&w.acc_a];
    assert_eq!(a.trash.total(), 2_000_000);
}

#[test]
fn a_day_s_figures_are_one_row_per_account_and_kind() {
    let w = world();
    let today = now_ms() / DAY_MS;
    for i in 0..30 {
        apply(
            &w.cat,
            w.lib_a,
            &pair(&format!("a{i:02}"), T0 - DAY, &format!("IMG_{i:02}.HEIC")),
        );
    }
    download_all(&w.cat, w.acc_a, None);
    let rows: i64 = raw(&w)
        .query_row(
            "SELECT count(*) FROM storage_days WHERE day = ?1 AND account_id = ?2",
            params![today, w.acc_a],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(rows, 2);
}
