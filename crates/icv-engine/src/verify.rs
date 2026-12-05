//! Checks written files against what the catalog recorded: present, of
//! the recorded size and (unless quick) the recorded SHA-256. A file that
//! fails is queued for download again.

use std::collections::HashMap;
use std::path::PathBuf;

use icv_catalog::{Account, AccountId, Destination, FileId};
use serde::Serialize;

use crate::Engine;
use crate::download::hash_file;
use crate::error::Result;
use crate::fsx;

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
    /// Files that could not be read (the error was not "not found").
    pub unreadable: u64,
    pub requeued: u64,
    /// Damaged or missing files of items no longer in iCloud: they cannot
    /// be downloaded again.
    pub unrecoverable: u64,
}

impl Engine {
    /// Checks the written files of one account, or of all.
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
                .db(move |c| c.writer()?.local_files(account, None, after, 500))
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
    /// `max_files` files and about `max_bytes` bytes. A sync does this, so
    /// that what the vault holds is confirmed now and then (freeing iCloud
    /// space needs a recent confirmation).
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
        let files = self
            .inner
            .db(move |c| {
                c.writer()?
                    .stale_backup_files(account, verified_before, max_files)
            })
            .await?;
        let mut roots: HashMap<AccountId, Option<Account>> = HashMap::new();
        let mut bytes = 0u64;
        for f in files {
            if bytes >= max_bytes {
                break;
            }
            bytes += f.size.and_then(|s| u64::try_from(s).ok()).unwrap_or(0);
            let Some(root) = self.root_of(&f, &mut roots).await? else {
                continue;
            };
            self.check_file(&f, &root, false, &mut report).await?;
        }
        Ok(report)
    }

    /// The folder of a file's destination; `None` when it cannot be found
    /// (see [`Inner::library_root`]).
    async fn root_of(
        &self,
        f: &icv_catalog::LocalFile,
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

    /// Checks one written file and records the verdict.
    async fn check_file(
        &self,
        f: &icv_catalog::LocalFile,
        root: &std::path::Path,
        quick: bool,
        report: &mut VerifyReport,
    ) -> Result<()> {
        let inner = &self.inner;
        report.checked += 1;
        let expected_size = f.size.and_then(|s| u64::try_from(s).ok());
        let expected_hash = f.sha256.clone();
        let path = fsx::check_no_links(root, &f.local_path);
        let verdict: std::result::Result<(), &'static str> = match path {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Err("missing"),
            // A link on the way, or no clear answer: not touched.
            Err(_) => Err("unreadable"),
            Ok(path) => {
                let len = fsx::metadata(&path).map(|m| m.len());
                match len {
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => Err("missing"),
                    Err(_) => Err("unreadable"),
                    Ok(l) if expected_size.is_some_and(|s| s != l) => Err("size"),
                    Ok(_) if quick => Ok(()),
                    Ok(_) => match &expected_hash {
                        None => {
                            report.unhashed += 1;
                            Ok(())
                        }
                        Some(h) => {
                            let h = h.clone();
                            let hashed =
                                tokio::task::spawn_blocking(move || hash_file(&path, None)).await?;
                            match hashed {
                                Ok((_, d, _)) if d == h => Ok(()),
                                Ok(_) => Err("hash"),
                                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                                    Err("missing")
                                }
                                Err(_) => Err("unreadable"),
                            }
                        }
                    },
                }
            }
        };
        let file = f.file;
        let now = icv_catalog::time::now_ms();
        match verdict {
            Ok(()) => {
                report.ok += 1;
                inner
                    .db(move |c| c.writer()?.record_verification(file, true, None, now))
                    .await?;
            }
            Err("unreadable") => {
                report.unreadable += 1;
                tracing::warn!(file = file.get(), "a written file cannot be read");
            }
            Err(why) => {
                match why {
                    "missing" => report.missing += 1,
                    "size" => report.wrong_size += 1,
                    _ => report.wrong_hash += 1,
                }
                tracing::warn!(
                    file = file.get(),
                    problem = why,
                    "a written file does not match"
                );
                let msg = format!("verification: {why}");
                let queued = inner
                    .db(move |c| {
                        c.writer()?
                            .record_verification(file, false, Some(&msg), now)
                    })
                    .await?;
                if queued {
                    report.requeued += 1;
                } else {
                    report.unrecoverable += 1;
                }
            }
        }
        Ok(())
    }
}
