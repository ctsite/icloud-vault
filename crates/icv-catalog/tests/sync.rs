//! What the sync engine writes: idempotent batches, deletions, full
//! enumerations, download bookkeeping, runs, jobs and recovery.

mod common;

use common::*;
use icv_catalog::*;
use serde_json::json;

fn events_of(cat: &Catalog, v: &Viewer, kind: &str) -> Vec<Event> {
    cat.reader()
        .unwrap()
        .events(v, None, 1000)
        .unwrap()
        .into_iter()
        .filter(|e| e.kind == kind)
        .collect()
}

#[test]
fn batches_are_idempotent_and_order_free() {
    let w = world();
    // A membership before its album and asset, an asset before its master.
    let changes = vec![
        RecordChange::Membership(MembershipRecord {
            record_name: "x-IN-alb".into(),
            album_record: "alb".into(),
            asset_record: "x".into(),
            position: Some(1),
            ..MembershipRecord::default()
        }),
        RecordChange::Asset(Box::new(asset("x", T0))),
        RecordChange::Album(AlbumRecord {
            record_name: "alb".into(),
            name: Some("Late album".into()),
            kind: Some(0),
            ..AlbumRecord::default()
        }),
        RecordChange::Master(Box::new(master("x", "X.HEIC"))),
    ];
    let first = apply_with(&w.cat, w.lib_a, &changes, Some("token-1"), None);
    assert_eq!(first.assets_new, 1);
    let again = apply_with(&w.cat, w.lib_a, &changes, Some("token-2"), None);
    assert_eq!(again.assets_new, 0);
    assert_eq!(again.assets_unchanged, 1);

    let v = viewer(&w.cat, w.alice);
    let r = w.cat.reader().unwrap();
    let ids = timeline_ids(&w.cat, &v, &AssetFilter::default());
    assert_eq!(ids.len(), 1);
    let detail = r.asset(&v, ids[0]).unwrap().unwrap();
    assert_eq!(
        detail.master.as_ref().unwrap().filename.as_deref(),
        Some("X.HEIC")
    );
    assert_eq!(detail.albums.len(), 1);
    assert_eq!(detail.files.len(), 2);
    let raw = r.asset_records(&v, ids[0]).unwrap().unwrap();
    assert_eq!(raw.asset.unwrap()["recordName"], "x");
    assert_eq!(raw.master.unwrap()["recordName"], "m-x");
    // Search finds the album name and the file name.
    for text in ["late", "X.HEIC"] {
        let hits = r
            .search(
                &v,
                &SearchQuery {
                    text: Some(text),
                    ..SearchQuery::default()
                },
                None,
                10,
            )
            .unwrap();
        assert_eq!(hits.items.len(), 1, "{text}");
    }
    let lib = r.library(w.lib_a).unwrap().unwrap();
    assert_eq!(lib.sync_token.as_deref(), Some("token-2"));
}

#[test]
fn a_failed_batch_keeps_the_old_token() {
    let w = world();
    apply_with(
        &w.cat,
        w.lib_a,
        &pair("x", T0, "X.HEIC"),
        Some("good"),
        None,
    );
    // A batch for an enumeration that is not running fails as a whole.
    let err = w
        .cat
        .writer()
        .unwrap()
        .apply_changes(
            &ChangeBatch {
                library: w.lib_a,
                changes: &pair("y", T0, "Y.HEIC"),
                sync_token: Some("bad"),
                run: None,
                extract_version: 1,
                enumeration: Some(42),
            },
            T0,
        )
        .unwrap_err();
    assert!(matches!(err, Error::Invalid(_)));
    let r = w.cat.reader().unwrap();
    assert_eq!(
        r.library(w.lib_a).unwrap().unwrap().sync_token.as_deref(),
        Some("good")
    );
    let v = viewer(&w.cat, w.alice);
    assert_eq!(timeline_ids(&w.cat, &v, &AssetFilter::default()).len(), 1);
}

