//! Account folders: where an account's folder goes by default, and moving
//! an account's folders.
//!
//! Each iCloud account keeps what it backs up in one account folder,
//! `<root>/<owner's user name>/<Apple ID>/`, with fixed subfolders:
//! `photos/` (laid out by the template), `files/` (iCloud Drive) and
//! `shared-albums/`. Accounts linked before had a photos folder (and a
//! files folder) of their own; the service moves them.
//!
//! # Moving
//!
//! A move only renames, never copies, and never crosses file systems (a
//! rename that would fails, and the move is undone). Its steps (make a
//! folder, rename, remove an empty folder) are planned and written to the
//! catalog when the move starts, while the account is held; each step is
//! marked started before it runs and done after, so a move that stopped
//! half way goes on when the service starts again, recognising the steps
//! that had already happened. When a step fails, the steps done are undone
//! in reverse, and the account stays where it was, with the reason. The
//! account's folder columns change in one transaction at the end
//! ([`icv_catalog::Writer::finish_folder_move`]).
//!
//! The service's own `.icloud-vault/` folders (partial downloads, earlier
//! versions of files) belong to the folder they are in: the photos folder's
//! goes into `photos/` with the rest of its entries, the files folder's
//! moves with the files folder. Their paths are recorded relative to that
//! folder.
//!
//! When the old photos folder is the new account folder or one of its
//! parents (for example `/icloud/ann` becoming Ann's user folder), the move
//! is "in place": the new subfolders are made inside it and each entry it
//! held when the move started is renamed into `photos/`. Entries that
//! arrive later (another account's folder) are never swept in. If an entry
//! already has the name the move needs, the account does not move.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::io;
use std::path::{Path, PathBuf};

use icv_catalog::{
    AccountId, FILES_SUBFOLDER, FolderMove, FolderMoveId, Folders, MoveCause, MoveState, MoveStep,
    PHOTOS_SUBFOLDER, Realm, SHARED_ALBUMS_SUBFOLDER, StepOp, StepState,
};
use serde_json::{Value, json};

use crate::error::{EngineError, Result};
use crate::hooks::{self, HookPoint};
use crate::layout::{fold, sanitize_component};
use crate::{Engine, fsx};

/// The plan group of a move that vacates a path another account's new
/// folder needs.
pub const GROUP_VACATE: i64 = 1;
/// The plan group of a move in place.
pub const GROUP_IN_PLACE: i64 = 2;
/// The plan group of the other moves.
pub const GROUP_OTHER: i64 = 3;

/// Why a move did not happen: a code and its arguments (paths).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refusal {
    /// `target_exists`, `cross_device`, `symlink`, `name_taken`,
    /// `source_missing`, `target_in_use`, `io`; `undo_failed` when undoing
    /// failed too.
    pub code: &'static str,
    pub args: Value,
}

impl Refusal {
    fn new(code: &'static str, args: Value) -> Self {
        Self { code, args }
    }

    fn at(code: &'static str, path: &Path) -> Self {
        Self::new(code, json!({ "path": path.display().to_string() }))
    }
}

/// How a move ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MoveOutcome {
    /// The account uses its new folders.
    Done,
    /// Nothing changed, for this reason.
    Failed(Refusal),
    /// Undoing failed: part of the folders moved; the account does not
    /// sync until a person looks.
    Stuck(Refusal),
}

/// The name of an account's folder: the Apple ID, lower-cased and cleaned
/// as far as file names require; `-china` after it for an account of the
/// China realm (always, so the same Apple ID in both realms never meets in
/// one folder, whichever was linked first).
pub fn account_folder_name(apple_id: &str, realm: Realm) -> String {
    let name = sanitize_component(&apple_id.trim().to_lowercase());
    if realm == Realm::China {
        sanitize_component(&format!("{name}-china"))
    } else {
        name
    }
}

/// The name of a user's folder: their user name, cleaned as far as file
/// names require.
pub fn user_folder_name(user_name: &str) -> String {
    sanitize_component(user_name.trim())
}

/// The default account folder: `<root>/<user name>/<Apple ID>`.
pub fn default_account_folder(
    root: &Path,
    user_name: &str,
    apple_id: &str,
    realm: Realm,
) -> PathBuf {
    root.join(user_folder_name(user_name))
        .join(account_folder_name(apple_id, realm))
}

/// The root a folder lies in: the deepest of `roots` holding it, else the
/// folder's parent.
pub fn root_of(dir: &Path, roots: &[PathBuf]) -> PathBuf {
    roots
        .iter()
        .filter(|r| dir.starts_with(r) && dir != r.as_path())
        .max_by_key(|r| r.components().count())
        .cloned()
        .unwrap_or_else(|| dir.parent().unwrap_or(dir).to_path_buf())
}

/// Whether two folders are the same or one lies inside the other.
pub fn overlaps(a: &Path, b: &Path) -> bool {
    a.starts_with(b) || b.starts_with(a)
}

/// Where an account of the older layout goes after an upgrade, for the
/// plan.
#[derive(Debug, Clone)]
pub struct PlanInput {
    pub account: AccountId,
    pub photos: PathBuf,
    pub files: Option<PathBuf>,
    pub to_base: PathBuf,
}

