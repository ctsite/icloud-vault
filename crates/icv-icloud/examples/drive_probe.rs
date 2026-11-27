//! Reads iCloud Drive with a saved session and prints what Apple answers,
//! reduced to its structure: field names, types, counts and sizes, never
//! names or contents.
//!
//! ```text
//! drive_probe --state-dir DIR --capture-dir DIR --download-dir DIR discover
//! drive_probe ... list --id DRIVEWSID | --snapshot FILE --pick N
//! drive_probe ... details --id DRIVEWSID... | --snapshot FILE --pick N...
//! drive_probe ... tree [--max-requests N] [--batch N] [--apps] [--trash]
//! drive_probe ... download --snapshot FILE --pick N [--max-bytes N] [--range-test]
//!                 [--resume-test] [--relist] [--thumbnail]
//! drive_probe ... raw --service docws --path /ws/...      (GET only)
//! drive_probe ... cloudkit [--rebaseline]                  (zones; changed since the baseline)
//! drive_probe ... changes --zone NAME [--fresh | --from-listed] [--no-store] [--max-pages N]
//! drive_probe ... ck-item --snapshot FILE --pick N [--download fileContent]
//! drive_probe ... errors
//! drive_probe ... show SNAPSHOT            (offline)
//! drive_probe ... diff SNAPSHOT SNAPSHOT   (offline)
//! ```
//!
//! `tree` walks the drive breadth first and writes `snapshot.json` into its
//! capture directory: every item it saw, with its ids, parent, etag, type,
//! size and dates. `show` prints a snapshot as a numbered table without
//! names, and `--pick N` refers to row N. `diff` compares two snapshots, so
//! a rename, a move, an edit or a deletion made between two walks shows up
//! as what changed on which ids.
//!
//! The session is read from `DIR/session.json` (written by `auth_probe`) and
//! saved back after every run, because `/validate` renews its cookies. The
//! probe never signs in, and it only reads: no request it sends changes
//! anything in iCloud. It stops at the first sign that the session was
//! rejected or that Apple is throttling, and it waits between requests.
//!
//! Every response is written in full to the capture directory and the
//! downloads to the download directory. Both hold personal data: keep them
//! private (the probe creates them with mode 0700 and the files with 0600).

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fs::{self, OpenOptions};
use std::io::Write as _;
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use anyhow::{Context, Result, bail};
use clap::{Parser, Subcommand, ValueEnum};
use icv_icloud::auth::{Exchange, Observer};
use icv_icloud::drive::{
    CLOUDKIT_CONTAINER, DriveClient, DriveError, FolderRequest, ROOT_ID, Service, TRASH_ID,
};
use icv_icloud::photos::{ByteRange, Database, FileChecksum, SyncToken, ZoneCursor, ZoneId};
use icv_icloud::{AccountLogin, AuthClient, Realm, SessionState};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use unicode_normalization::{is_nfc, is_nfd};

/// Pause between two requests.
const PAUSE: Duration = Duration::from_millis(400);

#[derive(Parser)]
struct Args {
    /// Where `session.json` is kept.
    #[arg(long)]
    state_dir: PathBuf,
    /// Where raw responses and snapshots are written.
    #[arg(long)]
    capture_dir: PathBuf,
    /// Where downloaded files are written.
    #[arg(long)]
    download_dir: PathBuf,
    /// The account is in mainland China.
    #[arg(long)]
    china: bool,
    #[command(subcommand)]
    command: Command,
}

#[derive(Clone, Copy, ValueEnum)]
enum Svc {
    Drivews,
    Docws,
}

#[derive(clap::Args, Clone)]
struct Pick {
    /// A `drivewsid`.
    #[arg(long)]
    id: Option<String>,
    /// A snapshot written by `tree`.
    #[arg(long)]
    snapshot: Option<PathBuf>,
    /// Row of the snapshot (as `show` numbers them).
    #[arg(long)]
    pick: Option<usize>,
}

#[derive(Subcommand)]
enum Command {
    /// The drive's services, its root, Recently Deleted and the app libraries.
    Discover,
    /// `retrieveItemDetailsInFolders` for one folder.
    List {
        #[command(flatten)]
        pick: Pick,
    },
    /// `retrieveItemDetails` for some items (no children).
    Details {
        #[arg(long = "id")]
        ids: Vec<String>,
        #[arg(long)]
        snapshot: Option<PathBuf>,
        #[arg(long = "pick")]
        picks: Vec<usize>,
    },
    /// Walk the drive breadth first and write a snapshot.
    Tree {
        /// Stop after this many listing requests.
        #[arg(long, default_value_t = 40)]
        max_requests: usize,
        /// Folders per listing request.
        #[arg(long, default_value_t = 1)]
        batch: usize,
        /// Also walk the app libraries (`retrieveAppLibraries`).
        #[arg(long)]
        apps: bool,
        /// Also list Recently Deleted.
        #[arg(long)]
        trash: bool,
    },
    /// Get a file's download token and download it (or a part of it).
    Download {
        #[command(flatten)]
        pick: Pick,
        /// Download at most this many bytes (with a range) instead of the file.
        #[arg(long)]
        max_bytes: Option<u64>,
        /// Also request three ranges of the file and compare them.
        #[arg(long)]
        range_test: bool,
        /// Also break off a download half way and resume it with a range.
        #[arg(long)]
        resume_test: bool,
        /// List the item again afterwards, to see whether reading it changed
        /// its etag or its last-opened time.
        #[arg(long)]
        relist: bool,
        /// Also download the token's thumbnail, if it has one.
        #[arg(long)]
        thumbnail: bool,
    },
    /// One GET on drivews or docws.
    Raw {
        #[arg(long, value_enum)]
        service: Svc,
        #[arg(long)]
        path: String,
        /// Label for the capture file.
        #[arg(long)]
        label: Option<String>,
    },
    /// `zones/list` and `changes/database` of iCloud Drive's CloudKit
    /// container. The first run stores every token as the baseline; later
    /// runs show what changed since it and keep it, unless `--rebaseline`.
    Cloudkit {
        #[arg(long)]
        rebaseline: bool,
    },
    /// `changes/zone` of a zone of iCloud Drive's CloudKit container, from
    /// the stored token, the baseline (`--from-listed`) or the start.
    Changes {
        #[arg(long, default_value = "com.apple.CloudDocs")]
        zone: String,
        #[arg(long)]
        fresh: bool,
        /// Start from the token `zones/list` gave in the `cloudkit` run.
        #[arg(long)]
        from_listed: bool,
        /// Do not store where this walk ended.
        #[arg(long)]
        no_store: bool,
        #[arg(long, default_value_t = 200)]
        limit: u32,
        #[arg(long, default_value_t = 5)]
        max_pages: u64,
    },
    /// `records/lookup` of an item's CloudKit records (`documentStructure/`
    /// and `documentContent/`, or `directory/` for a folder), then a download
    /// of an asset field of the content record with its `downloadURL`.
    CkItem {
        #[command(flatten)]
        pick: Pick,
        /// Asset field to download (`fileContent`, `thumb1024`, `xattr`).
        #[arg(long)]
        download: Option<String>,
    },
    /// A few requests that are expected to fail, to see the error shapes.
    Errors,
    /// Offline: print a snapshot as a table without names.
    Show { snapshot: PathBuf },
    /// Offline: what changed between two snapshots.
    Diff { before: PathBuf, after: PathBuf },
}

