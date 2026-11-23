//! Kills at many points of a run (the runtime is dropped while the engine
//! waits at the point, so no cleanup runs), then a restart: the next run
//! must finish the work with no partial, duplicate or unrecorded file and
//! a catalog that matches the disk.

mod common;

use std::sync::atomic::Ordering;

use common::*;
use icv_catalog::RunStatus;
use icv_engine::hooks::HookPoint;
use icv_engine::{SyncMode, WalkKind};

#[test]
fn killed_while_listing_resumes_the_listing() {
    let h = Harness::new();
    h.fake.state.lock().unwrap().page_limit = 6;
    h.fake.add_photos(0, 30);
    h.sync_killed_at(|p| matches!(p, HookPoint::PageApplied { pages: 3 }));
    let cat = h.catalog();
    let lib = &cat.reader().unwrap().libraries(h.account).unwrap()[0];
    assert!(lib.enumerating && lib.sync_token.is_some());
    let runs = cat.reader().unwrap().sync_runs(h.account, None, 5).unwrap();
    assert_eq!(runs[0].status, RunStatus::Running, "killed, not finished");

    let r = h.sync(SyncMode::Auto);
    assert_eq!(r.status, RunStatus::Succeeded, "{:?}", r.error);
    assert_eq!(r.libraries[0].walk, WalkKind::Resumed);
    // What the first part listed is not taken for gone from iCloud.
    assert_eq!(r.totals().assets_gone, 0, "{:?}", r.totals());
    let runs = h
        .catalog()
        .reader()
        .unwrap()
        .sync_runs(h.account, None, 5)
        .unwrap();
    assert_eq!(runs[1].status, RunStatus::Interrupted);
    assert_eq!(h.files_in_backup(), 30);
    h.check_invariants();
    assert_eq!(h.partial_files(), 0);
}

#[test]
fn killed_mid_file_resumes_the_file() {
    let h = Harness::new();
    let mut big = NewItem::photo(1);
    big.size = 600_000;
    big.thumb = false;
    h.fake.add(1, big);
    let before = h.fake.counters.ranges.load(Ordering::Relaxed);
    // Small checkpoints: stop after some of the file is recorded.
    let hconfig = {
        let mut c = h.config();
        c.checkpoint_bytes = 64 * 1024;
        c
    };
    kill_with_config(
        &h,
        hconfig,
        |p| matches!(p, HookPoint::Checkpointed { bytes, .. } if bytes >= 200_000),
    );
    assert_eq!(h.files_in_backup(), 0);
    assert_eq!(h.partial_files(), 1);
    let r = h.sync(SyncMode::Auto);
    assert_eq!(r.status, RunStatus::Succeeded, "{:?}", r.error);
    assert_eq!(r.downloads.resumed, 1, "{:?}", r.downloads);
    assert!(h.fake.counters.ranges.load(Ordering::Relaxed) > before);
    assert_eq!(h.files_in_backup(), 1);
    assert_eq!(h.partial_files(), 0);
    h.check_invariants();
}

fn kill_with_config(
    h: &Harness,
    mut config: icv_engine::EngineConfig,
    stop: impl Fn(HookPoint) -> bool + Send + Sync + 'static,
) {
    use std::sync::Arc;
    use std::sync::atomic::AtomicBool;
    struct K(
        Box<dyn Fn(HookPoint) -> bool + Send + Sync>,
        Arc<AtomicBool>,
    );
    impl icv_engine::hooks::Hooks for K {
        fn at(&self, p: HookPoint) -> Option<icv_engine::hooks::HookFuture> {
            if (self.0)(p) {
                self.1.store(true, Ordering::SeqCst);
                Some(Box::pin(std::future::pending()))
            } else {
                None
            }
        }
    }
    let reached = Arc::new(AtomicBool::new(false));
    config.hooks = Some(Arc::new(K(Box::new(stop), reached.clone())));
    let rt = runtime();
    let engine = h.engine_with(config, &rt);
    let account = h.account;
    rt.spawn(async move {
        engine
            .sync_account(account, icv_engine::SyncRequest::new(SyncMode::Auto))
            .await
    });
    for _ in 0..3000 {
        if reached.load(Ordering::SeqCst) {
            break;
        }
        pause(5);
    }
    assert!(reached.load(Ordering::SeqCst), "never reached");
    pause(30);
    rt.shutdown_timeout(std::time::Duration::from_secs(5));
}

/// Kills at each point of a download in turn, on a fresh library each
/// time, and checks the restart.
#[test]
fn killed_at_every_step_of_a_download() {
    type Stop = fn(HookPoint) -> bool;
    let points: [(&str, Stop); 4] = [
        ("verified", |p| matches!(p, HookPoint::Verified { .. })),
        ("placed", |p| matches!(p, HookPoint::Placed { .. })),
        ("recorded", |p| matches!(p, HookPoint::Recorded { .. })),
        ("first page", |p| {
            matches!(p, HookPoint::PageApplied { pages: 1 })
        }),
    ];
    for (name, stop) in points {
        let h = Harness::new();
        h.fake.add_photos(0, 12);
        h.sync_killed_at(stop);
        let r = h.sync(SyncMode::Auto);
        assert_eq!(r.status, RunStatus::Succeeded, "{name}: {:?}", r.error);
        assert_eq!(h.files_in_backup(), 12, "{name}");
        assert_eq!(h.partial_files(), 0, "{name}");
        h.check_invariants();
        if name == "placed" {
            // The file was in place but not recorded: taken over, not
            // downloaded again or written twice.
            assert!(r.downloads.adopted >= 1, "{name}: {:?}", r.downloads);
        }
        // And everything is done: a further run has nothing to do.
        let r = h.sync(SyncMode::Auto);
        assert_eq!(r.downloads.files + r.downloads.adopted, 0, "{name}");
    }
}

#[test]
fn killed_while_purging_finishes_the_purge() {
    let h = Harness::new();
    let a = h.fake.add_photos(0, 6);
    assert_eq!(h.sync(SyncMode::Auto).status, RunStatus::Succeeded);
    // Mirror mode with no time in the trash: deleted in iCloud, purged
    // here by the same run.
    h.catalog()
        .writer()
        .unwrap()
        .set_vault_policy(
            &icv_catalog::Actor::system(),
            h.account,
            &icv_catalog::VaultPolicy {
                mode: icv_catalog::VaultMode::Mirror,
                mirror_after_days: 0,
                trash_days: 0,
            },
            0,
        )
        .unwrap();
    h.fake.expunge(&a[0]);
    h.fake.expunge(&a[1]);
    h.sync_killed_at(|p| matches!(p, HookPoint::PurgeFilesRemoved { .. }));
    let r = h.sync(SyncMode::Auto);
    assert_eq!(r.status, RunStatus::Succeeded, "{:?}", r.error);
    assert_eq!(h.files_in_backup(), 4);
    h.check_invariants();
    let left = h.catalog().reader().unwrap().trash(h.account, 10).unwrap();
    assert!(left.is_empty(), "{left:?}");
}