/// The order of moves planned together: `(account, group, seq)`.
///
/// An account whose new folder overlaps another account's folders as they
/// are now moves after that account. Among those free to move, the
/// accounts whose folders a new folder needs go first (group 1), then the
/// moves in place (group 2), then the rest (group 3). Accounts that wait
/// for each other in a circle come last; they fail when they run.
pub fn order_moves(inputs: &[PlanInput]) -> Vec<(AccountId, i64, i64)> {
    let current = |p: &PlanInput| -> Vec<PathBuf> {
        let mut v = vec![p.photos.clone()];
        v.extend(p.files.clone());
        v
    };
    let group = |p: &PlanInput| -> i64 {
        let vacates = inputs
            .iter()
            .any(|q| q.account != p.account && current(p).iter().any(|c| overlaps(c, &q.to_base)));
        if p.to_base.starts_with(&p.photos) {
            GROUP_IN_PLACE
        } else if vacates {
            GROUP_VACATE
        } else {
            GROUP_OTHER
        }
    };
    // after[p]: the accounts p has to wait for.
    let mut after: HashMap<AccountId, HashSet<AccountId>> = HashMap::new();
    for p in inputs {
        let deps = inputs
            .iter()
            .filter(|q| {
                q.account != p.account && current(q).iter().any(|c| overlaps(c, &p.to_base))
            })
            .map(|q| q.account)
            .collect();
        after.insert(p.account, deps);
    }
    let mut left: BTreeMap<(i64, AccountId), &PlanInput> =
        inputs.iter().map(|p| ((group(p), p.account), p)).collect();
    let mut done: HashSet<AccountId> = HashSet::new();
    let mut out = Vec::new();
    while !left.is_empty() {
        let next = left
            .keys()
            .find(|(_, a)| after[a].iter().all(|d| done.contains(d)))
            .copied()
            // A circle: take the first anyway.
            .unwrap_or_else(|| *left.keys().next().expect("not empty"));
        left.remove(&next);
        done.insert(next.1);
        out.push((next.1, next.0, i64::try_from(out.len()).unwrap_or(i64::MAX)));
    }
    out
}

/// What a path is, without following a symbolic link at its end.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Missing,
    Dir,
    Link,
    Other,
}

fn kind(p: &Path) -> io::Result<Kind> {
    match std::fs::symlink_metadata(p) {
        Ok(m) if m.file_type().is_symlink() => Ok(Kind::Link),
        Ok(m) if m.is_dir() => Ok(Kind::Dir),
        Ok(_) => Ok(Kind::Other),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Kind::Missing),
        Err(e) => Err(e),
    }
}

fn io_refusal(path: &Path, e: &io::Error) -> Refusal {
    if is_cross_device(e) {
        return Refusal::at("cross_device", path);
    }
    Refusal::new(
        "io",
        json!({ "path": path.display().to_string(), "error": e.to_string() }),
    )
}

fn is_cross_device(e: &io::Error) -> bool {
    // EXDEV is 18 on Linux and macOS.
    e.kind() == io::ErrorKind::CrossesDevices || e.raw_os_error() == Some(18)
}

/// Refuses a path with a symbolic link on it, below `base` (the root the
/// path lies in: links above it are the system's).
fn check_links(path: &Path, base: &Path) -> Result<(), Refusal> {
    let mut p = path.to_path_buf();
    loop {
        if p == base || !p.starts_with(base) {
            return Ok(());
        }
        match kind(&p) {
            Ok(Kind::Link) => return Err(Refusal::at("symlink", &p)),
            Ok(_) => {}
            Err(e) => return Err(io_refusal(&p, &e)),
        }
        if !p.pop() {
            return Ok(());
        }
    }
}

/// The entries of a folder, by name, sorted.
fn entries(dir: &Path) -> Result<Vec<String>, Refusal> {
    let mut out = Vec::new();
    let rd = std::fs::read_dir(dir).map_err(|e| io_refusal(dir, &e))?;
    for e in rd {
        let e = e.map_err(|e| io_refusal(dir, &e))?;
        let name = e.file_name().into_string().map_err(|n| {
            Refusal::new(
                "io",
                json!({ "path": dir.join(n).display().to_string(), "error": "the name is not UTF-8" }),
            )
        })?;
        out.push(name);
    }
    out.sort();
    Ok(out)
}

fn text(p: &Path) -> String {
    p.display().to_string()
}

/// Makes the missing folders from the deepest existing one down to `dir`
/// (its steps), refusing anything on the way that is not a folder.
fn make_chain(dir: &Path, steps: &mut Vec<MoveStep>) -> Result<(), Refusal> {
    let mut missing = Vec::new();
    let mut p = dir.to_path_buf();
    loop {
        match kind(&p).map_err(|e| io_refusal(&p, &e))? {
            Kind::Missing => missing.push(p.clone()),
            Kind::Dir => break,
            Kind::Link => return Err(Refusal::at("symlink", &p)),
            Kind::Other => return Err(Refusal::at("target_exists", &p)),
        }
        if !p.pop() {
            break;
        }
    }
    for m in missing.iter().rev() {
        steps.push(MoveStep::mkdir(text(m)));
    }
    Ok(())
}

/// A folder that must be free for the move: missing, or an empty folder
/// (removed first, so a rename can take its place when `remove`).
fn free_target(dir: &Path, remove: bool, steps: &mut Vec<MoveStep>) -> Result<bool, Refusal> {
    match kind(dir).map_err(|e| io_refusal(dir, &e))? {
        Kind::Missing => Ok(false),
        Kind::Dir if entries(dir)?.is_empty() => {
            if remove {
                steps.push(MoveStep::rmdir(text(dir)));
            }
            Ok(true)
        }
        Kind::Link => Err(Refusal::at("symlink", dir)),
        _ => Err(Refusal::at("target_exists", dir)),
    }
}