#[derive(Default, Serialize, Deserialize)]
struct Tokens {
    /// Where the last `changes` walk of each zone ended.
    #[serde(default)]
    zones: BTreeMap<String, SyncToken>,
    /// The tokens `zones/list` gave, kept as a baseline for later deltas.
    #[serde(default)]
    listed: BTreeMap<String, SyncToken>,
    /// `changes/database` tokens.
    #[serde(default)]
    databases: BTreeMap<String, SyncToken>,
}

/// What `tree` writes: every item seen, once.
#[derive(Default, Serialize, Deserialize)]
struct Snapshot {
    taken_at: u64,
    requests: usize,
    complete: bool,
    /// The folder objects as listed (without their `items`).
    folders: Vec<Value>,
    /// Every child seen in a listing, in order.
    items: Vec<SnapItem>,
}

#[derive(Clone, Serialize, Deserialize)]
struct SnapItem {
    depth: usize,
    /// The `drivewsid` of the folder it was listed in.
    listed_in: String,
    raw: Value,
}

impl SnapItem {
    fn s(&self, key: &str) -> Option<&str> {
        self.raw.get(key).and_then(Value::as_str)
    }
    fn id(&self) -> &str {
        self.s("drivewsid").unwrap_or("")
    }
}

#[tokio::main]
async fn main() -> Result<()> {
    let args = Args::parse();
    match &args.command {
        Command::Show { snapshot } => return show(&read_snapshot(snapshot)?),
        Command::Diff { before, after } => {
            return diff(&read_snapshot(before)?, &read_snapshot(after)?);
        }
        _ => {}
    }
    for dir in [&args.state_dir, &args.capture_dir, &args.download_dir] {
        create_private_dir(dir)?;
    }
    let session_path = args.state_dir.join("session.json");
    let state = load_state(&session_path)?;
    let realm = if args.china {
        Realm::china()
    } else {
        Realm::global()
    };
    let run = format!("{}-{}", unix_now(), command_name(&args.command));
    let capture = Capture::new(&args.capture_dir.join(&run))?;
    println!("run {run}");

    let mut auth = AuthClient::new(realm, state)?.with_observer(capture.observer());
    let result = run_command(&args, &mut auth, &capture, &run).await;
    save_state(&session_path, &auth.state())?;
    let requests = capture.count.load(Ordering::SeqCst);
    println!("requests: {requests}");
    append_line(
        &args.capture_dir.join("requests.log"),
        &format!("{run} {requests}"),
    )?;
    if let Err(e) = &result {
        println!("stopped: {e:#}");
    }
    result
}

fn command_name(c: &Command) -> &'static str {
    match c {
        Command::Discover => "discover",
        Command::List { .. } => "list",
        Command::Details { .. } => "details",
        Command::Tree { .. } => "tree",
        Command::Download { .. } => "download",
        Command::Raw { .. } => "raw",
        Command::Cloudkit { .. } => "cloudkit",
        Command::Changes { .. } => "changes",
        Command::Errors => "errors",
        Command::CkItem { .. } => "ck-item",
        Command::Show { .. } => "show",
        Command::Diff { .. } => "diff",
    }
}

async fn run_command(
    args: &Args,
    auth: &mut AuthClient,
    capture: &Capture,
    run: &str,
) -> Result<()> {
    let Some(login) = auth.validate().await? else {
        bail!("the saved session is not valid; it has to be renewed with auth_probe");
    };
    if !login.is_trusted() {
        bail!("the session is not fully signed in");
    }
    report_services(&login);
    match &args.command {
        Command::Cloudkit { rebaseline } => {
            let tokens_path = args.capture_dir.join("tokens.json");
            return cloudkit(auth, &login, capture, &tokens_path, *rebaseline).await;
        }
        Command::CkItem { pick, download } => {
            let item = resolve_item(pick)?;
            let dir = args.download_dir.join(run);
            create_private_dir(&dir)?;
            return ck_item(auth, &login, capture, &item, download.as_deref(), &dir).await;
        }
        Command::Changes {
            zone,
            fresh,
            from_listed,
            no_store,
            limit,
            max_pages,
        } => {
            let tokens_path = args.capture_dir.join("tokens.json");
            return changes(
                auth,
                &login,
                capture,
                zone,
                Start {
                    fresh: *fresh,
                    from_listed: *from_listed,
                    store: !*no_store,
                },
                *limit,
                *max_pages,
                &tokens_path,
            )
            .await;
        }
        _ => {}
    }
    let drive = auth.drive_client(&login)?.with_observer(capture.observer());
    match &args.command {
        Command::Discover => discover(&drive).await,
        Command::List { pick } => {
            let (id, share) = resolve(pick)?;
            let folders = stop(
                drive
                    .folders_json(&[FolderRequest {
                        drivewsid: id,
                        share_id: share,
                    }])
                    .await,
            )?;
            for f in &folders {
                describe_folder(f);
            }
            Ok(())
        }
        Command::Details {
            ids,
            snapshot,
            picks,
        } => {
            let mut all = ids.clone();
            if let Some(path) = snapshot {
                let snap = read_snapshot(path)?;
                for p in picks {
                    all.push(snap.items.get(*p).context("no such row")?.id().to_owned());
                }
            }
            let refs: Vec<&str> = all.iter().map(String::as_str).collect();
            let items = stop(drive.details_json(&refs).await)?;
            println!("details: asked {}, got {}", refs.len(), items.len());
            for (i, it) in items.iter().enumerate() {
                println!("  [{i}] {}", item_line(it));
                println!("      keys {}", keys_shape(it));
            }
            Ok(())
        }
        Command::Tree {
            max_requests,
            batch,
            apps,
            trash,
        } => {
            tree(
                &drive,
                &args.capture_dir.join(run),
                *max_requests,
                (*batch).max(1),
                *apps,
                *trash,
            )
            .await
        }
        Command::Download {
            pick,
            max_bytes,
            range_test,
            resume_test,
            relist,
            thumbnail,
        } => {
            let item = resolve_item(pick)?;
            let dir = args.download_dir.join(run);
            create_private_dir(&dir)?;
            download(
                &drive,
                &item,
                &dir,
                *max_bytes,
                *range_test,
                *resume_test,
                *relist,
                *thumbnail,
            )
            .await
        }
        Command::Raw {
            service,
            path,
            label,
        } => {
            capture.set_label(label.as_deref().unwrap_or("raw"));
            let service = match service {
                Svc::Drivews => Service::Drivews,
                Svc::Docws => Service::Docws,
            };
            match stop(drive.get_raw(service, path).await) {
                Ok(v) => println!("raw: {}", shape(&v, None, 0)),
                Err(e) => return Err(e),
            }
            Ok(())
        }
        Command::Errors => errors(&drive).await,
        Command::Cloudkit { .. }
        | Command::CkItem { .. }
        | Command::Changes { .. }
        | Command::Show { .. }
        | Command::Diff { .. } => unreachable!(),
    }
}