#[test]
fn events_follow_downloads_and_changes() {
    let w = world();
    let v = viewer(&w.cat, w.alice);
    let run = w
        .cat
        .writer()
        .unwrap()
        .start_sync_run(w.acc_a, RunKind::Full, RunCause::Manual, T0)
        .unwrap();
    apply_with(&w.cat, w.lib_a, &pair("x", T0, "X.HEIC"), None, Some(run));
    // Nothing is announced before its files are written.
    assert!(events_of(&w.cat, &v, ASSET_ADDED).is_empty());

    // The thumbnail (cache) comes first and does not complete the asset.
    let tasks = w
        .cat
        .writer()
        .unwrap()
        .claim_downloads(w.acc_a, 1, 60_000, T0)
        .unwrap();
    assert_eq!(tasks[0].destination, Destination::Cache);
    assert_eq!(tasks[0].record_type, "CPLMaster");
    assert_eq!(tasks[0].filename.as_deref(), Some("X.HEIC"));
    assert_eq!(tasks[0].local_ms, Some(T0));
    let done = w
        .cat
        .writer()
        .unwrap()
        .complete_download(
            tasks[0].file,
            &Downloaded {
                local_path: "thumbs/x.jpg",
                size: 10,
                sha256: &[1; 32],
                checksum_ok: None,
                verified: false,
            },
            Some(run),
            T0,
        )
        .unwrap();
    assert!(done.is_empty());
    let announced = download_all(&w.cat, w.acc_a, Some(run));
    assert_eq!(announced.len(), 1);
    let added = events_of(&w.cat, &v, ASSET_ADDED);
    assert_eq!(added.len(), 1);
    let files = added[0].payload["files"].as_array().unwrap();
    assert_eq!(files.len(), 1);
    assert_eq!(files[0]["kind"], "original");
    assert_eq!(files[0]["path"], "2023/11/m-x-original");
    assert_eq!(added[0].payload["local_date"], "2023-11-14");

    // A new change tag with the same visible metadata: no event.
    let mut same = asset("x", T0);
    same.change_tag = Some("t2".into());
    apply(
        &w.cat,
        w.lib_a,
        &[RecordChange::Asset(Box::new(same.clone()))],
    );
    assert!(events_of(&w.cat, &v, ASSET_UPDATED).is_empty());
    // A favourite: asset.updated.
    same.change_tag = Some("t3".into());
    same.favorite = true;
    apply(
        &w.cat,
        w.lib_a,
        &[RecordChange::Asset(Box::new(same.clone()))],
    );
    assert_eq!(events_of(&w.cat, &v, ASSET_UPDATED).len(), 1);
    // Into Recently Deleted, then gone: two deletion events.
    same.change_tag = Some("t4".into());
    same.trashed = true;
    let stats = apply(&w.cat, w.lib_a, &[RecordChange::Asset(Box::new(same))]);
    assert_eq!(stats.assets_trashed, 1);
    apply(
        &w.cat,
        w.lib_a,
        &[RecordChange::Gone {
            record_name: "x".into(),
        }],
    );
    // One event when it leaves iCloud; it stays in the library.
    let deleted = events_of(&w.cat, &v, ASSET_DELETED_IN_ICLOUD);
    assert_eq!(deleted.len(), 1);
    assert_eq!(deleted[0].payload["area"], "library");
    assert_eq!(deleted[0].payload["icloud_state"], "recently_deleted");

    // The run's completion lists what it added.
    w.cat
        .writer()
        .unwrap()
        .finish_sync_run(run, RunStatus::Succeeded, &json!({"assets": 1}), None, T0)
        .unwrap();
    let completed = events_of(&w.cat, &v, SYNC_COMPLETED);
    assert_eq!(completed.len(), 1);
    assert_eq!(completed[0].payload["added_assets"], json!(announced));
    let r = w.cat.reader().unwrap();
    let history = r.sync_runs(w.acc_a, None, 10).unwrap();
    assert_eq!(history[0].status, RunStatus::Succeeded);
    assert_eq!(
        r.account(w.acc_a).unwrap().unwrap().status,
        AccountStatus::Ok
    );
}

