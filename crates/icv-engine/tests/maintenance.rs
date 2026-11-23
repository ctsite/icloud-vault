//! Checking written files, re-arranging a backup folder, and names from
//! records that try to leave it.

mod common;

use common::*;
use icv_catalog::{AccountUpdate, Actor, RunStatus};
use icv_engine::SyncMode;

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
