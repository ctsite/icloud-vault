//! Deletions held for confirmation, their release, retention policies,
//! purges and tombstones, and assets taking their kind from their master.

mod common;

use common::*;
use icv_catalog::*;

fn apply_held(cat: &Catalog, library: LibraryId, changes: &[RecordChange]) -> ApplyStats {
    cat.writer()
        .unwrap()
        .apply_changes(
            &ChangeBatch {
                library,
                changes,
                sync_token: None,
                run: None,
                extract_version: 1,
                enumeration: None,
                hold_deletions: true,
            },
            T0 + HOUR,
        )
        .unwrap()
}

fn trashed(name: &str, tag: &str) -> RecordChange {
    let mut a = asset(name, T0);
    a.change_tag = Some(tag.into());
    a.trashed = true;
    RecordChange::Asset(Box::new(a))
}

fn expunged(name: &str, tag: &str) -> RecordChange {
    let mut a = asset(name, T0);
    a.change_tag = Some(tag.into());
    a.trashed = true;
    a.expunged = true;
    RecordChange::Asset(Box::new(a))
}

fn area_of(cat: &Catalog, library: LibraryId, name: &str) -> Option<(IcloudState, Area)> {
    cat.reader()
        .unwrap()
        .record_states(library, &[name])
        .unwrap()
        .into_iter()
        .next()
        .map(|s| (s.icloud_state, s.area.unwrap()))
}

/// Writes every pending file of the account, so its assets are announced.
fn download_all(cat: &Catalog, account: AccountId) {
    loop {
        let tasks = cat
            .writer()
            .unwrap()
            .claim_downloads(account, 100, 60_000, T0)
            .unwrap();
        if tasks.is_empty() {
            break;
        }
        for t in tasks {
            let path = format!("files/{}-{}", t.record_name, t.kind.as_str());
            cat.writer()
                .unwrap()
                .complete_download(
                    t.file,
                    &Downloaded {
                        local_path: &path,
                        size: 10,
                        sha256: &[0; 32],
                        checksum_ok: Some(true),
                        verified: true,
                    },
                    None,
                    T0,
                )
                .unwrap();
        }
    }
}

#[test]
fn deletions_wait_in_a_hold_until_released() {
    let w = world();
    apply(&w.cat, w.lib_a, &pair("x", T0, "X.HEIC"));
    apply(&w.cat, w.lib_a, &pair("y", T0, "Y.HEIC"));
    apply(&w.cat, w.lib_a, &pair("z", T0, "Z.HEIC"));
    download_all(&w.cat, w.acc_a);

    let stats = apply_held(
        &w.cat,
        w.lib_a,
        &[
            trashed("x", "t2"),
            RecordChange::Gone {
                record_name: "y".into(),
            },
        ],
    );
    assert_eq!(stats.deletions_held, 2);
    // Both still in the library.
    assert_eq!(
        area_of(&w.cat, w.lib_a, "x"),
        Some((IcloudState::Present, Area::Library))
    );
    assert_eq!(
        area_of(&w.cat, w.lib_a, "y"),
        Some((IcloudState::Present, Area::Library))
    );
    let r = w.cat.reader().unwrap();
    let summary = r.deletion_hold_summary(w.acc_a).unwrap();
    assert_eq!(
        (
            summary.held,
            summary.to_recently_deleted,
            summary.to_deleted
        ),
        (2, 1, 1)
    );
    assert_eq!(summary.library_items, 3);
    drop(r);

    // Held: the account waits and says so once.
    assert!(
        w.cat
            .writer()
            .unwrap()
            .hold_account_deletions(w.acc_a, &summary, None, T0)
            .unwrap()
    );
    assert!(
        !w.cat
            .writer()
            .unwrap()
            .hold_account_deletions(w.acc_a, &summary, None, T0)
            .unwrap()
    );
    let held_at = w
        .cat
        .reader()
        .unwrap()
        .account(w.acc_a)
        .unwrap()
        .unwrap()
        .deletions_held_at;
    assert!(held_at.is_some());

    // Releasing one leaves the account waiting; releasing all does not.
    let x_id = w
        .cat
        .reader()
        .unwrap()
        .held_deletions(w.acc_a, None, 10)
        .unwrap()
        .into_iter()
        .find(|h| h.record_name == "x")
        .unwrap()
        .asset;
    let one = w
        .cat
        .writer()
        .unwrap()
        .release_deletion_holds(
            &Actor::user(w.alice),
            w.acc_a,
            Some(&[x_id]),
            false,
            Some("deletions.confirm"),
            None,
            T0,
        )
        .unwrap();
    assert_eq!((one.released, one.events), (1, 1));
    assert_eq!(
        area_of(&w.cat, w.lib_a, "x"),
        Some((IcloudState::Trashed, Area::RecentlyDeleted))
    );
    assert!(
        w.cat
            .reader()
            .unwrap()
            .account(w.acc_a)
            .unwrap()
            .unwrap()
            .deletions_held_at
            .is_some()
    );
    let rest = w
        .cat
        .writer()
        .unwrap()
        .release_deletion_holds(&Actor::system(), w.acc_a, None, true, None, None, T0)
        .unwrap();
    assert_eq!((rest.released, rest.retained), (1, 1));
    assert_eq!(
        area_of(&w.cat, w.lib_a, "y"),
        Some((IcloudState::Gone, Area::DeletedInIcloud))
    );
    let acc = w.cat.reader().unwrap().account(w.acc_a).unwrap().unwrap();
    assert!(acc.deletions_held_at.is_none());
    // Someone else's account is out of reach.
    let err = w
        .cat
        .writer()
        .unwrap()
        .release_deletion_holds(
            &Actor::user(w.bob),
            w.acc_a,
            None,
            false,
            Some("deletions.confirm"),
            None,
            T0,
        )
        .unwrap_err();
    assert!(matches!(err, Error::Forbidden(_)));
}

