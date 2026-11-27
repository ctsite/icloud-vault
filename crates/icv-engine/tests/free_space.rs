//! Freeing iCloud space against the fake: what is offered, one batch at a
//! time to Recently Deleted, and every way an attempt can end (moved,
//! gone, changed since the last sync, a missing file, busy, throttled, a
//! rejected session, an atomic failure, a lost answer). Nothing but
//! `isDeleted` on assets is ever written.

mod common;

use std::collections::HashMap;

use common::*;
use icv_catalog::{
    AssetId, FreeSpaceFilter, FreeSpaceItem, FreeSpaceRules, IcloudState, Readiness,
};
use icv_engine::{BatchItem, Cancel, Engine, EngineError, ItemOutcome, SyncMode, SyncRequest};

fn rules() -> FreeSpaceRules {
    FreeSpaceRules { checked_since: 0 }
}

/// The items as their owner sees them (the harness's account gets one).
fn items(h: &Harness) -> Vec<FreeSpaceItem> {
    items_with(h, &FreeSpaceFilter::default(), rules())
}

fn items_with(h: &Harness, filter: &FreeSpaceFilter, rules: FreeSpaceRules) -> Vec<FreeSpaceItem> {
    let cat = h.catalog();
    let owner = owner(&cat, h.account);
    cat.reader()
        .unwrap()
        .free_space_items(owner, h.account, filter, rules)
        .unwrap()
}

fn owner(cat: &icv_catalog::Catalog, account: icv_catalog::AccountId) -> icv_catalog::UserId {
    let r = cat.reader().unwrap();
    if let Some(u) = r
        .users()
        .unwrap()
        .into_iter()
        .find(|u| u.username == "owner")
    {
        return u.id;
    }
    drop(r);
    let mut w = cat.writer().unwrap();
    let id = w
        .create_user(
            &icv_catalog::Actor::system(),
            &icv_catalog::NewUser {
                username: "owner",
                display_name: "Owner",
                password_hash: None,
                role: icv_catalog::Role::User,
                locale: None,
                must_change_password: false,
            },
            0,
        )
        .unwrap();
    w.grant_access(
        &icv_catalog::Actor::system(),
        account,
        id,
        icv_catalog::AccessRole::Owner,
        0,
    )
    .unwrap();
    id
}

fn by_record(h: &Harness) -> HashMap<String, FreeSpaceItem> {
    items(h)
        .into_iter()
        .map(|i| (i.record_name.clone(), i))
        .collect()
}

fn batch(list: &[&FreeSpaceItem]) -> Vec<BatchItem> {
    list.iter()
        .enumerate()
        .map(|(i, x)| BatchItem {
            position: i64::try_from(i).unwrap(),
            asset: x.asset,
        })
        .collect()
}

fn outcomes(a: &icv_engine::BatchAnswer) -> Vec<ItemOutcome> {
    a.items.iter().map(|(_, o)| *o).collect()
}

fn state_of(h: &Harness, asset: AssetId) -> IcloudState {
    h.catalog()
        .reader()
        .unwrap()
        .free_space_items_by_id(h.account, &[asset], rules())
        .unwrap()[0]
        .icloud_state
}

/// A library of ten photos, a Live Photo and a hidden photo, synced.
fn library() -> (Harness, Vec<String>) {
    let h = Harness::new();
    let mut assets = h.fake.add_photos(1, 10);
    let mut live = NewItem::photo(50);
    live.live = true;
    assets.push(h.fake.add(50, live));
    let mut hidden = NewItem::photo(60);
    hidden.hidden = true;
    h.fake.add(60, hidden);
    h.sync(SyncMode::Full);
    (h, assets)
}

#[test]
fn offers_only_what_is_safely_backed_up() {
    let (h, assets) = library();
    let all = by_record(&h);
    // The hidden photo is not offered at all; the Live Photo is not yet.
    assert_eq!(all.len(), 11);
    assert_eq!(all[&assets[10]].readiness, Readiness::Unsupported);
    for a in &assets[..10] {
        assert_eq!(all[a].readiness, Readiness::Ready, "{a}");
        assert!(all[a].bytes > 0);
    }
    // Not checked recently enough.
    let later = FreeSpaceRules {
        checked_since: icv_catalog::time::now_ms() + 60_000,
    };
    let stale = items_with(&h, &FreeSpaceFilter::default(), later);
    assert!(
        stale
            .iter()
            .filter(|i| i.record_name != assets[10])
            .all(|i| i.readiness == Readiness::NotRechecked)
    );
    // Videos only: none.
    let videos = items_with(
        &h,
        &FreeSpaceFilter {
            kind: Some(icv_catalog::MediaKind::Video),
            ..FreeSpaceFilter::default()
        },
        rules(),
    );
    assert!(videos.is_empty());
}

