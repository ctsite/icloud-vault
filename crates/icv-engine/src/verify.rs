//! Checks written files against what the catalog recorded: present, of
//! the recorded size and (unless quick) the recorded SHA-256. A file that
//! fails is queued for download again.

use std::collections::HashMap;
use std::path::PathBuf;

use icv_catalog::{AccountId, Destination, FileId};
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
        let mut roots: HashMap<AccountId, PathBuf> = HashMap::new();
        let mut after: Option<FileId> = None;
        loop {
            let files = inner
                .db(move |c| c.writer()?.local_files(account, None, after, 500))
                .await?;
            let Some(last) = files.last() else {
                break;
            };
            after = Some(last.file);
            for f in files {
                let root = match f.destination {
                    Destination::Cache => inner.config.cache_dir.clone(),
                    Destination::Backup => {
                        if let Some(r) = roots.get(&f.account) {
                            r.clone()
                        } else {
                            let a = f.account;
                            let dir = inner
                                .db(move |c| c.reader()?.account(a))
                                .await?
                                .map(|x| PathBuf::from(x.backup_dir))
                                .unwrap_or_default();
                            roots.insert(a, dir.clone());
                            dir
                        }
                    }
                };
                report.checked += 1;
                let expected_size = f.size.and_then(|s| u64::try_from(s).ok());
                let expected_hash = f.sha256.clone();
                let path = fsx::check_no_links(&root, &f.local_path);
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
                                        tokio::task::spawn_blocking(move || hash_file(&path, None))
                                            .await?;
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
            }
        }
        Ok(report)
    }
}