#[test]
fn a_restore_or_a_later_deletion_replaces_the_hold() {
    let w = world();
    apply(&w.cat, w.lib_a, &pair("x", T0, "X.HEIC"));
    apply_held(&w.cat, w.lib_a, &[trashed("x", "t2")]);
    // Emptied from Recently Deleted while held: the hold now says so.
    apply_held(&w.cat, w.lib_a, &[expunged("x", "t3")]);
    let held = w
        .cat
        .reader()
        .unwrap()
        .held_deletions(w.acc_a, None, 10)
        .unwrap();
    assert_eq!(held.len(), 1);
    assert_eq!(held[0].target, IcloudState::Expunged);
    // Restored: the hold is gone and the item stays.
    let mut back = asset("x", T0);
    back.change_tag = Some("t4".into());
    apply_held(&w.cat, w.lib_a, &[RecordChange::Asset(Box::new(back))]);
    assert_eq!(
        w.cat
            .reader()
            .unwrap()
            .deletion_hold_summary(w.acc_a)
            .unwrap()
            .held,
        0
    );
    assert_eq!(
        area_of(&w.cat, w.lib_a, "x"),
        Some((IcloudState::Present, Area::Library))
    );
}

#[test]
fn an_enumeration_holds_what_it_did_not_see() {
    let w = world();
    apply(&w.cat, w.lib_a, &pair("x", T0, "X.HEIC"));
    apply(&w.cat, w.lib_a, &pair("y", T0, "Y.HEIC"));
    let generation = w
        .cat
        .writer()
        .unwrap()
        .begin_enumeration(w.lib_a, T0)
        .unwrap();
    w.cat
        .writer()
        .unwrap()
        .apply_changes(
            &ChangeBatch {
                library: w.lib_a,
                changes: &pair("x", T0, "X.HEIC"),
                sync_token: Some("mid"),
                run: None,
                extract_version: 1,
                enumeration: Some(generation),
                hold_deletions: true,
            },
            T0,
        )
        .unwrap();
    let lib = w.cat.reader().unwrap().library(w.lib_a).unwrap().unwrap();
    assert!(lib.enumerating);
    assert_eq!(lib.enumeration, generation);
    let stats = w
        .cat
        .writer()
        .unwrap()
        .finish_enumeration(
            w.lib_a,
            generation,
            &EnumerationCoverage::all(),
            Some("end"),
            None,
            true,
            T0,
        )
        .unwrap();
    assert_eq!(stats.deletions_held, 1);
    assert_eq!(
        area_of(&w.cat, w.lib_a, "y"),
        Some((IcloudState::Present, Area::Library))
    );
}

