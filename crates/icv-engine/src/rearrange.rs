//! Moves an account's backup files to where the current layout template
//! puts them. Renames within the backup folder, never replacing another
//! file; the catalog follows each move. A move that a kill interrupted
//! (file moved, catalog not yet) is finished by the next run.

use std::path::Path;

use icv_catalog::{AccountId, Destination, FileId};
use serde::Serialize;

use crate::Engine;
use crate::config::AccountSettings;
use crate::download::hash_file;
use crate::error::{EngineError, Result};
use crate::fsx::{self, Placed};
use crate::layout::{FileFacts, collision_name, fold};

/// What a re-arrangement did (or would do, in a dry run).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct RearrangeReport {
    pub checked: u64,
    pub unchanged: u64,
    pub moved: u64,
    pub missing: u64,
    pub failed: u64,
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
                let target = settings.template.render(&FileFacts {
                    local_ms: f.local_ms,
                    filename: f.filename.as_deref(),
                    kind: f.kind,
                    uti: f.uti.as_deref(),
                    album: f.album.as_deref(),
                    account: &acct.display_name,
                    media: f.media_kind,
                    live: f.live,
                    item: &item,
                });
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
                let mut done = None;
                for n in 0..50u32 {
                    let candidate = if n == 0 {
                        target.clone()
                    } else {
                        collision_name(&target, &item, n - 1)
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
                    let Ok(to) = fsx::join_relative(&root, &candidate) else {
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
                        if same {
                            done = Some(candidate);
                        }
                        break;
                    }
                    let parent = Path::new(&candidate)
                        .parent()
                        .map(Path::to_path_buf)
                        .unwrap_or_default();
                    if fsx::ensure_dir(&root, &parent).is_err() {
                        break;
                    }
                    match fsx::place(&from, &to, false) {
                        Ok(Placed::Done) => {
                            if inner.config.fsync
                                && let Some(d) = to.parent()
                            {
                                let _ = fsx::sync_dir(d);
                            }
                            done = Some(candidate);
                            break;
                        }
                        Ok(Placed::Exists) => continue,
                        Err(_) => break,
                    }
                }
                match done {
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
}