/// Stops on a session problem or throttling; other errors are returned as
/// they are.
fn stop<T>(r: Result<T, DriveError>) -> Result<T> {
    match r {
        Err(e) if e.is_session_problem() || e.is_throttling() => {
            Err(anyhow::anyhow!(e).context("stopping: session rejected or throttled"))
        }
        Err(e) => Err(anyhow::anyhow!(e)),
        Ok(v) => Ok(v),
    }
}

fn report_services(login: &AccountLogin) {
    let web = login.raw.get("webservices");
    let mut names: Vec<String> = Vec::new();
    for name in [
        "drivews",
        "docws",
        "ubiquity",
        "iworkthumbnailws",
        "iworkexportws",
        "cksharews",
        "archivews",
        "ckdatabasews",
    ] {
        if let Some(ws) = web.and_then(|w| w.get(name)) {
            let host = ws
                .get("url")
                .and_then(Value::as_str)
                .and_then(|u| url::Url::parse(u).ok())
                .and_then(|u| u.host_str().map(mask_partition));
            names.push(format!(
                "{name} [{} {:?} pcs {:?}]",
                host.unwrap_or_default(),
                ws.get("status").and_then(Value::as_str),
                ws.get("pcsRequired").and_then(Value::as_bool)
            ));
        }
    }
    println!("services: {}", names.join(", "));
    println!(
        "account: ADP {}, web access {:?}",
        login.adp_enabled, login.web_access_allowed
    );
}

// ---------------------------------------------------------------- discover

async fn discover(drive: &DriveClient) -> Result<()> {
    for id in [ROOT_ID, TRASH_ID] {
        println!("== {id}");
        if let Some(folders) = stop_or_report(drive.folders_json(&[FolderRequest::new(id)]).await)?
        {
            folders.iter().for_each(describe_folder);
        }
        pause().await;
    }
    println!("== retrieveAppLibraries");
    if let Some(v) = stop_or_report(drive.app_libraries_json().await)? {
        let items = v.get("items").and_then(Value::as_array);
        println!(
            "  top keys {:?}, items {}",
            v.as_object().map(|o| o.keys().cloned().collect::<Vec<_>>()),
            items.map_or(0, Vec::len)
        );
        for (i, it) in items.into_iter().flatten().enumerate() {
            println!("  [{i}] {}", item_line(it));
            if i == 0 {
                println!("      keys {}", keys_shape(it));
            }
        }
    }
    Ok(())
}

/// Like [`stop`], but prints other errors and goes on.
fn stop_or_report<T>(r: Result<T, DriveError>) -> Result<Option<T>> {
    match r {
        Ok(v) => Ok(Some(v)),
        Err(e) if e.is_session_problem() || e.is_throttling() => {
            Err(anyhow::anyhow!(e).context("stopping: session rejected or throttled"))
        }
        Err(e) => {
            println!("  error: {e}");
            Ok(None)
        }
    }
}

fn describe_folder(f: &Value) {
    let items = f.get("items").and_then(Value::as_array);
    println!("  folder: {}", item_line(f));
    let mut top = f.clone();
    if let Some(o) = top.as_object_mut() {
        o.remove("items");
    }
    println!("    keys {}", keys_shape(&top));
    println!(
        "    items listed {}; numberOfItems {:?}, directChildrenCount {:?}, fileCount {:?}",
        items.map_or(0, Vec::len),
        f.get("numberOfItems"),
        f.get("directChildrenCount"),
        f.get("fileCount")
    );
    let mut kinds: BTreeMap<String, usize> = BTreeMap::new();
    let mut key_sets: BTreeMap<String, usize> = BTreeMap::new();
    for it in items.into_iter().flatten() {
        *kinds.entry(kind(it)).or_default() += 1;
        *key_sets.entry(keys_shape(it)).or_default() += 1;
    }
    println!("    item types {kinds:?}");
    for (k, n) in key_sets {
        println!("    x{n} keys {k}");
    }
    for (i, it) in items.into_iter().flatten().enumerate() {
        println!("    [{i}] {}", item_line(it));
    }
}

fn kind(it: &Value) -> String {
    it.get("type")
        .and_then(Value::as_str)
        .unwrap_or("<no type>")
        .to_owned()
}

/// One line about an item, without its name.
fn item_line(it: &Value) -> String {
    let s = |k: &str| it.get(k).and_then(Value::as_str);
    let id = s("drivewsid").unwrap_or("");
    let id_kind = id.split("::").next().unwrap_or("");
    let id_zone = id.split("::").nth(1).unwrap_or("");
    let name = s("name").unwrap_or("");
    format!(
        "{} id[{id_kind}::{id_zone}::<{}>] docwsid<{}> item_id<{}> zone {:?} ext {:?} size {:?} \
         name<{} chars, {}> etag {} parent<{}> created {} modified {} changed {} opened {} \
         status {:?} share {} restorePath {} children {:?}",
        kind(it),
        id.rsplit("::").next().map_or(0, str::len),
        s("docwsid").map_or(0, str::len),
        s("item_id").map_or(0, str::len),
        s("zone"),
        s("extension"),
        it.get("size"),
        name.chars().count(),
        form(name),
        s("etag").map_or("none".into(), etag_shape),
        s("parentId").map_or(0, str::len),
        s("dateCreated").map_or("-".into(), date_shape),
        s("dateModified").map_or("-".into(), date_shape),
        s("dateChanged").map_or("-".into(), date_shape),
        s("lastOpenTime").map_or("-".into(), date_shape),
        s("status"),
        it.get("shareID").is_some() || it.get("share").is_some(),
        it.get("restorePath").is_some(),
        it.get("items").and_then(Value::as_array).map(Vec::len),
    )
}

/// The Unicode form of a name.
fn form(name: &str) -> &'static str {
    if name.is_ascii() {
        "ascii"
    } else if is_nfc(name) && is_nfd(name) {
        "nfc=nfd"
    } else if is_nfc(name) {
        "nfc"
    } else if is_nfd(name) {
        "nfd"
    } else {
        "neither"
    }
}

/// Digits become 9 and letters a, so the format shows without the value.
fn date_shape(d: &str) -> String {
    d.chars()
        .map(|c| {
            if c.is_ascii_digit() {
                '9'
            } else if c.is_ascii_alphabetic() && c != 'T' && c != 'Z' {
                'a'
            } else {
                c
            }
        })
        .collect()
}

fn etag_shape(e: &str) -> String {
    let parts: Vec<String> = e
        .split(&[':', '-', '.'][..])
        .map(|p| {
            let class = if p.bytes().all(|b| b.is_ascii_digit()) {
                "d"
            } else if p.bytes().all(|b| b.is_ascii_hexdigit()) {
                "x"
            } else {
                "a"
            };
            format!("{class}{}", p.len())
        })
        .collect();
    format!("<{}>", parts.join("|"))
}

