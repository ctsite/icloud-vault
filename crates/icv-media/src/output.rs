//! Writing derivatives: temporary files next to the final ones, content
//! hashes, atomic renames, and where in the cache they go.
//!
//! A tool writes into a hidden temporary file in the output directory
//! (`.<stem>-<random>.tmp.<ext>`; the tools choose the format from the
//! extension). Once it succeeded the file is synced, hashed (SHA-256) and
//! renamed to `<stem>-<first 16 hex digits of the hash>.<ext>` in the same
//! directory, so a reader never sees a partial file and the name changes
//! whenever the content does (the website puts it in URLs and lets browsers
//! cache them for good). The temporary file is removed on every other path:
//! failure, timeout, panic. [`sweep_temp_files`] removes the ones a crash of
//! the whole process left behind.

use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use sha2::{Digest, Sha256};

use crate::error::{Error, Result};

/// Twelve random hex digits.
pub(crate) fn random_suffix() -> String {
    let mut b = [0u8; 6];
    if getrandom::fill(&mut b).is_err() {
        // Not secret; only has to differ between concurrent writers.
        let t = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        b.copy_from_slice(&t.to_le_bytes()[..6]);
    }
    hex(&b)
}

pub(crate) fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// A temporary output file, removed when dropped unless persisted.
#[derive(Debug)]
pub struct TempOutput {
    dir: PathBuf,
    stem: String,
    ext: String,
    path: PathBuf,
    armed: bool,
}

/// A derivative file in its final place.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Persisted {
    pub path: PathBuf,
    pub file_name: String,
    pub size: u64,
    /// SHA-256 of the content, 64 hex digits.
    pub sha256: String,
}