#[test]
fn purges_keep_shared_files_and_leave_tombstones() {
    let w = world();
    // Two assets on one master, and a third on its own.
    let mut twin = asset("x2", T0);
    twin.master_record = Some("m-x".into());
    apply(&w.cat, w.lib_a, &pair("x", T0, "X.HEIC"));
    apply(&w.cat, w.lib_a, &[RecordChange::Asset(Box::new(twin))]);
    apply(&w.cat, w.lib_a, &pair("y", T0, "Y.HEIC"));
    download_all(&w.cat, w.acc_a);
    apply(&w.cat, w.lib_a, &[expunged("x", "t2"), expunged("y", "t2")]);

    let ids = |cat: &Catalog| {
        cat.writer()
            .unwrap()
            .purge_candidates(w.acc_a, None, false, false, None, 10)
            .unwrap()
    };
    let candidates = ids(&w.cat);
    assert_eq!(candidates.len(), 2);
    // x's master is shared with x2, which is still in the library.
    let plan_x = w
        .cat
        .writer()
        .unwrap()
        .purge_plan(candidates[0], &[])
        .unwrap()
        .unwrap();
    assert!(plan_x.files.is_empty(), "{plan_x:?}");
    let plan_y = w
        .cat
        .writer()
        .unwrap()
        .purge_plan(candidates[1], &[])
        .unwrap()
        .unwrap();
    assert_eq!(plan_y.files.len(), 2);

    // Nothing in the library can be planned or purged.
    let x2 = w
        .cat
        .reader()
        .unwrap()
        .record_states(w.lib_a, &["x2"])
        .unwrap();
    assert_eq!(x2[0].area, Some(Area::Library));

    let n = w
        .cat
        .writer()
        .unwrap()
        .purge_assets(&Actor::user(w.alice), w.acc_a, &candidates, "manual", T0)
        .unwrap();
    assert_eq!(n, 2);
    assert!(ids(&w.cat).is_empty());
    assert!(area_of(&w.cat, w.lib_a, "y").is_none());
    // The shared master stays, y's is gone.
    let r = w.cat.reader().unwrap();
    let states = r.record_states(w.lib_a, &["m-x", "m-y"]).unwrap();
    assert_eq!(states.len(), 1);
    assert_eq!(states[0].record_name, "m-x");
    drop(r);

    // A later listing returns the deleted records again: ignored.
    let again = apply(
        &w.cat,
        w.lib_a,
        &[
            expunged("y", "t2"),
            RecordChange::Master(Box::new({
                let mut m = master("y", "Y.HEIC");
                m.expunged = true;
                m
            })),
        ],
    );
    assert_eq!(again.purged_skipped, 2);
    assert!(area_of(&w.cat, w.lib_a, "y").is_none());
    // Live again in iCloud: it comes back.
    apply(&w.cat, w.lib_a, &pair("y", T0, "Y.HEIC"));
    assert_eq!(
        area_of(&w.cat, w.lib_a, "y"),
        Some((IcloudState::Present, Area::Library))
    );
}

#[test]
fn retention_policies() {
    let w = world();
    let now = T0 + 100 * DAY;
    assert_eq!(Retention::default().purge_before(now), None);
    let mirror = Retention {
        mode: RetentionMode::Mirror,
        days: None,
    };
    assert_eq!(mirror.purge_before(now), Some(now));
    let thirty = Retention {
        mode: RetentionMode::PurgeAfter,
        days: Some(30),
    };
    assert_eq!(thirty.purge_before(now), Some(now - 30 * DAY));

    w.cat
        .writer()
        .unwrap()
        .set_retention(&Actor::user(w.alice), w.acc_a, &thirty, T0)
        .unwrap();
    assert_eq!(
        w.cat
            .reader()
            .unwrap()
            .account(w.acc_a)
            .unwrap()
            .unwrap()
            .retention,
        thirty
    );
    let bad = Retention {
        mode: RetentionMode::PurgeAfter,
        days: Some(0),
    };
    assert!(
        w.cat
            .writer()
            .unwrap()
            .set_retention(&Actor::user(w.alice), w.acc_a, &bad, T0)
            .is_err()
    );
    assert!(matches!(
        w.cat
            .writer()
            .unwrap()
            .set_retention(&Actor::user(w.bob), w.acc_a, &mirror, T0)
            .unwrap_err(),
        Error::Forbidden(_)
    ));
}