#[test]
fn gone_records_of_every_kind() {
    let w = world();
    let mut changes = pair("x", T0, "X.HEIC");
    changes.extend(pair("y", T0, "Y.HEIC"));
    changes.push(RecordChange::Album(AlbumRecord {
        record_name: "alb".into(),
        name: Some("Wedding".into()),
        kind: Some(0),
        ..AlbumRecord::default()
    }));
    for a in ["x", "y"] {
        changes.push(RecordChange::Membership(MembershipRecord {
            record_name: format!("{a}-IN-alb"),
            album_record: "alb".into(),
            asset_record: a.into(),
            position: Some(1),
            ..MembershipRecord::default()
        }));
    }
    changes.push(RecordChange::Person(Box::new(PersonRecord {
        record_name: "person".into(),
        ..PersonRecord::default()
    })));
    apply(&w.cat, w.lib_a, &changes);
    let v = viewer(&w.cat, w.alice);
    let wedding = |cat: &Catalog| {
        cat.reader()
            .unwrap()
            .search(
                &v,
                &SearchQuery {
                    text: Some("wedding"),
                    ..SearchQuery::default()
                },
                None,
                10,
            )
            .unwrap()
            .items
            .len()
    };
    assert_eq!(wedding(&w.cat), 2);

    let stats = apply(
        &w.cat,
        w.lib_a,
        &[
            RecordChange::Gone {
                record_name: "x-IN-alb".into(),
            },
            RecordChange::Gone {
                record_name: "never-seen".into(),
            },
            RecordChange::Gone {
                record_name: "person".into(),
            },
        ],
    );
    assert_eq!(stats.gone_unknown, 1);
    // A relation iCloud dropped goes at the end of the sync, since its
    // photo is still in iCloud (a real removal from the album).
    assert_eq!(wedding(&w.cat), 2);
    w.cat
        .writer()
        .unwrap()
        .settle_relations(w.lib_a, T0)
        .unwrap();
    assert_eq!(wedding(&w.cat), 1);
    let r = w.cat.reader().unwrap();
    assert_eq!(r.albums(&v, &Narrowing::default()).unwrap()[0].count, 1);
    assert!(r.people(&v, &Narrowing::default()).unwrap().is_empty());
    drop(r);

    apply(
        &w.cat,
        w.lib_a,
        &[RecordChange::Gone {
            record_name: "alb".into(),
        }],
    );
    // Its photos are all still in iCloud: the album goes.
    assert_eq!(
        w.cat
            .writer()
            .unwrap()
            .settle_relations(w.lib_a, T0)
            .unwrap(),
        (1, 1)
    );
    assert_eq!(wedding(&w.cat), 0);
    assert!(
        w.cat
            .reader()
            .unwrap()
            .albums(&v, &Narrowing::default())
            .unwrap()
            .is_empty()
    );

    // A gone master: its files are dropped from the queue.
    apply(
        &w.cat,
        w.lib_a,
        &[RecordChange::Gone {
            record_name: "m-y".into(),
        }],
    );
    let counts = w.cat.reader().unwrap().download_counts(w.acc_a).unwrap();
    assert_eq!(counts.removed, 2);
    assert_eq!(counts.pending, 2);
}

#[test]
fn a_full_enumeration_finds_what_disappeared() {
    let w = world();
    let mut changes = pair("x", T0, "X.HEIC");
    changes.extend(pair("y", T0, "Y.HEIC"));
    changes.push(RecordChange::Album(AlbumRecord {
        record_name: "alb".into(),
        name: Some("Old".into()),
        kind: Some(0),
        ..AlbumRecord::default()
    }));
    changes.push(RecordChange::Membership(MembershipRecord {
        record_name: "x-IN-alb".into(),
        album_record: "alb".into(),
        asset_record: "x".into(),
        position: Some(1),
        ..MembershipRecord::default()
    }));
    apply(&w.cat, w.lib_a, &changes);

    let generation = w
        .cat
        .writer()
        .unwrap()
        .begin_enumeration(w.lib_a, T0)
        .unwrap();
    // Only x and its album are listed this time.
    let mut seen = pair("x", T0, "X.HEIC");
    seen.push(RecordChange::Album(AlbumRecord {
        record_name: "alb".into(),
        name: Some("Old".into()),
        kind: Some(0),
        ..AlbumRecord::default()
    }));
    w.cat
        .writer()
        .unwrap()
        .apply_changes(
            &ChangeBatch {
                library: w.lib_a,
                changes: &seen,
                sync_token: None,
                run: None,
                extract_version: 1,
                enumeration: Some(generation),
            },
            T0,
        )
        .unwrap();
    // Memberships were not listed, so they are not judged.
    let coverage = EnumerationCoverage {
        memberships: false,
        ..EnumerationCoverage::all()
    };
    let stats = w
        .cat
        .writer()
        .unwrap()
        .finish_enumeration(w.lib_a, generation, &coverage, Some("fresh"), None, T0)
        .unwrap();
    assert_eq!(stats.assets_gone, 1);
    let v = viewer(&w.cat, w.alice);
    let r = w.cat.reader().unwrap();
    // Not listed: no longer in iCloud, still in the library.
    let in_library = timeline_ids(&w.cat, &v, &AssetFilter::default());
    assert_eq!(in_library.len(), 2);
    let gone = timeline_ids(
        &w.cat,
        &v,
        &AssetFilter {
            in_icloud: Some(false),
            ..AssetFilter::default()
        },
    );
    assert_eq!(gone.len(), 1);
    assert_eq!(r.asset(&v, gone[0]).unwrap().unwrap().record_name, "y");
    assert_eq!(r.albums(&v, &Narrowing::default()).unwrap()[0].count, 1);
    let lib = r.library(w.lib_a).unwrap().unwrap();
    assert!(!lib.enumerating);
    assert_eq!(lib.full_sync_at, Some(T0));
    assert_eq!(lib.sync_token.as_deref(), Some("fresh"));
    drop(r);
    // A finished enumeration cannot take more batches.
    assert!(
        w.cat
            .writer()
            .unwrap()
            .finish_enumeration(w.lib_a, generation, &coverage, None, None, T0)
            .is_err()
    );
}