/// The keys of an object with the JSON type of each value.
fn keys_shape(v: &Value) -> String {
    match v {
        Value::Object(o) => {
            let parts: Vec<String> = o
                .iter()
                .map(|(k, v)| {
                    let t = match v {
                        Value::Null => "null".to_owned(),
                        Value::Bool(_) => "bool".to_owned(),
                        Value::Number(_) => "num".to_owned(),
                        Value::String(_) => "str".to_owned(),
                        Value::Array(a) => format!("arr{}", a.len()),
                        Value::Object(_) => format!("obj{}", keys_shape(v)),
                    };
                    format!("{k}:{t}")
                })
                .collect();
            format!("{{{}}}", parts.join(","))
        }
        _ => "<not an object>".into(),
    }
}

/// A JSON value with strings reduced to their length (except a few keys
/// whose values say nothing about the user's files).
fn shape(v: &Value, key: Option<&str>, depth: usize) -> String {
    const SHOWN: &[&str] = &[
        "type",
        "status",
        "zone",
        "extension",
        "errorCode",
        "error",
        "serverErrorCode",
        "reason",
        "errorReason",
        "message",
        "errorMessage",
    ];
    match v {
        Value::String(s) if key.is_some_and(|k| SHOWN.contains(&k)) => format!("{s:?}"),
        Value::Number(_) if key.is_some_and(|k| k.to_ascii_lowercase().contains("dsid")) => {
            "<number>".into()
        }
        Value::String(s) => format!("<str {}>", s.len()),
        Value::Array(a) if depth > 3 => format!("[{} items]", a.len()),
        Value::Array(a) => {
            let mut parts: Vec<String> =
                a.iter().take(3).map(|x| shape(x, key, depth + 1)).collect();
            if a.len() > 3 {
                parts.push(format!("<{} more>", a.len() - 3));
            }
            format!("[{}]", parts.join(", "))
        }
        Value::Object(o) if depth > 4 => format!("{{{} keys}}", o.len()),
        Value::Object(o) => {
            let parts: Vec<String> = o
                .iter()
                .map(|(k, x)| format!("{k}: {}", shape(x, Some(k), depth + 1)))
                .collect();
            format!("{{{}}}", parts.join(", "))
        }
        other => other.to_string(),
    }
}

// ---------------------------------------------------------------- tree

fn is_folder(it: &Value) -> bool {
    matches!(
        it.get("type").and_then(Value::as_str),
        Some("FOLDER" | "APP_LIBRARY" | "APP_CONTAINER")
    )
}

async fn tree(
    drive: &DriveClient,
    run_dir: &Path,
    max_requests: usize,
    batch: usize,
    apps: bool,
    trash: bool,
) -> Result<()> {
    let mut snap = Snapshot {
        taken_at: unix_now(),
        ..Snapshot::default()
    };
    let mut queue: VecDeque<(FolderRequest, usize)> = VecDeque::new();
    queue.push_back((FolderRequest::new(ROOT_ID), 0));
    if trash {
        queue.push_back((FolderRequest::new(TRASH_ID), 0));
    }
    let mut seen: BTreeSet<String> = BTreeSet::new();
    if apps {
        let libs = stop(drive.app_libraries_json().await)?;
        snap.requests += 1;
        for it in libs
            .get("items")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            let id = it.get("drivewsid").and_then(Value::as_str).unwrap_or("");
            snap.items.push(SnapItem {
                depth: 0,
                listed_in: "retrieveAppLibraries".into(),
                raw: it.clone(),
            });
            if !id.is_empty() && seen.insert(id.to_owned()) {
                queue.push_back((FolderRequest::new(id), 1));
            }
        }
        pause().await;
    }
    let mut multi_checked = false;
    while !queue.is_empty() {
        if snap.requests >= max_requests {
            println!(
                "stopping at --max-requests {max_requests}; {} folders left",
                queue.len()
            );
            break;
        }
        let n = batch.min(queue.len());
        let group: Vec<(FolderRequest, usize)> = queue.drain(..n).collect();
        let asked: Vec<FolderRequest> = group.iter().map(|(f, _)| f.clone()).collect();
        let folders = stop(drive.folders_json(&asked).await)?;
        snap.requests += 1;
        if n > 1 && !multi_checked {
            multi_checked = true;
            let order_kept = folders
                .iter()
                .zip(&asked)
                .all(|(f, a)| f.get("drivewsid").and_then(Value::as_str) == Some(&a.drivewsid));
            println!(
                "batch of {n}: got {} folders back, same order: {order_kept}",
                folders.len()
            );
        }
        for (folder, (_, depth)) in folders.iter().zip(&group) {
            let fid = folder
                .get("drivewsid")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_owned();
            let items: Vec<Value> = folder
                .get("items")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            let listed = folder.get("numberOfItems").and_then(Value::as_u64);
            if listed.is_some_and(|n| n as usize != items.len()) {
                println!(
                    "  folder at depth {depth}: numberOfItems {listed:?} but {} items listed",
                    items.len()
                );
            }
            let mut top = folder.clone();
            if let Some(o) = top.as_object_mut() {
                o.remove("items");
            }
            snap.folders.push(top);
            for it in items {
                if is_folder(&it) {
                    let id = it.get("drivewsid").and_then(Value::as_str).unwrap_or("");
                    if !id.is_empty() && seen.insert(id.to_owned()) {
                        queue.push_back((
                            FolderRequest {
                                drivewsid: id.to_owned(),
                                share_id: it.get("shareID").cloned(),
                            },
                            depth + 1,
                        ));
                    }
                }
                snap.items.push(SnapItem {
                    depth: depth + 1,
                    listed_in: fid.clone(),
                    raw: it,
                });
            }
        }
        pause().await;
    }
    snap.complete = queue.is_empty();
    let path = run_dir.join("snapshot.json");
    write_json(&path, &snap)?;
    println!(
        "tree: {} listing requests, {} folders listed, {} items, complete {}",
        snap.requests,
        snap.folders.len(),
        snap.items.len(),
        snap.complete
    );
    println!("snapshot: {}", path.display());
    show(&snap)
}

fn show(snap: &Snapshot) -> Result<()> {
    let mut kinds: BTreeMap<String, usize> = BTreeMap::new();
    let mut total: u64 = 0;
    for it in &snap.items {
        *kinds.entry(kind(&it.raw)).or_default() += 1;
        total += it.raw.get("size").and_then(Value::as_u64).unwrap_or(0);
    }
    println!(
        "snapshot: {} items {kinds:?}, {total} bytes in files, {} folders listed",
        snap.items.len(),
        snap.folders.len()
    );
    for (i, it) in snap.items.iter().enumerate() {
        println!("#{i} d{} {}", it.depth, item_line(&it.raw));
    }
    for f in &snap.folders {
        println!(
            "folder {} fileCount {:?} directChildrenCount {:?} numberOfItems {:?} assetQuota {:?} etag {}",
            f.get("drivewsid")
                .and_then(Value::as_str)
                .map_or("", |s| s.split("::").next().unwrap_or("")),
            f.get("fileCount"),
            f.get("directChildrenCount"),
            f.get("numberOfItems"),
            f.get("assetQuota"),
            f.get("etag")
                .and_then(Value::as_str)
                .map_or("none".into(), etag_shape)
        );
    }
    Ok(())
}

