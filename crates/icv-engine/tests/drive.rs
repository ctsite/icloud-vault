//! The backup of iCloud Drive against the fake iCloud: the first sync
//! lays the drive out under the files folder and downloads it; later syncs
//! follow renames, moves, edits, deletions, Recently Deleted and moves to
//! another app's folder without downloading again what did not change.

mod common;

use common::*;
use icv_catalog::{Actor, FilesUpdate, IcloudState};
use icv_engine::SyncMode;

fn enable(h: &Harness) -> std::path::PathBuf {
    let dir = h.dir.path().join("photos").join("family-files");
    h.catalog()
        .writer()
        .unwrap()
        .set_files_settings(
            &Actor::system(),
            h.account,
            &FilesUpdate {
                enabled: true,
                dir: Some(dir.to_str().unwrap()),
                options: None,
            },
            0,
        )
        .unwrap();
    dir
}

fn tree(dir: &std::path::Path) -> Vec<String> {
    let mut out: Vec<String> = walk(dir)
        .into_iter()
        .map(|p| p.strip_prefix(dir).unwrap().to_string_lossy().into_owned())
        .filter(|p| !p.starts_with(".icloud-vault"))
        .collect();
    out.sort();
    out
}

#[test]
fn the_first_sync_lays_out_and_downloads_the_drive() {
    let h = Harness::new();
    let sample = h.fake.drive_sample();
    let dir = enable(&h);
    let report = h.sync(SyncMode::Auto);
    assert_eq!(
        report.status,
        icv_catalog::RunStatus::Succeeded,
        "{:?}",
        report.error
    );
    assert!(report.files_error.is_none(), "{:?}", report.files_error);
    let files = report.files.expect("the files phase ran");
    assert!(!files.unavailable);
    assert_eq!(files.downloads.failed, 0, "{files:?}");
    assert_eq!(files.downloads.downloaded, sample.files.len() as u64);
    let t = tree(&dir);
    for want in [
        "Documents/Report.pdf",
        "Documents/Notes.txt",
        "Documents/Empty.txt",
        "Documents/Trips/Itinerary.csv",
        "Documents/Trips/Lisbon 2024/Clip.mov",
        "Archive.zip",
        "README",
        "Pages/Letter.pages",
        "Numbers/Budget.numbers",
    ] {
        assert!(t.iter().any(|p| p == want), "{want} missing from {t:?}");
    }
    // The composed and decomposed accents are two names on disk, in NFC.
    assert!(
        t.iter()
            .any(|p| p == "Documents/Trips/Lisbon 2024/Caf\u{e9}.jpg"),
        "{t:?}"
    );
    assert!(
        t.iter()
            .any(|p| p == "Documents/Trips/Lisbon 2024/Caf\u{e9} 2.jpg"),
        "{t:?}"
    );
    assert_eq!(
        std::fs::read(dir.join("Documents/Report.pdf")).unwrap(),
        h.fake.drive_content(&sample.files[0])
    );
    assert_eq!(
        std::fs::metadata(dir.join("Documents/Empty.txt"))
            .unwrap()
            .len(),
        0
    );

    // Nothing changed: nothing downloaded again.
    let again = h.sync(SyncMode::Auto).files.unwrap();
    assert_eq!(again.downloads.downloaded, 0);
    assert_eq!(again.moved, 0);
}

