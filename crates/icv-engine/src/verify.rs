//! Checks written files against what the catalog recorded: present, of
//! the recorded size and (unless quick) the recorded SHA-256. A file that
//! fails is queued for download again. Only reading a file in full confirms
//! it: a quick check that finds a file of the recorded size records
//! nothing about it.
//!
//! The files to check are read on a read connection; no transaction is
//! open while a file is read and hashed. Each verdict is written on its
//! own, and only if the file's row is still as it was read: a file written
//! again, moved or removed meanwhile keeps what that recorded.

use std::collections::HashMap;
use std::path::PathBuf;

use icv_catalog::{
    Account, AccountId, CheckFile, CheckProblem, CheckRecorded, Destination, FileId, FileState,
};
use serde::Serialize;

use crate::Engine;
use crate::download::hash_file;
use crate::error::{EngineError, Result};
use crate::fsx;
use crate::hooks::{self, HookPoint};
use crate::progress::Cancel;

/// What a check found.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct VerifyReport {
    pub checked: u64,
    pub ok: u64,
    pub missing: u64,
    pub wrong_size: u64,
    pub wrong_hash: u64,
    /// Files with no recorded hash (only the size was checked).
    pub unhashed: u64,
    /// Files a quick check found of the recorded size, without reading
    /// them: nothing is recorded about them (neither a confirmation nor a
    /// problem), since their size alone does not show their content is as
    /// written.
    pub size_matched: u64,
    /// Files that could not be read (the error was not "not found").
    pub unreadable: u64,
    pub requeued: u64,
    /// Damaged or missing files of items no longer in iCloud: they cannot
    /// be downloaded again.
    pub unrecoverable: u64,
    /// Files that changed while they were checked (written again, moved,
    /// removed): their verdict was not recorded.
    pub changed: u64,
    /// Copies found as written, but older than iCloud's version of their
    /// file, of files an earlier check found a problem with: not put back,
    /// so that the newer version is downloaded (or, no longer in iCloud,
    /// stays lost). Nothing is recorded.
    pub outdated: u64,
}

/// What checking the files that cannot be retrieved from iCloud again
/// found ([`Engine::recheck_unrecoverable`]).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct RecheckReport {
    /// `ok`: confirmed (they leave the list); `requeued`: in iCloud again
    /// and queued for download; `unrecoverable`: still missing or damaged.
    pub report: VerifyReport,
    /// Files of the list not checked this time (over the limits, or the
    /// check was stopped).
    pub remaining: usize,
}

impl Engine {
    /// Checks the written files of one account, or of all. With `quick`,
    /// only their sizes, except those an earlier check found a problem
    /// with, which are read in full: a size that matches is counted
    /// ([`VerifyReport::size_matched`]) and not recorded, so it neither
    /// confirms a file nor makes it recently checked.
    pub async fn verify(&self, account: Option<AccountId>, quick: bool) -> Result<VerifyReport> {
        let inner = &self.inner;
        let mut report = VerifyReport::default();
        let mut roots: HashMap<AccountId, Option<Account>> = HashMap::new();
        let mut after: Option<FileId> = None;
        // An account whose folders are moving (or stopped half way) is left
        // alone: its files are not where the catalog says yet.
        let moving = inner.db(|c| c.reader()?.accounts_moving_folders()).await?;
        for a in &moving {
            tracing::warn!(account = a.get(), "not verified: its folders are moving");
        }
        loop {
            let files = inner
                .db(move |c| c.reader()?.files_to_check(account, after, 500))
                .await?;
            let Some(last) = files.last() else {
                break;
            };
            after = Some(last.file);
            for f in files {
                if moving.contains(&f.account) {
                    continue;
                }
                let Some(root) = self.root_of(&f, &mut roots).await? else {
                    continue;
                };
                self.check_file(&f, &root, quick, &mut report).await?;
            }
        }
        Ok(report)
    }

