//! Checking written files, re-arranging a backup folder, and names from
//! records that try to leave it.

mod common;

use std::sync::Arc;

use common::*;
use icv_catalog::{AccountUpdate, Actor, Destination, FileKind, RunStatus};
use icv_engine::hooks::{HookFuture, HookPoint, Hooks};
use icv_engine::layout::collision_name;
use icv_engine::{SyncMode, SyncRequest};

/// Waits after every page of a listing, so that downloads run between
/// pages.
struct SlowPages(u64);

impl Hooks for SlowPages {
    fn at(&self, point: HookPoint) -> Option<HookFuture> {
        matches!(point, HookPoint::PageApplied { .. }).then(|| {
            let ms = self.0;
            Box::pin(tokio::time::sleep(std::time::Duration::from_millis(ms))) as HookFuture
        })
    }
}

/// The written backup files: path and kind.
fn backup_files(h: &Harness) -> Vec<(String, FileKind)> {
    h.catalog()
        .writer()
        .unwrap()
        .local_files(Some(h.account), Some(Destination::Backup), None, 1000)
        .unwrap()
        .into_iter()
        .map(|f| (f.local_path, f.kind))
        .collect()
}

#[test]
fn originals_wait_for_their_items_date() {
    let h = Harness::new();
    // One record a page: an item's master comes a page before its asset,
    // and the downloads start with the first page.
    h.fake.state.lock().unwrap().page_limit = 1;
    h.fake.add_photos(0, 3);
    let mut config = h.config();
    config.hooks = Some(Arc::new(SlowPages(150)));
    let rt = runtime();
    let engine = h.engine_with(config, &rt);
    let r = rt
        .block_on(engine.sync_account(h.account, SyncRequest::new(SyncMode::Auto)))
        .unwrap();
    assert_eq!(r.status, RunStatus::Succeeded, "{:?}", r.error);
    let mut paths: Vec<String> = backup_files(&h).into_iter().map(|(p, _)| p).collect();
    paths.sort();
    assert_eq!(
        paths,
        [
            "2020/01/01/IMG_0000.HEIC",
            "2020/01/01/IMG_0001.HEIC",
            "2020/01/01/IMG_0002.HEIC"
        ]
    );
    assert!(!h.backup.join("1970").exists() && !h.backup.join("Undated").exists());
    h.check_invariants();
}

#[test]
fn an_original_without_its_item_is_undated_until_the_item_comes() {
    let h = Harness::new();
    let a = h.fake.add_photos(0, 2);
    h.fake.detach_asset(&a[1]);
    let r = h.sync(SyncMode::Auto);
    assert_eq!(r.status, RunStatus::Succeeded, "{:?}", r.error);
    // Once the listing is over it is backed up all the same.
    assert!(h.backup.join("2020/01/01/IMG_0000.HEIC").exists());
    assert!(h.backup.join("Undated/IMG_0001.HEIC").exists());
    h.check_invariants();
    h.fake.attach_asset(&a[1]);
    let r = h.sync(SyncMode::Auto);
    assert_eq!(r.status, RunStatus::Succeeded, "{:?}", r.error);
    assert!(h.backup.join("2020/01/01/IMG_0001.HEIC").exists());
    assert!(
        !h.backup.join("Undated").exists(),
        "the folder goes once empty"
    );
    assert_eq!(r.downloads.files, 0, "moved, not downloaded again");
    h.check_invariants();
}

#[test]
fn originals_left_under_1970_by_earlier_versions_move_to_their_date() {
    let h = Harness::new();
    h.fake.add_photos(0, 3);
    assert_eq!(h.sync(SyncMode::Auto).status, RunStatus::Succeeded);
    // Where 0.1.x put originals that came before their items: under the
    // dates of 1970-01-01, the second one with a collision name.
    let cat = h.catalog();
    let files = cat
        .writer()
        .unwrap()
        .local_files(Some(h.account), Some(Destination::Backup), None, 100)
        .unwrap();
    let mut moved = Vec::new();
    for (n, old) in [(0, "IMG_0000.HEIC"), (1, "IMG_0001.HEIC")] {
        let f = files.iter().find(|f| f.local_path.ends_with(old)).unwrap();
        let master = f.owner_record.clone().unwrap();
        let path = if n == 0 {
            format!("1970/01/01/{old}")
        } else {
            collision_name(&format!("1970/01/01/{old}"), &master, 0)
        };
        std::fs::create_dir_all(h.backup.join("1970/01/01")).unwrap();
        std::fs::rename(h.backup.join(&f.local_path), h.backup.join(&path)).unwrap();
        cat.writer()
            .unwrap()
            .move_local_file(f.file, &path, 0)
            .unwrap();
        moved.push(path);
    }
    h.check_invariants();
    let r = h.sync(SyncMode::Auto);
    assert_eq!(r.status, RunStatus::Succeeded, "{:?}", r.error);
    let mut paths: Vec<String> = backup_files(&h).into_iter().map(|(p, _)| p).collect();
    paths.sort();
    assert_eq!(
        paths,
        [
            "2020/01/01/IMG_0000.HEIC",
            "2020/01/01/IMG_0001.HEIC",
            "2020/01/01/IMG_0002.HEIC"
        ]
    );
    assert!(!h.backup.join("1970").exists(), "{moved:?}");
    h.check_invariants();
}