#[test]
fn later_syncs_follow_iclouds_changes_and_keep_what_left() {
    let h = Harness::new();
    let s = h.fake.drive_sample();
    let dir = enable(&h);
    h.sync(SyncMode::Auto);
    let (report_pdf, notes, itinerary, archive, readme) = (
        &s.files[0],
        &s.files[1],
        &s.files[3],
        &s.files[7],
        &s.files[8],
    );
    let (documents, trips) = (&s.folders[0], &s.folders[1]);

    h.fake.drive_rename(report_pdf, "Annual report");
    h.fake.drive_move(readme, documents);
    h.fake
        .drive_edit(notes, b"Things to pack:\n- passport\n- charger\n".to_vec());
    h.fake.drive_delete(archive);
    h.fake.drive_trash(trips);
    let r = h.sync(SyncMode::Auto);
    assert!(r.files_error.is_none(), "{:?}", r.files_error);
    let f = r.files.unwrap();
    assert_eq!(f.downloads.downloaded, 1, "only the edited file: {f:?}");
    assert!(f.moved >= 2, "{f:?}");
    let t = tree(&dir);
    assert!(
        t.iter().any(|p| p == "Documents/Annual report.pdf"),
        "{t:?}"
    );
    assert!(!t.iter().any(|p| p == "Documents/Report.pdf"), "{t:?}");
    assert!(t.iter().any(|p| p == "Documents/README"), "{t:?}");
    assert_eq!(
        std::fs::read(dir.join("Documents/Notes.txt")).unwrap(),
        b"Things to pack:\n- passport\n- charger\n"
    );
    // The content before is kept aside.
    let versions = walk(&dir.join(".icloud-vault/versions"));
    assert_eq!(versions.len(), 1, "{versions:?}");
    assert_eq!(
        std::fs::read(&versions[0]).unwrap(),
        b"Things to pack:\n- passport\n"
    );
    // Deleted in iCloud, and in Recently Deleted: both stay in the vault.
    assert!(t.iter().any(|p| p == "Archive.zip"), "{t:?}");
    assert!(
        t.iter().any(|p| p == "Documents/Trips/Itinerary.csv"),
        "{t:?}"
    );
    let cat = h.catalog();
    let states: Vec<(String, IcloudState)> = cat
        .reader()
        .unwrap()
        .drive_tree(h.account)
        .unwrap()
        .into_iter()
        .map(|r| (r.display_name(), r.icloud_state))
        .collect();
    let state_of = |n: &str| states.iter().find(|(x, _)| x == n).map(|(_, s)| *s);
    assert_eq!(state_of("Archive.zip"), Some(IcloudState::Gone));
    assert_eq!(state_of("Trips"), Some(IcloudState::RecentlyDeleted));
    // What the folder holds went along (its own records did not change).
    assert_eq!(
        state_of("Itinerary.csv"),
        Some(IcloudState::RecentlyDeleted)
    );
    // The zone's hidden `.Trash` folder is never shown nor laid out.
    let rows = cat.reader().unwrap().drive_tree(h.account).unwrap();
    let trash_dir = rows.iter().find(|r| r.display_name() == ".Trash").unwrap();
    assert!(trash_dir.trash_dir && !trash_dir.in_tree && trash_dir.local_path.is_none());
    assert!(!dir.join(".Trash").exists());

    // Put back from Recently Deleted: in iCloud again, nothing downloaded.
    h.fake.drive_put_back(trips);
    let f = h.sync(SyncMode::Auto).files.unwrap();
    assert_eq!(f.downloads.downloaded, 0, "{f:?}");
    let states: Vec<(String, IcloudState)> = cat
        .reader()
        .unwrap()
        .drive_tree(h.account)
        .unwrap()
        .into_iter()
        .map(|r| (r.display_name(), r.icloud_state))
        .collect();
    assert!(
        states
            .iter()
            .filter(|(n, _)| n == "Trips" || n == "Itinerary.csv")
            .all(|(_, s)| *s == IcloudState::Present),
        "{states:?}"
    );
    // Emptied from Recently Deleted for good: gone, still in the vault.
    h.fake.drive_trash(itinerary);
    h.sync(SyncMode::Auto);
    h.fake.drive_empty_trash_item(itinerary);
    h.sync(SyncMode::Auto);
    let gone = cat
        .reader()
        .unwrap()
        .drive_tree(h.account)
        .unwrap()
        .into_iter()
        .find(|r| r.display_name() == "Itinerary.csv")
        .unwrap();
    assert_eq!(gone.icloud_state, IcloudState::Gone);
    assert!(dir.join("Documents/Trips/Itinerary.csv").is_file());
}

