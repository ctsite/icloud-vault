//! `restore-check`: a rehearsal of a restore, on a copy of the data folder
//! and of the account folders, before it is needed.
//!
//! It checks four things, in order:
//!
//! 1. The catalog's version: a copy newer than this program cannot be used
//!    by it (exit 2); an older one is upgraded, on a temporary copy, to see
//!    that it can be.
//! 2. The master key: it opens every value sealed with it (the saved Apple
//!    sign-ins first), locally. Apple is not contacted.
//! 3. The folders: each account's photos, files and shared-albums folders
//!    are where the catalog says (in the container), or where `--map` puts
//!    that path here; readable and not reached through a symbolic link.
//! 4. The files: every file the catalog records as written there exists
//!    with its recorded size; the SHA-256 of a sample of each account's
//!    files (or of all) is computed and compared.
//!
//! Nothing is written to the copy, or anywhere but a temporary folder for
//! the copy of the database (`TMPDIR`): the database is copied and opened
//! there (see [`icv_catalog::open_copy`]); everything else is only read.
//! The download queue and the records of checks are not touched, no Apple
//! sign-in is made, and no scheduler or website runs. A data folder whose
//! lock a running service holds is refused.
//!
//! Exit codes: 0 when everything passed, 1 when something is missing or
//! does not match (or the master key does not open what it sealed), 2 when
//! the copy cannot be used at all (or the rehearsal cannot run).

use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::Read;
use std::path::{Component, Path, PathBuf};
use std::time::{Duration, Instant};

use clap::Args;
use icv_catalog::{Account, CheckProblem, CopyRefusal, SealedOwner, WrittenIn};
use icv_server::secrets::SecretError;
use icv_server::{KeyRing, KeySource};
use serde::Serialize;
use sha2::{Digest, Sha256};

/// Something is missing or does not match.
pub const PROBLEMS: u8 = 1;
/// The copy cannot be used (or the rehearsal cannot run).
pub const UNUSABLE: u8 = 2;

/// The share of each account's files whose SHA-256 is computed by default,
/// in percent, and its bounds in files.
const DEFAULT_PERCENT: usize = 1;
const DEFAULT_MIN: usize = 50;
const DEFAULT_MAX: usize = 2_000;

#[derive(Args, Debug)]
pub struct RestoreCheckArgs {
    /// The copy of the data folder (`/data`) to rehearse with; only read.
    #[arg(long, value_name = "DIR")]
    pub data: PathBuf,
    /// Where a folder the catalog names is in this container,
    /// `<path in the catalog>=<path here>`, for example
    /// `--map /icloud=/restore/icloud` (repeatable; the longest match
    /// wins). Paths no map covers are looked for as they are.
    #[arg(long = "map", value_name = "FROM=TO", value_parser = parse_map)]
    pub maps: Vec<Map>,
    /// Compute the SHA-256 of this share of each account's files, in
    /// percent (default: 1%, at least 50 and at most 2,000 files per
    /// account; 0 checks sizes only).
    #[arg(long, value_name = "PERCENT", conflicts_with = "full", value_parser = parse_percent)]
    pub sample: Option<f64>,
    /// Compute the SHA-256 of every file.
    #[arg(long)]
    pub full: bool,
    /// Draw the sample with this seed (each report prints the one it used),
    /// to check the same files again.
    #[arg(long)]
    pub seed: Option<u64>,
    /// List at most this many problem files; the rest are counted.
    #[arg(long, value_name = "N", default_value_t = 300)]
    pub limit: usize,
}

/// A folder of the catalog and where it is here.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Map {
    from: PathBuf,
    to: PathBuf,
}

/// An absolute path without `.` or `..`, as its components.
fn clean_absolute(text: &str) -> Option<PathBuf> {
    let p = Path::new(text);
    if !p.is_absolute()
        || p.components()
            .any(|c| matches!(c, Component::CurDir | Component::ParentDir))
    {
        return None;
    }
    Some(p.components().collect())
}

fn parse_map(text: &str) -> Result<Map, String> {
    let (from, to) = text
        .split_once('=')
        .ok_or("not <path in the catalog>=<path here>")?;
    let bad = |p: &str| format!("{p:?} is not an absolute path without . or ..");
    Ok(Map {
        from: clean_absolute(from).ok_or_else(|| bad(from))?,
        to: clean_absolute(to).ok_or_else(|| bad(to))?,
    })
}

fn parse_percent(text: &str) -> Result<f64, String> {
    match text.parse::<f64>() {
        Ok(p) if (0.0..=100.0).contains(&p) => Ok(p),
        _ => Err("not a percent from 0 to 100".into()),
    }
}

/// Where the catalog's `path` is here, and the folder below which it must
/// not pass a symbolic link: the target of the longest map that covers it
/// (matched by whole components), else the path itself from `/`.
fn locate(maps: &[Map], path: &Path) -> (PathBuf, PathBuf) {
    let best = maps
        .iter()
        .filter(|m| path.starts_with(&m.from))
        .max_by_key(|m| m.from.components().count());
    match best {
        Some(m) => {
            let rest = path.strip_prefix(&m.from).unwrap_or(Path::new(""));
            let local = if rest.as_os_str().is_empty() {
                m.to.clone()
            } else {
                m.to.join(rest)
            };
            (local, m.to.clone())
        }
        None => (path.to_path_buf(), PathBuf::from("/")),
    }
}

/// How a folder was found.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
enum FolderState {
    Ok,
    Missing,
    /// It, or a folder on the way to it, is a symbolic link.
    Symlink,
    NotAFolder,
    Unreadable,
}