#[test]
fn a_newer_parser_rewrites_unchanged_records() {
    let w = world();
    apply(&w.cat, w.lib_a, &pair("x", T0, "X.HEIC"));
    let mut better = asset("x", T0);
    better.title = Some("Parsed better".into());
    let changes = [RecordChange::Asset(Box::new(better))];
    let batch = |version| ChangeBatch {
        library: w.lib_a,
        changes: &changes,
        sync_token: None,
        run: None,
        extract_version: version,
        enumeration: None,
    };
    let stats = w
        .cat
        .writer()
        .unwrap()
        .apply_changes(&batch(1), T0)
        .unwrap();
    assert_eq!(stats.assets_unchanged, 1);
    let stats = w
        .cat
        .writer()
        .unwrap()
        .apply_changes(&batch(2), T0)
        .unwrap();
    assert_eq!(stats.assets_changed, 1);
    let v = viewer(&w.cat, w.alice);
    let id = timeline_ids(&w.cat, &v, &AssetFilter::default())[0];
    assert_eq!(
        w.cat
            .reader()
            .unwrap()
            .asset(&v, id)
            .unwrap()
            .unwrap()
            .title
            .as_deref(),
        Some("Parsed better")
    );
    let raw = w
        .cat
        .writer()
        .unwrap()
        .raw_records(w.lib_a, Some("CPLAsset"), None, 10)
        .unwrap();
    assert_eq!(raw.len(), 1);
    assert_eq!(raw[0].record_name, "x");
}