#[test]
fn assets_take_kind_and_size_from_their_master() {
    let w = world();
    let mut a = asset("v", T0);
    a.media_kind = MediaKind::Unknown;
    a.width = None;
    a.height = None;
    apply(&w.cat, w.lib_a, &[RecordChange::Asset(Box::new(a))]);
    let mut m = master("v", "V.MOV");
    m.media_kind = MediaKind::Video;
    m.flags = MediaFlags::LIVE_PHOTO;
    m.width = Some(1920);
    m.height = Some(1080);
    apply(&w.cat, w.lib_a, &[RecordChange::Master(Box::new(m))]);
    let v = viewer(&w.cat, w.alice);
    let ids = timeline_ids(&w.cat, &v, &AssetFilter::default());
    let d = w.cat.reader().unwrap().asset(&v, ids[0]).unwrap().unwrap();
    assert_eq!(d.summary.media_kind, MediaKind::Video);
    assert!(d.summary.flags.contains(MediaFlags::LIVE_PHOTO));
    assert_eq!(
        (d.summary.width, d.summary.height),
        (Some(1920), Some(1080))
    );
}

#[test]
fn unowned_accounts_are_for_the_service_only() {
    let w = world();
    let new = NewAccount {
        display_name: "cli",
        apple_id: "cli@example.invalid",
        realm: Realm::Global,
        backup_dir: "/photos/cli",
        layout_template: "{yyyy}/{filename}",
        schedule: serde_json::json!({}),
        filters: serde_json::json!({}),
        options: serde_json::json!({}),
        save_password: false,
    };
    assert!(
        w.cat
            .writer()
            .unwrap()
            .create_unowned_account(&Actor::user(w.admin), &new, T0)
            .is_err()
    );
    let id = w
        .cat
        .writer()
        .unwrap()
        .create_unowned_account(&Actor::system(), &new, T0)
        .unwrap();
    let acc = w.cat.reader().unwrap().account(id).unwrap().unwrap();
    assert_eq!(acc.owner, None);
    assert_eq!(acc.retention, Retention::default());
}

#[test]
fn jobs_waiting_for_a_tool_are_queued_again_once() {
    let w = world();
    let job = |key: &'static str| NewJob {
        kind: "media.still",
        account: Some(w.acc_a),
        asset: None,
        payload: serde_json::json!({}),
        priority: 0,
        run_after: T0,
        max_attempts: 3,
        dedupe_key: Some(key),
    };
    let fail = |cat: &Catalog| {
        let j = cat
            .writer()
            .unwrap()
            .claim_job(&["media.still"], 60_000, T0)
            .unwrap()
            .unwrap();
        cat.writer()
            .unwrap()
            .fail_job(
                j.id,
                "missing tool: vips",
                false,
                &RetryPolicy::default(),
                T0,
            )
            .unwrap();
    };
    // Failed twice under one key, then queued a third time.
    for _ in 0..2 {
        w.cat
            .writer()
            .unwrap()
            .enqueue_job(&job("k"), T0)
            .unwrap()
            .unwrap();
        fail(&w.cat);
    }
    w.cat
        .writer()
        .unwrap()
        .enqueue_job(&job("k"), T0)
        .unwrap()
        .unwrap();
    // Another key failed once, alone.
    w.cat
        .writer()
        .unwrap()
        .enqueue_job(&job("other"), T0 + 1)
        .unwrap()
        .unwrap();
    let n = w
        .cat
        .writer()
        .unwrap()
        .requeue_failed_jobs(&["media.still"], Some("missing tool: "), T0)
        .unwrap();
    assert_eq!(n, 0, "nothing failed under \"other\" yet; \"k\" is queued");
    fail(&w.cat);
    let n = w
        .cat
        .writer()
        .unwrap()
        .requeue_failed_jobs(&["media.still"], Some("missing tool: "), T0)
        .unwrap();
    assert_eq!(
        n, 1,
        "one of the failed rows of a key, and only when none waits"
    );
    let queued = w.cat.reader().unwrap().jobs(JobState::Queued, 10).unwrap();
    assert_eq!(queued.len(), 2);
}
