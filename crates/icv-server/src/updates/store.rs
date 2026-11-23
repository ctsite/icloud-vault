//! What the update check knows, kept in `<data>/updates.json`: the
//! releases last seen (with GitHub's ETags), when the last check ran and
//! whether it failed, and the administrators' choices ("skip this version",
//! "remind me later").
//!
//! A file rather than the catalog: every check would otherwise add an entry
//! to the audit log, and the file stays readable by any later version.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::release::KnownRelease;

pub const FILE_NAME: &str = "updates.json";

/// The releases of one repository as last seen.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Feed {
    pub etag: Option<String>,
    pub releases: Vec<KnownRelease>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Stored {
    pub format: u32,
    /// The last check that reached GitHub (ms).
    pub last_checked_at: Option<i64>,
    /// The last check, successful or not (ms).
    pub last_attempt_at: Option<i64>,
    /// The last check failed.
    pub check_failed: bool,
    /// GitHub asked not to ask again before this (ms).
    pub rate_limited_until: Option<i64>,
    pub service: Feed,
    pub package: Feed,
    pub skipped_version: Option<String>,
    /// "Remind me later": no reminders before this (ms).
    pub remind_after: Option<i64>,
    /// Versions the administrators were notified of.
    pub notified: Vec<String>,
}

pub struct Store {
    path: PathBuf,
}

impl Store {
    pub fn new(data_dir: &Path) -> Self {
        Self {
            path: data_dir.join(FILE_NAME),
        }
    }

    /// What is stored; the defaults when nothing (or nothing readable) is.
    pub fn load(&self) -> Stored {
        std::fs::read(&self.path)
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    }

    pub fn save(&self, s: &Stored) -> std::io::Result<()> {
        let mut s = s.clone();
        s.format = 1;
        let text = serde_json::to_vec_pretty(&s).map_err(std::io::Error::other)?;
        write_atomic(&self.path, &text)
    }
}

/// Writes `bytes` to `path` through a temporary file in the same folder.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let dir = path.parent().unwrap_or_else(|| Path::new("."));
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let tmp = dir.join(format!(".{name}.{}.tmp", std::process::id()));
    std::fs::write(&tmp, bytes)?;
    match std::fs::rename(&tmp, path) {
        Ok(()) => Ok(()),
        Err(e) => {
            let _ = std::fs::remove_file(&tmp);
            Err(e)
        }
    }
}
