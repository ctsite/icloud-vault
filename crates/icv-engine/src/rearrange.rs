//! Moves an account's backup files to where the current layout template
//! puts them. Renames within the backup folder, never replacing another
//! file; the catalog follows each move. A move that a kill interrupted
//! (file moved, catalog not yet) is finished by the next run.
//!
//! A sync also moves the files that were placed without a date (an
//! original downloaded before its item was known) once the date is known
//! ([`Engine::date_undated_files`]): to the folder of `Undated`, or under
//! 1970-01-01 where versions before 0.1.2 put them.

use std::path::{Path, PathBuf};

use icv_catalog::{AccountId, Destination, FileId, LocalFile, MediaKind};
use serde::Serialize;

use crate::Engine;
use crate::config::AccountSettings;
use crate::download::hash_file;
use crate::error::{EngineError, Result};
use crate::fsx::{self, Placed};
use crate::layout::{FileFacts, Template, collision_name, fold};

/// What a re-arrangement did (or would do, in a dry run).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct RearrangeReport {
    pub checked: u64,
    pub unchanged: u64,
    pub moved: u64,
    pub missing: u64,
    pub failed: u64,
}

/// Collision names tried for one file.
const NAMES: u32 = 50;

fn facts<'a>(f: &'a LocalFile, account: &'a str, item: &'a str) -> FileFacts<'a> {
    FileFacts {
        local_ms: f.local_ms,
        filename: f.filename.as_deref(),
        kind: f.kind,
        uti: f.uti.as_deref(),
        album: f.album.as_deref(),
        account,
        media: f.media_kind,
        live: f.live,
        item,
    }
}

/// Whether a master's file lies where it was put without a date: by this
/// version (in `Undated`) or by an earlier one (under 1970-01-01), with
/// the facts known then (no item: no album, no kind) and the name it got
/// on a collision.
fn placed_undated(template: &Template, f: &LocalFile, account: &str) -> bool {
    let Some(master) = f.owner_record.as_deref().filter(|_| f.of_master) else {
        return false;
    };
    let then = FileFacts {
        local_ms: None,
        filename: f.filename.as_deref(),
        kind: f.kind,
        uti: f.uti.as_deref(),
        album: None,
        account,
        media: MediaKind::Unknown,
        live: false,
        item: master,
    };
    let here = fold(&f.local_path);
    [template.render(&then), template.render_epoch(&then)]
        .iter()
        .any(|place| {
            fold(place) == here
                || (0..NAMES).any(|n| fold(&collision_name(place, master, n)) == here)
        })
}

impl Engine {
    /// Re-arranges an account's backup folder to its current template.
    pub async fn rearrange(&self, account: AccountId, dry_run: bool) -> Result<RearrangeReport> {
        let _active = self.activate(account, Default::default())?;
        let inner = &self.inner;
        let acct = inner
            .db(move |c| c.reader()?.account(account))
            .await?
            .ok_or_else(|| EngineError::Invalid("no such account".into()))?;
        let settings = AccountSettings::of(&acct)?;
        let root = Path::new(&acct.backup_dir).to_path_buf();
        let mut report = RearrangeReport::default();
        let mut after: Option<FileId> = None;
        loop {
            let files = inner
                .db(move |c| {
                    c.writer()?
                        .local_files(Some(account), Some(Destination::Backup), after, 500)
                })
                .await?;
            let Some(last) = files.last() else {
                break;
            };
            after = Some(last.file);
            for f in files {
                report.checked += 1;
                let item = f.asset_record.clone().unwrap_or_default();
                let target = settings
                    .template
                    .render(&facts(&f, &acct.display_name, &item));
                if fold(&target) == fold(&f.local_path) {
                    report.unchanged += 1;
                    continue;
                }
                let Ok(from) = fsx::check_no_links(&root, &f.local_path) else {
                    report.missing += 1;
                    continue;
                };
                let exists = match fsx::exists(&from) {
                    Ok(x) => x,
                    Err(e) => {
                        tracing::warn!(file = f.file.get(), error = %e, "cannot look up a file");
                        report.failed += 1;
                        continue;
                    }
                };
                if dry_run {
                    if exists {
                        report.moved += 1;
                    } else {
                        report.missing += 1;
                    }
                    continue;
                }
                match self
                    .move_within(account, &root, &f, &from, exists, &target, &item)
                    .await?
                {
                    Some(new_path) => {
                        let file = f.file;
                        let now = icv_catalog::time::now_ms();
                        inner
                            .db(move |c| c.writer()?.move_local_file(file, &new_path, now))
                            .await?;
                        if let Some(dir) = from.parent() {
                            fsx::prune_empty_dirs(&root, dir);
                        }
                        report.moved += 1;
                    }
                    None if !exists => report.missing += 1,
                    None => report.failed += 1,
                }
            }
        }
        Ok(report)
    }

