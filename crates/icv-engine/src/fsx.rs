//! File system steps that must not leave half-done work behind or reach
//! outside the configured folders.

use std::fs::{self, File};
use std::io;
use std::path::{Component, Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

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

/// How often a step on the file system was tried again after an
/// unexpected answer, and the last such answer (for reports).
static RETRIED: AtomicU64 = AtomicU64::new(0);
static LAST_RETRY: Mutex<Option<String>> = Mutex::new(None);

fn note_retry(what: &str, path: &Path, e: &io::Error) {
    RETRIED.fetch_add(1, Ordering::Relaxed);
    if let Ok(mut l) = LAST_RETRY.lock() {
        *l = Some(format!("{what} {}: {e}", path.display()));
    }
    tracing::warn!(path = %path.display(), error = %e, "{what} answered unexpectedly; trying again");
}

/// How many file system steps were tried again since the program started,
/// and the last unexpected answer.
pub fn retried() -> (u64, Option<String>) {
    (
        RETRIED.load(Ordering::Relaxed),
        LAST_RETRY.lock().ok().and_then(|l| l.clone()),
    )
}

/// Tries before a folder or a file move is given up.
const TRIES: u32 = 4;

fn pause(attempt: u32) {
    std::thread::sleep(std::time::Duration::from_millis(10 << attempt.min(6)));
}

/// Whether an error says the step can never work (no use trying again).
fn is_final(e: &io::Error) -> bool {
    matches!(
        e.kind(),
        io::ErrorKind::PermissionDenied
            | io::ErrorKind::ReadOnlyFilesystem
            | io::ErrorKind::StorageFull
            | io::ErrorKind::InvalidInput
            | io::ErrorKind::NotADirectory
    )
}

/// Creates the folders of `relative_dir` under `root`, one level at a
/// time, refusing any level that exists as a symbolic link or a file, so a
/// link planted inside the backup folder cannot lead the engine out of it.
/// `root` itself is created if missing (it may be a link the administrator
/// set up).
///
/// Several downloads may create the same new folder at once. Whatever
/// `mkdir` answers, the folder is looked at again: if it is there, the
/// step succeeded. Answers other than "not found" and refusals are tried
/// again a few times, for `lstat` as for `mkdir`: on a Linux NAS (kernel
/// 5.10, in a container) looking up a folder that concurrent downloads had
/// just created now and then answered "No child process" (ECHILD), an
/// answer `lstat` is not documented to give.
pub fn ensure_dir(root: &Path, relative_dir: &Path) -> io::Result<PathBuf> {
    ensure_dir_with(root, relative_dir, &Ops::REAL)
}

/// The two file system calls folder creation makes, replaceable in tests.
pub(crate) struct Ops<'a> {
    pub lstat: &'a dyn Fn(&Path) -> io::Result<fs::Metadata>,
    pub mkdir: &'a dyn Fn(&Path) -> io::Result<()>,
}

impl Ops<'static> {
    const REAL: Ops<'static> = Ops {
        lstat: &|p| fs::symlink_metadata(p),
        mkdir: &|p| fs::create_dir(p),
    };
}

pub(crate) fn ensure_dir_with(
    root: &Path,
    relative_dir: &Path,
    ops: &Ops<'_>,
) -> io::Result<PathBuf> {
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
        make_level(&path, ops)?;
    }
    Ok(path)
}

/// Makes sure `path` is a real folder (not a link, not a file).
fn make_level(path: &Path, ops: &Ops<'_>) -> io::Result<()> {
    let is_real_dir =
        |p: &Path| (ops.lstat)(p).is_ok_and(|m| m.is_dir() && !m.file_type().is_symlink());
    let mut last: Option<io::Error> = None;
    for attempt in 0..TRIES {
        match (ops.lstat)(path) {
            Ok(m) if m.file_type().is_symlink() => {
                return Err(io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    format!("refusing the symbolic link {}", path.display()),
                ));
            }
            Ok(m) if m.is_dir() => return Ok(()),
            Ok(_) => {
                return Err(io::Error::new(
                    io::ErrorKind::AlreadyExists,
                    format!("{} is a file", path.display()),
                ));
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) if is_final(&e) => return Err(e),
            Err(e) => {
                note_retry("lstat", path, &e);
                last = Some(e);
                pause(attempt);
                continue;
            }
        }
        match (ops.mkdir)(path) {
            Ok(()) => return Ok(()),
            // Made by another writer meanwhile: the next look tells.
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
            Err(e) if is_final(&e) => return Err(e),
            Err(e) => {
                // The folder may be there although mkdir said otherwise.
                if is_real_dir(path) {
                    note_retry("mkdir", path, &e);
                    return Ok(());
                }
                note_retry("mkdir", path, &e);
                last = Some(e);
                pause(attempt);
            }
        }
    }
    // A last look, then give up with what was seen.
    if is_real_dir(path) {
        Ok(())
    } else {
        Err(last.unwrap_or_else(|| io::Error::other(format!("cannot create {}", path.display()))))
    }
}