fn diff(before: &Snapshot, after: &Snapshot) -> Result<()> {
    let index = |s: &Snapshot| -> BTreeMap<String, SnapItem> {
        s.items
            .iter()
            .filter(|i| !i.id().is_empty())
            .map(|i| (i.id().to_owned(), i.clone()))
            .collect()
    };
    let a = index(before);
    let b = index(after);
    const FIELDS: &[&str] = &[
        "name",
        "extension",
        "parentId",
        "etag",
        "size",
        "dateCreated",
        "dateModified",
        "dateChanged",
        "lastOpenTime",
        "docwsid",
        "item_id",
        "zone",
        "type",
        "fileCount",
        "directChildrenCount",
        "numberOfItems",
        "assetQuota",
    ];
    println!(
        "before {} items, after {} items (by drivewsid {} / {})",
        before.items.len(),
        after.items.len(),
        a.len(),
        b.len()
    );
    for (id, x) in &a {
        match b.get(id) {
            None => println!("gone:    {}", item_line(&x.raw)),
            Some(y) => {
                let changed: Vec<&str> = FIELDS
                    .iter()
                    .copied()
                    .filter(|f| x.raw.get(*f) != y.raw.get(*f))
                    .collect();
                let moved = x.listed_in != y.listed_in;
                if !changed.is_empty() || moved {
                    println!(
                        "changed: {} fields {changed:?} listed in another folder {moved}",
                        kind(&y.raw)
                    );
                }
            }
        }
    }
    for (id, y) in &b {
        if !a.contains_key(id) {
            println!("new:     {}", item_line(&y.raw));
            // Same document under a new drivewsid?
            for key in ["docwsid", "item_id"] {
                if let Some(v) = y.s(key)
                    && let Some(x) = a.values().find(|x| x.s(key) == Some(v))
                {
                    println!(
                        "         same {key} as a gone item whose drivewsid was {}",
                        x.id().split("::").take(2).collect::<Vec<_>>().join("::")
                    );
                }
            }
        }
    }
    // Folders: did the etags of ancestors change?
    let fa: BTreeMap<String, &Value> = before
        .folders
        .iter()
        .filter_map(|f| Some((f.get("drivewsid")?.as_str()?.to_owned(), f)))
        .collect();
    for f in &after.folders {
        let Some(id) = f.get("drivewsid").and_then(Value::as_str) else {
            continue;
        };
        if let Some(old) = fa.get(id) {
            let changed: Vec<&str> = FIELDS
                .iter()
                .copied()
                .filter(|k| old.get(*k) != f.get(*k))
                .collect();
            if !changed.is_empty() {
                println!(
                    "folder {} changed {changed:?}",
                    id.split("::").next().unwrap_or("")
                );
            }
        }
    }
    Ok(())
}

// ---------------------------------------------------------------- download

fn resolve(pick: &Pick) -> Result<(String, Option<Value>)> {
    if let Some(id) = &pick.id {
        return Ok((id.clone(), None));
    }
    let item = resolve_item(pick)?;
    Ok((item.id().to_owned(), item.raw.get("shareID").cloned()))
}

fn resolve_item(pick: &Pick) -> Result<SnapItem> {
    if let Some(id) = &pick.id {
        return Ok(SnapItem {
            depth: 0,
            listed_in: String::new(),
            raw: json!({ "drivewsid": id }),
        });
    }
    let snap = read_snapshot(pick.snapshot.as_ref().context("--id or --snapshot")?)?;
    let n = pick.pick.context("--pick")?;
    snap.items.get(n).cloned().context("no such row")
}

#[allow(clippy::too_many_arguments)]
async fn download(
    drive: &DriveClient,
    item: &SnapItem,
    dir: &Path,
    max_bytes: Option<u64>,
    range_test: bool,
    resume_test: bool,
    relist: bool,
    thumbnail: bool,
) -> Result<()> {
    let id = item.id().to_owned();
    let mut parts = id.split("::");
    let (_, zone, doc) = (parts.next(), parts.next(), parts.next());
    let zone = item.s("zone").or(zone).context("no zone")?.to_owned();
    let doc = item
        .s("docwsid")
        .or(doc)
        .context("no document id")?
        .to_owned();
    let owner = item
        .raw
        .get("owner")
        .and_then(|o| o.get("ownerRecordName"))
        .and_then(Value::as_str)
        .filter(|_| {
            id.starts_with("FILE_IN_SHARED_FOLDER") || id.starts_with("FOLDER_IN_SHARED_FOLDER")
        })
        .map(str::to_owned);
    let expected_size = item.raw.get("size").and_then(Value::as_u64);
    println!(
        "item: {} (owner given {})",
        item_line(&item.raw),
        owner.is_some()
    );
    let before = if relist {
        let d = stop(drive.details_json(&[&id]).await)?;
        pause().await;
        d.into_iter().next()
    } else {
        None
    };
    let token = stop(
        drive
            .download_token_json(&zone, &doc, owner.as_deref())
            .await,
    )?;
    println!("token: {}", shape(&token, None, 0));
    let (which, tok) = match (token.get("data_token"), token.get("package_token")) {
        (Some(t), _) => ("data_token", t),
        (None, Some(t)) => ("package_token", t),
        _ => bail!("no data_token or package_token"),
    };
    let url = tok
        .get("url")
        .and_then(Value::as_str)
        .context("no url")?
        .to_owned();
    describe_url(&url);
    let checksum = tok
        .get("signature")
        .and_then(Value::as_str)
        .and_then(FileChecksum::parse);
    println!(
        "{which}: signature {:?}, reference_signature {:?}, wrapping_key {}",
        checksum.as_ref().map(|c| format!("type {:#04x}", c.kind())),
        tok.get("reference_signature")
            .and_then(Value::as_str)
            .and_then(FileChecksum::parse)
            .map(|c| format!("type {:#04x}", c.kind())),
        tok.get("wrapping_key").is_some()
    );
    pause().await;

    let ext = item
        .s("extension")
        .map(|e| {
            e.chars()
                .filter(char::is_ascii_alphanumeric)
                .collect::<String>()
        })
        .unwrap_or_default();
    let file = dir.join(format!(
        "file.{}",
        if ext.is_empty() { "bin" } else { &ext }
    ));
    let range = max_bytes.map(|n| ByteRange {
        start: 0,
        end: Some(n.saturating_sub(1)),
    });
    let (bytes, sha, status) = fetch_to(drive, &url, range, &file, None).await?;
    let content = fs::read(&file)?;
    let sum_ok = checksum.as_ref().and_then(|c| c.matches(&content));
    println!(
        "downloaded {bytes} bytes (HTTP {status}), size in listing {expected_size:?}, sha256 {}, \
         signature matches {sum_ok:?}",
        &sha[..16]
    );
    let head = fs::read(&file)?;
    println!("first bytes {}", hex(&head[..head.len().min(8)]));

    if let Some(n) = max_bytes
        && let Some(total) = expected_size.filter(|t| *t > n)
    {
        pause().await;
        let tail = dir.join("tail.bin");
        let (b, _, st) =
            fetch_to(drive, &url, Some(ByteRange::from(total - 64)), &tail, None).await?;
        println!("tail range: {b} bytes (HTTP {st})");
    }
    if range_test && max_bytes.is_none() {
        let whole = fs::read(&file)?;
        let len = whole.len() as u64;
        for (label, r) in [
            ("0-", ByteRange::from(0)),
            (
                "100-199",
                ByteRange {
                    start: 100,
                    end: Some(199),
                },
            ),
            ("tail 64", ByteRange::from(len.saturating_sub(64))),
        ] {
            pause().await;
            let part = dir.join(format!("range-{}.bin", r.start));
            let _ = fs::remove_file(&part);
            let (b, _, st) = fetch_to(drive, &url, Some(r), &part, None).await?;
            let got = fs::read(&part)?;
            let end = r.end.map_or(len, |e| (e + 1).min(len));
            let same = got.as_slice() == &whole[r.start as usize..end as usize];
            println!("range {label}: HTTP {st}, {b} bytes, same as the file: {same}");
        }
    }
    if resume_test && max_bytes.is_none() {
        let whole = fs::read(&file)?;
        let half = (whole.len() / 2) as u64;
        pause().await;
        let part = dir.join("resume.bin");
        let (b, _, st) = fetch_to(drive, &url, None, &part, Some(half)).await?;
        println!("broke off after {b} bytes (HTTP {st})");
        pause().await;
        let (b2, _, st2) = fetch_to(drive, &url, Some(ByteRange::from(b)), &part, None).await?;
        let joined = fs::read(&part)?;
        println!(
            "resumed: HTTP {st2}, {b2} more bytes, joined file same as the whole: {}",
            joined == whole
        );
    }
    if thumbnail {
        match token.get("thumbnail_token") {
            Some(t) => {
                let url = t.get("url").and_then(Value::as_str).context("no url")?;
                describe_url(url);
                pause().await;
                let path = dir.join("thumbnail.bin");
                let (b, _, st) = fetch_to(drive, url, None, &path, None).await?;
                let bytes = fs::read(&path)?;
                let sum = t
                    .get("signature")
                    .and_then(Value::as_str)
                    .and_then(FileChecksum::parse)
                    .and_then(|c| c.matches(&bytes));
                println!(
                    "thumbnail: HTTP {st}, {b} bytes, first bytes {}, signature matches {sum:?}",
                    hex(&bytes[..bytes.len().min(8)])
                );
            }
            None => println!("thumbnail: the token has none"),
        }
    }
    if let Some(before) = before {
        pause().await;
        let after = stop(drive.details_json(&[&id]).await)?;
        if let Some(after) = after.first() {
            let changed: Vec<&str> = ["etag", "lastOpenTime", "dateChanged", "dateModified"]
                .into_iter()
                .filter(|k| before.get(*k) != after.get(*k))
                .collect();
            println!("relisted: fields changed by the download {changed:?}");
        }
    }
    Ok(())
}