    /// Checks again, in full, the account's backup files last confirmed
    /// before `verified_before`, least recently confirmed first, up to
    /// `max_files` files and about `max_bytes` bytes (the first file
    /// always, unless `max_bytes` is 0; see
    /// [`icv_catalog::Reader::stale_backup_files`]). A sync does this, so
    /// that what the vault holds is confirmed now and then (freeing iCloud
    /// space needs a recent confirmation). Nothing is checked while the
    /// account's folders are moving.
    pub async fn recheck_stale(
        &self,
        account: AccountId,
        verified_before: i64,
        max_files: usize,
        max_bytes: u64,
    ) -> Result<VerifyReport> {
        let mut report = VerifyReport::default();
        if max_files == 0 {
            return Ok(report);
        }
        // The account, whether its folders are moving and its files, as of
        // one moment.
        let found = self
            .inner
            .db(move |c| {
                c.reader()?.consistent(|r| {
                    if r.accounts_moving_folders()?.contains(&account) {
                        return Ok(None);
                    }
                    let acct = r.account(account)?;
                    let files =
                        r.stale_backup_files(account, verified_before, max_files, max_bytes)?;
                    Ok(Some((acct, files)))
                })
            })
            .await?;
        let Some((acct, files)) = found else {
            tracing::info!(
                account = account.get(),
                "not checked again: its folders are moving"
            );
            return Ok(report);
        };
        let mut roots: HashMap<AccountId, Option<Account>> = HashMap::from([(account, acct)]);
        for f in files {
            let Some(root) = self.root_of(&f, &mut roots).await? else {
                continue;
            };
            self.check_file(&f, &root, false, &mut report).await?;
        }
        Ok(report)
    }

    /// Checks again, now, the account's files that cannot be retrieved
    /// from iCloud (a check found them missing or damaged and their item is
    /// no longer there; see [`icv_catalog::Reader::unrecoverable_to_check`]),
    /// the longest known first, up to `max_files` files and about
    /// `max_bytes` bytes. One that matches again (put back from a backup of
    /// the NAS) is confirmed, whatever became of it since, unless iCloud's
    /// version of it changed after the copy was written (the newer one is
    /// lost, and the copy does not stand in for it: counted `outdated`);
    /// one whose item is in iCloud again is queued for download. Refused
    /// while other work on the account runs ([`EngineError::Busy`]) or its
    /// folders are moving ([`EngineError::FolderMoving`]); a sync does not
    /// start meanwhile.
    pub async fn recheck_unrecoverable(
        &self,
        account: AccountId,
        max_files: usize,
        max_bytes: u64,
    ) -> Result<RecheckReport> {
        let cancel = Cancel::default();
        let _active = self.activate(account, cancel.clone())?;
        let found = self
            .inner
            .db(move |c| {
                c.reader()?.consistent(|r| {
                    if r.accounts_moving_folders()?.contains(&account) {
                        return Ok(None);
                    }
                    let acct = r.account(account)?;
                    let (files, total) = r.unrecoverable_to_check(account, max_files, max_bytes)?;
                    Ok(Some((acct, files, total)))
                })
            })
            .await?;
        let Some((acct, files, total)) = found else {
            return Err(EngineError::FolderMoving);
        };
        let mut out = RecheckReport {
            remaining: total.saturating_sub(files.len()),
            ..RecheckReport::default()
        };
        let mut roots: HashMap<AccountId, Option<Account>> = HashMap::from([(account, acct)]);
        for (n, f) in files.iter().enumerate() {
            if cancel.is_cancelled() {
                out.remaining += files.len() - n;
                break;
            }
            let Some(root) = self.root_of(f, &mut roots).await? else {
                out.remaining += 1;
                continue;
            };
            self.check_file(f, &root, false, &mut out.report).await?;
        }
        Ok(out)
    }

    /// The folder of a file's destination; `None` when it cannot be found
    /// (see [`Inner::library_root`]).
    async fn root_of(
        &self,
        f: &CheckFile,
        accounts: &mut HashMap<AccountId, Option<Account>>,
    ) -> Result<Option<PathBuf>> {
        if f.destination == Destination::Cache {
            return Ok(Some(self.inner.config.cache_dir.clone()));
        }
        let acct = match accounts.get(&f.account) {
            Some(a) => a.clone(),
            None => {
                let a = f.account;
                let acct = self.inner.db(move |c| c.reader()?.account(a)).await?;
                accounts.insert(a, acct.clone());
                acct
            }
        };
        Ok(acct.and_then(|a| self.inner.library_root(&a, f.destination)))
    }