    /// Moves the account's files that were placed without a date and whose
    /// item now has one to their dated place (part of a sync, which holds
    /// the account). A file whose item's media work runs just then is left
    /// for the next sync.
    pub(crate) async fn date_undated_files(
        &self,
        acct: &icv_catalog::Account,
        settings: &AccountSettings,
    ) -> Result<RearrangeReport> {
        let inner = &self.inner;
        let account = acct.id;
        let template = settings.template.clone();
        let marks = template.undated_marks();
        let mut report = RearrangeReport::default();
        if marks.is_empty() {
            return Ok(report);
        }
        let root = Path::new(&acct.backup_dir).to_path_buf();
        let mut after: Option<FileId> = None;
        loop {
            let m = marks.clone();
            let files = inner
                .db(move |c| {
                    c.writer()?
                        .local_master_files_marked(account, &m, after, 500)
                })
                .await?;
            let Some(last) = files.last() else {
                break;
            };
            after = Some(last.file);
            for f in files {
                if f.local_ms.is_none() || !placed_undated(&template, &f, &acct.display_name) {
                    continue;
                }
                report.checked += 1;
                let item = f.asset_record.clone().unwrap_or_default();
                let target = template.render(&facts(&f, &acct.display_name, &item));
                if fold(&target) == fold(&f.local_path) {
                    report.unchanged += 1;
                    continue;
                }
                let Ok(from) = fsx::check_no_links(&root, &f.local_path) else {
                    report.missing += 1;
                    continue;
                };
                let exists = match fsx::exists(&from) {
                    Ok(x) => x,
                    Err(e) => {
                        tracing::warn!(file = f.file.get(), error = %e, "cannot look up a file");
                        report.failed += 1;
                        continue;
                    }
                };
                // Media jobs name their input by its path.
                let file = f.file;
                if !inner
                    .db(move |c| c.writer()?.prepare_file_move(file))
                    .await?
                {
                    report.failed += 1;
                    continue;
                }
                match self
                    .move_within(account, &root, &f, &from, exists, &target, &item)
                    .await?
                {
                    Some(new_path) => {
                        let now = icv_catalog::time::now_ms();
                        inner
                            .db(move |c| c.writer()?.relocate_file(file, &new_path, now))
                            .await?;
                        if let Some(dir) = from.parent() {
                            fsx::prune_empty_dirs(&root, dir);
                        }
                        report.moved += 1;
                    }
                    None if !exists => report.missing += 1,
                    None => report.failed += 1,
                }
            }
        }
        if report.moved + report.failed + report.missing > 0 {
            tracing::info!(
                account = account.get(),
                moved = report.moved,
                missing = report.missing,
                failed = report.failed,
                "files placed without a date moved to their dated folders"
            );
        }
        Ok(report)
    }

    /// Moves `f` (at `from`, unless `exists` is false) to `target` or a
    /// collision name of it, never over another file; returns the path it
    /// now has. A file already moved by a run killed before recording it
    /// is recognised by its size and hash.
    #[allow(clippy::too_many_arguments)]
    async fn move_within(
        &self,
        account: AccountId,
        root: &Path,
        f: &LocalFile,
        from: &Path,
        exists: bool,
        target: &str,
        item: &str,
    ) -> Result<Option<String>> {
        let inner = &self.inner;
        for n in 0..NAMES {
            let candidate = if n == 0 {
                target.to_owned()
            } else {
                collision_name(target, item, n - 1)
            };
            let (file, c2) = (f.file, candidate.clone());
            if inner
                .db(move |c| {
                    c.writer()?
                        .path_in_use(account, Destination::Backup, &c2, file)
                })
                .await?
            {
                continue;
            }
            let Ok(to) = fsx::join_relative(root, &candidate) else {
                continue;
            };
            if !exists {
                // Moved by a run that was killed before recording it.
                let same = hash_file(&to, None)
                    .map(|(s, d, _)| {
                        Some(i64::try_from(s).unwrap_or(-1)) == f.size
                            && f.sha256.as_deref() == Some(d.as_slice())
                    })
                    .unwrap_or(false);
                return Ok(same.then_some(candidate));
            }
            let parent: PathBuf = Path::new(&candidate)
                .parent()
                .map(Path::to_path_buf)
                .unwrap_or_default();
            if fsx::ensure_dir(root, &parent).is_err() {
                return Ok(None);
            }
            match fsx::place(from, &to, false) {
                Ok(Placed::Done) => {
                    if inner.config.fsync
                        && let Some(d) = to.parent()
                    {
                        let _ = fsx::sync_dir(d);
                    }
                    return Ok(Some(candidate));
                }
                Ok(Placed::Exists) => continue,
                Err(_) => return Ok(None),
            }
        }
        Ok(None)
    }
}