fn describe_url(url: &str) {
    match url::Url::parse(url) {
        Ok(u) => {
            let params: Vec<String> = u
                .query_pairs()
                .map(|(k, v)| {
                    if k == "e" {
                        let left = v.parse::<i64>().map(|e| e - unix_now() as i64);
                        format!("e(expires in {left:?} s)")
                    } else {
                        format!("{k}<{}>", v.len())
                    }
                })
                .collect();
            println!(
                "url: host {}, path segments {}, has ${{f}}: {}, params {params:?}",
                u.host_str().map(mask_partition).unwrap_or_default(),
                u.path_segments().map_or(0, Iterator::count),
                url.contains("${f}"),
            );
        }
        Err(e) => println!("url: unparsable ({e})"),
    }
}

/// Downloads into `file` (appending when the range starts after 0),
/// optionally stopping after `stop_after` bytes. Returns the bytes
/// received, the SHA-256 of the whole file and the HTTP status.
async fn fetch_to(
    drive: &DriveClient,
    url: &str,
    range: Option<ByteRange>,
    file: &Path,
    stop_after: Option<u64>,
) -> Result<(u64, String, u16)> {
    let mut dl = stop(drive.download(url, range).await)?;
    let append = dl.offset > 0 && file.exists();
    println!(
        "  GET: HTTP {}, offset {}, total {:?}, length {:?}, type {:?}, headers {:?}",
        dl.status,
        dl.offset,
        dl.total_size,
        dl.content_length,
        dl.content_type,
        dl.headers
            .iter()
            .map(|(k, v)| match k.as_str() {
                "accept-ranges" | "content-range" | "cache-control" => {
                    format!("{k}={}", v.to_str().unwrap_or("?"))
                }
                _ => k.as_str().to_owned(),
            })
            .collect::<Vec<_>>()
    );
    let mut f = OpenOptions::new()
        .create(true)
        .write(true)
        .append(append)
        .truncate(!append)
        .mode(0o600)
        .open(file)?;
    let mut got: u64 = 0;
    while let Some(chunk) = dl.chunk().await.map_err(DriveError::from)? {
        let take = match stop_after {
            Some(limit) => (limit - got).min(chunk.len() as u64) as usize,
            None => chunk.len(),
        };
        f.write_all(&chunk[..take])?;
        got += take as u64;
        if stop_after.is_some_and(|l| got >= l) {
            break;
        }
    }
    f.sync_all()?;
    drop(f);
    let sha = hex(&Sha256::digest(fs::read(file)?));
    Ok((got, sha, dl.status))
}

// ---------------------------------------------------------------- errors

async fn errors(drive: &DriveClient) -> Result<()> {
    let bogus_file = "FILE::com.apple.CloudDocs::00000000-0000-4000-8000-000000000000";
    let bogus_folder = "FOLDER::com.apple.CloudDocs::00000000-0000-4000-8000-000000000000";
    println!("== details of an unknown file");
    report_error(drive.details_json(&[bogus_file]).await.map(|v| json!(v)))?;
    pause().await;
    println!("== listing of an unknown folder");
    report_error(
        drive
            .folders_json(&[FolderRequest::new(bogus_folder)])
            .await
            .map(|v| json!(v)),
    )?;
    pause().await;
    println!("== listing of a malformed id");
    report_error(
        drive
            .folders_json(&[FolderRequest::new("not-a-drivewsid")])
            .await
            .map(|v| json!(v)),
    )?;
    pause().await;
    println!("== download token of an unknown document");
    report_error(
        drive
            .download_token_json(
                "com.apple.CloudDocs",
                "00000000-0000-4000-8000-000000000000",
                None,
            )
            .await,
    )?;
    Ok(())
}

fn report_error(r: Result<Value, DriveError>) -> Result<()> {
    match r {
        Ok(v) => println!("  answered: {}", shape(&v, None, 0)),
        Err(e) if e.is_session_problem() || e.is_throttling() => {
            return Err(anyhow::anyhow!(e).context("stopping: session rejected or throttled"));
        }
        Err(e) => println!("  error: {e}"),
    }
    Ok(())
}

// ---------------------------------------------------------------- CloudKit