#[test]
fn downloads_retry_back_off_and_resume() {
    let w = world();
    apply(&w.cat, w.lib_a, &pair("x", T0, "X.HEIC"));
    let policy = RetryPolicy {
        max_attempts: 2,
        base_delay_ms: 1000,
        max_delay_ms: 10_000,
    };
    let mut wr = w.cat.writer().unwrap();
    let tasks = wr.claim_downloads(w.acc_a, 10, 60_000, T0).unwrap();
    assert_eq!(tasks.len(), 2);
    // Claimed files are not handed out twice while the lease runs.
    assert!(
        wr.claim_downloads(w.acc_a, 10, 60_000, T0)
            .unwrap()
            .is_empty()
    );
    let original = tasks
        .iter()
        .find(|t| t.kind == FileKind::Original)
        .unwrap()
        .file;
    wr.checkpoint_download(original, ".partial/x", 4096, T0 + 60_000, T0)
        .unwrap();
    assert_eq!(
        wr.fail_download(original, "connection reset", true, &policy, None, T0)
            .unwrap(),
        FileState::Pending
    );
    // Not before the backoff.
    assert!(
        wr.claim_downloads(w.acc_a, 10, 60_000, T0 + 500)
            .unwrap()
            .is_empty()
    );
    let retry = wr
        .claim_downloads(w.acc_a, 10, 60_000, T0 + 61_000)
        .unwrap();
    let t = retry.iter().find(|t| t.file == original).unwrap();
    assert_eq!(t.attempt, 2);
    assert_eq!(t.partial, Some((".partial/x".into(), 4096)));
    assert_eq!(
        wr.fail_download(original, "connection reset", true, &policy, None, T0)
            .unwrap(),
        FileState::Failed
    );
    drop(wr);
    let r = w.cat.reader().unwrap();
    assert_eq!(r.download_counts(w.acc_a).unwrap().failed, 1);
    let failures = r.sync_failures(w.acc_a, None, true, 10).unwrap();
    assert_eq!(failures.len(), 2);
    assert_eq!(failures[0].record_name.as_deref(), Some("m-x"));
    drop(r);

    // A manual retry, then a crash while downloading, then a restart.
    let mut wr = w.cat.writer().unwrap();
    assert_eq!(wr.retry_failed_downloads(w.acc_a, None, T0).unwrap(), 1);
    let run = wr
        .start_sync_run(w.acc_a, RunKind::Incremental, RunCause::Schedule, T0)
        .unwrap();
    assert!(matches!(
        wr.start_sync_run(w.acc_a, RunKind::Incremental, RunCause::Manual, T0),
        Err(Error::Conflict(_))
    ));
    let claimed = wr.claim_downloads(w.acc_a, 10, 600_000, T0).unwrap();
    assert!(!claimed.is_empty());
    let job = wr
        .enqueue_job(
            &NewJob {
                kind: "thumbnail",
                account: Some(w.acc_a),
                asset: None,
                payload: json!({}),
                priority: 0,
                run_after: T0,
                max_attempts: 3,
                dedupe_key: Some("thumb:x"),
            },
            T0,
        )
        .unwrap()
        .unwrap();
    wr.claim_job(&["thumbnail"], 60_000, T0).unwrap().unwrap();
    // The thumbnail is still claimed from before, under a running lease.
    assert_eq!(claimed.len(), 1);
    let recovery = wr.recover_after_restart(T0 + 1).unwrap();
    assert_eq!(recovery.downloads_requeued, 2);
    assert_eq!(recovery.runs_interrupted, 1);
    assert_eq!(recovery.jobs_requeued, 1);
    let again = wr.claim_downloads(w.acc_a, 10, 60_000, T0 + 2).unwrap();
    assert_eq!(again.len(), 2);
    drop(wr);
    let r = w.cat.reader().unwrap();
    assert_eq!(
        r.sync_run(run).unwrap().unwrap().status,
        RunStatus::Interrupted
    );
    assert_eq!(r.job(job).unwrap().unwrap().state, JobState::Queued);
}

#[test]
fn a_changed_remote_file_is_downloaded_again() {
    let w = world();
    apply(&w.cat, w.lib_a, &pair("x", T0, "X.HEIC"));
    download_all(&w.cat, w.acc_a, None);
    let counts = w.cat.reader().unwrap().download_counts(w.acc_a).unwrap();
    assert_eq!((counts.verified, counts.pending), (2, 0));
    // The edit was redone: the asset gets an edited rendition, and the
    // master's thumbnail changes.
    let mut edited = asset("x", T0);
    edited.change_tag = Some("t2".into());
    edited.adjustment = Some(json!({"type": "com.example.edit"}));
    edited.files = vec![file(FileKind::Full, Destination::Backup, "edit-1")];
    let mut m = master("x", "X.HEIC");
    m.change_tag = Some("t2".into());
    m.files[1].checksum = Some("thumb-x-new".into());
    apply(
        &w.cat,
        w.lib_a,
        &[
            RecordChange::Asset(Box::new(edited.clone())),
            RecordChange::Master(Box::new(m)),
        ],
    );
    let counts = w.cat.reader().unwrap().download_counts(w.acc_a).unwrap();
    assert_eq!((counts.verified, counts.pending), (1, 2));
    let tasks = w
        .cat
        .writer()
        .unwrap()
        .claim_downloads(w.acc_a, 10, 60_000, T0)
        .unwrap();
    let thumb = tasks.iter().find(|t| t.kind == FileKind::Thumb).unwrap();
    assert!(thumb.previous_path.is_some());
    // The edit is reverted: the never-downloaded rendition goes away.
    edited.change_tag = Some("t3".into());
    edited.adjustment = None;
    edited.files.clear();
    apply(&w.cat, w.lib_a, &[RecordChange::Asset(Box::new(edited))]);
    let counts = w.cat.reader().unwrap().download_counts(w.acc_a).unwrap();
    assert_eq!(counts.removed, 1);
}