/// Whether something is at `path` (a link counts): `Ok(false)` only when
/// the system says it is not there; any other answer is tried again a few
/// times and then returned as an error, never taken for "absent".
pub fn exists(path: &Path) -> io::Result<bool> {
    let mut last = None;
    for attempt in 0..TRIES {
        match fs::symlink_metadata(path) {
            Ok(_) => return Ok(true),
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(false),
            Err(e) if is_final(&e) => return Err(e),
            Err(e) => {
                note_retry("lstat", path, &e);
                last = Some(e);
                pause(attempt);
            }
        }
    }
    Err(last.unwrap_or_else(|| io::Error::other("cannot look up the file")))
}

/// The metadata of a file (following links), with odd answers tried again
/// as in [`exists`].
pub fn metadata(path: &Path) -> io::Result<fs::Metadata> {
    let mut last = None;
    for attempt in 0..TRIES {
        match fs::metadata(path) {
            Ok(m) => return Ok(m),
            Err(e) if e.kind() == io::ErrorKind::NotFound || is_final(&e) => return Err(e),
            Err(e) => {
                note_retry("stat", path, &e);
                last = Some(e);
                pause(attempt);
            }
        }
    }
    Err(last.unwrap_or_else(|| io::Error::other("cannot look up the file")))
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

/// Flushes a folder's entries (a rename in it) to disk; odd answers are
/// tried again a few times.
pub fn sync_dir(dir: &Path) -> io::Result<()> {
    let mut last = None;
    for attempt in 0..TRIES {
        match File::open(dir).and_then(|f| f.sync_all()) {
            Ok(()) => return Ok(()),
            Err(e) if e.kind() == io::ErrorKind::NotFound || is_final(&e) => return Err(e),
            Err(e) => {
                note_retry("fsync", dir, &e);
                last = Some(e);
                pause(attempt);
            }
        }
    }
    Err(last.unwrap_or_else(|| io::Error::other("cannot flush the folder")))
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
    let mut last = None;
    for attempt in 0..TRIES {
        match place_once(tmp, target, replace) {
            Ok(p) => return Ok(p),
            Err(e) if is_final(&e) => return Err(e),
            Err(e) => {
                // The move may have happened although the answer says not.
                if matches!(exists(tmp), Ok(false)) && matches!(exists(target), Ok(true)) {
                    note_retry("place", target, &e);
                    return Ok(Placed::Done);
                }
                note_retry("place", target, &e);
                last = Some(e);
                pause(attempt);
            }
        }
    }
    Err(last.unwrap_or_else(|| io::Error::other("cannot place the file")))
}

fn place_once(tmp: &Path, target: &Path, replace: bool) -> io::Result<Placed> {
    if replace {
        fs::rename(tmp, target)?;
        return Ok(Placed::Done);
    }
    match fs::hard_link(tmp, target) {
        Ok(()) => {
            // In place. A temporary name left behind is swept later; trying
            // again would find the target taken and pick a second name.
            if let Err(e) = fs::remove_file(tmp) {
                tracing::warn!(path = %tmp.display(), error = %e, "cannot remove a temporary file");
            }
            Ok(Placed::Done)
        }
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => Ok(Placed::Exists),
        Err(e) => {
            // No hard links here (or an odd answer): rename, but only once
            // the target is known to be free; rename would replace it.
            match fs::symlink_metadata(target) {
                Ok(_) => Ok(Placed::Exists),
                Err(n) if n.kind() == io::ErrorKind::NotFound => {
                    fs::rename(tmp, target)?;
                    Ok(Placed::Done)
                }
                Err(_) => Err(e),
            }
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

    /// Diagnostic: what `mkdir` answers when several threads create the
    /// same new folder at once (run with `--ignored --nocapture`).
    #[test]
    #[ignore = "diagnostic"]
    fn concurrent_mkdir_answers() {
        use std::collections::BTreeMap;
        use std::sync::{Arc, Barrier, Mutex};
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_path_buf();
        let threads = 8;
        let rounds = 400;
        let barrier = Arc::new(Barrier::new(threads));
        let seen = Arc::new(Mutex::new(BTreeMap::<String, u64>::new()));
        let handles: Vec<_> = (0..threads)
            .map(|_| {
                let (b, seen, root) = (barrier.clone(), seen.clone(), root.clone());
                std::thread::spawn(move || {
                    for r in 0..rounds {
                        b.wait();
                        let key = match fs::create_dir(root.join(format!("d{r}"))) {
                            Ok(()) => "ok".to_owned(),
                            Err(e) => format!("{:?} {:?}", e.kind(), e.raw_os_error()),
                        };
                        *seen.lock().unwrap().entry(key).or_default() += 1;
                    }
                })
            })
            .collect();
        for h in handles {
            h.join().unwrap();
        }
        eprintln!("mkdir answers: {:?}", seen.lock().unwrap());
    }

    fn with_mkdir<'a>(mkdir: &'a dyn Fn(&Path) -> io::Result<()>) -> Ops<'a> {
        Ops {
            lstat: &|p| fs::symlink_metadata(p),
            mkdir,
        }
    }

    fn echild() -> io::Error {
        io::Error::from_raw_os_error(10)
    }

    /// What the NAS showed: looking up a folder that concurrent downloads
    /// just made answers ECHILD now and then.
    #[test]
    fn odd_lstat_answers_do_not_fail_a_folder() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("root");
        // ECHILD for the first look at each level, then the real answer.
        let seen = std::sync::Mutex::new(std::collections::HashSet::new());
        let first_odd = |p: &Path| -> io::Result<fs::Metadata> {
            if seen.lock().unwrap().insert(p.to_path_buf()) {
                Err(echild())
            } else {
                fs::symlink_metadata(p)
            }
        };
        let ops = Ops {
            lstat: &first_odd,
            mkdir: &|p| fs::create_dir(p),
        };
        let before = retried().0;
        let p = ensure_dir_with(&root, Path::new("2020/12/28"), &ops).unwrap();
        assert!(p.is_dir());
        assert!(retried().0 >= before + 3);
        // A new level beside it: the same.
        let p = ensure_dir_with(&root, Path::new("2020/12/29"), &ops).unwrap();
        assert!(p.is_dir());
        // Always ECHILD: an error after a few tries, nothing taken for
        // absent or present.
        let always = |_: &Path| -> io::Result<fs::Metadata> { Err(echild()) };
        let made = std::cell::Cell::new(0);
        let count = |p: &Path| -> io::Result<()> {
            made.set(made.get() + 1);
            fs::create_dir(p)
        };
        let ops = Ops {
            lstat: &always,
            mkdir: &count,
        };
        let e = ensure_dir_with(&root, Path::new("2021"), &ops).unwrap_err();
        assert_eq!(e.raw_os_error(), Some(10));
        assert_eq!(made.get(), 0, "no mkdir without a clear answer");
    }

    #[test]
    fn odd_mkdir_answers_do_not_fail_a_folder() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("root");
        // Another writer made the folder, and mkdir answered ECHILD.
        let made_anyway = |p: &Path| -> io::Result<()> {
            fs::create_dir(p)?;
            Err(echild())
        };
        let before = retried().0;
        let p = ensure_dir_with(&root, Path::new("2020/01"), &with_mkdir(&made_anyway)).unwrap();
        assert!(p.is_dir());
        assert!(retried().0 >= before + 2);
        // ECHILD once without making it, then it works.
        let calls = std::cell::Cell::new(0);
        let flaky = |p: &Path| -> io::Result<()> {
            calls.set(calls.get() + 1);
            if calls.get() == 1 {
                Err(echild())
            } else {
                fs::create_dir(p)
            }
        };
        assert!(
            ensure_dir_with(&root, Path::new("2021"), &with_mkdir(&flaky))
                .unwrap()
                .is_dir()
        );
        assert_eq!(calls.get(), 2);
        // Never works: the error comes back after a few tries.
        let never = |_: &Path| -> io::Result<()> { Err(echild()) };
        let e = ensure_dir_with(&root, Path::new("2022"), &with_mkdir(&never)).unwrap_err();
        assert_eq!(e.raw_os_error(), Some(10));
        // Refusals are not tried again.
        let denied =
            |_: &Path| -> io::Result<()> { Err(io::Error::from(io::ErrorKind::PermissionDenied)) };
        let e = ensure_dir_with(&root, Path::new("2023"), &with_mkdir(&denied)).unwrap_err();
        assert_eq!(e.kind(), io::ErrorKind::PermissionDenied);
    }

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