#[test]
fn a_file_moved_to_an_apps_folder_is_renamed_not_downloaded_again() {
    let h = Harness::new();
    let s = h.fake.drive_sample();
    let dir = enable(&h);
    h.sync(SyncMode::Auto);
    let pages = &s.apps[0];
    h.fake.drive_move_across(&s.files[0], pages);
    let f = h.sync(SyncMode::Auto).files.unwrap();
    assert_eq!(f.adopted, 1, "{f:?}");
    assert_eq!(f.downloads.downloaded, 0, "{f:?}");
    let t = tree(&dir);
    assert!(t.iter().any(|p| p == "Pages/Report.pdf"), "{t:?}");
    assert!(!t.iter().any(|p| p == "Documents/Report.pdf"), "{t:?}");
}

#[test]
fn a_full_sync_after_a_refused_token_changes_nothing() {
    let h = Harness::new();
    h.fake.drive_sample();
    let dir = enable(&h);
    h.sync(SyncMode::Auto);
    let before = tree(&dir);
    h.fake.drive_reject_tokens();
    let r = h.sync(SyncMode::Auto);
    assert!(r.files_error.is_none(), "{:?}", r.files_error);
    let f = r.files.unwrap();
    assert!(f.full_listings >= 1, "{f:?}");
    assert_eq!(f.apply.left_icloud, 0, "{f:?}");
    assert_eq!(f.downloads.downloaded, 0);
    assert_eq!(tree(&dir), before);
}

#[test]
fn only_the_chosen_top_level_folders_and_new_ones_are_downloaded() {
    let h = Harness::new();
    let s = h.fake.drive_sample();
    let dir = h.dir.path().join("photos").join("family-files");
    let documents = s.folders[0].rsplit("::").next().unwrap().to_owned();
    // Chosen after the sample was made (iCloud's times are whole seconds).
    std::thread::sleep(std::time::Duration::from_millis(1100));
    let options = serde_json::json!({
        "folders": [format!("d:{documents}")],
        "new_folders": true,
        "chosen_at": icv_catalog::time::now_ms(),
    });
    h.catalog()
        .writer()
        .unwrap()
        .set_files_settings(
            &Actor::system(),
            h.account,
            &FilesUpdate {
                enabled: true,
                dir: Some(dir.to_str().unwrap()),
                options: Some(&options),
            },
            0,
        )
        .unwrap();
    let f = h.sync(SyncMode::Auto).files.unwrap();
    assert_eq!(f.downloads.failed, 0, "{f:?}");
    let t = tree(&dir);
    assert!(t.iter().any(|p| p == "Documents/Report.pdf"), "{t:?}");
    assert!(t.iter().any(|p| p == "README"), "loose files always: {t:?}");
    assert!(!t.iter().any(|p| p.starts_with("Pages")), "{t:?}");
    assert!(!t.iter().any(|p| p.starts_with("Numbers")), "{t:?}");
    let skipped: Vec<String> = h
        .catalog()
        .reader()
        .unwrap()
        .drive_tree(h.account)
        .unwrap()
        .into_iter()
        .filter(|r| !r.selected)
        .map(|r| r.display_name())
        .collect();
    assert!(skipped.iter().any(|n| n == "Letter.pages"), "{skipped:?}");

    // A top-level folder made in iCloud after the choice is new: taken.
    std::thread::sleep(std::time::Duration::from_millis(1100));
    let later = h
        .fake
        .drive_folder("FOLDER::com.apple.CloudDocs::root", "Later");
    h.fake
        .drive_file(&later, "note", Some("txt"), b"new\n".to_vec());
    let f = h.sync(SyncMode::Auto).files.unwrap();
    assert_eq!(f.downloads.downloaded, 1, "{f:?}");
    assert!(dir.join("Later/note.txt").is_file());
    assert!(!dir.join("Pages").exists());
}