#[test]
fn unwanted_files_are_skipped_until_wanted() {
    let w = world();
    let mut changes = pair("x", T0, "X.HEIC");
    if let RecordChange::Master(m) = &mut changes[1] {
        m.files.push(RemoteFile {
            wanted: false,
            ..file(FileKind::LiveVideo, Destination::Backup, "live-x")
        });
    }
    apply(&w.cat, w.lib_a, &changes);
    let v = viewer(&w.cat, w.alice);
    // Skipped files do not hold back the announcement.
    assert_eq!(download_all(&w.cat, w.acc_a, None).len(), 1);
    assert_eq!(events_of(&w.cat, &v, ASSET_ADDED).len(), 1);
    let n = w
        .cat
        .writer()
        .unwrap()
        .set_kind_wanted(w.acc_a, FileKind::LiveVideo, true, T0)
        .unwrap();
    assert_eq!(n, 1);
    assert_eq!(
        w.cat
            .reader()
            .unwrap()
            .download_counts(w.acc_a)
            .unwrap()
            .pending,
        1
    );
}

#[test]
fn jobs_are_deduplicated_and_retried() {
    let (_dir, cat) = catalog();
    let mut wr = cat.writer().unwrap();
    let job = |key| NewJob {
        kind: "relayout",
        account: None,
        asset: None,
        payload: json!({"n": 1}),
        priority: 5,
        run_after: T0,
        max_attempts: 2,
        dedupe_key: key,
    };
    let id = wr.enqueue_job(&job(Some("k")), T0).unwrap().unwrap();
    assert!(wr.enqueue_job(&job(Some("k")), T0).unwrap().is_none());
    assert!(wr.claim_job(&["other"], 1000, T0).unwrap().is_none());
    let claimed = wr.claim_job(&["relayout"], 1000, T0).unwrap().unwrap();
    assert_eq!((claimed.id, claimed.attempts), (id, 1));
    let policy = RetryPolicy {
        max_attempts: 2,
        base_delay_ms: 100,
        max_delay_ms: 100,
    };
    assert_eq!(
        wr.fail_job(id, "busy", true, &policy, T0).unwrap(),
        JobState::Queued
    );
    assert!(
        wr.claim_job(&["relayout"], 1000, T0 + 50)
            .unwrap()
            .is_none()
    );
    wr.claim_job(&["relayout"], 1000, T0 + 100)
        .unwrap()
        .unwrap();
    assert_eq!(
        wr.fail_job(id, "busy", true, &policy, T0).unwrap(),
        JobState::Failed
    );
    // Finished, so the key is free again.
    assert!(wr.enqueue_job(&job(Some("k")), T0).unwrap().is_some());
}

#[test]
fn accounts_needing_a_sign_in_notify_owner_and_administrators() {
    let w = world();
    w.cat
        .writer()
        .unwrap()
        .set_account_status(
            w.acc_a,
            AccountStatus::NeedsReauth,
            Some("session expired"),
            T0,
        )
        .unwrap();
    let r = w.cat.reader().unwrap();
    assert_eq!(r.unread_notifications(w.alice).unwrap(), 1);
    assert_eq!(r.unread_notifications(w.admin).unwrap(), 1);
    assert_eq!(r.unread_notifications(w.bob).unwrap(), 0);
    let v = viewer(&w.cat, w.alice);
    assert_eq!(events_of(&w.cat, &v, ACCOUNT_NEEDS_REAUTH).len(), 1);
    drop(r);
    // A failed run does not hide that the account needs a person.
    let run = w
        .cat
        .writer()
        .unwrap()
        .start_sync_run(w.acc_a, RunKind::Incremental, RunCause::Schedule, T0)
        .unwrap();
    w.cat
        .writer()
        .unwrap()
        .set_account_status(w.acc_a, AccountStatus::NeedsReauth, None, T0)
        .unwrap();
    w.cat
        .writer()
        .unwrap()
        .finish_sync_run(run, RunStatus::Failed, &json!({}), Some("421"), T0)
        .unwrap();
    let r = w.cat.reader().unwrap();
    assert_eq!(
        r.account(w.acc_a).unwrap().unwrap().status,
        AccountStatus::NeedsReauth
    );
    assert_eq!(events_of(&w.cat, &v, SYNC_FAILED).len(), 1);
}