/// Plans the steps of a move from the account's folders as they are now.
/// `base`: where symbolic links stop mattering (the backup root).
pub fn plan_steps(
    from: &Folders,
    to: &Folders,
    link_base: &dyn Fn(&Path) -> PathBuf,
) -> Result<Vec<MoveStep>, Refusal> {
    let mut steps = Vec::new();
    let photos = PathBuf::from(&from.photos);
    let files = from.files.as_ref().map(PathBuf::from);
    for p in [
        from.base.as_ref(),
        Some(&from.photos),
        from.files.as_ref(),
        to.base.as_ref(),
        Some(&to.photos),
        to.files.as_ref(),
    ]
    .into_iter()
    .flatten()
    {
        let p = Path::new(p);
        check_links(p, &link_base(p))?;
    }
    match (&from.base, &to.base) {
        (None, Some(base)) => {
            to_account_folder(&photos, files.as_deref(), Path::new(base), &mut steps)?
        }
        (Some(old), Some(new)) => between_account_folders(
            Path::new(old),
            &photos,
            files.as_deref(),
            Path::new(new),
            &mut steps,
        )?,
        (Some(old), None) => back_to_older_layout(
            Path::new(old),
            &photos,
            files.as_deref(),
            Path::new(&to.photos),
            to.files.as_deref().map(Path::new),
            &mut steps,
        )?,
        (None, None) => {
            return Err(Refusal::new(
                "io",
                json!({ "error": "the account already has the older layout" }),
            ));
        }
    }
    Ok(steps)
}

/// The photos folder must be a folder (a missing one is refused: its
/// files would seem lost).
fn check_source(dir: &Path) -> Result<(), Refusal> {
    match kind(dir).map_err(|e| io_refusal(dir, &e))? {
        Kind::Dir => Ok(()),
        Kind::Missing => Err(Refusal::at("source_missing", dir)),
        Kind::Link => Err(Refusal::at("symlink", dir)),
        Kind::Other => Err(Refusal::at("source_missing", dir)),
    }
}

/// The files folder, if it is there to move.
fn files_source(dir: Option<&Path>) -> Result<Option<&Path>, Refusal> {
    let Some(dir) = dir else { return Ok(None) };
    match kind(dir).map_err(|e| io_refusal(dir, &e))? {
        Kind::Dir => Ok(Some(dir)),
        Kind::Missing => Ok(None),
        Kind::Link => Err(Refusal::at("symlink", dir)),
        Kind::Other => Err(Refusal::at("source_missing", dir)),
    }
}

/// Where `path` lies inside `dir`, if it does: lexically, or because one
/// of its folders is `dir` itself under another spelling (a file system
/// that ignores case).
fn within(path: &Path, dir: &Path) -> Option<PathBuf> {
    if let Ok(rel) = path.strip_prefix(dir) {
        return Some(rel.to_path_buf());
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let id = |p: &Path| {
            std::fs::symlink_metadata(p)
                .ok()
                .map(|m| (m.dev(), m.ino()))
        };
        let target = id(dir)?;
        let mut a = path.to_path_buf();
        loop {
            if id(&a) == Some(target) {
                return path.strip_prefix(&a).ok().map(Path::to_path_buf);
            }
            if !a.pop() {
                return None;
            }
        }
    }
    #[cfg(not(unix))]
    None
}

/// Whether two paths name the same entry on disk: the same path, or
/// another spelling of it on a file system that ignores case.
fn same_entry(a: &Path, b: &Path) -> bool {
    if a == b {
        return true;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let id = |p: &Path| {
            std::fs::symlink_metadata(p)
                .ok()
                .map(|m| (m.dev(), m.ino()))
        };
        let x = id(a);
        x.is_some() && x == id(b)
    }
    #[cfg(not(unix))]
    false
}

fn taken(names: &[String], name: &str) -> bool {
    let f = fold(name);
    names.iter().any(|n| fold(n) == f)
}

/// Whether the account folder `base` holds a `shared-albums/` folder a
/// move back to the older layout left there (it held shared albums): a
/// real folder of exactly that name. It is the account's own, and stays
/// where it is when the account moves there again.
fn left_shared_albums(base: &Path) -> Result<bool, Refusal> {
    let dir = base.join(SHARED_ALBUMS_SUBFOLDER);
    if kind(base).map_err(|e| io_refusal(base, &e))? != Kind::Dir
        || kind(&dir).map_err(|e| io_refusal(&dir, &e))? != Kind::Dir
    {
        return Ok(false);
    }
    // Exactly that name, not another spelling on a file system that
    // ignores case.
    Ok(entries(base)?.iter().any(|n| n == SHARED_ALBUMS_SUBFOLDER))
}

/// Whether `base` holds nothing but the shared albums left there, and
/// each folder from `top` down to it nothing but the next one: what a
/// move back to the older layout left of an account folder.
fn only_left_shared_albums(top: &Path, base: &Path) -> Result<bool, Refusal> {
    if entries(base)? != [SHARED_ALBUMS_SUBFOLDER] {
        return Ok(false);
    }
    let mut child = base.to_path_buf();
    while child != top {
        let Some(parent) = child.parent().map(Path::to_path_buf) else {
            return Ok(false);
        };
        if parent != top {
            let name = child
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            if kind(&parent).map_err(|e| io_refusal(&parent, &e))? != Kind::Dir
                || entries(&parent)? != [name]
            {
                return Ok(false);
            }
        }
        child = parent;
    }
    Ok(true)
}