    /// Checks one written file and records the verdict, unless the file
    /// changed meanwhile.
    async fn check_file(
        &self,
        f: &CheckFile,
        root: &std::path::Path,
        quick: bool,
        report: &mut VerifyReport,
    ) -> Result<()> {
        let inner = &self.inner;
        report.checked += 1;
        let expected_size = f.size.and_then(|s| u64::try_from(s).ok());
        let expected_hash = f.sha256.clone();
        let path = fsx::check_no_links(root, &f.local_path);
        let verdict: Verdict = match path {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                Verdict::Problem(CheckProblem::Missing)
            }
            // A link on the way, or no clear answer: not touched.
            Err(_) => Verdict::Unreadable,
            Ok(path) => {
                let len = fsx::metadata(&path).map(|m| m.len());
                match len {
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                        Verdict::Problem(CheckProblem::Missing)
                    }
                    Err(_) => Verdict::Unreadable,
                    Ok(l) if expected_size.is_some_and(|s| s != l) => {
                        Verdict::Problem(CheckProblem::Size)
                    }
                    // A file a check found a problem with is read in
                    // full, quick or not: its size alone does not show it
                    // is as written again.
                    Ok(_) if quick && f.problem.is_none() => Verdict::SizeMatched,
                    Ok(_) => match &expected_hash {
                        None => {
                            report.unhashed += 1;
                            Verdict::Ok
                        }
                        Some(h) => {
                            let h = h.clone();
                            let hashed =
                                tokio::task::spawn_blocking(move || hash_file(&path, None)).await?;
                            match hashed {
                                Ok((_, d, _)) if d == h => Verdict::Ok,
                                Ok(_) => Verdict::Problem(CheckProblem::Hash),
                                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                                    Verdict::Problem(CheckProblem::Missing)
                                }
                                Err(_) => Verdict::Unreadable,
                            }
                        }
                    },
                }
            }
        };
        let file = f.file;
        let problem = match verdict {
            Verdict::SizeMatched => {
                // Not a confirmation: nothing is recorded, so the time it
                // was last confirmed (what the backup health and freeing
                // iCloud space go by) stays as it was.
                report.size_matched += 1;
                return Ok(());
            }
            Verdict::Unreadable => {
                // No clear answer: nothing is recorded.
                report.unreadable += 1;
                tracing::warn!(file = file.get(), "a written file cannot be read");
                return Ok(());
            }
            Verdict::Ok => None,
            Verdict::Problem(p) => Some(p),
        };
        if problem.is_none() && !matches!(f.state, FileState::Downloaded | FileState::Verified) {
            if f.problem.is_none() {
                // A copy kept while the file is downloaded again (iCloud has
                // a new one): intact, but nothing to confirm.
                report.ok += 1;
                return Ok(());
            }
            if f.outdated {
                // As written, but iCloud's version changed since: the newer
                // one is what the vault wants (or lost), not this copy.
                report.outdated += 1;
                return Ok(());
            }
        }
        hooks::reach(&inner.config.hooks, HookPoint::Checked { file: file.get() }).await;
        let now = icv_catalog::time::now_ms();
        let read = f.clone();
        let recorded = inner
            .db(move |c| c.writer()?.record_check(&read, problem, now))
            .await?;
        match (problem, recorded) {
            (_, CheckRecorded::Changed) => {
                report.changed += 1;
                tracing::debug!(
                    file = file.get(),
                    "a file changed while it was checked; the verdict is dropped"
                );
            }
            (None, _) => report.ok += 1,
            (Some(why), recorded) => {
                match why {
                    CheckProblem::Missing => report.missing += 1,
                    CheckProblem::Size => report.wrong_size += 1,
                    CheckProblem::Hash => report.wrong_hash += 1,
                }
                tracing::warn!(
                    file = file.get(),
                    problem = why.as_str(),
                    "a written file does not match"
                );
                if recorded == CheckRecorded::Queued {
                    report.requeued += 1;
                } else {
                    report.unrecoverable += 1;
                }
            }
        }
        Ok(())
    }
}

/// What reading a file found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Verdict {
    Ok,
    /// Of the recorded size, not read (a quick check).
    SizeMatched,
    Problem(CheckProblem),
    /// No clear answer (a link on the way, an error other than "not
    /// found").
    Unreadable,
}