impl FolderState {
    fn words(self) -> &'static str {
        match self {
            Self::Ok => "there",
            Self::Missing => "missing",
            Self::Symlink => "reached through a symbolic link",
            Self::NotAFolder => "not a folder",
            Self::Unreadable => "not readable",
        }
    }
}

/// Checks a folder: `base` must exist; below it, no component may be a
/// symbolic link; the folder must be one and readable.
fn check_folder(base: &Path, local: &Path) -> FolderState {
    match std::fs::metadata(base) {
        Ok(m) if m.is_dir() => {}
        Ok(_) => return FolderState::NotAFolder,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return FolderState::Missing,
        Err(_) => return FolderState::Unreadable,
    }
    let rel = local.strip_prefix(base).unwrap_or(Path::new(""));
    let mut p = base.to_path_buf();
    for c in rel.components() {
        let Component::Normal(name) = c else {
            return FolderState::Unreadable;
        };
        p.push(name);
        match std::fs::symlink_metadata(&p) {
            Ok(m) if m.file_type().is_symlink() => return FolderState::Symlink,
            Ok(m) if !m.is_dir() => return FolderState::NotAFolder,
            Ok(_) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return FolderState::Missing,
            Err(_) => return FolderState::Unreadable,
        }
    }
    match std::fs::read_dir(local) {
        Ok(_) => FolderState::Ok,
        Err(_) => FolderState::Unreadable,
    }
}

/// What looking for a file found.
#[derive(Debug, PartialEq, Eq)]
enum Found {
    /// A regular file of this size, here.
    File(u64, PathBuf),
    /// Nothing (or not a file) there.
    Missing,
    /// A symbolic link on the way, or the file is one.
    Symlink,
    Unreadable(String),
}

/// Looks for the file `rel` (relative, as the catalog records it) below
/// the folder `root`, which was checked already: no component below it
/// may be a symbolic link.
fn find_file(root: &Path, rel: &str) -> Found {
    let rel = Path::new(rel);
    let mut p = root.to_path_buf();
    let mut last = None;
    for c in rel.components() {
        let Component::Normal(name) = c else {
            return Found::Unreadable("not a path inside its folder".into());
        };
        p.push(name);
        match std::fs::symlink_metadata(&p) {
            Ok(m) if m.file_type().is_symlink() => return Found::Symlink,
            Ok(m) => last = Some(m),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Found::Missing,
            Err(e) => return Found::Unreadable(e.to_string()),
        }
    }
    match last {
        Some(m) if m.is_file() => Found::File(m.len(), p),
        Some(_) => Found::Missing,
        None => Found::Unreadable("no file name".into()),
    }
}

fn sha256_of(path: &Path) -> std::io::Result<Vec<u8>> {
    let mut f = File::open(path)?;
    let mut sha = Sha256::new();
    let mut buf = vec![0u8; 256 * 1024];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        sha.update(&buf[..n]);
    }
    Ok(sha.finalize().to_vec())
}

/// SplitMix64's finaliser: a fixed mix of 64 bits, the same on every
/// machine and in every version.
fn mix(mut z: u64) -> u64 {
    z = z.wrapping_add(0x9E37_79B9_7F4A_7C15);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

/// The place of a file in the draw of `seed`: the files with the lowest
/// are taken. It depends only on the seed, the file's table and its row,
/// so the same seed draws the same files of the same catalog, whatever
/// order they are read in.
fn rank(seed: u64, folder: WrittenIn, id: i64) -> u64 {
    let table: u64 = match folder {
        WrittenIn::Photos | WrittenIn::SharedAlbums => 1,
        WrittenIn::Files => 2,
    };
    let row = id as u64;
    mix(seed ^ mix((table << 56) ^ row))
}

/// How many of an account's files the sample takes.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Sampling {
    /// 1%, at least 50, at most 2,000.
    Default,
    /// This percent of the files, rounded up.
    Percent(f64),
    Full,
}

impl Sampling {
    fn size(self, files: usize) -> usize {
        let n = match self {
            Self::Default => (files * DEFAULT_PERCENT)
                .div_ceil(100)
                .clamp(DEFAULT_MIN, DEFAULT_MAX),
            Self::Percent(p) => (files as f64 * p / 100.0).ceil() as usize,
            Self::Full => files,
        };
        n.min(files)
    }

    fn word(self) -> &'static str {
        match self {
            Self::Default => "default",
            Self::Percent(_) => "percent",
            Self::Full => "full",
        }
    }
}

/// The rows of `files` the sample of `seed` takes.
fn draw(seed: u64, files: &[icv_catalog::WrittenFile], n: usize) -> HashSet<(bool, i64)> {
    let mut ranked: Vec<(u64, bool, i64)> = files
        .iter()
        .map(|f| {
            (
                rank(seed, f.folder, f.id),
                f.folder == WrittenIn::Files,
                f.id,
            )
        })
        .collect();
    ranked.sort_unstable();
    ranked
        .into_iter()
        .take(n)
        .map(|(_, drive, id)| (drive, id))
        .collect()
}

/// A seed when none is given: small enough to type.
fn new_seed() -> u64 {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let low = nanos as u64;
    mix(low ^ (u64::from(std::process::id()) << 32)) >> 32
}

/// A folder of the caller's for the copy of the database, removed when
/// dropped.
struct Scratch(PathBuf);