/// From the older layout (photos folder `photos`, files folder `files`)
/// to the account folder `base`.
fn to_account_folder(
    photos: &Path,
    files: Option<&Path>,
    base: &Path,
    steps: &mut Vec<MoveStep>,
) -> Result<(), Refusal> {
    check_source(photos)?;
    let files = files_source(files)?;
    // A files folder inside the photos folder (an earlier version allowed
    // it) moves out of it first; one that holds the account folder, or
    // lies in it otherwise, is in the way.
    if let Some(f) = files
        && (within(base, f).is_some() || (overlaps(f, base) && within(f, photos).is_none()))
    {
        return Err(Refusal::at("target_exists", f));
    }
    let new_photos = base.join(PHOTOS_SUBFOLDER);
    let new_files = base.join(FILES_SUBFOLDER);
    let shared = base.join(SHARED_ALBUMS_SUBFOLDER);
    // Shared albums a move back to the older layout left in the account
    // folder: kept as they are (not made, not moved, not in the way).
    let left = left_shared_albums(base)?;
    if let Some(rel) = within(base, photos) {
        // In place: the old photos folder is the account folder or holds
        // it. Its entries now go into photos/, but for the files folder
        // when it is one of them (that goes to files/) and the shared
        // albums left there.
        let mut all = entries(photos)?;
        if rel.as_os_str().is_empty() && left {
            all.retain(|n| n != SHARED_ALBUMS_SUBFOLDER);
        }
        if !rel.as_os_str().is_empty() && left && only_left_shared_albums(photos, base)? {
            // The folders down to the account folder are what the move
            // back left; they stay.
            let first = rel
                .components()
                .next()
                .map(|c| c.as_os_str().to_string_lossy().into_owned())
                .unwrap_or_default();
            all.retain(|n| *n != first);
        }
        let names: Vec<String> = all
            .iter()
            .filter(|n| !files.is_some_and(|f| same_entry(&photos.join(n), f)))
            .cloned()
            .collect();
        if rel.as_os_str().is_empty() {
            for n in [PHOTOS_SUBFOLDER, FILES_SUBFOLDER, SHARED_ALBUMS_SUBFOLDER] {
                // The files folder may be called files/ already.
                let list = if n == FILES_SUBFOLDER { &names } else { &all };
                if taken(list, n) {
                    return Err(Refusal::new(
                        "name_taken",
                        json!({ "name": n, "path": text(&photos.join(n)) }),
                    ));
                }
            }
        } else {
            let first = rel
                .components()
                .next()
                .map(|c| c.as_os_str().to_string_lossy().into_owned())
                .unwrap_or_default();
            if taken(&all, &first) {
                return Err(Refusal::new(
                    "name_taken",
                    json!({ "name": first, "path": text(&photos.join(&first)) }),
                ));
            }
            make_chain(base, steps)?;
        }
        steps.push(MoveStep::mkdir(text(&new_photos)));
        match files {
            Some(f) if same_entry(f, &new_files) => {}
            Some(f) => steps.push(MoveStep::rename(text(f), text(&new_files))),
            None => steps.push(MoveStep::mkdir(text(&new_files))),
        }
        for n in &names {
            steps.push(MoveStep::rename(
                text(&photos.join(n)),
                text(&new_photos.join(n)),
            ));
        }
        if !left {
            steps.push(MoveStep::mkdir(text(&shared)));
        }
        return Ok(());
    }
    if photos.starts_with(base) {
        return Err(Refusal::at("target_exists", base));
    }
    if left {
        // Free when it holds nothing else.
        if entries(base)? != [SHARED_ALBUMS_SUBFOLDER] {
            return Err(Refusal::at("target_exists", base));
        }
    } else if !free_target(base, false, steps)? {
        make_chain(base, steps)?;
    }
    // The files first: a files folder on another volume fails before
    // anything else moved.
    match files {
        Some(f) => steps.push(MoveStep::rename(text(f), text(&new_files))),
        None => steps.push(MoveStep::mkdir(text(&new_files))),
    }
    steps.push(MoveStep::rename(text(photos), text(&new_photos)));
    if !left {
        steps.push(MoveStep::mkdir(text(&shared)));
    }
    Ok(())
}

/// From one account folder to another (a new owner, a chosen folder).
fn between_account_folders(
    old: &Path,
    photos: &Path,
    files: Option<&Path>,
    new: &Path,
    steps: &mut Vec<MoveStep>,
) -> Result<(), Refusal> {
    check_source(old)?;
    if old == new {
        return Ok(());
    }
    if overlaps(old, new) {
        return Err(Refusal::at("target_exists", new));
    }
    // The photos and files folders are the account folder's own.
    for p in std::iter::once(photos).chain(files) {
        if !p.starts_with(old) {
            return Err(Refusal::at("source_missing", p));
        }
    }
    if !free_target(new, true, steps)?
        && let Some(parent) = new.parent()
    {
        make_chain(parent, steps)?;
    }
    steps.push(MoveStep::rename(text(old), text(new)));
    Ok(())
}

