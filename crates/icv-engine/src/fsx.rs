//! File system steps that must not leave half-done work behind or reach
//! outside the configured folders.

use std::fs::{self, File};
use std::io;
use std::path::{Component, Path, PathBuf};

/// The engine's own folder inside each root (partial downloads).
pub const WORK_DIR: &str = ".icloud-vault";

/// Joins a `/`-separated relative path to `root`, refusing anything but
/// plain names (no `..`, no root, no prefix).
pub fn join_relative(root: &Path, relative: &str) -> io::Result<PathBuf> {
    let rel = Path::new(relative);
    if relative.is_empty()
        || rel.is_absolute()
        || !rel.components().all(|c| matches!(c, Component::Normal(_)))
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("not a plain relative path: {relative:?}"),
        ));
    }
    Ok(root.join(rel))
}

/// Creates the folders of `relative_dir` under `root`, one level at a
/// time, refusing any level that exists as a symbolic link or a file, so a
/// link planted inside the backup folder cannot lead the engine out of it.
/// `root` itself is created if missing (it may be a link the administrator
/// set up).
pub fn ensure_dir(root: &Path, relative_dir: &Path) -> io::Result<PathBuf> {
    fs::create_dir_all(root)?;
    let mut path = root.to_path_buf();
    for c in relative_dir.components() {
        let Component::Normal(name) = c else {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "not a plain relative folder",
            ));
        };
        path.push(name);
        match fs::symlink_metadata(&path) {
            Ok(m) if m.file_type().is_symlink() => {
                return Err(io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    format!("refusing the symbolic link {}", path.display()),
                ));
            }
            Ok(m) if m.is_dir() => {}
            Ok(_) => {
                return Err(io::Error::new(
                    io::ErrorKind::AlreadyExists,
                    format!("{} is a file", path.display()),
                ));
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => match fs::create_dir(&path) {
                Ok(()) => {}
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {
                    if !fs::symlink_metadata(&path)?.is_dir() {
                        return Err(e);
                    }
                }
                Err(e) => return Err(e),
            },
            Err(e) => return Err(e),
        }
    }
    Ok(path)
}

/// Checks that an existing file below `root` is reached without symbolic
/// links in between.
pub fn check_no_links(root: &Path, relative: &str) -> io::Result<PathBuf> {
    let full = join_relative(root, relative)?;
    let mut path = root.to_path_buf();
    for c in Path::new(relative).components() {
        if let Component::Normal(name) = c {
            path.push(name);
            match fs::symlink_metadata(&path) {
                Ok(m) if m.file_type().is_symlink() => {
                    return Err(io::Error::new(
                        io::ErrorKind::PermissionDenied,
                        format!("refusing the symbolic link {}", path.display()),
                    ));
                }
                Ok(_) => {}
                Err(e) => return Err(e),
            }
        }
    }
    Ok(full)
}

/// Flushes a folder's entries (a rename in it) to disk.
pub fn sync_dir(dir: &Path) -> io::Result<()> {
    File::open(dir)?.sync_all()
}

/// The outcome of [`place`].
#[derive(Debug, PartialEq, Eq)]
pub enum Placed {
    Done,
    /// Something is already there; nothing was changed.
    Exists,
}

/// Moves a finished temporary file to `target` without replacing what
/// may be there: a hard link (which fails if the name exists) and then the
/// removal of the temporary name. Where hard links are not supported, an
/// existence check and a rename (the engine also reserves names, so no
/// other writer of its own races it). With `replace`, a plain rename.
pub fn place(tmp: &Path, target: &Path, replace: bool) -> io::Result<Placed> {
    if replace {
        fs::rename(tmp, target)?;
        return Ok(Placed::Done);
    }
    match fs::hard_link(tmp, target) {
        Ok(()) => {
            fs::remove_file(tmp)?;
            Ok(Placed::Done)
        }
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => Ok(Placed::Exists),
        Err(_) => {
            if fs::symlink_metadata(target).is_ok() {
                return Ok(Placed::Exists);
            }
            fs::rename(tmp, target)?;
            Ok(Placed::Done)
        }
    }
}

/// Removes a file, ignoring one that is already gone.
pub fn remove_if_exists(path: &Path) -> io::Result<bool> {
    match fs::remove_file(path) {
        Ok(()) => Ok(true),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e),
    }
}

/// Removes empty folders from `dir` up to (not including) `root`.
pub fn prune_empty_dirs(root: &Path, dir: &Path) {
    let mut d = dir.to_path_buf();
    while d.starts_with(root) && d != root {
        if fs::remove_dir(&d).is_err() {
            break;
        }
        if !d.pop() {
            break;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_relative_paths_only() {
        let root = Path::new("/r");
        assert!(join_relative(root, "a/b.jpg").is_ok());
        for bad in ["", "/a", "../a", "a/../../b", "./a"] {
            assert!(join_relative(root, bad).is_err(), "{bad}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn refuses_links_out_of_the_root() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("root");
        let outside = dir.path().join("outside");
        fs::create_dir_all(&root).unwrap();
        fs::create_dir_all(&outside).unwrap();
        std::os::unix::fs::symlink(&outside, root.join("2021")).unwrap();
        let err = ensure_dir(&root, Path::new("2021/03")).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::PermissionDenied);
        assert!(!outside.join("03").exists());
        fs::write(outside.join("f"), b"x").unwrap();
        assert!(check_no_links(&root, "2021/f").is_err());
        assert!(ensure_dir(&root, Path::new("2022/04")).unwrap().is_dir());
    }

    #[test]
    fn placing_never_replaces_by_accident() {
        let dir = tempfile::tempdir().unwrap();
        let tmp = dir.path().join("t");
        let target = dir.path().join("x.jpg");
        fs::write(&tmp, b"new").unwrap();
        fs::write(&target, b"old").unwrap();
        assert_eq!(place(&tmp, &target, false).unwrap(), Placed::Exists);
        assert_eq!(fs::read(&target).unwrap(), b"old");
        assert!(tmp.exists());
        let free = dir.path().join("y.jpg");
        assert_eq!(place(&tmp, &free, false).unwrap(), Placed::Done);
        assert!(!tmp.exists());
        fs::write(&tmp, b"newer").unwrap();
        assert_eq!(place(&tmp, &target, true).unwrap(), Placed::Done);
        assert_eq!(fs::read(&target).unwrap(), b"newer");
    }
}