impl Scratch {
    fn new() -> std::io::Result<Self> {
        let base = std::env::temp_dir();
        let pid = std::process::id();
        let start = new_seed();
        for n in 0..100u64 {
            let p = base.join(format!(
                "icloud-vault-restore-check-{pid}-{}",
                start.wrapping_add(n)
            ));
            let mut b = std::fs::DirBuilder::new();
            #[cfg(unix)]
            std::os::unix::fs::DirBuilderExt::mode(&mut b, 0o700);
            match b.create(&p) {
                Ok(()) => return Ok(Self(p)),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
                Err(e) => return Err(e),
            }
        }
        Err(std::io::Error::other("cannot make a temporary folder"))
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

// ---------------------------------------------------------------------------
// The report

#[derive(Debug, Default, Serialize)]
struct Report {
    /// `ok`, `problems` or `unusable`.
    result: &'static str,
    /// The copy of the data folder.
    data: String,
    /// Why the copy cannot be used.
    #[serde(skip_serializing_if = "Option::is_none")]
    reason: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    catalog: Option<CatalogReport>,
    #[serde(skip_serializing_if = "Option::is_none")]
    master_key: Option<KeyReport>,
    folders: Vec<FolderReport>,
    #[serde(skip_serializing_if = "Option::is_none")]
    files: Option<Tally>,
    #[serde(skip_serializing_if = "Option::is_none")]
    sample: Option<SampleReport>,
    accounts: Vec<AccountReport>,
    /// The first problem files (`--limit`), in the order they were found.
    problems: Vec<ProblemFile>,
    /// Problem files beyond those listed.
    problems_not_listed: u64,
}

#[derive(Debug, Serialize)]
struct CatalogReport {
    /// The copy's version.
    version: i64,
    /// The version this program writes (and the newest it reads).
    program_version: i64,
    /// The copy is older and was upgraded, on a temporary copy, to be read.
    upgraded: bool,
    /// The copy had a WAL file, which was read with it.
    with_wal: bool,
    /// The program the copy says last worked on it, if it says.
    #[serde(skip_serializing_if = "Option::is_none")]
    written_by: Option<String>,
}

#[derive(Debug, Default, Serialize)]
struct Opened {
    total: u64,
    opened: u64,
}

#[derive(Debug, Serialize)]
struct FailedSignIn {
    account: i64,
    name: String,
    /// `session` or `password`.
    kind: &'static str,
}

#[derive(Debug, Serialize)]
struct KeyReport {
    /// Where the key was read from.
    source: String,
    /// `ok`, `nothing_sealed`, `missing`, `unreadable`, `invalid` or
    /// `does_not_open`.
    state: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    detail: Option<String>,
    apple_sign_ins: Opened,
    apple_sign_ins_not_opened: Vec<FailedSignIn>,
    two_step: Opened,
    webhooks: Opened,
    channels: Opened,
}

impl KeyReport {
    fn all_open(&self) -> bool {
        [
            &self.apple_sign_ins,
            &self.two_step,
            &self.webhooks,
            &self.channels,
        ]
        .iter()
        .all(|o| o.opened == o.total)
    }
}

#[derive(Debug, Serialize)]
struct FolderReport {
    account: i64,
    name: String,
    /// `photos`, `shared_albums` or `files`.
    kind: WrittenIn,
    /// As the catalog has it.
    path: String,
    /// Where it was looked for.
    checked_at: String,
    state: FolderState,
    /// Files the catalog records as written in it.
    files: u64,
    /// It counts as a problem: not usable, or missing while files should
    /// be in it.
    problem: bool,
}

/// Counts of files.
#[derive(Debug, Default, Clone, Serialize)]
struct Tally {
    files: u64,
    bytes: u64,
    /// There, of the recorded size, and (if in the sample) of the recorded
    /// SHA-256.
    ok: u64,
    missing: u64,
    wrong_size: u64,
    wrong_hash: u64,
    /// A symbolic link on the way, or the file is one.
    symlinks: u64,
    unreadable: u64,
    /// In folders that cannot be used: not looked for one by one.
    in_unusable_folders: u64,
    in_unusable_folders_bytes: u64,
    /// The sample: drawn, and of those, read in full.
    drawn: u64,
    hashed: u64,
    hashed_bytes: u64,
    /// Drawn and found, but without a recorded SHA-256 (size only).
    without_hash: u64,
}

impl Tally {
    fn problems(&self) -> u64 {
        self.missing
            + self.wrong_size
            + self.wrong_hash
            + self.symlinks
            + self.unreadable
            + self.in_unusable_folders
    }

    fn add(&mut self, o: &Self) {
        self.files += o.files;
        self.bytes += o.bytes;
        self.ok += o.ok;
        self.missing += o.missing;
        self.wrong_size += o.wrong_size;
        self.wrong_hash += o.wrong_hash;
        self.symlinks += o.symlinks;
        self.unreadable += o.unreadable;
        self.in_unusable_folders += o.in_unusable_folders;
        self.in_unusable_folders_bytes += o.in_unusable_folders_bytes;
        self.drawn += o.drawn;
        self.hashed += o.hashed;
        self.hashed_bytes += o.hashed_bytes;
        self.without_hash += o.without_hash;
    }
}

#[derive(Debug, Serialize)]
struct SampleReport {
    seed: u64,
    /// `default`, `percent` or `full`.
    mode: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    percent: Option<f64>,
    drawn: u64,
    hashed: u64,
    hashed_bytes: u64,
    /// Of all the files and bytes the catalog records as written.
    share_of_files: f64,
    share_of_bytes: f64,
}

#[derive(Debug, Serialize)]
struct AccountReport {
    id: i64,
    name: String,
    #[serde(flatten)]
    tally: Tally,
}

#[derive(Debug, Serialize)]
struct ProblemFile {
    account: i64,
    kind: WrittenIn,
    /// As the catalog has it (in the container).
    path: String,
    /// Where it was looked for.
    checked_at: String,
    /// `missing`, `size`, `hash`, `symlink` or `unreadable`.
    problem: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    expected_size: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    found_size: Option<u64>,
    /// What a check of the service had already found wrong with it before
    /// the copy was made, if anything.
    #[serde(skip_serializing_if = "Option::is_none")]
    known: Option<CheckProblem>,
}

// ---------------------------------------------------------------------------
// The checks

/// Runs the rehearsal and prints its report; returns the exit code.
pub fn run(args: &RestoreCheckArgs, json: bool) -> u8 {
    let mut report = Report {
        data: args.data.display().to_string(),
        ..Report::default()
    };
    let code = match rehearse(args, &mut report) {
        Ok(code) => code,
        Err(why) => {
            report.result = "unusable";
            report.reason = Some(why);
            UNUSABLE
        }
    };
    if json {
        match serde_json::to_string_pretty(&report) {
            Ok(s) => println!("{s}"),
            Err(e) => eprintln!("cannot encode the result: {e}"),
        }
    } else {
        print!("{}", text(&report, args));
    }
    code
}

fn rehearse(args: &RestoreCheckArgs, report: &mut Report) -> Result<u8, String> {
    let maps = &args.maps;
    let sampling = match (args.full, args.sample) {
        (true, _) => Sampling::Full,
        (false, Some(p)) => Sampling::Percent(p),
        (false, None) => Sampling::Default,
    };
    let data = &args.data;
    match std::fs::metadata(data) {
        Ok(m) if m.is_dir() => {}
        Ok(_) => return Err(format!("{} is not a folder", data.display())),
        Err(e) => return Err(format!("cannot read {}: {e}", data.display())),
    }
    // A data folder a running service holds is not a copy.
    let _lock = check_lock(data)?;
    let scratch = Scratch::new().map_err(|e| {
        format!(
            "cannot make a temporary folder in {}: {e}",
            std::env::temp_dir().display()
        )
    })?;
    let canonical = |p: &Path| std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
    let scratch_at = canonical(&scratch.0);
    let inside = std::iter::once(data.clone())
        .chain(maps.iter().map(|m| m.to.clone()))
        .map(|p| canonical(&p))
        .find(|p| scratch_at.starts_with(p));
    if let Some(p) = inside {
        return Err(format!(
            "the temporary folder {} is inside {}, which is only to be read; \
             set TMPDIR to a folder elsewhere",
            scratch.0.display(),
            p.display()
        ));
    }

    // 1. The catalog's version.
    let copy = icv_catalog::open_copy(&data.join("icloud-vault.db"), &scratch.0)
        .map_err(|e| refusal(&e))?;
    report.catalog = Some(CatalogReport {
        version: copy.found,
        program_version: icv_catalog::latest_schema_version(),
        upgraded: copy.upgraded(),
        with_wal: copy.with_wal,
        written_by: copy.written_by.as_ref().map(|p| p.version.clone()),
    });
    let reader = copy.catalog.reader().map_err(|e| e.to_string())?;
    let accounts = reader.accounts().map_err(|e| e.to_string())?;
    let sealed = reader.sealed_values().map_err(|e| e.to_string())?;
    let mut written = Vec::with_capacity(accounts.len());
    for a in &accounts {
        written.push(reader.written_files(a.id).map_err(|e| e.to_string())?);
    }
    drop(reader);
    drop(copy);
    drop(scratch);

    // 2. The master key.
    let key = check_key(data, &sealed, &accounts);
    let key_ok = key.all_open();
    report.master_key = Some(key);

    // 3. The folders.
    let mut usable: HashMap<(i64, WrittenIn), Option<(PathBuf, String)>> = HashMap::new();
    for (a, files) in accounts.iter().zip(&written) {
        for (kind, path) in folders_of(a) {
            let local_of = |p: &str| locate(maps, Path::new(p));
            let (local, base) = local_of(&path);
            let state = check_folder(&base, &local);
            let count = files.iter().filter(|f| f.folder == kind).count() as u64;
            let problem = match state {
                FolderState::Ok => false,
                FolderState::Missing => count > 0,
                _ => true,
            };
            usable.insert(
                (a.id.get(), kind),
                (state == FolderState::Ok).then(|| (local.clone(), path.clone())),
            );
            report.folders.push(FolderReport {
                account: a.id.get(),
                name: a.display_name.clone(),
                kind,
                path,
                checked_at: local.display().to_string(),
                state,
                files: count,
                problem,
            });
        }
    }

    // 4. The files.
    let seed = args.seed.unwrap_or_else(new_seed);
    let total: u64 = written.iter().map(|w| w.len() as u64).sum();
    let mut done = 0u64;
    let mut last_note = Instant::now();
    let mut totals = Tally::default();
    for (a, files) in accounts.iter().zip(&written) {
        let mut t = Tally::default();
        let n = sampling.size(files.len());
        let sample = draw(seed, files, n);
        t.drawn = sample.len() as u64;
        for f in files {
            done += 1;
            if last_note.elapsed() > Duration::from_secs(10) {
                tracing::info!("checked {done} of {total} files");
                last_note = Instant::now();
            }
            let size = f.size.and_then(|s| u64::try_from(s).ok());
            t.files += 1;
            t.bytes += size.unwrap_or(0);
            let Some(Some((root, root_text))) = usable.get(&(a.id.get(), f.folder)) else {
                t.in_unusable_folders += 1;
                t.in_unusable_folders_bytes += size.unwrap_or(0);
                continue;
            };
            let mut problem = |what: &'static str, found: Option<u64>, at: &Path| {
                if report.problems.len() < args.limit {
                    report.problems.push(ProblemFile {
                        account: a.id.get(),
                        kind: f.folder,
                        path: format!("{}/{}", root_text.trim_end_matches('/'), f.local_path),
                        checked_at: at.display().to_string(),
                        problem: what,
                        expected_size: f.size,
                        found_size: found,
                        known: f.problem,
                    });
                } else {
                    report.problems_not_listed += 1;
                }
            };
            let at = root.join(&f.local_path);
            match find_file(root, &f.local_path) {
                Found::Missing => {
                    t.missing += 1;
                    problem("missing", None, &at);
                }
                Found::Symlink => {
                    t.symlinks += 1;
                    problem("symlink", None, &at);
                }
                Found::Unreadable(e) => {
                    tracing::debug!(path = %at.display(), error = %e, "cannot read");
                    t.unreadable += 1;
                    problem("unreadable", None, &at);
                }
                Found::File(len, path) => {
                    if size.is_some_and(|s| s != len) {
                        t.wrong_size += 1;
                        problem("size", Some(len), &path);
                        continue;
                    }
                    let drawn = sample.contains(&(f.folder == WrittenIn::Files, f.id));
                    match (&f.sha256, drawn) {
                        (_, false) => t.ok += 1,
                        (None, true) => {
                            t.without_hash += 1;
                            t.ok += 1;
                        }
                        (Some(want), true) => match sha256_of(&path) {
                            Ok(got) => {
                                t.hashed += 1;
                                t.hashed_bytes += len;
                                if &got == want {
                                    t.ok += 1;
                                } else {
                                    t.wrong_hash += 1;
                                    problem("hash", Some(len), &path);
                                }
                            }
                            Err(e) => {
                                tracing::debug!(path = %path.display(), error = %e, "cannot read");
                                t.unreadable += 1;
                                problem("unreadable", Some(len), &path);
                            }
                        },
                    }
                }
            }
        }
        totals.add(&t);
        report.accounts.push(AccountReport {
            id: a.id.get(),
            name: a.display_name.clone(),
            tally: t,
        });
    }
    let share = |part: u64, whole: u64| {
        if whole == 0 {
            0.0
        } else {
            part as f64 / whole as f64
        }
    };
    report.sample = Some(SampleReport {
        seed,
        mode: sampling.word(),
        percent: match sampling {
            Sampling::Percent(p) => Some(p),
            _ => None,
        },
        drawn: totals.drawn,
        hashed: totals.hashed,
        hashed_bytes: totals.hashed_bytes,
        share_of_files: share(totals.hashed, totals.files),
        share_of_bytes: share(totals.hashed_bytes, totals.bytes),
    });
    let folders_ok = report.folders.iter().all(|f| !f.problem);
    let files_ok = totals.problems() == 0;
    report.files = Some(totals);
    Ok(if key_ok && folders_ok && files_ok {
        report.result = "ok";
        0
    } else {
        report.result = "problems";
        PROBLEMS
    })
}

/// Refuses a data folder whose lock a running service holds. The lock file
/// is opened to read and never made; the shared lock taken here is held
/// for the rehearsal, so that no service starts on the folder meanwhile.
fn check_lock(data: &Path) -> Result<Option<File>, String> {
    let path = data.join("icloud-vault.lock");
    let file = match File::open(&path) {
        Ok(f) => f,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => {
            tracing::warn!(path = %path.display(), error = %e, "cannot tell whether a service uses this folder");
            return Ok(None);
        }
    };
    match file.try_lock_shared() {
        Ok(()) => Ok(Some(file)),
        Err(std::fs::TryLockError::WouldBlock) => Err(format!(
            "a running service uses {} (it holds its lock): rehearse with a copy, \
             not with the folder in use",
            data.display()
        )),
        Err(std::fs::TryLockError::Error(e)) => {
            tracing::warn!(path = %path.display(), error = %e, "cannot tell whether a service uses this folder");
            Ok(None)
        }
    }
}

/// Why the copy's catalog cannot be used, in words.
fn refusal(e: &CopyRefusal) -> String {
    match e {
        CopyRefusal::TooNew {
            found,
            supported,
            written_by,
        } => match written_by {
            Some(p) => format!(
                "the catalog is version {found}, written by Vault for iCloud {}; this one \
                 ({}) reads up to version {supported}. Use the image of version {} or newer",
                p.version,
                crate::VERSION,
                p.version
            ),
            None => format!(
                "the catalog is version {found}, written by a newer version of Vault for \
                 iCloud; this one ({}) reads up to version {supported}. Use the image the \
                 copy was made with, or a newer one",
                crate::VERSION
            ),
        },
        e => e.to_string(),
    }
}

/// An account's folders: photos, then shared albums and files where it has
/// them.
fn folders_of(a: &Account) -> Vec<(WrittenIn, String)> {
    let mut out = vec![(WrittenIn::Photos, a.backup_dir.clone())];
    if let Some(d) = a.shared_albums_dir() {
        out.push((WrittenIn::SharedAlbums, d));
    }
    if let Some(d) = &a.files_dir {
        out.push((WrittenIn::Files, d.clone()));
    }
    out
}

/// Opens every sealed value with the master key the service would use
/// with this copy: `ICV_SECRET_KEY_FILE`, `ICV_SECRET_KEY`, else
/// `secret.key` in the copy (read only; never made).
fn check_key(data: &Path, sealed: &[icv_catalog::SealedValue], accounts: &[Account]) -> KeyReport {
    let source = KeySource::from_env(data);
    let (described, file) = match &source {
        KeySource::File(p) => (format!("ICV_SECRET_KEY_FILE ({})", p.display()), Some(p)),
        KeySource::Inline(_) => ("ICV_SECRET_KEY".to_owned(), None),
        KeySource::DataDir(p) => (p.display().to_string(), Some(p)),
    };
    let mut r = KeyReport {
        source: described,
        state: "ok",
        detail: None,
        apple_sign_ins: Opened::default(),
        apple_sign_ins_not_opened: Vec::new(),
        two_step: Opened::default(),
        webhooks: Opened::default(),
        channels: Opened::default(),
    };
    for v in sealed {
        match &v.owner {
            SealedOwner::Account { .. } => r.apple_sign_ins.total += 1,
            SealedOwner::User(_) => r.two_step.total += 1,
            SealedOwner::Integration(_) => r.webhooks.total += 1,
            SealedOwner::Channel(_) => r.channels.total += 1,
        }
    }
    let ring = match file {
        Some(p) if !p.exists() => Err(("missing", None)),
        Some(p) => KeyRing::load(&KeySource::File(p.clone()), true).map_err(key_error),
        None => KeyRing::load(&source, true).map_err(key_error),
    };
    let ring = match ring {
        Ok(ring) => ring,
        Err((state, detail)) => {
            if sealed.is_empty() {
                r.state = "nothing_sealed";
            } else {
                r.state = state;
                r.detail = detail;
                for v in sealed {
                    if let SealedOwner::Account { account, kind } = &v.owner {
                        r.apple_sign_ins_not_opened
                            .push(failed_sign_in(accounts, *account, kind));
                    }
                }
            }
            return r;
        }
    };
    if sealed.is_empty() {
        r.state = "nothing_sealed";
        return r;
    }
    for v in sealed {
        let (context, tally) = match &v.owner {
            SealedOwner::Account { account, kind } => (
                icv_server::secrets::account_context(*account, kind),
                &mut r.apple_sign_ins,
            ),
            SealedOwner::User(u) => (icv_server::secrets::totp_context(*u), &mut r.two_step),
            SealedOwner::Integration(i) => (icv_server::webhooks::context(*i), &mut r.webhooks),
            SealedOwner::Channel(c) => (icv_server::channels::context(*c), &mut r.channels),
        };
        if ring.open(&context, &v.blob, &v.key_id).is_ok() {
            tally.opened += 1;
        } else if let SealedOwner::Account { account, kind } = &v.owner {
            r.apple_sign_ins_not_opened
                .push(failed_sign_in(accounts, *account, kind));
        }
    }
    if !r.all_open() {
        r.state = "does_not_open";
    }
    r
}

fn key_error(e: SecretError) -> (&'static str, Option<String>) {
    match e {
        SecretError::Unreadable { reason, .. } => ("unreadable", Some(reason)),
        SecretError::Missing(_) => ("missing", None),
        e @ SecretError::Invalid { .. } => ("invalid", Some(e.to_string())),
        e => ("invalid", Some(e.to_string())),
    }
}

fn failed_sign_in(
    accounts: &[Account],
    account: icv_catalog::AccountId,
    kind: &str,
) -> FailedSignIn {
    FailedSignIn {
        account: account.get(),
        name: accounts
            .iter()
            .find(|a| a.id == account)
            .map(|a| a.display_name.clone())
            .unwrap_or_default(),
        kind: if kind == icv_server::secrets::ICLOUD_SESSION {
            "session"
        } else {
            "password"
        },
    }
}

// ---------------------------------------------------------------------------
// The report in words

/// `12,345`.
fn n(v: u64) -> String {
    let s = v.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// `1.2 GB` (powers of 1,000).
fn bytes(v: u64) -> String {
    const UNITS: [&str; 5] = ["KB", "MB", "GB", "TB", "PB"];
    if v < 1_000 {
        return format!("{v} bytes");
    }
    let mut x = v as f64 / 1_000.0;
    let mut unit = 0;
    while x >= 1_000.0 && unit < UNITS.len() - 1 {
        x /= 1_000.0;
        unit += 1;
    }
    format!("{x:.1} {}", UNITS[unit])
}

/// A share as a percentage, `0.4%`.
fn percent(share: f64) -> String {
    let p = share * 100.0;
    if p == 0.0 {
        "0%".into()
    } else if p < 0.1 {
        "under 0.1%".into()
    } else {
        format!("{p:.1}%")
    }
}

fn plural(count: u64, one: &str, many: &str) -> String {
    format!("{} {}", n(count), if count == 1 { one } else { many })
}

fn kind_words(k: WrittenIn) -> &'static str {
    match k {
        WrittenIn::Photos => "photos",
        WrittenIn::SharedAlbums => "shared albums",
        WrittenIn::Files => "files",
    }
}

fn text(r: &Report, args: &RestoreCheckArgs) -> String {
    use std::fmt::Write as _;
    let mut s = String::new();
    let _ = writeln!(
        s,
        "Restore rehearsal of {} (only read: nothing in it was changed)\n",
        r.data
    );
    if let Some(c) = &r.catalog {
        let how = if c.upgraded {
            format!(
                "version {}, from an earlier version of Vault for iCloud: it upgrades to version {} \
                 (tried on a temporary copy)",
                c.version, c.program_version
            )
        } else {
            format!(
                "version {}, as this version of Vault for iCloud writes it",
                c.version
            )
        };
        let wal = if c.with_wal {
            " It was read with its WAL file."
        } else {
            ""
        };
        let _ = writeln!(s, "1. Catalog: {how}.{wal}");
    }
    if let Some(k) = &r.master_key {
        let _ = writeln!(s, "2. Master key: {}", key_words(k));
    }
    if r.catalog.is_some() {
        let total = r.folders.len() as u64;
        let accounts = r.accounts.len() as u64;
        let bad: Vec<&FolderReport> = r.folders.iter().filter(|f| f.problem).collect();
        if bad.is_empty() {
            let _ = writeln!(
                s,
                "3. Folders: all {} of {} are there and readable.",
                plural(total, "folder", "folders"),
                plural(accounts, "account", "accounts")
            );
        } else {
            let _ = writeln!(
                s,
                "3. Folders: {} of {} cannot be used:",
                n(bad.len() as u64),
                plural(total, "folder", "folders")
            );
            for f in bad {
                let _ = writeln!(
                    s,
                    "   - {} ({}), {}: {} is {}{}; {} in it not checked",
                    f.name,
                    f.account,
                    kind_words(f.kind),
                    f.path,
                    f.state.words(),
                    looked_at(&f.path, &f.checked_at),
                    plural(f.files, "file", "files")
                );
            }
        }
        for f in r
            .folders
            .iter()
            .filter(|f| !f.problem && f.state != FolderState::Ok)
        {
            let _ = writeln!(
                s,
                "   - {} ({}), {}: {} is missing{}, but nothing was written in it; the service \
                 makes it again when needed",
                f.name,
                f.account,
                kind_words(f.kind),
                f.path,
                looked_at(&f.path, &f.checked_at)
            );
        }
    }
    if let (Some(t), Some(sample)) = (&r.files, &r.sample) {
        let _ = writeln!(
            s,
            "4. Files: {}, {}.",
            plural(t.files, "file", "files"),
            bytes(t.bytes)
        );
        if t.problems() == 0 {
            if t.files == 0 {
                let _ = writeln!(s, "   The catalog records none as written yet.");
            } else {
                let _ = writeln!(s, "   All are there with their recorded size.");
            }
        } else {
            let mut parts = Vec::new();
            for (count, words) in [
                (t.missing, "missing"),
                (t.wrong_size, "of another size"),
                (t.wrong_hash, "with other content"),
                (t.symlinks, "reached through a symbolic link"),
                (t.unreadable, "not readable"),
                (t.in_unusable_folders, "in folders that cannot be used"),
            ] {
                if count > 0 {
                    parts.push(format!("{} {words}", n(count)));
                }
            }
            let _ = writeln!(
                s,
                "   {} with a problem: {}.",
                plural(t.problems(), "file", "files"),
                parts.join(", ")
            );
        }
        let checked = match (sample.hashed, t.wrong_hash) {
            (0, _) => "none checked".to_owned(),
            (_, 0) => "all match".to_owned(),
            (_, 1) => "1 does not match".to_owned(),
            (_, bad) => format!("{} do not match", n(bad)),
        };
        let _ = writeln!(
            s,
            "   SHA-256 of {} ({} of the files, {} of the bytes): {checked}.",
            plural(sample.hashed, "file", "files"),
            percent(sample.share_of_files),
            percent(sample.share_of_bytes)
        );
        if t.without_hash > 0 {
            let _ = writeln!(
                s,
                "   {} of the sample have no recorded SHA-256: only their size was compared.",
                n(t.without_hash)
            );
        }
        let _ = writeln!(
            s,
            "   Seed {}: `--seed {}` draws the same files again.",
            sample.seed, sample.seed
        );
        for a in &r.accounts {
            let t = &a.tally;
            let share = |p: u64, w: u64| if w == 0 { 0.0 } else { p as f64 / w as f64 };
            let _ = writeln!(
                s,
                "   - {} ({}): {}, {}; {} with a problem; SHA-256 of {} ({})",
                a.name,
                a.id,
                plural(t.files, "file", "files"),
                bytes(t.bytes),
                n(t.problems()),
                n(t.hashed),
                percent(share(t.hashed, t.files))
            );
        }
    }
    if !r.problems.is_empty() {
        let all = r.problems.len() as u64 + r.problems_not_listed;
        let _ = writeln!(
            s,
            "\nProblem files ({}{}), by their path in the catalog:",
            n(all),
            if r.problems_not_listed > 0 {
                format!(
                    "; only the first {} listed, see --limit",
                    n(args.limit as u64)
                )
            } else {
                String::new()
            }
        );
        for p in &r.problems {
            let what = match p.problem {
                "missing" => "missing".to_owned(),
                "size" => format!(
                    "{} bytes, {} recorded",
                    n(p.found_size.unwrap_or(0)),
                    n(p.expected_size
                        .and_then(|s| u64::try_from(s).ok())
                        .unwrap_or(0))
                ),
                "hash" => "other content (SHA-256)".to_owned(),
                "symlink" => "reached through a symbolic link".to_owned(),
                _ => "not readable".to_owned(),
            };
            let known = p
                .known
                .map(|k| format!(" (known before the copy: {})", k.as_str()))
                .unwrap_or_default();
            let _ = writeln!(s, "  {}: {what}{known}", p.path);
        }
    }
    if !s.ends_with("\n\n") {
        let _ = writeln!(s);
    }
    match r.result {
        "ok" => {
            let _ = writeln!(s, "Everything passed.");
        }
        "problems" => {
            let _ = writeln!(s, "Something is missing or does not match (exit 1).");
        }
        _ => {
            let _ = writeln!(
                s,
                "The copy cannot be used: {} (exit 2).",
                r.reason.as_deref().unwrap_or("unknown")
            );
        }
    }
    s
}

fn looked_at(path: &str, at: &str) -> String {
    if path == at {
        String::new()
    } else {
        format!(" (looked for at {at})")
    }
}

fn key_words(k: &KeyReport) -> String {
    let opened = |o: &Opened, one: &str, many: &str| plural(o.total, one, many);
    let others = k.two_step.total + k.webhooks.total + k.channels.total;
    match k.state {
        "nothing_sealed" => "nothing is sealed with it, so there is nothing to open.".to_owned(),
        "ok" => {
            let mut parts = Vec::new();
            match k.apple_sign_ins.total {
                0 => {}
                1 => parts.push("the saved Apple sign-in".to_owned()),
                _ => parts.push(format!(
                    "all {}",
                    opened(&k.apple_sign_ins, "", "saved Apple sign-ins")
                )),
            }
            if others > 0 {
                let what = plural(others, "other sealed value", "other sealed values");
                parts.push(if parts.is_empty() && others > 1 {
                    format!("all {what}")
                } else {
                    what
                });
            }
            format!(
                "{} opens {}, here only: Apple is not contacted.",
                k.source,
                parts.join(" and ")
            )
        }
        state => {
            let why = match state {
                "missing" => format!("there is no key at {}", k.source),
                "unreadable" => format!(
                    "{} cannot be read ({})",
                    k.source,
                    k.detail.as_deref().unwrap_or("")
                ),
                "invalid" => format!("{} is not a valid key", k.source),
                _ => format!("{} does not open everything it sealed", k.source),
            };
            let mut s = format!("{why}.");
            let failed = |o: &Opened| o.total - o.opened;
            let all_failed = state != "does_not_open";
            let count = |o: &Opened| if all_failed { o.total } else { failed(o) };
            if count(&k.apple_sign_ins) > 0 {
                let names: Vec<String> = k
                    .apple_sign_ins_not_opened
                    .iter()
                    .map(|f| format!("{} ({}), {}", f.name, f.account, f.kind))
                    .collect();
                s.push_str(&format!(
                    "\n   - {} cannot be opened ({}): those accounts must be signed in to Apple \
                     again; nothing else of them is lost.",
                    plural(
                        count(&k.apple_sign_ins),
                        "saved Apple sign-in",
                        "saved Apple sign-ins"
                    ),
                    names.join("; ")
                ));
            }
            if count(&k.two_step) > 0 {
                s.push_str(&format!(
                    "\n   - {} cannot be opened: those users sign in with a recovery code, or an \
                     administrator turns their two-step verification off, and then set it up again.",
                    plural(count(&k.two_step), "two-step verification secret", "two-step verification secrets")
                ));
            }
            if count(&k.webhooks) > 0 {
                s.push_str(&format!(
                    "\n   - {} cannot be opened: those webhooks need a new key.",
                    plural(count(&k.webhooks), "webhook key", "webhook keys")
                ));
            }
            if count(&k.channels) > 0 {
                s.push_str(&format!(
                    "\n   - The settings of {} cannot be opened: set them up again.",
                    plural(
                        count(&k.channels),
                        "notification channel",
                        "notification channels"
                    )
                ));
            }
            s
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn map(t: &str) -> Map {
        parse_map(t).unwrap()
    }

    #[test]
    fn maps_match_whole_components_and_the_longest_wins() {
        let maps = [
            map("/icloud=/restore/icloud"),
            map("/icloud/ann/=/elsewhere/ann"),
        ];
        let at = |p: &str| locate(&maps, Path::new(p));
        assert_eq!(
            at("/icloud/bob/b@example.com/photos"),
            (
                PathBuf::from("/restore/icloud/bob/b@example.com/photos"),
                PathBuf::from("/restore/icloud")
            )
        );
        assert_eq!(
            at("/icloud/ann/photos"),
            (
                PathBuf::from("/elsewhere/ann/photos"),
                PathBuf::from("/elsewhere/ann")
            )
        );
        assert_eq!(at("/icloud").0, PathBuf::from("/restore/icloud"));
        // Not a component of /icloud.
        assert_eq!(
            at("/icloud2/x"),
            (PathBuf::from("/icloud2/x"), PathBuf::from("/"))
        );
        for bad in ["icloud=/x", "/icloud", "/icloud=x", "/icloud/../etc=/x"] {
            assert!(parse_map(bad).is_err(), "{bad}");
        }
        // A `.` in the middle is no step at all.
        assert_eq!(map("/a=/b/./c").to, PathBuf::from("/b/c"));
    }

    #[test]
    fn the_default_sample_is_one_percent_between_fifty_and_two_thousand() {
        assert_eq!(Sampling::Default.size(0), 0);
        assert_eq!(Sampling::Default.size(30), 30);
        assert_eq!(Sampling::Default.size(4_000), 50);
        assert_eq!(Sampling::Default.size(10_001), 101);
        assert_eq!(Sampling::Default.size(1_000_000), 2_000);
        assert_eq!(Sampling::Percent(10.0).size(1_000_000), 100_000);
        assert_eq!(Sampling::Percent(10.0).size(15), 2);
        assert_eq!(Sampling::Percent(0.0).size(15), 0);
        assert_eq!(Sampling::Full.size(15), 15);
    }

    #[test]
    fn a_seed_draws_the_same_files_whatever_their_order() {
        let file = |folder, id| icv_catalog::WrittenFile {
            folder,
            id,
            local_path: String::new(),
            size: None,
            sha256: None,
            problem: None,
        };
        let mut files: Vec<_> = (1..=500)
            .map(|i| file(WrittenIn::Photos, i))
            .chain((1..=500).map(|i| file(WrittenIn::Files, i)))
            .collect();
        let a = draw(7, &files, 50);
        assert_eq!(a.len(), 50);
        files.reverse();
        assert_eq!(draw(7, &files, 50), a);
        assert_ne!(draw(8, &files, 50), a);
        // The tables' rows are told apart.
        assert!(a.iter().any(|(drive, _)| *drive) && a.iter().any(|(drive, _)| !*drive));
        // Fixed across versions and machines.
        assert_eq!(mix(0), 0xE220_A839_7B1D_CDAF);
    }

    #[test]
    fn numbers_read_well() {
        assert_eq!(n(0), "0");
        assert_eq!(n(1_234_567), "1,234,567");
        assert_eq!(bytes(999), "999 bytes");
        assert_eq!(bytes(1_500_000_000), "1.5 GB");
        assert_eq!(percent(0.0), "0%");
        assert_eq!(percent(0.0004), "under 0.1%");
        assert_eq!(percent(0.0123), "1.2%");
    }
}