#[test]
fn moves_batches_and_answers_each_item() {
    let (h, assets) = library();
    let rt = runtime();
    let engine = h.engine_with(h.config(), &rt);
    let all = by_record(&h);
    let s = rt
        .block_on(engine.open_free_space(h.account, Cancel::new()))
        .unwrap();
    // A sync waits while the account is held.
    let r = rt.block_on(engine.sync_account(h.account, SyncRequest::new(SyncMode::Auto)));
    assert!(matches!(r, Err(EngineError::Busy)), "{r:?}");

    // Three move.
    let first: Vec<&FreeSpaceItem> = assets[..3].iter().map(|a| &all[a]).collect();
    let a = rt.block_on(s.send(&batch(&first), rules())).unwrap();
    assert_eq!(outcomes(&a), vec![ItemOutcome::Moved; 3]);
    for x in &first {
        assert_eq!(h.fake.item(&x.record_name).state, ItemState::Trashed);
        // Taken in as a sync would: in Recently Deleted now.
        assert_eq!(state_of(&h, x.asset), IcloudState::RecentlyDeleted);
    }
    // Sent again: iCloud's library no longer has them.
    let a = rt.block_on(s.send(&batch(&first), rules())).unwrap();
    assert_eq!(outcomes(&a), vec![ItemOutcome::Gone; 3]);
    assert_eq!(h.fake.moved(), 3);

    // Changed in iCloud since the last sync, deleted there meanwhile, a
    // Live Photo, a file missing on disk: none is sent.
    h.fake.favorite(&assets[3], true);
    h.fake.trash(&assets[4]);
    let missing = &all[&assets[5]];
    for f in walk(&h.backup) {
        let checksum = h.fake.item(&assets[5]).master;
        let content = std::fs::read(&f).unwrap();
        if icv_testkit::file_checksum(&content) == checksum {
            std::fs::remove_file(&f).unwrap();
        }
    }
    let list = [
        &all[&assets[3]],
        &all[&assets[4]],
        missing,
        &all[&assets[10]],
    ];
    let a = rt.block_on(s.send(&batch(&list), rules())).unwrap();
    assert_eq!(
        outcomes(&a),
        vec![
            ItemOutcome::Changed,
            ItemOutcome::Gone,
            ItemOutcome::Changed,
            ItemOutcome::Changed
        ]
    );
    assert_eq!(h.fake.item(&assets[3]).state, ItemState::Live);
    assert_eq!(
        state_of(&h, all[&assets[4]].asset),
        IcloudState::RecentlyDeleted
    );
    // The missing file is downloaded again by the next sync.
    let item = &h
        .catalog()
        .reader()
        .unwrap()
        .free_space_items_by_id(h.account, &[missing.asset], rules())
        .unwrap()[0];
    assert_eq!(item.readiness, Readiness::VerifyFailed);
    assert_eq!(h.fake.moved(), 3);

    // Throttled, a busy zone, an answer that says "busy" per record.
    let six = [&all[&assets[6]]];
    h.fake
        .fail_next(Endpoint::Modify, Fault::Status(503, "THROTTLED", Some(7)));
    let a = rt.block_on(s.send(&batch(&six), rules())).unwrap();
    assert_eq!(outcomes(&a), vec![ItemOutcome::Busy]);
    assert_eq!(a.retry_after, Some(7));
    h.fake
        .fail_next(Endpoint::Modify, Fault::RefuseRecords("TRY_AGAIN_LATER"));
    let a = rt.block_on(s.send(&batch(&six), rules())).unwrap();
    assert_eq!(outcomes(&a), vec![ItemOutcome::Busy]);
    h.fake
        .fail_next(Endpoint::Lookup, Fault::ThrottledInBody(30));
    let a = rt.block_on(s.send(&batch(&six), rules())).unwrap();
    assert_eq!(outcomes(&a), vec![ItemOutcome::Busy]);
    assert_eq!(a.retry_after, Some(30));
    assert_eq!(h.fake.item(&assets[6]).state, ItemState::Live);
    // A rejected session that still validates: busy, nothing written.
    h.fake.fail_next(Endpoint::Modify, Fault::Misdirected);
    let a = rt.block_on(s.send(&batch(&six), rules())).unwrap();
    assert_eq!(outcomes(&a), vec![ItemOutcome::Busy]);

    // An atomic request that one record fails: the other is sent again.
    h.fake.refuse_record(&assets[7], Some("CONFLICT"));
    let pair = [&all[&assets[7]], &all[&assets[8]]];
    let a = rt.block_on(s.send(&batch(&pair), rules())).unwrap();
    assert_eq!(outcomes(&a), vec![ItemOutcome::Changed, ItemOutcome::Moved]);
    h.fake.refuse_record(&assets[7], None);

    // The answer is lost after iCloud took the change: the lookup tells.
    h.fake.fail_next(Endpoint::Modify, Fault::DropAfterWrite);
    let a = rt.block_on(s.send(&batch(&six), rules())).unwrap();
    assert_eq!(outcomes(&a), vec![ItemOutcome::Moved]);
    assert_eq!(
        state_of(&h, all[&assets[6]].asset),
        IcloudState::RecentlyDeleted
    );

    rt.block_on(s.close());
    // Free again for a sync, which agrees with what was recorded.
    let report = rt
        .block_on(engine.sync_account(h.account, SyncRequest::new(SyncMode::Auto)))
        .unwrap();
    assert_eq!(report.status, icv_catalog::RunStatus::Succeeded);
    for a in [&assets[0], &assets[1], &assets[2], &assets[6], &assets[8]] {
        assert_eq!(
            state_of(&h, all[a].asset),
            IcloudState::RecentlyDeleted,
            "{a}"
        );
    }
    assert_eq!(state_of(&h, all[&assets[9]].asset), IcloudState::Present);
    // Only `isDeleted` on assets was ever written.
    assert_eq!(h.fake.forbidden_writes(), 0);
    for body in h.fake.modify_requests() {
        assert_eq!(body["atomic"], true);
        for op in body["operations"].as_array().unwrap() {
            assert_eq!(op["operationType"], "update");
            assert_eq!(op["record"]["recordType"], "CPLAsset");
            assert_eq!(
                op["record"]["fields"],
                serde_json::json!({"isDeleted": {"value": 1}})
            );
        }
    }
}