impl TempOutput {
    /// A new temporary file name in `dir` (created if missing). `stem` and
    /// `ext` must be plain words; the file itself is created by the tool.
    pub fn new(dir: &Path, stem: &str, ext: &str) -> Result<Self> {
        if !dir.is_absolute() {
            return Err(Error::Invalid(format!(
                "output directory {} is not absolute",
                dir.display()
            )));
        }
        let plain = |s: &str| {
            !s.is_empty()
                && s.chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
        };
        if !plain(stem) || !plain(ext) {
            return Err(Error::Invalid(format!("bad output name {stem:?}.{ext:?}")));
        }
        fs::create_dir_all(dir).map_err(|e| Error::io(dir, e))?;
        let path = dir.join(format!(".{stem}-{}.tmp.{ext}", random_suffix()));
        Ok(Self {
            dir: dir.to_path_buf(),
            stem: stem.to_string(),
            ext: ext.to_string(),
            path,
            armed: true,
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Syncs, hashes and renames the written file to its final name. If a
    /// file with that name exists already it has the same content, and the
    /// temporary file is just removed.
    pub fn persist(mut self) -> Result<Persisted> {
        let path = self.path.clone();
        let file = File::open(&path).map_err(|e| Error::io(&path, e))?;
        file.sync_all().map_err(|e| Error::io(&path, e))?;
        let (size, sha256) = hash_file(&path)?;
        if size == 0 {
            return Err(Error::BadOutput {
                tool: "output".into(),
                detail: "the tool wrote an empty file".into(),
            });
        }
        let file_name = format!("{}-{}.{}", self.stem, &sha256[..16], self.ext);
        let target = self.dir.join(&file_name);
        if target.exists() {
            let _ = fs::remove_file(&path);
        } else {
            fs::rename(&path, &target).map_err(|e| Error::io(&target, e))?;
        }
        self.armed = false;
        Ok(Persisted {
            path: target,
            file_name,
            size,
            sha256,
        })
    }
}

impl Drop for TempOutput {
    fn drop(&mut self) {
        if self.armed {
            let _ = fs::remove_file(&self.path);
        }
    }
}

/// A symbolic link to an input, in the output directory, removed when
/// dropped: for inputs whose names a tool would misread.
#[derive(Debug)]
pub struct TempLink {
    path: PathBuf,
}

impl TempLink {
    /// A link to `target` (absolute) in `dir`, with `target`'s extension.
    #[cfg(unix)]
    pub fn new(dir: &Path, target: &Path) -> Result<Self> {
        fs::create_dir_all(dir).map_err(|e| Error::io(dir, e))?;
        let ext = target
            .extension()
            .and_then(|e| e.to_str())
            .filter(|e| !e.is_empty() && e.chars().all(|c| c.is_ascii_alphanumeric()))
            .unwrap_or("bin");
        let path = dir.join(format!(".in-{}.tmp.{ext}", random_suffix()));
        std::os::unix::fs::symlink(target, &path).map_err(|e| Error::io(&path, e))?;
        Ok(Self { path })
    }

    #[cfg(not(unix))]
    pub fn new(_dir: &Path, target: &Path) -> Result<Self> {
        Err(Error::Invalid(format!(
            "cannot link to {}",
            target.display()
        )))
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempLink {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}

/// Size and SHA-256 (hex) of a file.
pub fn hash_file(path: &Path) -> Result<(u64, String)> {
    let mut f = File::open(path).map_err(|e| Error::io(path, e))?;
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 256 * 1024];
    let mut size = 0u64;
    loop {
        let n = f.read(&mut buf).map_err(|e| Error::io(path, e))?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
        size += n as u64;
    }
    Ok((size, hex(&h.finalize())))
}

/// Whether a file name is one of this crate's temporary files.
pub fn is_temp_name(name: &str) -> bool {
    name.starts_with('.') && name.contains(".tmp.")
}

/// Removes temporary files older than `older_than` from `dir` and its
/// subdirectories (left by a process that died while a tool ran). Returns
/// how many were removed.
pub fn sweep_temp_files(dir: &Path, older_than: Duration) -> Result<usize> {
    let mut removed = 0;
    let mut stack = vec![dir.to_path_buf()];
    let now = SystemTime::now();
    while let Some(d) = stack.pop() {
        let entries = match fs::read_dir(&d) {
            Ok(e) => e,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(e) => return Err(Error::io(&d, e)),
        };
        for entry in entries.flatten() {
            let Ok(ft) = entry.file_type() else { continue };
            if ft.is_dir() {
                stack.push(entry.path());
                continue;
            }
            let name = entry.file_name();
            if !ft.is_file() || !is_temp_name(&name.to_string_lossy()) {
                continue;
            }
            let old = entry
                .metadata()
                .and_then(|m| m.modified())
                .ok()
                .and_then(|m| now.duration_since(m).ok())
                .is_some_and(|age| age >= older_than);
            if old && fs::remove_file(entry.path()).is_ok() {
                removed += 1;
            }
        }
    }
    Ok(removed)
}

/// Where derivatives go in the cache (`/cache` in the container):
/// `<root>/derivatives/<account>/<asset % 1000, three digits>/<asset>/`.
/// The middle level keeps directories small in a library of a hundred
/// thousand assets. The catalog stores paths relative to the root.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CacheLayout {
    pub root: PathBuf,
}

impl CacheLayout {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    /// The directory of one asset's derivatives (catalog ids).
    pub fn asset_dir(&self, account: i64, asset: i64) -> PathBuf {
        self.root
            .join("derivatives")
            .join(account.to_string())
            .join(format!("{:03}", asset.rem_euclid(1000)))
            .join(asset.to_string())
    }

    /// `path` relative to the root, with `/` separators, for the catalog.
    pub fn relative(&self, path: &Path) -> Option<String> {
        let rel = path.strip_prefix(&self.root).ok()?;
        let parts: Option<Vec<&str>> = rel.components().map(|c| c.as_os_str().to_str()).collect();
        Some(parts?.join("/"))
    }

    /// The absolute path of a relative path from the catalog. Refuses
    /// anything that would leave the root.
    pub fn resolve(&self, relative: &str) -> Option<PathBuf> {
        let ok = !relative.is_empty()
            && !relative.starts_with('/')
            && relative
                .split('/')
                .all(|p| !p.is_empty() && p != "." && p != "..");
        ok.then(|| self.root.join(relative))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn persists_under_the_content_hash() {
        let dir = tempfile::tempdir().unwrap();
        let out_dir = dir.path().join("a/b");
        let t = TempOutput::new(&out_dir, "thumb", "webp").unwrap();
        let name = t.path().file_name().unwrap().to_string_lossy().to_string();
        assert!(is_temp_name(&name), "{name}");
        assert!(name.ends_with(".webp"));
        fs::write(t.path(), b"hello").unwrap();
        let p = t.persist().unwrap();
        assert_eq!(
            p.sha256,
            "2cf24dba5fb0a30e26e83b2ac5b9e29e1b161e5c1fa7425e73043362938b9824"
        );
        assert_eq!(p.file_name, "thumb-2cf24dba5fb0a30e.webp");
        assert_eq!(p.size, 5);
        assert_eq!(fs::read(&p.path).unwrap(), b"hello");
        // The same content again: same name, no temporary file left.
        let t = TempOutput::new(&out_dir, "thumb", "webp").unwrap();
        fs::write(t.path(), b"hello").unwrap();
        assert_eq!(t.persist().unwrap().path, p.path);
        assert_eq!(fs::read_dir(&out_dir).unwrap().count(), 1);
    }

    #[test]
    fn removes_the_temporary_file_unless_persisted() {
        let dir = tempfile::tempdir().unwrap();
        let t = TempOutput::new(dir.path(), "preview", "webp").unwrap();
        fs::write(t.path(), b"partial").unwrap();
        let path = t.path().to_path_buf();
        drop(t);
        assert!(!path.exists());
        let t = TempOutput::new(dir.path(), "preview", "webp").unwrap();
        fs::write(t.path(), b"").unwrap();
        assert!(t.persist().is_err());
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0);
    }

    #[test]
    fn refuses_odd_names_and_relative_dirs() {
        let dir = tempfile::tempdir().unwrap();
        assert!(TempOutput::new(dir.path(), "../x", "webp").is_err());
        assert!(TempOutput::new(dir.path(), "x", "we/bp").is_err());
        assert!(TempOutput::new(Path::new("rel"), "x", "webp").is_err());
    }

    #[test]
    fn sweeps_old_temporary_files_only() {
        let dir = tempfile::tempdir().unwrap();
        let sub = dir.path().join("1/001/1");
        fs::create_dir_all(&sub).unwrap();
        fs::write(sub.join(".thumb-abc.tmp.webp"), b"x").unwrap();
        fs::write(sub.join("thumb-0123456789abcdef.webp"), b"x").unwrap();
        assert_eq!(
            sweep_temp_files(dir.path(), Duration::from_secs(3600)).unwrap(),
            0
        );
        assert_eq!(sweep_temp_files(dir.path(), Duration::ZERO).unwrap(), 1);
        assert!(sub.join("thumb-0123456789abcdef.webp").exists());
        assert_eq!(
            sweep_temp_files(&dir.path().join("missing"), Duration::ZERO).unwrap(),
            0
        );
    }

    #[cfg(unix)]
    #[test]
    fn links_are_removed() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("odd [1]");
        fs::write(&target, b"x").unwrap();
        let link = TempLink::new(&dir.path().join("out"), &target).unwrap();
        assert_eq!(fs::read(link.path()).unwrap(), b"x");
        assert!(is_temp_name(
            &link.path().file_name().unwrap().to_string_lossy()
        ));
        let p = link.path().to_path_buf();
        drop(link);
        assert!(!p.exists() && target.exists());
    }

    #[test]
    fn cache_layout() {
        let l = CacheLayout::new("/cache");
        let d = l.asset_dir(3, 12345);
        assert_eq!(d, Path::new("/cache/derivatives/3/345/12345"));
        assert_eq!(
            l.relative(&d.join("thumb-x.webp")).unwrap(),
            "derivatives/3/345/12345/thumb-x.webp"
        );
        assert_eq!(l.relative(Path::new("/other/x")), None);
        assert_eq!(
            l.resolve("derivatives/3/x.webp").unwrap(),
            Path::new("/cache/derivatives/3/x.webp")
        );
        assert_eq!(l.resolve("../etc/passwd"), None);
        assert_eq!(l.resolve("/etc/passwd"), None);
        assert_eq!(l.resolve("a//b"), None);
        assert_eq!(l.asset_dir(1, 7), Path::new("/cache/derivatives/1/007/7"));
    }
}
