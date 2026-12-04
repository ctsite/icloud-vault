//! The vault: photos that leave iCloud stay, with their last-known albums
//! and metadata; the vault's trash, restores and purges; items gone before
//! they were seen; the mirror mode and its held deletions.

mod common;

use common::*;
use icv_catalog::time::now_ms;
use icv_catalog::*;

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

fn state_of(cat: &Catalog, library: LibraryId, name: &str) -> Option<(IcloudState, Area)> {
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

fn id_of(w: &World, name: &str) -> AssetId {
    let v = session_viewer(&w.cat, w.alice, format!("cookie-{name}").as_bytes(), true);
    asset_id(&w.cat, &v, Area::Library, name)
        .or_else(|| asset_id(&w.cat, &v, Area::Hidden, name))
        .or_else(|| asset_id(&w.cat, &v, Area::Trash, name))
        .unwrap()
}

#[test]
fn a_photo_that_leaves_icloud_stays_as_it_was_last_seen() {
    let w = world();
    let mut x = asset("x", T0);
    x.favorite = true;
    x.title = Some("Harbour".into());
    apply(&w.cat, w.lib_a, &[RecordChange::Asset(Box::new(x))]);
    apply(
        &w.cat,
        w.lib_a,
        &[RecordChange::Master(Box::new(master("x", "X.HEIC")))],
    );
    download_all(&w.cat, w.acc_a);
    let v = viewer(&w.cat, w.alice);

    // Into iCloud's Recently Deleted, with the favourite and title gone
    // from the record: the vault keeps what it last saw.
    let stats = apply(&w.cat, w.lib_a, &[trashed("x", "t2")]);
    assert_eq!(stats.assets_trashed, 1);
    assert_eq!(
        state_of(&w.cat, w.lib_a, "x"),
        Some((IcloudState::RecentlyDeleted, Area::Library))
    );
    let id = id_of(&w, "x");
    let d = w.cat.reader().unwrap().asset(&v, id).unwrap().unwrap();
    assert!(d.summary.favorite);
    assert_eq!(d.title.as_deref(), Some("Harbour"));
    let left = w
        .cat
        .reader()
        .unwrap()
        .left_icloud(&v, 30, None, 10, T0 + DAY)
        .unwrap();
    assert_eq!(left.items.len(), 1);
    let when = left.items[0].1;

    // Gone for good: still there, the departure time unchanged.
    let stats = apply(
        &w.cat,
        w.lib_a,
        &[RecordChange::Gone {
            record_name: "x".into(),
        }],
    );
    assert_eq!(stats.assets_gone, 1);
    assert_eq!(
        state_of(&w.cat, w.lib_a, "x"),
        Some((IcloudState::Gone, Area::Library))
    );
    let left = w
        .cat
        .reader()
        .unwrap()
        .left_icloud(&v, 30, None, 10, T0 + DAY)
        .unwrap();
    assert_eq!(left.items[0].1, when);
    assert_eq!(timeline_ids(&w.cat, &v, &AssetFilter::default()), vec![id]);

    // Back in iCloud: present again, with what the record now says.
    let mut back = asset("x", T0);
    back.change_tag = Some("t3".into());
    let stats = apply(&w.cat, w.lib_a, &[RecordChange::Asset(Box::new(back))]);
    assert_eq!(stats.assets_restored, 1);
    assert_eq!(
        state_of(&w.cat, w.lib_a, "x"),
        Some((IcloudState::Present, Area::Library))
    );
    assert!(
        w.cat
            .reader()
            .unwrap()
            .left_icloud(&v, 30, None, 10, T0 + DAY)
            .unwrap()
            .items
            .is_empty()
    );
}

#[test]
fn album_relations_of_photos_that_left_icloud_are_kept() {
    let w = world();
    let mut changes = Vec::new();
    for name in ["x", "y", "z"] {
        changes.extend(pair(name, T0, &format!("{name}.HEIC")));
    }
    changes.push(RecordChange::Album(AlbumRecord {
        record_name: "alb".into(),
        name: Some("Trips".into()),
        kind: Some(0),
        change_tag: Some("a1".into()),
        ..AlbumRecord::default()
    }));
    for name in ["x", "y", "z"] {
        changes.push(RecordChange::Membership(MembershipRecord {
            record_name: format!("{name}-IN-alb"),
            album_record: "alb".into(),
            asset_record: name.into(),
            ..MembershipRecord::default()
        }));
    }
    apply(&w.cat, w.lib_a, &changes);
    let v = viewer(&w.cat, w.alice);
    let count = |cat: &Catalog| {
        cat.reader()
            .unwrap()
            .albums(&v, &Narrowing::default())
            .unwrap()
            .first()
            .map(|a| a.count)
    };
    assert_eq!(count(&w.cat), Some(3));

    // x is deleted in iCloud, which also drops its relation; y is only
    // taken out of the album (a real removal).
    apply(
        &w.cat,
        w.lib_a,
        &[
            trashed("x", "t2"),
            RecordChange::Gone {
                record_name: "x-IN-alb".into(),
            },
            RecordChange::Gone {
                record_name: "y-IN-alb".into(),
            },
        ],
    );
    let (relations, albums) = w
        .cat
        .writer()
        .unwrap()
        .settle_relations(w.lib_a, T0)
        .unwrap();
    assert_eq!((relations, albums), (1, 0));
    assert_eq!(count(&w.cat), Some(2), "x stays in the album, y left it");

    // The relation is dropped when x is expunged too (the other moment
    // Apple may drop it): still kept.
    apply(&w.cat, w.lib_a, &[expunged("x", "t3")]);
    w.cat
        .writer()
        .unwrap()
        .settle_relations(w.lib_a, T0)
        .unwrap();
    assert_eq!(count(&w.cat), Some(2));

    // The album itself is deleted in iCloud: z (still in iCloud) leaves
    // it; the album stays for x, which lives only in the vault.
    apply(
        &w.cat,
        w.lib_a,
        &[RecordChange::Gone {
            record_name: "alb".into(),
        }],
    );
    let (relations, albums) = w
        .cat
        .writer()
        .unwrap()
        .settle_relations(w.lib_a, T0)
        .unwrap();
    assert_eq!((relations, albums), (1, 0));
    assert_eq!(count(&w.cat), Some(1));

    // In the trash, x leaves the album's count; the album stays (x can be
    // restored).
    let x = id_of(&w, "x");
    w.cat
        .writer()
        .unwrap()
        .trash_assets(
            &Actor::user(w.alice),
            w.acc_a,
            &[x],
            TrashReason::Removed,
            T0,
        )
        .unwrap();
    assert_eq!(count(&w.cat), Some(0));
    // Once x is purged, nothing holds the album: it goes with the purge.
    w.cat
        .writer()
        .unwrap()
        .purge_assets(&Actor::user(w.alice), w.acc_a, &[x], "manual", T0)
        .unwrap();
    assert_eq!(count(&w.cat), None);
    assert_eq!(
        w.cat
            .writer()
            .unwrap()
            .settle_relations(w.lib_a, T0)
            .unwrap(),
        (0, 0)
    );
}

#[test]
fn items_gone_when_first_seen_are_not_taken_in() {
    let w = world();
    let mut m = master("g", "G.HEIC");
    m.expunged = true;
    m.trashed = true;
    let stats = apply(
        &w.cat,
        w.lib_a,
        &[
            RecordChange::Master(Box::new(m.clone())),
            expunged("g", "t1"),
        ],
    );
    assert_eq!(stats.assets_skipped_gone, 1);
    assert!(
        w.cat
            .reader()
            .unwrap()
            .record_states(w.lib_a, &["g", "m-g"])
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        w.cat
            .reader()
            .unwrap()
            .download_counts(w.acc_a)
            .unwrap()
            .pending,
        0
    );
    // Later deliveries are ignored, also a live one.
    let stats = apply(&w.cat, w.lib_a, &pair("g", T0, "G.HEIC"));
    assert_eq!(stats.purged_skipped, 2);
    // One first seen in iCloud's Recently Deleted is taken in (it can come
    // back there).
    apply(
        &w.cat,
        w.lib_a,
        &[
            trashed("r", "t1"),
            RecordChange::Master(Box::new(master("r", "R.HEIC"))),
        ],
    );
    assert_eq!(
        state_of(&w.cat, w.lib_a, "r"),
        Some((IcloudState::RecentlyDeleted, Area::Library))
    );
}

#[test]
fn the_vault_trash() {
    let w = world();
    apply(&w.cat, w.lib_a, &pair("x", T0, "X.HEIC"));
    apply(&w.cat, w.lib_a, &pair("y", T0, "Y.HEIC"));
    download_all(&w.cat, w.acc_a);
    let x = id_of(&w, "x");
    let v = viewer(&w.cat, w.alice);
    // Only the owner or the super administrator removes photos.
    for who in [w.bob, w.admin] {
        let e = w
            .cat
            .writer()
            .unwrap()
            .trash_assets(&Actor::user(who), w.acc_a, &[x], TrashReason::Removed, T0)
            .unwrap_err();
        assert!(matches!(e, Error::Forbidden(_)), "{e:?}");
    }
    let n = w
        .cat
        .writer()
        .unwrap()
        .trash_assets(
            &Actor::user(w.alice),
            w.acc_a,
            &[x],
            TrashReason::Removed,
            T0,
        )
        .unwrap();
    assert_eq!(n, 1);
    assert_eq!(timeline_ids(&w.cat, &v, &AssetFilter::default()).len(), 1);
    let trash = w.cat.reader().unwrap().trash(w.acc_a, 10).unwrap();
    assert_eq!(trash.len(), 1);
    assert_eq!(
        (trash[0].asset, trash[0].trashed_by, trash[0].reason),
        (x, Some(w.alice), TrashReason::Removed)
    );
    // A change in iCloud does not take it out of the trash.
    let mut changed = asset("x", T0);
    changed.change_tag = Some("t2".into());
    changed.favorite = true;
    apply(&w.cat, w.lib_a, &[RecordChange::Asset(Box::new(changed))]);
    assert_eq!(
        state_of(&w.cat, w.lib_a, "x"),
        Some((IcloudState::Present, Area::Trash))
    );
    // Not by the super administrator, only by the owner; trashed again.
    assert!(matches!(
        w.cat
            .writer()
            .unwrap()
            .restore_assets(&Actor::user(w.root), w.acc_a, &[x], T0),
        Err(Error::Forbidden(_))
    ));
    assert_eq!(
        w.cat
            .writer()
            .unwrap()
            .restore_assets(&Actor::user(w.alice), w.acc_a, &[x], T0)
            .unwrap(),
        1
    );
    assert_eq!(timeline_ids(&w.cat, &v, &AssetFilter::default()).len(), 2);
    w.cat
        .writer()
        .unwrap()
        .trash_assets(
            &Actor::user(w.alice),
            w.acc_a,
            &[x],
            TrashReason::Removed,
            T0 + DAY,
        )
        .unwrap();
    // Due after its time in the trash.
    let due = |before| {
        w.cat
            .writer()
            .unwrap()
            .trash_due(w.acc_a, Some(before), None, 10)
            .unwrap()
    };
    assert!(due(T0).is_empty());
    assert_eq!(due(T0 + DAY), vec![x]);
    let plan = w
        .cat
        .writer()
        .unwrap()
        .purge_plan(x, &[x])
        .unwrap()
        .unwrap();
    assert_eq!(plan.files.len(), 2);
    let n = w
        .cat
        .writer()
        .unwrap()
        .purge_assets(&Actor::system(), w.acc_a, &[x], "trash", T0)
        .unwrap();
    assert_eq!(n, 1);
    assert!(state_of(&w.cat, w.lib_a, "x").is_none());
    // A later listing returns it: it stays out.
    let mut again = asset("x", T0);
    again.change_tag = Some("t3".into());
    let stats = apply(&w.cat, w.lib_a, &[RecordChange::Asset(Box::new(again))]);
    assert_eq!(stats.purged_skipped, 1);
    // Audited and announced.
    let audit = w
        .cat
        .reader()
        .unwrap()
        .audit_log(&AuditFilter {
            actions: &[AuditAction::Exact("assets.trash".into())],
            ..AuditFilter::default()
        })
        .unwrap();
    assert_eq!(audit.len(), 2);
    share_with_root(&w);
    let root = viewer(&w.cat, w.root);
    let kinds: Vec<String> = w
        .cat
        .reader()
        .unwrap()
        .events(&root, None, 100)
        .unwrap()
        .into_iter()
        .map(|e| e.kind)
        .collect();
    for k in [ASSET_TRASHED, ASSET_RESTORED, ASSET_PURGED] {
        assert!(kinds.iter().any(|x| x == k), "{k}: {kinds:?}");
    }
}

#[test]
fn purges_keep_shared_files() {
    let w = world();
    // Two assets on one master, and a third on its own.
    let mut twin = asset("x2", T0);
    twin.master_record = Some("m-x".into());
    apply(&w.cat, w.lib_a, &pair("x", T0, "X.HEIC"));
    apply(&w.cat, w.lib_a, &[RecordChange::Asset(Box::new(twin))]);
    apply(&w.cat, w.lib_a, &pair("y", T0, "Y.HEIC"));
    download_all(&w.cat, w.acc_a);
    let (x, x2) = (id_of(&w, "x"), id_of(&w, "x2"));
    w.cat
        .writer()
        .unwrap()
        .trash_assets(
            &Actor::system(),
            w.acc_a,
            &[x, x2],
            TrashReason::Removed,
            T0,
        )
        .unwrap();
    // x's master is shared with x2: not alone, unless purged together.
    let alone = w
        .cat
        .writer()
        .unwrap()
        .purge_plan(x, &[x])
        .unwrap()
        .unwrap();
    assert!(alone.files.is_empty(), "{alone:?}");
    let together = w
        .cat
        .writer()
        .unwrap()
        .purge_plan(x, &[x, x2])
        .unwrap()
        .unwrap();
    assert_eq!(together.files.len(), 2);
    // Not in the trash: no plan.
    let y = id_of(&w, "y");
    assert!(
        w.cat
            .writer()
            .unwrap()
            .purge_plan(y, &[y])
            .unwrap()
            .is_none()
    );
    let n = w
        .cat
        .writer()
        .unwrap()
        .purge_assets(&Actor::system(), w.acc_a, &[x, x2], "trash", T0)
        .unwrap();
    assert_eq!(n, 2);
    assert!(
        w.cat
            .reader()
            .unwrap()
            .record_states(w.lib_a, &["m-x"])
            .unwrap()
            .is_empty()
    );
}

#[test]
fn mirror_mode_and_held_deletions() {
    let w = world();
    let mirror = VaultPolicy {
        mode: VaultMode::Mirror,
        mirror_after_days: 0,
        trash_days: 30,
    };
    assert!(matches!(
        w.cat
            .writer()
            .unwrap()
            .set_vault_policy(&Actor::user(w.bob), w.acc_a, &mirror, T0)
            .unwrap_err(),
        Error::Forbidden(_)
    ));
    let bad = VaultPolicy {
        trash_days: -1,
        ..mirror
    };
    assert!(
        w.cat
            .writer()
            .unwrap()
            .set_vault_policy(&Actor::user(w.alice), w.acc_a, &bad, T0)
            .is_err()
    );
    w.cat
        .writer()
        .unwrap()
        .set_vault_policy(&Actor::user(w.alice), w.acc_a, &mirror, T0)
        .unwrap();
    assert_eq!(
        w.cat
            .reader()
            .unwrap()
            .account(w.acc_a)
            .unwrap()
            .unwrap()
            .policy,
        mirror
    );

    apply(&w.cat, w.lib_a, &pair("x", T0, "X.HEIC"));
    apply(&w.cat, w.lib_a, &pair("y", T0, "Y.HEIC"));
    apply(&w.cat, w.lib_a, &[trashed("x", "t2")]);
    let now = now_ms();
    let due = |cat: &Catalog| {
        cat.writer()
            .unwrap()
            .mirror_due(w.acc_a, now + 1, None, 10)
            .unwrap()
    };
    assert_eq!(due(&w.cat), vec![id_of(&w, "x")]);
    let summary = w
        .cat
        .reader()
        .unwrap()
        .mirror_summary(w.acc_a, now + 1)
        .unwrap();
    assert_eq!((summary.due, summary.library_items), (1, 2));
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
    // Dismissed: kept for good.
    let kept = w
        .cat
        .writer()
        .unwrap()
        .resolve_held_deletions(&Actor::user(w.alice), w.acc_a, true, T0)
        .unwrap();
    assert_eq!(kept, 1);
    assert!(due(&w.cat).is_empty());
    assert!(
        w.cat
            .reader()
            .unwrap()
            .account(w.acc_a)
            .unwrap()
            .unwrap()
            .deletions_held_at
            .is_none()
    );
    // Back in iCloud, the keep is forgotten; leaving again makes it due.
    let mut back = asset("x", T0);
    back.change_tag = Some("t3".into());
    apply(&w.cat, w.lib_a, &[RecordChange::Asset(Box::new(back))]);
    apply(&w.cat, w.lib_a, &[trashed("x", "t4")]);
    assert_eq!(due(&w.cat).len(), 1);
    let audit = w
        .cat
        .reader()
        .unwrap()
        .audit_log(&AuditFilter {
            actions: &[AuditAction::Exact("deletions.dismiss".into())],
            ..AuditFilter::default()
        })
        .unwrap();
    assert_eq!(audit.len(), 1);
}

#[test]
fn files_of_items_gone_from_icloud_are_not_wanted_again() {
    let w = world();
    let mut m = master("x", "X.HEIC");
    for f in &mut m.files {
        f.wanted = false;
    }
    apply(
        &w.cat,
        w.lib_a,
        &[
            RecordChange::Asset(Box::new(asset("x", T0))),
            RecordChange::Master(Box::new(m)),
        ],
    );
    apply(
        &w.cat,
        w.lib_a,
        &[RecordChange::Gone {
            record_name: "m-x".into(),
        }],
    );
    apply(&w.cat, w.lib_a, &pair("y", T0, "Y.HEIC"));
    for f in [FileKind::Original, FileKind::Thumb] {
        w.cat
            .writer()
            .unwrap()
            .set_kind_wanted(w.acc_a, f, false, T0)
            .unwrap();
    }
    // Wanted again: only y's files (x's master is gone from iCloud).
    let n: usize = [FileKind::Original, FileKind::Thumb]
        .into_iter()
        .map(|k| {
            w.cat
                .writer()
                .unwrap()
                .set_kind_wanted(w.acc_a, k, true, T0)
                .unwrap()
        })
        .sum();
    assert_eq!(n, 2);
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
        folder: icv_catalog::AccountFolder::Photos("/icloud/cli"),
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
    assert_eq!(acc.policy, VaultPolicy::default());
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

#[test]
fn renditions_wanted_again_follow_the_sync_rule() {
    let w = world();
    // x has Apple's medium still and the large one; y only the large one;
    // z is in the vault's trash.
    let mut mx = master("x", "X.HEIC");
    mx.files
        .push(file(FileKind::Medium, Destination::Cache, "med-x"));
    mx.files
        .push(file(FileKind::Large, Destination::Cache, "large-x"));
    let mut my = master("y", "Y.HEIC");
    my.files
        .push(file(FileKind::Large, Destination::Cache, "large-y"));
    let mut mz = master("z", "Z.HEIC");
    mz.files
        .push(file(FileKind::Large, Destination::Cache, "large-z"));
    for m in [&mut mx, &mut my, &mut mz] {
        for f in &mut m.files {
            f.wanted = false;
        }
    }
    apply(
        &w.cat,
        w.lib_a,
        &[
            RecordChange::Asset(Box::new(asset("x", T0))),
            RecordChange::Master(Box::new(mx)),
            RecordChange::Asset(Box::new(asset("y", T0))),
            RecordChange::Master(Box::new(my)),
            RecordChange::Asset(Box::new(asset("z", T0))),
            RecordChange::Master(Box::new(mz)),
        ],
    );
    let z = id_of(&w, "z");
    w.cat
        .writer()
        .unwrap()
        .trash_assets(&Actor::system(), w.acc_a, &[z], TrashReason::Removed, T0)
        .unwrap();
    // Apple's large still is wanted only where the medium one is missing,
    // and not for an item in the trash.
    let n = w
        .cat
        .writer()
        .unwrap()
        .set_kind_wanted(w.acc_a, FileKind::Large, true, T0)
        .unwrap();
    assert_eq!(n, 1);
    let n = w
        .cat
        .writer()
        .unwrap()
        .set_kind_wanted(w.acc_a, FileKind::Medium, true, T0)
        .unwrap();
    assert_eq!(n, 1);
}

#[test]
fn a_purged_master_comes_back_with_a_new_item() {
    let w = world();
    apply(&w.cat, w.lib_a, &pair("x", T0, "X.HEIC"));
    download_all(&w.cat, w.acc_a);
    let x = id_of(&w, "x");
    w.cat
        .writer()
        .unwrap()
        .trash_assets(&Actor::system(), w.acc_a, &[x], TrashReason::Removed, T0)
        .unwrap();
    w.cat
        .writer()
        .unwrap()
        .purge_assets(&Actor::system(), w.acc_a, &[x], "manual", T0)
        .unwrap();
    // The purged master alone is not taken back.
    let stats = apply(
        &w.cat,
        w.lib_a,
        &[RecordChange::Master(Box::new(master("x", "X.HEIC")))],
    );
    assert_eq!(stats.purged_skipped, 1);
    // A new item on it, the master listed first in the same batch: both
    // are taken, and its files are wanted.
    let mut again = asset("x2", T0);
    again.master_record = Some("m-x".into());
    let stats = apply(
        &w.cat,
        w.lib_a,
        &[
            RecordChange::Master(Box::new(master("x", "X.HEIC"))),
            RecordChange::Asset(Box::new(again)),
        ],
    );
    assert_eq!(stats.assets_new, 1, "{stats:?}");
    let states = w
        .cat
        .reader()
        .unwrap()
        .record_states(w.lib_a, &["m-x", "x", "x2"])
        .unwrap();
    let names: Vec<&str> = states.iter().map(|s| s.record_name.as_str()).collect();
    assert_eq!(names, ["m-x", "x2"]);
    assert_eq!(
        w.cat
            .reader()
            .unwrap()
            .download_counts(w.acc_a)
            .unwrap()
            .pending,
        2
    );
}