#[test]
fn the_files_trash_still_expires_once_the_backup_is_turned_off() {
    let h = Harness::new();
    h.fake.drive_sample();
    let dir = enable(&h);
    h.sync(SyncMode::Auto);
    let cat = h.catalog();
    let report = cat
        .reader()
        .unwrap()
        .drive_tree(h.account)
        .unwrap()
        .into_iter()
        .find(|r| r.display_name() == "Report.pdf")
        .unwrap()
        .id;
    let rt = runtime();
    let engine = h.engine_with(h.config(), &rt);
    rt.block_on(engine.trash_files(&Actor::system(), h.account, vec![report]))
        .unwrap();
    // A trash period of no days, and the backup turned off.
    cat.writer()
        .unwrap()
        .set_vault_policy(
            &Actor::system(),
            h.account,
            &icv_catalog::VaultPolicy {
                trash_days: 0,
                ..icv_catalog::VaultPolicy::default()
            },
            0,
        )
        .unwrap();
    cat.writer()
        .unwrap()
        .set_files_settings(
            &Actor::system(),
            h.account,
            &FilesUpdate {
                enabled: false,
                dir: None,
                options: None,
            },
            0,
        )
        .unwrap();
    assert!(dir.join("Documents/Report.pdf").is_file());
    let r = h.sync(SyncMode::Auto);
    assert!(r.files.is_none(), "the drive is not read");
    assert!(
        !dir.join("Documents/Report.pdf").exists(),
        "cleared on time"
    );
    assert!(dir.join("Documents/Notes.txt").is_file(), "the rest stays");
}

fn mirror_mode(h: &Harness, guard: serde_json::Value) {
    let cat = h.catalog();
    cat.writer()
        .unwrap()
        .update_account(
            &Actor::system(),
            h.account,
            &icv_catalog::AccountUpdate {
                display_name: None,
                backup_dir: None,
                base_dir: None,
                layout_template: None,
                schedule: None,
                filters: None,
                options: Some(serde_json::json!({ "mass_deletion": guard })),
                save_password: None,
                enabled: None,
                ..Default::default()
            },
            0,
        )
        .unwrap();
    cat.writer()
        .unwrap()
        .set_vault_policy(
            &Actor::system(),
            h.account,
            &icv_catalog::VaultPolicy {
                mode: icv_catalog::VaultMode::Mirror,
                mirror_after_days: 0,
                trash_days: 30,
            },
            icv_catalog::time::now_ms(),
        )
        .unwrap();
}

#[test]
fn mirror_mode_follows_icloud_and_holds_unusually_many() {
    let h = Harness::new();
    let s = h.fake.drive_sample();
    let dir = enable(&h);
    h.sync(SyncMode::Auto);
    let cat = h.catalog();
    // A few files at a time go to the trash at once.
    mirror_mode(&h, serde_json::json!({"min_items": 3, "fraction": 0.1}));
    h.fake.drive_delete(&s.files[7]);
    let f = h.sync(SyncMode::Auto).files.unwrap();
    assert_eq!(f.vault.mirrored, 1, "{f:?}");
    assert_eq!(f.vault.held, 0);
    assert_eq!(
        cat.writer()
            .unwrap()
            .drive_trash_due(h.account, None)
            .unwrap()
            .len(),
        1
    );
    // Unusually many: held, nothing moved, a notification for a decision.
    for i in [0, 1, 3] {
        h.fake.drive_delete(&s.files[i]);
    }
    let f = h.sync(SyncMode::Auto).files.unwrap();
    assert_eq!(f.vault.mirrored, 0, "{f:?}");
    assert_eq!(f.vault.held, 3, "{f:?}");
    let cfg = cat
        .reader()
        .unwrap()
        .files_config(h.account)
        .unwrap()
        .unwrap();
    assert!(cfg.held_at.is_some());
    assert_eq!(
        cat.writer()
            .unwrap()
            .drive_trash_due(h.account, None)
            .unwrap()
            .len(),
        1
    );
    // Another sync keeps waiting.
    let f = h.sync(SyncMode::Auto).files.unwrap();
    assert_eq!((f.vault.mirrored, f.vault.held), (0, 3));
    // Confirmed: they go.
    let rt = runtime();
    let engine = h.engine_with(h.config(), &rt);
    let moved = rt
        .block_on(engine.confirm_file_deletions(&Actor::system(), h.account))
        .unwrap();
    assert_eq!(moved, 3);
    assert!(
        cat.reader()
            .unwrap()
            .files_config(h.account)
            .unwrap()
            .unwrap()
            .held_at
            .is_none()
    );
    assert_eq!(
        cat.writer()
            .unwrap()
            .drive_trash_due(h.account, None)
            .unwrap()
            .len(),
        4
    );
    assert!(
        dir.join("Documents/Report.pdf").is_file(),
        "in the trash, still on disk"
    );
}