/// From an account folder back to the older layout (photos folder
/// `photos_to`, files folder `files_to`; the files stay in the account
/// folder when there was none).
fn back_to_older_layout(
    base: &Path,
    photos: &Path,
    files: Option<&Path>,
    photos_to: &Path,
    files_to: Option<&Path>,
    steps: &mut Vec<MoveStep>,
) -> Result<(), Refusal> {
    check_source(base)?;
    check_source(photos)?;
    let files = files_source(files)?;
    let names = entries(photos)?;
    let mut left: HashSet<String> = entries(base)?.into_iter().collect();
    let in_place = base.starts_with(photos_to);
    let files_move = match (files, files_to) {
        (Some(f), Some(t)) if f != t => Some((f, t)),
        _ => None,
    };
    // A files folder that goes back inside the photos folder goes after
    // the photos (its folders on the way come back with them); any other
    // first, as when moving there.
    let files_inside = files_move.and_then(|(_, t)| within(t, photos_to));
    if let Some((f, t)) = files_move
        && files_inside.is_none()
    {
        if overlaps(t, base) {
            return Err(Refusal::at("target_exists", t));
        }
        if !free_target(t, true, steps)?
            && let Some(parent) = t.parent()
        {
            make_chain(parent, steps)?;
        }
        steps.push(MoveStep::rename(text(f), text(t)));
        left.remove(FILES_SUBFOLDER);
    }
    if in_place {
        // Back in place: the entries of photos/ go back up.
        let existing = entries(photos_to)?;
        for n in &names {
            let clash = if photos_to == base {
                [PHOTOS_SUBFOLDER, FILES_SUBFOLDER, SHARED_ALBUMS_SUBFOLDER]
                    .iter()
                    .any(|s| fold(s) == fold(n))
                    || taken(&existing, n)
            } else {
                taken(&existing, n)
            };
            if clash {
                return Err(Refusal::new(
                    "name_taken",
                    json!({ "name": n, "path": text(&photos_to.join(n)) }),
                ));
            }
        }
        for n in &names {
            steps.push(MoveStep::rename(
                text(&photos.join(n)),
                text(&photos_to.join(n)),
            ));
        }
        steps.push(MoveStep::rmdir(text(photos)));
    } else {
        if photos_to.starts_with(base) {
            return Err(Refusal::at("target_exists", photos_to));
        }
        if !free_target(photos_to, true, steps)?
            && let Some(parent) = photos_to.parent()
        {
            make_chain(parent, steps)?;
        }
        steps.push(MoveStep::rename(text(photos), text(photos_to)));
    }
    left.remove(PHOTOS_SUBFOLDER);
    if let (Some((f, t)), Some(rel)) = (files_move, files_inside) {
        if overlaps(t, base) && photos_to != base {
            return Err(Refusal::at("target_exists", t));
        }
        // Where what will be at `photos_to/r` is now: in photos/ when it
        // comes back with the photos, else where it is.
        let now = |r: &Path| -> PathBuf {
            let first = r
                .components()
                .next()
                .map(|c| c.as_os_str().to_string_lossy().into_owned())
                .unwrap_or_default();
            if in_place && !taken(&names, &first) {
                photos_to.join(r)
            } else {
                photos.join(r)
            }
        };
        let here = now(&rel);
        match kind(&here).map_err(|e| io_refusal(&here, &e))? {
            Kind::Missing => {}
            Kind::Dir if entries(&here)?.is_empty() => steps.push(MoveStep::rmdir(text(t))),
            Kind::Link => return Err(Refusal::at("symlink", t)),
            _ => return Err(Refusal::at("target_exists", t)),
        }
        // Its folders on the way that will not be there.
        let mut missing = Vec::new();
        let mut p = rel.parent().map(Path::to_path_buf).unwrap_or_default();
        while !p.as_os_str().is_empty() {
            let here = now(&p);
            match kind(&here).map_err(|e| io_refusal(&here, &e))? {
                Kind::Missing => missing.push(photos_to.join(&p)),
                Kind::Dir => break,
                Kind::Link => return Err(Refusal::at("symlink", &photos_to.join(&p))),
                Kind::Other => return Err(Refusal::at("target_exists", &photos_to.join(&p))),
            }
            if !p.pop() {
                break;
            }
        }
        for m in missing.iter().rev() {
            steps.push(MoveStep::mkdir(text(m)));
        }
        steps.push(MoveStep::rename(text(f), text(t)));
        left.remove(FILES_SUBFOLDER);
    }
    let shared = base.join(SHARED_ALBUMS_SUBFOLDER);
    if kind(&shared).ok() == Some(Kind::Dir) && entries(&shared)?.is_empty() {
        steps.push(MoveStep::rmdir(text(&shared)));
        left.remove(SHARED_ALBUMS_SUBFOLDER);
    }
    let files_here = base.join(FILES_SUBFOLDER);
    if left.contains(FILES_SUBFOLDER)
        && files_to.is_none()
        && kind(&files_here).ok() == Some(Kind::Dir)
        && entries(&files_here)?.is_empty()
    {
        steps.push(MoveStep::rmdir(text(&files_here)));
        left.remove(FILES_SUBFOLDER);
    }
    if left.is_empty() && base != photos_to && !photos_to.starts_with(base) {
        steps.push(MoveStep::rmdir(text(base)));
    }
    Ok(())
}

/// Whether a step has happened, from what is on disk: `Some(true)` done,
/// `Some(false)` not done, `None` neither (both or none of a rename's
/// paths are there).
fn happened(s: &MoveStep) -> io::Result<Option<bool>> {
    let dst = Path::new(&s.dst);
    Ok(match s.op {
        StepOp::Mkdir => Some(kind(dst)? == Kind::Dir),
        StepOp::Rmdir => Some(kind(dst)? == Kind::Missing),
        StepOp::Rename => {
            let src = Path::new(s.src.as_deref().unwrap_or_default());
            match (kind(src)? != Kind::Missing, kind(dst)? != Kind::Missing) {
                (false, true) => Some(true),
                (true, false) => Some(false),
                _ => None,
            }
        }
    })
}

/// Runs a step that has not happened. A rename never replaces anything.
fn run_step(s: &MoveStep) -> io::Result<()> {
    let dst = Path::new(&s.dst);
    match s.op {
        StepOp::Mkdir => std::fs::create_dir(dst),
        StepOp::Rmdir => std::fs::remove_dir(dst),
        StepOp::Rename => {
            if kind(dst)? != Kind::Missing {
                return Err(io::Error::new(
                    io::ErrorKind::AlreadyExists,
                    format!("{} exists", dst.display()),
                ));
            }
            std::fs::rename(s.src.as_deref().unwrap_or_default(), dst)?;
            if let Some(p) = dst.parent() {
                let _ = fsx::sync_dir(p);
            }
            Ok(())
        }
    }
}

/// The step that undoes `s`.
fn inverse(s: &MoveStep) -> MoveStep {
    match s.op {
        StepOp::Mkdir => MoveStep::rmdir(s.dst.clone()),
        StepOp::Rmdir => MoveStep::mkdir(s.dst.clone()),
        StepOp::Rename => MoveStep::rename(s.dst.clone(), s.src.clone().unwrap_or_default()),
    }
}

/// Why the steps stopped: a refusal (undo), or a test's simulated kill
/// (leave everything as it is).
enum Halt {
    Refused(Refusal),
    Killed,
}

impl From<Refusal> for Halt {
    fn from(r: Refusal) -> Self {
        Self::Refused(r)
    }
}

fn step_refusal(s: &MoveStep, e: &io::Error) -> Refusal {
    if is_cross_device(e) {
        return Refusal::new(
            "cross_device",
            json!({ "from": s.src, "to": s.dst, "path": s.src }),
        );
    }
    if e.kind() == io::ErrorKind::AlreadyExists {
        return Refusal::at("target_exists", Path::new(&s.dst));
    }
    io_refusal(Path::new(s.src.as_deref().unwrap_or(&s.dst)), e)
}

