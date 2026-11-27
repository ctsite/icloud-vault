//! Where backups may go: the allowed roots (an administrator's setting,
//! inside the container's backup mounts) and the checks of a backup folder.
//!
//! Paths are checked as text first (absolute, no `.` or `..`, strictly
//! inside a root) and then on disk: every part that exists, from the root
//! down, must be a real folder, not a symbolic link, so a link placed in a
//! backup folder cannot lead a backup elsewhere. The engine checks the
//! same again when it creates folders.

use std::path::{Component, Path, PathBuf};

use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::error::ApiError;
use crate::messages::{self as m, Message};

/// The setting with the allowed roots (a list of absolute paths).
pub const SETTING: &str = "backup_roots";

/// Longest path accepted.
const MAX_PATH: usize = 1024;

/// Why a path is not accepted: a code and its message.
#[derive(Debug, Clone, PartialEq)]
pub struct Refusal {
    pub code: &'static str,
    pub message: Message,
}

impl Refusal {
    fn new(code: &'static str, key: m::Key) -> Self {
        Self {
            code,
            message: Message::new(key),
        }
    }

    fn arg(mut self, name: &str, v: impl Into<serde_json::Value>) -> Self {
        self.message = self.message.arg(name, v);
        self
    }

    /// As `422 validation.failed` on `field`.
    pub fn on(self, field: &str) -> ApiError {
        ApiError::new(http::StatusCode::UNPROCESSABLE_ENTITY, "validation.failed").field_message(
            field,
            self.code,
            self.message,
        )
    }
}

/// A path as typed, checked as text: absolute, without `.`/`..`, control
/// characters or a trailing separator's empty parts.
pub fn lexical(path: &str) -> Result<PathBuf, Refusal> {
    let invalid = || Refusal::new("backup.path_invalid", m::BACKUP_PATH_INVALID);
    if path.is_empty() || path.len() > MAX_PATH || path.chars().any(char::is_control) {
        return Err(invalid());
    }
    let p = Path::new(path);
    if !p.is_absolute() || path.contains("//") || path.contains('\\') {
        return Err(invalid());
    }
    if path.split('/').any(|seg| seg == "." || seg == "..")
        || p.components()
            .any(|c| matches!(c, Component::ParentDir | Component::CurDir))
    {
        return Err(invalid());
    }
    let trimmed = path.trim_end_matches('/');
    Ok(PathBuf::from(if trimmed.is_empty() {
        "/"
    } else {
        trimmed
    }))
}

/// Errors unless every existing part of `path` below `root` (and `root`
/// itself) is a real folder.
fn no_links_below(root: &Path, path: &Path) -> Result<(), Refusal> {
    let mut here = PathBuf::new();
    for c in path.components() {
        here.push(c);
        if !here.starts_with(root) && here != root {
            continue;
        }
        match std::fs::symlink_metadata(&here) {
            Ok(meta) if meta.file_type().is_symlink() => {
                return Err(Refusal::new("backup.symlink", m::BACKUP_SYMLINK)
                    .arg("path", here.display().to_string()));
            }
            Ok(meta) if !meta.is_dir() => {
                return Err(Refusal::new("backup.not_a_folder", m::BACKUP_NOT_A_FOLDER)
                    .arg("path", here.display().to_string()));
            }
            Ok(_) => {}
            // What does not exist yet is made by the engine, folder by
            // folder, refusing links.
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(_) => {
                return Err(Refusal::new("backup.unreadable", m::BACKUP_UNREADABLE)
                    .arg("path", here.display().to_string()));
            }
        }
    }
    Ok(())
}

/// Checks a root an administrator wants to allow: an existing real
/// folder, and inside one of the backup mounts (`ceiling`) when the
/// container names any.
pub fn check_root(path: &str, ceiling: &[PathBuf]) -> Result<PathBuf, Refusal> {
    let p = lexical(path)?;
    if p == Path::new("/") {
        return Err(Refusal::new("backup.path_invalid", m::BACKUP_PATH_INVALID));
    }
    if !ceiling.is_empty() && !ceiling.iter().any(|c| p.starts_with(c)) {
        return Err(
            Refusal::new("backup.outside_mounts", m::BACKUP_OUTSIDE_MOUNTS).arg(
                "roots",
                ceiling
                    .iter()
                    .map(|c| c.display().to_string())
                    .collect::<Vec<_>>()
                    .join(", "),
            ),
        );
    }
    // Below a mount every part must be a real folder; without mounts, the
    // root itself.
    let start = ceiling
        .iter()
        .find(|c| p.starts_with(c))
        .cloned()
        .unwrap_or_else(|| p.clone());
    no_links_below(&start, &p)?;
    match std::fs::metadata(&p) {
        Ok(m) if m.is_dir() => Ok(p),
        _ => Err(Refusal::new("backup.root_missing", m::BACKUP_ROOT_MISSING)
            .arg("path", p.display().to_string())),
    }
}