async fn cloudkit(
    auth: &mut AuthClient,
    login: &AccountLogin,
    capture: &Capture,
    tokens_path: &Path,
    rebaseline: bool,
) -> Result<()> {
    let ck = auth
        .drive_records_client(login)?
        .with_observer(capture.observer());
    let mut tokens: Tokens = read_json(tokens_path)?.unwrap_or_default();
    if rebaseline {
        tokens.listed.clear();
        tokens.databases.clear();
    }
    for db in [Database::Private, Database::Shared] {
        println!("== {CLOUDKIT_CONTAINER} {} zones/list", db.as_str());
        match ck.list_zones(db).await {
            Ok(zones) => {
                println!("  {} zones", zones.len());
                for z in &zones {
                    println!(
                        "  zone {} token {}",
                        zone_shape(&z.zone_id),
                        token_shape(z.sync_token.as_ref())
                    );
                    // A zone first seen now gets its baseline now.
                    if let Some(t) = &z.sync_token {
                        tokens
                            .listed
                            .entry(format!("{}/{}", db.as_str(), z.zone_id.zone_name))
                            .or_insert_with(|| t.clone());
                    }
                }
            }
            Err(e) => {
                println!("  error: {e}");
                drive_stop(&e)?;
            }
        }
        pause().await;
        println!("== {CLOUDKIT_CONTAINER} {} changes/database", db.as_str());
        let key = db.as_str().to_owned();
        let start = tokens.databases.get(&key).cloned();
        match ck.database_changes(db, start.as_ref()).await {
            Ok(c) => {
                println!(
                    "  from {}: zones {}, moreComing {}, token {}",
                    if start.is_some() {
                        "the baseline"
                    } else {
                        "the start"
                    },
                    c.zones.len(),
                    c.more_coming,
                    token_shape(c.sync_token.as_ref())
                );
                for z in &c.zones {
                    println!("  zone {}", zone_shape(&z.zone_id));
                }
                if let Some(t) = c.sync_token {
                    tokens.databases.entry(key).or_insert(t);
                }
            }
            Err(e) => {
                println!("  error: {e}");
                drive_stop(&e)?;
            }
        }
        pause().await;
    }
    write_json(tokens_path, &tokens)?;
    Ok(())
}

#[allow(clippy::too_many_arguments)]
async fn ck_item(
    auth: &mut AuthClient,
    login: &AccountLogin,
    capture: &Capture,
    item: &SnapItem,
    download: Option<&str>,
    dir: &Path,
) -> Result<()> {
    let ck = auth
        .drive_records_client(login)?
        .with_observer(capture.observer());
    let id = item.id();
    let mut parts = id.split("::");
    let (kind_part, zone_part, doc_part) = (parts.next(), parts.next(), parts.next());
    let zone = item.s("zone").or(zone_part).context("no zone")?;
    let doc = item.s("docwsid").or(doc_part).context("no document id")?;
    let names: Vec<String> = if kind_part == Some("FILE") {
        vec![
            format!("documentStructure/{doc}"),
            format!("documentContent/{doc}"),
        ]
    } else {
        vec![format!("directory/{doc}")]
    };
    let refs: Vec<&str> = names.iter().map(String::as_str).collect();
    let records = match ck
        .lookup(Database::Private, &ZoneId::named(zone), &refs)
        .await
    {
        Ok(r) => r,
        Err(e) => {
            println!("  error: {e}");
            drive_stop(&e)?;
            return Ok(());
        }
    };
    println!("drivews etag {:?}", item.s("etag").map(etag_shape));
    for r in &records {
        println!(
            "record {} type {:?} tag {:?} error {:?} fields {:?}",
            r.record_name.split('/').next().unwrap_or(""),
            r.record_type,
            r.record_change_tag.as_deref().map(etag_shape),
            r.server_error_code,
            r.fields.keys().collect::<Vec<_>>()
        );
    }
    let tags: Vec<&str> = records
        .iter()
        .filter_map(|r| r.record_change_tag.as_deref())
        .collect();
    println!(
        "drivews etag equals the records' change tags joined by \"::\": {}",
        item.s("etag") == Some(tags.join("::").as_str())
    );
    let Some(field) = download else {
        return Ok(());
    };
    let content = records
        .iter()
        .find(|r| r.fields.contains_key(field))
        .context("no record has that field")?;
    let asset = content.fields[field].get("value").context("no value")?;
    let url = asset
        .get("downloadURL")
        .and_then(Value::as_str)
        .context("no downloadURL")?
        .to_owned();
    describe_url(&url);
    let size = asset.get("size").and_then(Value::as_u64);
    let sum = asset
        .get("fileChecksum")
        .and_then(Value::as_str)
        .and_then(FileChecksum::parse);
    pause().await;
    let path = dir.join(format!("{field}.bin"));
    let mut dl = match ck.download(&url, None).await {
        Ok(d) => d,
        Err(e) => {
            println!("  error: {e}");
            drive_stop(&e)?;
            return Ok(());
        }
    };
    let mut bytes = Vec::new();
    while let Some(chunk) = dl.chunk().await.map_err(DriveError::from)? {
        bytes.extend_from_slice(&chunk);
    }
    write_file(&path, &bytes)?;
    println!(
        "{field}: HTTP {}, {} bytes (record says {size:?}), type {:?}, first bytes {}, fileChecksum matches {:?}",
        dl.status,
        bytes.len(),
        dl.content_type,
        hex(&bytes[..bytes.len().min(8)]),
        sum.as_ref().and_then(|c| c.matches(&bytes))
    );
    Ok(())
}

fn write_file(path: &Path, bytes: &[u8]) -> Result<()> {
    let mut f = OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(true)
        .mode(0o600)
        .open(path)?;
    f.write_all(bytes)?;
    Ok(())
}

fn drive_stop(e: &DriveError) -> Result<()> {
    if e.is_session_problem() || e.is_throttling() {
        bail!("stopping: session rejected or throttled");
    }
    Ok(())
}

struct Start {
    fresh: bool,
    from_listed: bool,
    store: bool,
}