/// What a test injected at a point: an I/O error (`EXDEV` makes one of
/// crossing file systems), or `KILL`, which stops the move there as if the
/// process were killed.
fn injected(engine: &Engine, point: HookPoint) -> Result<Option<io::Error>, Halt> {
    match hooks::failure(&engine.inner.config.hooks, point) {
        None => Ok(None),
        Some(m) if m == "KILL" => Err(Halt::Killed),
        Some(m) if m == "EXDEV" => Ok(Some(io::Error::from_raw_os_error(18))),
        Some(m) => Ok(Some(io::Error::other(m))),
    }
}

impl Engine {
    /// The folder below which symbolic links on a path matter: the backup
    /// root it lies in, or, with no roots set, the deepest folder the
    /// move's paths share.
    fn link_base(&self, path: &Path, others: &[PathBuf]) -> PathBuf {
        let mut roots = self.inner.config.allowed_roots.clone();
        roots.extend(
            self.inner
                .config
                .added_roots
                .read()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .iter()
                .cloned(),
        );
        if let Some(r) = roots
            .iter()
            .filter(|r| path.starts_with(r))
            .max_by_key(|r| r.components().count())
        {
            return r.clone();
        }
        // No root: the deepest folder the move's paths share.
        let mut common = path.to_path_buf();
        for o in others {
            while !o.starts_with(&common) && common.pop() {}
        }
        common
    }

    /// Runs a folder move: starts it when it waits, plans and records its
    /// steps when it has none, runs (or goes on with) them, and switches
    /// the account to its new folders; on a failure, undoes the steps done.
    ///
    /// The account is held while it runs: [`EngineError::Busy`] while
    /// other work runs on it (the move has started then, so no new sync
    /// starts; call again).
    pub async fn run_folder_move(&self, id: FolderMoveId) -> Result<MoveOutcome> {
        let m = self
            .inner
            .db(move |c| c.reader()?.folder_move(id))
            .await?
            .ok_or_else(|| EngineError::Invalid("no such folder move".into()))?;
        let account = m.account;
        if m.state == MoveState::Waiting {
            let now = icv_catalog::time::now_ms();
            self.inner
                .db(move |c| c.writer()?.start_folder_move(id, now))
                .await?;
        } else if !m.state.is_open() || m.state == MoveState::Stuck {
            return Err(EngineError::Invalid("the folder move is finished".into()));
        }
        let _active = self.activate(account, Default::default())?;
        let trash = self.trash_lock(account);
        let _trash = trash.lock().await;
        let planning = self.planning_lock(account);
        let _planning = planning.lock().await;
        let engine = self.clone();
        tokio::task::spawn_blocking(move || engine.run_move_blocking(id))
            .await
            .map_err(|e| EngineError::Task(e.to_string()))?
    }

    fn run_move_blocking(&self, id: FolderMoveId) -> Result<MoveOutcome> {
        let cat = self.inner.catalog.clone();
        let m: FolderMove = cat
            .reader()?
            .folder_move(id)?
            .ok_or_else(|| EngineError::Invalid("no such folder move".into()))?;
        let mut steps = cat.reader()?.folder_move_steps(id)?;
        if m.state == MoveState::Moving && steps.is_empty() {
            let account = cat
                .reader()?
                .account(m.account)?
                .ok_or_else(|| EngineError::Invalid("no such account".into()))?;
            let from = Folders {
                base: account.base_dir.clone(),
                photos: account.backup_dir.clone(),
                files: account.files_dir.clone(),
            };
            let planned = self.check_target(&m, &from).and_then(|()| {
                let all: Vec<PathBuf> =
                    [Some(&from.photos), from.files.as_ref(), from.base.as_ref()]
                        .into_iter()
                        .chain([Some(&m.to.photos), m.to.files.as_ref(), m.to.base.as_ref()])
                        .flatten()
                        .map(PathBuf::from)
                        .collect();
                plan_steps(&from, &m.to, &|p| self.link_base(p, &all))
            });
            match planned {
                Ok(s) => {
                    cat.writer()?.record_folder_move_steps(id, &s)?;
                    steps = cat.reader()?.folder_move_steps(id)?;
                }
                Err(r) => {
                    let now = icv_catalog::time::now_ms();
                    cat.writer()?
                        .fail_folder_move(id, false, r.code, &r.args, now)?;
                    tracing::warn!(
                        account = m.account.get(),
                        reason = r.code,
                        "the account's folders did not move"
                    );
                    return Ok(MoveOutcome::Failed(r));
                }
            }
        }
        let m = cat
            .reader()?
            .folder_move(id)?
            .ok_or_else(|| EngineError::Invalid("no such folder move".into()))?;
        if m.state == MoveState::Moving {
            match self.forward(id, &steps) {
                Ok(()) => {
                    let now = icv_catalog::time::now_ms();
                    cat.writer()?.finish_folder_move(id, now)?;
                    tracing::info!(account = m.account.get(), to = %m.to.photos, "the account's folders moved");
                    return Ok(MoveOutcome::Done);
                }
                Err(Halt::Killed) => return Err(EngineError::Cancelled),
                Err(Halt::Refused(r)) => {
                    cat.writer()?.undo_folder_move(id, r.code, &r.args)?;
                    steps = cat.reader()?.folder_move_steps(id)?;
                }
            }
        }
        // Undoing (now, or since before a restart).
        let m = cat
            .reader()?
            .folder_move(id)?
            .ok_or_else(|| EngineError::Invalid("no such folder move".into()))?;
        let reason = Refusal {
            code: reason_code(m.reason.as_deref()),
            args: m.reason_args.clone(),
        };
        let now = icv_catalog::time::now_ms();
        match self.backward(id, &steps) {
            Ok(()) => {
                cat.writer()?
                    .fail_folder_move(id, false, reason.code, &reason.args, now)?;
                tracing::warn!(
                    account = m.account.get(),
                    reason = reason.code,
                    "the account's folders did not move"
                );
                Ok(MoveOutcome::Failed(reason))
            }
            Err(Halt::Killed) => Err(EngineError::Cancelled),
            Err(Halt::Refused(r)) => {
                let args =
                    json!({ "reason": reason.code, "reasonArgs": reason.args, "undo": r.args });
                cat.writer()?
                    .fail_folder_move(id, true, "undo_failed", &args, now)?;
                tracing::error!(
                    account = m.account.get(),
                    "undoing a folder move failed; the account waits for a person"
                );
                Ok(MoveOutcome::Stuck(Refusal::new("undo_failed", args)))
            }
        }
    }