#[test]
fn account_rules() {
    let w = world();
    let mut wr = w.cat.writer().unwrap();
    let nested = NewAccount {
        display_name: "nested",
        apple_id: "nested@example.invalid",
        realm: Realm::Global,
        folder: icv_catalog::AccountFolder::Photos("/icloud/alpha/inner"),
        layout_template: "{filename}",
        schedule: json!({}),
        filters: json!({}),
        options: json!({}),
        save_password: false,
    };
    assert!(matches!(
        wr.create_account(&Actor::user(w.admin), w.alice, &nested, T0),
        Err(Error::Conflict(_))
    ));
    let relative = NewAccount {
        folder: icv_catalog::AccountFolder::Photos("photos/../etc"),
        ..nested.clone()
    };
    assert!(matches!(
        wr.create_account(&Actor::user(w.admin), w.alice, &relative, T0),
        Err(Error::Invalid(_))
    ));
    // Users may link their own Apple ID, not someone else's, and not once
    // the administrators turn it off.
    let own = NewAccount {
        folder: icv_catalog::AccountFolder::Photos("/icloud/own"),
        ..nested.clone()
    };
    assert!(matches!(
        wr.create_account(&Actor::user(w.alice), w.bob, &own, T0),
        Err(Error::Forbidden(_))
    ));
    let id = wr
        .create_account(&Actor::user(w.alice), w.alice, &own, T0)
        .unwrap();
    wr.set_setting(&Actor::user(w.admin), SETTING_USERS_MAY_LINK, &false, T0)
        .unwrap();
    let other = NewAccount {
        apple_id: "other@example.invalid",
        folder: icv_catalog::AccountFolder::Photos("/icloud/other"),
        ..nested
    };
    assert!(matches!(
        wr.create_account(&Actor::user(w.alice), w.alice, &other, T0),
        Err(Error::Forbidden(_))
    ));
    // Secrets are stored sealed and dropped when the password is not kept.
    wr.put_account_secret(id, "password", b"sealed-bytes", "key-1", T0)
        .unwrap();
    wr.update_account(
        &Actor::user(w.alice),
        id,
        &AccountUpdate {
            save_password: Some(false),
            ..AccountUpdate::default()
        },
        T0,
    )
    .unwrap();
    drop(wr);
    let r = w.cat.reader().unwrap();
    assert!(r.account_secret(id, "password").unwrap().is_none());
    assert_eq!(r.owned_accounts(w.alice).unwrap(), vec![w.acc_a, id]);
    drop(r);
    // An administrator may step down while the super administrator stays.
    w.cat
        .writer()
        .unwrap()
        .set_role(&Actor::user(w.admin), w.admin, Role::User, T0)
        .unwrap();
}

#[test]
fn the_last_administrator_stays_before_setup() {
    let (_dir, cat) = catalog();
    let only = user(&cat, "only", Role::Admin);
    let mut wr = cat.writer().unwrap();
    assert!(matches!(
        wr.set_role(&Actor::user(only), only, Role::User, T0),
        Err(Error::Conflict(_))
    ));
    assert!(matches!(
        wr.set_user_disabled(&Actor::user(only), only, true, T0),
        Err(Error::Conflict(_))
    ));
}

#[test]
fn sign_in_bookkeeping() {
    let w = world();
    let mut wr = w.cat.writer().unwrap();
    assert_eq!(wr.record_login_failure(w.bob, 3, 60_000, T0).unwrap(), None);
    assert_eq!(wr.record_login_failure(w.bob, 3, 60_000, T0).unwrap(), None);
    assert_eq!(
        wr.record_login_failure(w.bob, 3, 60_000, T0).unwrap(),
        Some(T0 + 60_000)
    );
    wr.record_login_success(w.bob, T0).unwrap();
    wr.set_totp_secret(w.bob, b"sealed-totp", "key-1", T0)
        .unwrap();
    assert!(wr.use_totp_step(w.bob, 100, T0).unwrap());
    // The same step again is a replay.
    assert!(!wr.use_totp_step(w.bob, 100, T0).unwrap());
    assert!(wr.use_totp_step(w.bob, 101, T0).unwrap());
    wr.replace_recovery_codes(w.bob, &[b"h1".to_vec(), b"h2".to_vec()], T0)
        .unwrap();
    assert!(wr.use_recovery_code(w.bob, b"h1", T0).unwrap());
    assert!(!wr.use_recovery_code(w.bob, b"h1", T0).unwrap());
    drop(wr);
    let r = w.cat.reader().unwrap();
    let creds = r.user_credentials("BOB").unwrap().unwrap();
    assert_eq!((creds.failed_logins, creds.totp_enabled), (0, true));
    assert!(r.user(w.bob).unwrap().unwrap().totp_enabled);
    assert!(matches!(
        w.cat.writer().unwrap().create_user(
            &Actor::user(w.alice),
            &NewUser {
                username: "mallory",
                display_name: "m",
                password_hash: None,
                role: Role::Admin,
                locale: None,
                must_change_password: false,
            },
            T0,
        ),
        Err(Error::Forbidden(_))
    ));
    assert!(matches!(
        w.cat.writer().unwrap().create_user(
            &Actor::system(),
            &NewUser {
                username: "Alice",
                display_name: "dup",
                password_hash: None,
                role: Role::User,
                locale: None,
                must_change_password: false,
            },
            T0,
        ),
        Err(Error::Conflict(_))
    ));
}