/// Checks a backup folder against the allowed roots; returns it as it
/// will be stored.
pub fn check_folder(path: &str, roots: &[PathBuf]) -> Result<PathBuf, Refusal> {
    if roots.is_empty() {
        return Err(Refusal::new("backup.no_roots", m::BACKUP_NO_ROOTS));
    }
    let p = lexical(path)?;
    let Some(root) = roots.iter().find(|r| p.starts_with(r) && p != **r) else {
        return Err(
            Refusal::new("backup.outside_roots", m::BACKUP_OUTSIDE_ROOTS).arg(
                "roots",
                roots
                    .iter()
                    .map(|r| r.display().to_string())
                    .collect::<Vec<_>>()
                    .join(", "),
            ),
        );
    };
    no_links_below(root, &p)?;
    // The root itself must still be where it was said to be.
    match std::fs::symlink_metadata(root) {
        Ok(m) if m.is_dir() => {}
        _ => {
            return Err(Refusal::new("backup.root_missing", m::BACKUP_ROOT_MISSING)
                .arg("path", root.display().to_string()));
        }
    }
    Ok(p)
}

/// The roots in effect: the setting, or the backup mounts when it was
/// never set.
pub fn effective(stored: Option<Vec<String>>, ceiling: &[PathBuf]) -> Vec<PathBuf> {
    match stored {
        Some(list) => list.into_iter().map(PathBuf::from).collect(),
        None => ceiling.to_vec(),
    }
}

/// Hands the allowed roots to the engine, which checks every backup
/// folder against them before a sync.
pub fn share_with_engine(state: &crate::state::AppState, roots: &[String]) {
    *state
        .engine()
        .config()
        .added_roots
        .write()
        .unwrap_or_else(std::sync::PoisonError::into_inner) =
        roots.iter().map(PathBuf::from).collect();
}

/// Free bytes on the disk holding `path` (or its nearest existing parent).
pub fn free_bytes(path: &Path) -> Option<u64> {
    disk_bytes(path).map(|(_, free)| free)
}

/// The size of the disk holding `path` (or its nearest existing parent)
/// and its free bytes.
pub fn disk_bytes(path: &Path) -> Option<(u64, u64)> {
    let mut p = path.to_path_buf();
    loop {
        if p.exists() {
            break;
        }
        if !p.pop() {
            return None;
        }
    }
    #[cfg(unix)]
    {
        let s = rustix::fs::statvfs(&p).ok()?;
        Some((
            s.f_blocks.saturating_mul(s.f_frsize),
            s.f_bavail.saturating_mul(s.f_frsize),
        ))
    }
    #[cfg(not(unix))]
    {
        let _ = p;
        None
    }
}

/// An allowed root, as administrators see it.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct RootView {
    pub path: String,
    pub exists: bool,
    pub free_bytes: Option<u64>,
}

pub fn root_view(p: &Path) -> RootView {
    RootView {
        path: p.display().to_string(),
        exists: p.is_dir(),
        free_bytes: free_bytes(p),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_are_checked_as_text() {
        for bad in [
            "",
            "relative/path",
            "/icloud/../etc",
            "/icloud/./x",
            "/icloud//x",
            "/icloud/\u{7}",
            "C:\\photos",
        ] {
            assert!(lexical(bad).is_err(), "{bad:?}");
        }
        assert_eq!(
            lexical("/icloud/ann/").unwrap(),
            PathBuf::from("/icloud/ann")
        );
    }

    #[test]
    fn folders_stay_inside_their_roots_and_off_links() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("photos");
        std::fs::create_dir_all(root.join("ann")).unwrap();
        let outside = dir.path().join("elsewhere");
        std::fs::create_dir_all(&outside).unwrap();
        let roots = vec![root.clone()];
        let ok = format!("{}/bob/new", root.display());
        assert_eq!(check_folder(&ok, &roots).unwrap(), PathBuf::from(&ok));
        assert_eq!(
            check_folder(&root.display().to_string(), &roots)
                .unwrap_err()
                .code,
            "backup.outside_roots"
        );
        let escape = format!("{}/../elsewhere/x", root.display());
        assert_eq!(
            check_folder(&escape, &roots).unwrap_err().code,
            "backup.path_invalid"
        );
        assert_eq!(
            check_folder(&format!("{}/x", outside.display()), &roots)
                .unwrap_err()
                .code,
            "backup.outside_roots"
        );
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(&outside, root.join("link")).unwrap();
            let via = format!("{}/link/x", root.display());
            assert_eq!(
                check_folder(&via, &roots).unwrap_err().code,
                "backup.symlink"
            );
            assert_eq!(
                check_root(&format!("{}/link", root.display()), &roots)
                    .unwrap_err()
                    .code,
                "backup.symlink"
            );
        }
        std::fs::write(root.join("file"), b"x").unwrap();
        assert_eq!(
            check_folder(&format!("{}/file/x", root.display()), &roots)
                .unwrap_err()
                .code,
            "backup.not_a_folder"
        );
        assert_eq!(check_folder(&ok, &[]).unwrap_err().code, "backup.no_roots");
        // Roots must exist and stay inside the mounts.
        assert!(check_root(&root.display().to_string(), &[]).is_ok());
        assert_eq!(
            check_root(&outside.display().to_string(), &roots)
                .unwrap_err()
                .code,
            "backup.outside_mounts"
        );
        assert_eq!(
            check_root(&format!("{}/missing", root.display()), &roots)
                .unwrap_err()
                .code,
            "backup.root_missing"
        );
        assert!(free_bytes(&root.join("not-yet")).is_some_and(|b| b > 0));
    }
}