    /// Checks, as the move starts, that the new account folder overlaps no
    /// other account's folders.
    fn check_target(&self, m: &FolderMove, _from: &Folders) -> Result<(), Refusal> {
        let Some(base) = &m.to.base else {
            return Ok(());
        };
        let free = self
            .inner
            .catalog
            .reader()
            .and_then(|r| r.account_folder_free(base, Some(m.account)));
        match free {
            Ok(true) => Ok(()),
            Ok(false) => Err(Refusal::at("target_in_use", Path::new(base))),
            Err(e) => Err(Refusal::new("io", json!({ "error": e.to_string() }))),
        }
    }

    fn mark(&self, id: FolderMoveId, seq: i64, state: StepState) -> Result<(), Refusal> {
        self.inner
            .catalog
            .writer()
            .and_then(|mut w| w.set_folder_move_step(id, seq, state))
            .map_err(|e| Refusal::new("io", json!({ "error": e.to_string() })))
    }

    /// Runs the steps not done yet, in order.
    fn forward(&self, id: FolderMoveId, steps: &[MoveStep]) -> Result<(), Halt> {
        let hooks = &self.inner.config.hooks;
        for s in steps {
            match s.state {
                StepState::Done => continue,
                StepState::Started => {
                    // Stopped while it ran: did it happen?
                    match happened(s) {
                        Ok(Some(true)) => {
                            self.mark(id, s.seq, StepState::Done)?;
                            continue;
                        }
                        Ok(Some(false)) => {}
                        Ok(None) => {
                            return Err(Refusal::at("target_exists", Path::new(&s.dst)).into());
                        }
                        Err(e) => return Err(io_refusal(Path::new(&s.dst), &e).into()),
                    }
                }
                StepState::Pending => self.mark(id, s.seq, StepState::Started)?,
                StepState::Undoing | StepState::Undone => {
                    return Err(Refusal::new(
                        "io",
                        json!({ "error": "the move was being undone" }),
                    )
                    .into());
                }
            }
            let point = HookPoint::FolderMoveStep {
                seq: s.seq,
                done: false,
            };
            block_on_hook(hooks, point);
            // A step that fails changes nothing (a rename, a new or a
            // removed folder happens whole or not at all): back to pending,
            // so undoing does not look for it.
            let failed = match injected(self, point)? {
                Some(e) => Some(e),
                None => run_step(s).err(),
            };
            if let Some(e) = failed {
                self.mark(id, s.seq, StepState::Pending)?;
                return Err(step_refusal(s, &e).into());
            }
            let after = HookPoint::FolderMoveStep {
                seq: s.seq,
                done: true,
            };
            block_on_hook(hooks, after);
            injected(self, after)?;
            self.mark(id, s.seq, StepState::Done)?;
        }
        Ok(())
    }

    /// Undoes the steps that happened, last first.
    fn backward(&self, id: FolderMoveId, steps: &[MoveStep]) -> Result<(), Halt> {
        let hooks = &self.inner.config.hooks;
        for s in steps.iter().rev() {
            if matches!(s.state, StepState::Pending | StepState::Undone) {
                continue;
            }
            // Whether it happened, from the disk (a started step may not
            // have; an undoing one may be undone already).
            let did = happened(s).map_err(|e| io_refusal(Path::new(&s.dst), &e))?;
            let undone = happened(&inverse(s)).map_err(|e| io_refusal(Path::new(&s.dst), &e))?;
            let needed = match (did, undone) {
                (Some(true), _) => true,
                (Some(false), _) => false,
                (None, Some(true)) => false,
                (None, _) => {
                    return Err(Refusal::at("target_exists", Path::new(&s.dst)).into());
                }
            };
            if s.state != StepState::Undoing {
                self.mark(id, s.seq, StepState::Undoing)?;
            }
            if needed {
                let point = HookPoint::FolderMoveUndo {
                    seq: s.seq,
                    done: false,
                };
                block_on_hook(hooks, point);
                if let Some(e) = injected(self, point)? {
                    return Err(step_refusal(&inverse(s), &e).into());
                }
                run_step(&inverse(s)).map_err(|e| step_refusal(&inverse(s), &e))?;
                let after = HookPoint::FolderMoveUndo {
                    seq: s.seq,
                    done: true,
                };
                block_on_hook(hooks, after);
                injected(self, after)?;
            }
            self.mark(id, s.seq, StepState::Undone)?;
        }
        Ok(())
    }