#[test]
fn verify_finds_damage_and_the_next_sync_repairs_it() {
    let h = Harness::new();
    h.fake.add_photos(0, 5);
    assert_eq!(h.sync(SyncMode::Auto).status, RunStatus::Succeeded);
    let files: Vec<_> = walk(&h.backup)
        .into_iter()
        .filter(|p| !p.to_string_lossy().contains(".icloud-vault"))
        .collect();
    // Same size, different content; and one gone.
    let mut bytes = std::fs::read(&files[0]).unwrap();
    bytes[100] ^= 0xFF;
    std::fs::write(&files[0], bytes).unwrap();
    std::fs::remove_file(&files[1]).unwrap();
    let rt = runtime();
    let engine = h.engine_with(h.config(), &rt);
    let quick = rt.block_on(engine.verify(Some(h.account), true)).unwrap();
    assert_eq!((quick.missing, quick.wrong_hash), (1, 0), "{quick:?}");
    let full = rt.block_on(engine.verify(Some(h.account), false)).unwrap();
    assert_eq!(full.checked, 10);
    assert_eq!((full.missing, full.wrong_hash), (1, 1), "{full:?}");
    let r = h.sync(SyncMode::Auto);
    assert_eq!(r.downloads.files, 2, "{:?}", r.downloads);
    h.check_invariants();
    let again = rt.block_on(engine.verify(Some(h.account), false)).unwrap();
    assert_eq!(again.ok, 10, "{again:?}");
}

#[test]
fn rearranging_moves_files_to_the_new_template() {
    let h = Harness::new();
    h.fake.add_photos(0, 6);
    assert_eq!(h.sync(SyncMode::Auto).status, RunStatus::Succeeded);
    h.catalog()
        .writer()
        .unwrap()
        .update_account(
            &Actor::system(),
            h.account,
            &AccountUpdate {
                layout_template: Some("{yyyy}/{media}/{name}.{ext}"),
                ..AccountUpdate::default()
            },
            0,
        )
        .unwrap();
    let rt = runtime();
    let engine = h.engine_with(h.config(), &rt);
    let dry = rt.block_on(engine.rearrange(h.account, true)).unwrap();
    assert_eq!(dry.moved, 6);
    assert!(
        h.backup.join("2020/01/01").exists(),
        "a dry run moves nothing"
    );
    let r = rt.block_on(engine.rearrange(h.account, false)).unwrap();
    assert_eq!((r.moved, r.failed), (6, 0), "{r:?}");
    assert!(h.backup.join("2020/photo/IMG_0000.HEIC").exists());
    assert!(
        !h.backup.join("2020/01").exists(),
        "old folders are removed"
    );
    h.check_invariants();
    let again = rt.block_on(engine.rearrange(h.account, false)).unwrap();
    assert_eq!(again.unchanged, 6);
    // New files follow the new template too.
    h.fake.add_photos(50, 1);
    h.sync(SyncMode::Auto);
    assert!(h.backup.join("2020/photo/IMG_0050.HEIC").exists());
    h.check_invariants();
}

#[test]
fn names_from_records_stay_inside_the_backup_folder() {
    let h = Harness::new();
    h.catalog()
        .writer()
        .unwrap()
        .update_account(
            &Actor::system(),
            h.account,
            &AccountUpdate {
                layout_template: Some("{album}/{filename}"),
                ..AccountUpdate::default()
            },
            0,
        )
        .unwrap();
    let evil = [
        "../../escape.HEIC",
        "/etc/passwd",
        "..",
        "a\\..\\..\\b.HEIC",
        "CON.HEIC",
        "trailing. ",
    ];
    let mut items = Vec::new();
    for (i, name) in evil.iter().enumerate() {
        let mut n = NewItem::photo(i as u64);
        n.filename = (*name).into();
        items.push(h.fake.add(i as u64, n));
    }
    let album = h.fake.add_album("../../outside");
    for a in &items {
        h.fake.add_to_album(a, &album);
    }
    let r = h.sync(SyncMode::Auto);
    assert_eq!(r.status, RunStatus::Succeeded, "{:?}", r.error);
    assert_eq!(r.downloads.failed, 0, "{:?}", r.downloads);
    // Everything written is below the backup folder (and the cache).
    let top = h.dir.path();
    for p in walk(top) {
        let rel = p.strip_prefix(top).unwrap().to_string_lossy().into_owned();
        assert!(
            rel.starts_with("photos/family/")
                || rel.starts_with("cache/")
                || rel.starts_with("sessions/")
                || rel.starts_with("catalog")
                || rel == "start.json",
            "written outside: {rel}"
        );
    }
    assert_eq!(h.files_in_backup(), evil.len());
    h.check_invariants();
}