#[allow(clippy::too_many_arguments)]
async fn changes(
    auth: &mut AuthClient,
    login: &AccountLogin,
    capture: &Capture,
    zone: &str,
    start: Start,
    limit: u32,
    max_pages: u64,
    tokens_path: &Path,
) -> Result<()> {
    let ck = auth
        .drive_records_client(login)?
        .with_observer(capture.observer());
    let mut tokens: Tokens = read_json(tokens_path)?.unwrap_or_default();
    let key = format!("{CLOUDKIT_CONTAINER}/{zone}");
    let token = if start.fresh {
        None
    } else if start.from_listed {
        Some(
            tokens
                .listed
                .get(&format!("private/{zone}"))
                .cloned()
                .context("no baseline token for that zone")?,
        )
    } else {
        tokens.zones.get(&key).cloned()
    };
    println!(
        "changes/zone from {}",
        match (&token, start.from_listed) {
            (None, _) => "the beginning",
            (Some(_), true) => "the zones/list baseline",
            (Some(_), false) => "the stored token",
        }
    );
    let mut cursor = ZoneCursor::new(ZoneId::named(zone), token).with_results_limit(limit);
    let mut types: BTreeMap<String, usize> = BTreeMap::new();
    let mut fields: BTreeMap<String, BTreeMap<String, usize>> = BTreeMap::new();
    let mut names: BTreeMap<String, usize> = BTreeMap::new();
    for page in 0..max_pages {
        let records = match ck.next_changes(Database::Private, &mut cursor).await {
            Ok(Some(r)) => r,
            Ok(None) => break,
            Err(e) => {
                println!("  error: {e}");
                drive_stop(&e)?;
                return Ok(());
            }
        };
        println!(
            "  page {page}: {} records, caught up {}, token {}",
            records.len(),
            cursor.is_caught_up(),
            token_shape(cursor.token())
        );
        for r in &records {
            let t = r.record_type.clone().unwrap_or_else(|| "<none>".into());
            let prefix = r.record_name.split('/').next().unwrap_or("").to_owned();
            *names
                .entry(format!("{prefix} {t} deleted={}", r.deleted))
                .or_default() += 1;
            *types.entry(t.clone()).or_default() += 1;
            let per = fields.entry(t).or_default();
            for (name, value) in &r.fields {
                let kind = value.get("type").and_then(Value::as_str).unwrap_or("?");
                *per.entry(format!("{name}: {kind}")).or_default() += 1;
            }
        }
        if start.store
            && let Some(t) = cursor.token()
        {
            tokens.zones.insert(key.clone(), t.clone());
            write_json(tokens_path, &tokens)?;
        }
        if cursor.is_caught_up() {
            break;
        }
        pause().await;
    }
    println!("pages {}, records {}", cursor.pages(), cursor.records());
    println!("record names {names:?}");
    println!("record types {types:?}");
    for (t, f) in fields {
        println!("  {t}: {} fields", f.len());
        for (name, n) in f {
            println!("    {name} x{n}");
        }
    }
    Ok(())
}

fn zone_shape(z: &ZoneId) -> String {
    format!(
        "{} (owner {}, type {:?})",
        z.zone_name,
        z.owner_record_name
            .as_ref()
            .map_or("none".to_owned(), |o| format!("<{} bytes>", o.len())),
        z.zone_type
    )
}

fn token_shape(t: Option<&SyncToken>) -> String {
    t.map_or("none".into(), |t| format!("<{} bytes>", t.as_str().len()))
}

fn mask_partition(host: &str) -> String {
    match host.split_once('-') {
        Some((p, rest))
            if p.len() > 1 && p.starts_with('p') && p[1..].bytes().all(|b| b.is_ascii_digit()) =>
        {
            format!("p<NN>-{rest}")
        }
        _ => host.to_owned(),
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

async fn pause() {
    tokio::time::sleep(PAUSE).await;
}

// ---------------------------------------------------------------- capture

/// Writes every exchange in full (cookie values left out) and prints one
/// masked line per exchange.
#[derive(Clone)]
struct Capture {
    dir: PathBuf,
    count: Arc<AtomicUsize>,
    label: Arc<std::sync::Mutex<String>>,
}

impl Capture {
    fn new(dir: &Path) -> Result<Self> {
        create_private_dir(dir)?;
        Ok(Self {
            dir: dir.to_owned(),
            count: Arc::new(AtomicUsize::new(0)),
            label: Arc::new(std::sync::Mutex::new(String::new())),
        })
    }

    fn set_label(&self, label: &str) {
        if let Ok(mut l) = self.label.lock() {
            *l = label.replace([':', '/'], "_");
        }
    }

    fn observer(&self) -> Observer {
        let me = self.clone();
        Arc::new(move |x: &Exchange<'_>| me.record(x))
    }

    fn record(&self, x: &Exchange<'_>) {
        let n = self.count.fetch_add(1, Ordering::SeqCst) + 1;
        let host = x.url.host_str().unwrap_or("");
        let shown_host = mask_partition(host);
        let path = if host.contains("icloud-content") {
            "<download path>".to_owned()
        } else {
            // Ids in paths are left out of the printed line.
            x.url
                .path_segments()
                .map(|s| {
                    s.map(|seg| if seg.len() > 24 { "<id>" } else { seg })
                        .collect::<Vec<_>>()
                        .join("/")
                })
                .unwrap_or_default()
        };
        println!(
            "--> #{n} [{}] {} {shown_host}/{path} => {} ({} bytes)",
            x.step,
            x.method,
            x.status.as_u16(),
            x.body.len()
        );
        let mut headers: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for (k, v) in x.headers {
            let v = v.to_str().unwrap_or("<binary>");
            let v = if k == "set-cookie" {
                v.split('=').next().unwrap_or("").to_owned() + "=<value>"
            } else {
                v.to_owned()
            };
            headers.entry(k.as_str().to_owned()).or_default().push(v);
        }
        let as_json = |s: &str| {
            serde_json::from_str::<Value>(s).unwrap_or_else(|_| Value::String(s.to_owned()))
        };
        let is_auth = matches!(x.step, "validate" | "accountLogin");
        let entry = json!({
            "step": x.step,
            "method": x.method.as_str(),
            "url": if is_auth { Value::Null } else { Value::String(x.url.to_string()) },
            "status": x.status.as_u16(),
            "headers": headers,
            "request": x.request_body.map(as_json),
            "response": if is_auth { Value::String(format!("<{} bytes>", x.body.len())) } else { as_json(x.body) },
        });
        let label = self.label.lock().map(|l| l.clone()).unwrap_or_default();
        let name = format!(
            "{n:04}-{}{}{}.json",
            x.step.replace(['/', ' '], "_"),
            if label.is_empty() { "" } else { "-" },
            label
        );
        let _ = write_json(&self.dir.join(name), &entry);
    }
}

// ---------------------------------------------------------------- files

fn create_private_dir(dir: &Path) -> Result<()> {
    fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
    fs::set_permissions(dir, fs::Permissions::from_mode(0o700))?;
    Ok(())
}

fn load_state(path: &Path) -> Result<SessionState> {
    let text = fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
    serde_json::from_str(&text).with_context(|| format!("parsing {}", path.display()))
}

fn save_state(path: &Path, state: &SessionState) -> Result<()> {
    write_json(path, state)
}

fn read_snapshot(path: &Path) -> Result<Snapshot> {
    read_json(path)?.with_context(|| format!("no snapshot at {}", path.display()))
}

/// Writes JSON atomically with mode 0600.
fn write_json<T: Serialize + ?Sized>(path: &Path, value: &T) -> Result<()> {
    let tmp = path.with_extension("tmp");
    {
        let mut f = OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(true)
            .mode(0o600)
            .open(&tmp)?;
        f.write_all(serde_json::to_string_pretty(value)?.as_bytes())?;
        f.sync_all()?;
    }
    fs::rename(&tmp, path)?;
    Ok(())
}

fn read_json<T: for<'de> Deserialize<'de>>(path: &Path) -> Result<Option<T>> {
    match fs::read_to_string(path) {
        Ok(text) => Ok(Some(serde_json::from_str(&text)?)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.into()),
    }
}

fn append_line(path: &Path, line: &str) -> Result<()> {
    let mut f = OpenOptions::new()
        .create(true)
        .append(true)
        .mode(0o600)
        .open(path)?;
    writeln!(f, "{line}")?;
    Ok(())
}

fn unix_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}