#[test]
fn kept_versions_go_after_their_days() {
    let h = Harness::new();
    let s = h.fake.drive_sample();
    let dir = enable(&h);
    h.sync(SyncMode::Auto);
    h.fake.drive_edit(&s.files[1], b"changed\n".to_vec());
    h.sync(SyncMode::Auto);
    assert_eq!(walk(&dir.join(".icloud-vault/versions")).len(), 1);
    // Thirty days on (as far as the catalog knows).
    let db = rusqlite::Connection::open(&h.catalog_path).unwrap();
    db.execute(
        "UPDATE drive_files SET purge_after = 1 WHERE superseded_at IS NOT NULL",
        [],
    )
    .unwrap();
    drop(db);
    let f = h.sync(SyncMode::Auto).files.unwrap();
    assert_eq!(f.vault.versions_removed, 1, "{f:?}");
    assert!(walk(&dir.join(".icloud-vault/versions")).is_empty());
    assert_eq!(
        std::fs::read(dir.join("Documents/Notes.txt")).unwrap(),
        b"changed\n"
    );
}

#[test]
fn a_download_cut_short_resumes_in_a_later_sync() {
    let h = Harness::new();
    let documents = h
        .fake
        .drive_folder("FOLDER::com.apple.CloudDocs::root", "Big");
    let content: Vec<u8> = (0..300_000u32).map(|i| (i % 251) as u8).collect();
    let big = h
        .fake
        .drive_file(&documents, "big", Some("bin"), content.clone());
    let key = h.fake.drive_node(&big).unwrap().file.unwrap();
    h.fake.fail_file(&key, Fault::Truncate(100_000));
    let dir = enable(&h);
    let f = h.sync(SyncMode::Auto).files.unwrap();
    assert_eq!(f.downloads.failed, 1, "{f:?}");
    assert!(!dir.join("Big/big.bin").exists());
    let partial = walk(&dir.join(".icloud-vault/partial"));
    assert_eq!(partial.len(), 1, "kept for later");
    // The next run (after the retry waits are lifted) goes on from there.
    h.fake.clear_file_faults();
    h.catalog()
        .writer()
        .unwrap()
        .retry_failed_drive_files(h.account)
        .unwrap();
    let before = h
        .fake
        .counters
        .bytes
        .load(std::sync::atomic::Ordering::Relaxed);
    let f = h.sync(SyncMode::Auto).files.unwrap();
    let sent = h
        .fake
        .counters
        .bytes
        .load(std::sync::atomic::Ordering::Relaxed)
        - before;
    assert_eq!(
        (f.downloads.downloaded, f.downloads.resumed),
        (1, 1),
        "{f:?}"
    );
    assert!(sent < 300_000, "only the rest was sent: {sent}");
    assert_eq!(std::fs::read(dir.join("Big/big.bin")).unwrap(), content);
}