    /// Plans the moves of every account of the older layout that has an
    /// owner and never had a move planned, to its default account folder,
    /// in the order they can move; returns the moves planned. `not_before`:
    /// none starts before.
    pub async fn plan_upgrade_moves(&self, not_before: i64) -> Result<Vec<FolderMoveId>> {
        let roots = self.roots();
        self.inner
            .db(move |c| {
                let r = c.reader()?;
                let todo = r.accounts_to_plan_folders()?;
                if todo.is_empty() {
                    return Ok(Vec::new());
                }
                let all = r.accounts()?;
                let mut inputs = Vec::new();
                for a in all.iter().filter(|a| todo.contains(&a.id)) {
                    let Some(owner) = a.owner.and_then(|o| r.user(o).ok().flatten()) else {
                        continue;
                    };
                    let photos = PathBuf::from(&a.backup_dir);
                    let root = root_of(&photos, &roots);
                    let to_base =
                        default_account_folder(&root, &owner.username, &a.apple_id, a.realm);
                    inputs.push(PlanInput {
                        account: a.id,
                        photos,
                        files: a.files_dir.as_ref().map(PathBuf::from),
                        to_base,
                    });
                }
                let order = order_moves(&inputs);
                let by_id: HashMap<AccountId, &PlanInput> =
                    inputs.iter().map(|p| (p.account, p)).collect();
                let moves: Vec<icv_catalog::NewFolderMove> = order
                    .into_iter()
                    .map(|(account, group, seq)| {
                        let p = by_id[&account];
                        icv_catalog::NewFolderMove {
                            account,
                            cause: MoveCause::Upgrade,
                            to: Folders::of_base(&text(&p.to_base)),
                            to_custom: false,
                            plan_seq: seq,
                            plan_group: group,
                            not_before,
                            owner_before: None,
                            owner_after: None,
                        }
                    })
                    .collect();
                let now = icv_catalog::time::now_ms();
                c.writer()?.plan_folder_moves(&moves, now)
            })
            .await
    }

    /// The backup roots set and added.
    pub fn roots(&self) -> Vec<PathBuf> {
        let mut roots = self.inner.config.allowed_roots.clone();
        roots.extend(
            self.inner
                .config
                .added_roots
                .read()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .iter()
                .cloned(),
        );
        roots
    }
}

fn reason_code(code: Option<&str>) -> &'static str {
    match code {
        Some("target_exists") => "target_exists",
        Some("cross_device") => "cross_device",
        Some("symlink") => "symlink",
        Some("name_taken") => "name_taken",
        Some("source_missing") => "source_missing",
        Some("target_in_use") => "target_in_use",
        _ => "io",
    }
}

/// Waits at a test's pause point (moves run on a blocking thread).
fn block_on_hook(hooks: &Option<std::sync::Arc<dyn hooks::Hooks>>, point: HookPoint) {
    if let Some(h) = hooks
        && let Some(f) = h.at(point)
    {
        tokio::runtime::Handle::current().block_on(f);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_follow_the_apple_id() {
        assert_eq!(
            account_folder_name(" Ann.Lee@Example.com ", Realm::Global),
            "ann.lee@example.com"
        );
        // The China realm: always "-china", linked in the other realm or not.
        assert_eq!(
            account_folder_name("ann@example.com", Realm::China),
            "ann@example.com-china"
        );
        assert_eq!(account_folder_name("a/b:c", Realm::Global), "a_b_c");
        assert_eq!(
            default_account_folder(
                Path::new("/icloud"),
                "ann",
                "Ann@example.com",
                Realm::Global
            ),
            PathBuf::from("/icloud/ann/ann@example.com")
        );
        assert_eq!(
            default_account_folder(Path::new("/icloud"), "ann", "Ann@example.com", Realm::China),
            PathBuf::from("/icloud/ann/ann@example.com-china")
        );
    }

    #[test]
    fn roots_are_the_deepest_holding_the_folder() {
        let roots = vec![PathBuf::from("/icloud"), PathBuf::from("/icloud/more")];
        assert_eq!(
            root_of(Path::new("/icloud/more/ann"), &roots),
            PathBuf::from("/icloud/more")
        );
        assert_eq!(
            root_of(Path::new("/icloud/ann"), &roots),
            PathBuf::from("/icloud")
        );
        assert_eq!(
            root_of(Path::new("/elsewhere/ann"), &roots),
            PathBuf::from("/elsewhere")
        );
    }

    fn input(id: i64, photos: &str, files: Option<&str>, to: &str) -> PlanInput {
        PlanInput {
            account: AccountId::new(id),
            photos: photos.into(),
            files: files.map(Into::into),
            to_base: to.into(),
        }
    }

    #[test]
    fn moves_wait_for_the_folders_they_need() {
        // 1: Alice's account sits where Bob's user folder goes. 2: Bob's,
        // waiting for it. 4: Carol's, in place; 3: her second account,
        // whose folder goes inside her first's old one (planned after it
        // although it comes first). 5 and 6: Dave's, one of them inside
        // his user folder already.
        let order = order_moves(&[
            input(6, "/icloud/dave-1", None, "/icloud/dave/d@x"),
            input(5, "/icloud/dave/old", None, "/icloud/dave/d2@x"),
            input(
                4,
                "/icloud/carol",
                Some("/icloud/carol-files"),
                "/icloud/carol/c@x",
            ),
            input(3, "/icloud/carol-2", None, "/icloud/carol/c2@x"),
            input(
                2,
                "/icloud/bobby",
                Some("/icloud/bobby-files"),
                "/icloud/bob/b@x",
            ),
            input(1, "/icloud/bob", None, "/icloud/alice/a@x"),
        ]);
        let ids: Vec<i64> = order.iter().map(|o| o.0.get()).collect();
        assert_eq!(ids, vec![1, 4, 2, 3, 5, 6]);
        let groups: Vec<i64> = order.iter().map(|o| o.1).collect();
        assert_eq!(
            groups,
            vec![
                GROUP_VACATE,
                GROUP_IN_PLACE,
                GROUP_OTHER,
                GROUP_OTHER,
                GROUP_OTHER,
                GROUP_OTHER
            ]
        );
        let seqs: Vec<i64> = order.iter().map(|o| o.2).collect();
        assert_eq!(seqs, vec![0, 1, 2, 3, 4, 5]);
    }

    #[test]
    fn circles_still_get_an_order() {
        let order = order_moves(&[
            input(1, "/icloud/bob", None, "/icloud/alice/a@x"),
            input(2, "/icloud/alice", None, "/icloud/bob/b@x"),
        ]);
        assert_eq!(order.len(), 2);
    }
}