#[test]
fn an_album_arriving_after_its_members_is_searchable() {
    let w = world();
    let mut first = pair("x", T0, "X.HEIC");
    first.push(RecordChange::Membership(MembershipRecord {
        record_name: "x-IN-alb".into(),
        album_record: "alb".into(),
        asset_record: "x".into(),
        position: Some(1),
        ..MembershipRecord::default()
    }));
    apply(&w.cat, w.lib_a, &first);
    apply(
        &w.cat,
        w.lib_a,
        &[RecordChange::Album(AlbumRecord {
            record_name: "alb".into(),
            name: Some("Glacier".into()),
            kind: Some(0),
            ..AlbumRecord::default()
        })],
    );
    let v = viewer(&w.cat, w.alice);
    let hits = w
        .cat
        .reader()
        .unwrap()
        .search(
            &v,
            &SearchQuery {
                text: Some("glacier"),
                ..SearchQuery::default()
            },
            None,
            10,
        )
        .unwrap();
    assert_eq!(hits.items.len(), 1);
}

#[test]
fn claims_can_hold_the_originals_of_items_not_listed_yet() {
    let w = world();
    // The master comes first; where its original goes depends on the
    // asset's date.
    apply(
        &w.cat,
        w.lib_a,
        &[RecordChange::Master(Box::new(master("x", "X.HEIC")))],
    );
    let mut wr = w.cat.writer().unwrap();
    let held = wr
        .claim_downloads_dated(w.acc_a, 10, 60_000, T0, true)
        .unwrap();
    let kinds: Vec<FileKind> = held.iter().map(|t| t.kind).collect();
    assert_eq!(kinds, [FileKind::Thumb]);
    drop(wr);
    apply(
        &w.cat,
        w.lib_a,
        &[RecordChange::Asset(Box::new(asset("x", T0)))],
    );
    let tasks = w
        .cat
        .writer()
        .unwrap()
        .claim_downloads_dated(w.acc_a, 10, 60_000, T0, true)
        .unwrap();
    assert_eq!(tasks.len(), 1);
    assert_eq!(tasks[0].kind, FileKind::Original);
    assert_eq!(tasks[0].local_ms, Some(T0));
}

#[test]
fn a_file_moves_without_the_media_jobs_that_name_it() {
    let w = world();
    apply(&w.cat, w.lib_a, &pair("x", T0, "X.HEIC"));
    download_all(&w.cat, w.acc_a, None);
    let mut wr = w.cat.writer().unwrap();
    let asset = wr.assets_due_for_media(w.acc_a, None, 10).unwrap()[0];
    wr.mark_media_planned(asset, T0).unwrap();
    let original = wr
        .local_files(Some(w.acc_a), Some(Destination::Backup), None, 10)
        .unwrap()[0]
        .file;
    let job = |key: &'static str| NewJob {
        kind: "media.metadata",
        account: Some(w.acc_a),
        asset: Some(asset),
        payload: json!({}),
        priority: 5,
        run_after: T0,
        max_attempts: 4,
        dedupe_key: Some(key),
    };
    // While a media job of the item runs, the file stays.
    let running = wr.enqueue_job(&job("a"), T0).unwrap().unwrap();
    wr.claim_job(&["media.metadata"], 60_000, T0)
        .unwrap()
        .unwrap();
    assert!(!wr.prepare_file_move(original).unwrap());
    wr.complete_job(running, T0).unwrap();
    // A queued one goes (it names the old path); the item is planned
    // again once the file moved.
    let queued = wr.enqueue_job(&job("b"), T0).unwrap().unwrap();
    assert!(wr.prepare_file_move(original).unwrap());
    wr.relocate_file(original, "2023/11/X.HEIC", T0).unwrap();
    assert_eq!(wr.assets_due_for_media(w.acc_a, None, 10).unwrap(), [asset]);
    drop(wr);
    let r = w.cat.reader().unwrap();
    assert!(r.job(queued).unwrap().is_none());
    assert_eq!(r.job(running).unwrap().unwrap().state, JobState::Done);
}