#[test]
fn a_session_that_no_longer_validates_signs_the_account_out() {
    let (h, assets) = library();
    let rt = runtime();
    let engine: Engine = h.engine_with(h.config(), &rt);
    let all = by_record(&h);
    let s = rt
        .block_on(engine.open_free_space(h.account, Cancel::new()))
        .unwrap();
    h.fake.state.lock().unwrap().session_valid = false;
    h.fake.fail_next(Endpoint::Modify, Fault::Misdirected);
    let a = rt
        .block_on(s.send(&batch(&[&all[&assets[0]]]), rules()))
        .unwrap();
    assert_eq!(outcomes(&a), vec![ItemOutcome::SignedOut]);
    rt.block_on(s.close());
    let acct = h
        .catalog()
        .reader()
        .unwrap()
        .account(h.account)
        .unwrap()
        .unwrap();
    assert_eq!(acct.status, icv_catalog::AccountStatus::NeedsReauth);
    // And a new attempt does not even start.
    let r = rt.block_on(engine.open_free_space(h.account, Cancel::new()));
    assert!(matches!(r, Err(EngineError::NeedsReauth)), "{:?}", r.err());
    assert_eq!(h.fake.moved(), 0);
}

#[test]
fn a_sync_checks_files_again_that_were_confirmed_long_ago() {
    let (h, _) = library();
    let conn = rusqlite::Connection::open(&h.catalog_path).unwrap();
    conn.execute(
        "UPDATE asset_files SET verified_at = 1000 WHERE destination = 'backup'",
        [],
    )
    .unwrap();
    let old = |c: &rusqlite::Connection| -> i64 {
        c.query_row(
            "SELECT count(*) FROM asset_files WHERE destination = 'backup' AND verified_at = 1000",
            [],
            |r| r.get(0),
        )
        .unwrap()
    };
    assert!(old(&conn) > 10);
    let mut config = h.config();
    config.recheck_files = 5;
    let rt = runtime();
    let engine = h.engine_with(config, &rt);
    rt.block_on(engine.sync_account(h.account, SyncRequest::new(SyncMode::Auto)))
        .unwrap();
    let before = old(&conn);
    rt.block_on(engine.sync_account(h.account, SyncRequest::new(SyncMode::Auto)))
        .unwrap();
    // Five a run, the oldest first.
    assert_eq!(old(&conn), before - 5);
    let report = rt
        .block_on(engine.recheck_stale(h.account, 2000, 1000, u64::MAX))
        .unwrap();
    assert_eq!(report.checked, u64::try_from(before - 5).unwrap());
    assert_eq!(report.ok, report.checked);
    assert_eq!(old(&conn), 0);
}
