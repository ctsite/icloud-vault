//! Moves one photo of a test account to iCloud's Recently Deleted with the
//! request the service uses, and checks what happened. It exists to try
//! the one write this project makes to iCloud on a real account, once,
//! before the service makes it.
//!
//! ```text
//! free_space_probe --state-dir DIR --capture-dir DIR list
//! free_space_probe ... lookup --record NAME
//! free_space_probe ... move --record NAME --write-to-icloud
//! ```
//!
//! `list` and `lookup` only read. `move` writes, and only with
//! `--write-to-icloud`: it takes one asset record name, checks that it is
//! a `CPLAsset` in the library (not in Recently Deleted) whose master is a
//! PNG, lists the library and Recently Deleted, sends one `records/modify`
//! (never a second one: a marker file in the capture directory, created
//! before sending, makes every later `move` refuse), looks the record up
//! again, lists both again and says whether exactly that one item moved.
//! It never deletes for good and never touches Recently Deleted.
//!
//! The session is read from `DIR/session.json` (written by `auth_probe`)
//! and saved back afterwards. The probe never signs in: an invalid session,
//! a rejected one (401, 421) or throttling stops it at once. Every response
//! is written in full to the capture directory (mode 0700, files 0600):
//! it holds personal data.

use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, OpenOptions};
use std::io::Write as _;
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use anyhow::{Context, Result, bail};
use clap::{Parser, Subcommand};
use icv_icloud::auth::{Exchange, Observer};
use icv_icloud::photos::wire::{Filter, QueryRequest};
use icv_icloud::photos::{
    Database, PhotosClient, PhotosError, QueryCursor, Record, TrashOutcome, TrashTarget, ZoneId,
};
use icv_icloud::{AuthClient, Realm, SessionState};
use serde::Serialize;
use serde_json::{Value, json};

/// Pause between two requests.
const PAUSE: Duration = Duration::from_millis(400);

const LIBRARY_INDEX: &str = "CPLAssetAndMasterByAssetDateWithoutHiddenOrDeleted";
const DELETED_INDEX: &str = "CPLAssetAndMasterDeletedByExpungedDate";

#[derive(Parser)]
struct Args {
    /// Where `session.json` is kept.
    #[arg(long)]
    state_dir: PathBuf,
    /// Where raw responses and the marker of a move are written.
    #[arg(long)]
    capture_dir: PathBuf,
    /// The account is in mainland China.
    #[arg(long)]
    china: bool,
    /// A stand-in's address instead of Apple's (rehearsals).
    #[arg(long, hide = true)]
    icloud_base: Option<String>,
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// The items in the library and in Recently Deleted (reads only).
    List,
    /// One asset and its master (reads only).
    Lookup {
        #[arg(long)]
        record: String,
    },
    /// Moves one asset to Recently Deleted: one request, once.
    Move {
        #[arg(long)]
        record: String,
        /// Required: this writes to iCloud.
        #[arg(long)]
        write_to_icloud: bool,
    },
}

#[tokio::main]
async fn main() -> Result<()> {
    let args = Args::parse();
    for dir in [&args.state_dir, &args.capture_dir] {
        create_private_dir(dir)?;
    }
    if let Command::Move {
        write_to_icloud: false,
        ..
    } = &args.command
    {
        bail!("move writes to iCloud: it needs --write-to-icloud");
    }
    let session_path = args.state_dir.join("session.json");
    let state = load_state(&session_path)?;
    let realm = match &args.icloud_base {
        Some(base) => Realm {
            auth: format!("{base}/appleauth/auth"),
            home: base.clone(),
            setup: format!("{base}/setup/ws/1"),
        },
        None if args.china => Realm::china(),
        None => Realm::global(),
    };
    let name = match &args.command {
        Command::List => "list",
        Command::Lookup { .. } => "lookup",
        Command::Move { .. } => "move",
    };
    let run = format!("{}-{name}", unix_now());
    let capture = Capture::new(&args.capture_dir.join(&run))?;
    println!("run {run}");
    let mut auth = AuthClient::new(realm, state)?.with_observer(capture.observer());
    let result = run_command(&args, &mut auth, &capture).await;
    save_state(&session_path, &auth.state())?;
    println!("requests: {}", capture.count.load(Ordering::SeqCst));
    if let Err(e) = &result {
        println!("stopped: {e:#}");
    }
    result
}

async fn run_command(args: &Args, auth: &mut AuthClient, capture: &Capture) -> Result<()> {
    let Some(login) = auth.validate().await? else {
        bail!("the saved session is not valid; it has to be renewed with auth_probe");
    };
    if !login.is_trusted() {
        bail!("the session is not fully signed in");
    }
    let client = auth
        .photos_client(&login)?
        .with_observer(capture.observer());
    pause().await;
    let zone = primary_zone(&client).await?;
    match &args.command {
        Command::List => {
            let snap = snapshot(&client, &zone).await?;
            snap.print();
            Ok(())
        }
        Command::Lookup { record } => {
            let (asset, master) = asset_and_master(&client, &zone, record).await?;
            print_state("asset", &asset);
            if let Some(m) = &master {
                print_state("master", m);
            }
            Ok(())
        }
        Command::Move { record, .. } => {
            move_one(&client, &zone, record, &args.capture_dir, &capture.dir).await
        }
    }
}

/// `PrimarySync` as `zones/list` names it (with its owner and type).
async fn primary_zone(client: &PhotosClient) -> Result<ZoneId> {
    let zones = stop(client.list_zones(Database::Private).await)?;
    zones
        .into_iter()
        .map(|z| z.zone_id)
        .find(|z| z.zone_name == "PrimarySync")
        .context("no PrimarySync zone")
}

/// The asset names in the library and in Recently Deleted.
struct Snapshot {
    library: BTreeMap<String, String>,
    deleted: BTreeMap<String, String>,
}

impl Snapshot {
    fn print(&self) {
        for (title, items) in [
            ("library", &self.library),
            ("recently deleted", &self.deleted),
        ] {
            println!("{title}: {} items", items.len());
            for (name, kind) in items {
                println!("  {}… {kind}", short(name));
            }
        }
    }
}

fn short(name: &str) -> &str {
    name.get(..8).unwrap_or(name)
}

async fn snapshot(client: &PhotosClient, zone: &ZoneId) -> Result<Snapshot> {
    Ok(Snapshot {
        library: walk(client, zone, LIBRARY_INDEX).await?,
        deleted: walk(client, zone, DELETED_INDEX).await?,
    })
}

/// Every asset of an index, with its master's item type.
async fn walk(
    client: &PhotosClient,
    zone: &ZoneId,
    index: &str,
) -> Result<BTreeMap<String, String>> {
    let request = QueryRequest::new(zone.clone(), index)
        .filter(Filter::equals_int("startRank", 0))
        .filter(Filter::equals_string("direction", "ASCENDING"));
    let mut cursor = QueryCursor::new(request);
    let mut records: Vec<Record> = Vec::new();
    while let Some(page) = stop(client.next_page(Database::Private, &mut cursor).await)? {
        records.extend(page);
        if cursor.is_done() || cursor.pages() >= 200 {
            break;
        }
        pause().await;
    }
    pause().await;
    let types: BTreeMap<&str, &str> = records
        .iter()
        .filter(|r| r.record_type.as_deref() == Some("CPLMaster"))
        .map(|r| (r.record_name.as_str(), r.string("itemType").unwrap_or("?")))
        .collect();
    Ok(records
        .iter()
        .filter(|r| r.record_type.as_deref() == Some("CPLAsset"))
        .map(|r| {
            let kind = r
                .reference("masterRef")
                .and_then(|m| types.get(m).copied())
                .unwrap_or("?");
            (r.record_name.clone(), kind.to_owned())
        })
        .collect::<BTreeMap<String, String>>())
    .map(|mut m| {
        // In Recently Deleted: when iCloud clears each (the newest deletion
        // has the latest date).
        for r in &records {
            if let (Some(v), Some(kind)) = (r.int("dateExpunged"), m.get_mut(&r.record_name)) {
                kind.push_str(&format!(" dateExpunged {v}"));
            }
        }
        m
    })
}

async fn asset_and_master(
    client: &PhotosClient,
    zone: &ZoneId,
    name: &str,
) -> Result<(Record, Option<Record>)> {
    let asset = lookup_one(client, zone, name).await?;
    let master = match asset.reference("masterRef") {
        Some(m) => {
            pause().await;
            Some(lookup_one(client, zone, m).await?)
        }
        None => None,
    };
    Ok((asset, master))
}

async fn lookup_one(client: &PhotosClient, zone: &ZoneId, name: &str) -> Result<Record> {
    let mut records = stop(client.lookup(Database::Private, zone, &[name], None).await)?;
    if records.len() != 1 {
        bail!("the lookup answered {} records", records.len());
    }
    Ok(records.remove(0))
}

/// The fields that say where a record is.
fn state_of(r: &Record) -> Value {
    let field = |n: &str| r.fields.get(n).and_then(|f| f.get("value")).cloned();
    json!({
        "recordType": r.record_type,
        "deleted": r.deleted,
        "serverErrorCode": r.server_error_code,
        "recordChangeTag": r.record_change_tag,
        "isDeleted": field("isDeleted"),
        "isExpunged": field("isExpunged"),
        "dateExpunged": field("dateExpunged"),
        "trashReason": field("trashReason"),
        "isHidden": field("isHidden"),
        "itemType": field("itemType"),
        "expirationTime": r.extra.get("expirationTime"),
    })
}

fn print_state(what: &str, r: &Record) {
    println!("{what} {}…: {}", short(&r.record_name), state_of(r));
}

#[derive(Serialize)]
struct Report {
    record: String,
    sent_at_ms: i64,
    before_asset: Value,
    before_master: Value,
    request: Value,
    outcome: Value,
    after_asset: Value,
    after_master: Value,
    library_before: usize,
    library_after: usize,
    deleted_before: usize,
    deleted_after: usize,
    left_library: Vec<String>,
    joined_library: Vec<String>,
    joined_deleted: Vec<String>,
    left_deleted: Vec<String>,
    only_this_one_moved: bool,
}

async fn move_one(
    client: &PhotosClient,
    zone: &ZoneId,
    record: &str,
    capture_root: &Path,
    run_dir: &Path,
) -> Result<()> {
    let marker = capture_root.join("move.marker");
    if marker.exists() {
        bail!(
            "{} exists: a move was already sent, and this probe sends one only",
            marker.display()
        );
    }
    // Where everything is before.
    let before = snapshot(client, zone).await?;
    match (
        before.library.get(record),
        before.deleted.contains_key(record),
    ) {
        (Some(kind), false) if kind == "public.png" => {}
        (Some(kind), false) if kind.starts_with("public.png ") => {
            bail!("the item is marked deleted already")
        }
        (Some(kind), false) => bail!("the item's master is {kind}, not a PNG"),
        (_, true) => bail!("the item is in Recently Deleted already"),
        (None, false) => bail!("the item is not in the library"),
    }
    let (asset, master) = asset_and_master(client, zone, record).await?;
    print_state("before: asset", &asset);
    if asset.record_type.as_deref() != Some("CPLAsset") || asset.server_error_code.is_some() {
        bail!("not an asset record");
    }
    if asset.int("isDeleted").unwrap_or(0) != 0 || asset.int("isExpunged").unwrap_or(0) != 0 {
        bail!("the asset is marked deleted already");
    }
    let Some(master) = master else {
        bail!("the asset names no master");
    };
    print_state("before: master", &master);
    if master.string("itemType") != Some("public.png") {
        bail!("the master is not a PNG");
    }
    let Some(tag) = asset.record_change_tag.clone() else {
        bail!("the asset has no change tag");
    };
    let target = TrashTarget {
        record_name: record.to_owned(),
        change_tag: tag,
    };
    let request = icv_icloud::photos::trash::modify_body(zone, std::slice::from_ref(&target));
    // From here on, one request at most, ever.
    let mut f = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&marker)
        .with_context(|| format!("creating {}", marker.display()))?;
    let sent_at_ms = unix_now_ms();
    writeln!(f, "{sent_at_ms} {record}")?;
    f.sync_all()?;
    drop(f);
    pause().await;
    println!("sending one records/modify for {}…", short(record));
    let answer = client
        .move_to_recently_deleted(Database::Private, zone, std::slice::from_ref(&target))
        .await;
    let outcome = match &answer {
        Ok(list) => json!(
            list.iter()
                .map(|(n, o)| match o {
                    TrashOutcome::Changed {
                        is_deleted,
                        change_tag,
                    } => json!({"record": short(n), "changed": true, "isDeleted": is_deleted,
                                "newTag": change_tag.is_some()}),
                    TrashOutcome::Refused { code, reason } => {
                        json!({"record": short(n), "refused": code, "reason": reason})
                    }
                })
                .collect::<Vec<_>>()
        ),
        Err(e) => json!({"error": e.to_string()}),
    };
    println!("answer: {outcome}");
    if let Err(e) = &answer
        && (e.is_session_problem() || e.is_throttling())
    {
        // Not taken; nothing more is sent.
        bail!("iCloud refused the request ({e}); stopping");
    }
    // Whatever the answer, find out where the item is now (reads only).
    tokio::time::sleep(Duration::from_secs(2)).await;
    let (after_asset, after_master) = asset_and_master(client, zone, record).await?;
    print_state("after: asset", &after_asset);
    if let Some(m) = &after_master {
        print_state("after: master", m);
    }
    let after = snapshot(client, zone).await?;
    let keys = |m: &BTreeMap<String, String>| m.keys().cloned().collect::<BTreeSet<String>>();
    let (lb, la, db, da) = (
        keys(&before.library),
        keys(&after.library),
        keys(&before.deleted),
        keys(&after.deleted),
    );
    let diff = |a: &BTreeSet<String>, b: &BTreeSet<String>| {
        a.difference(b).cloned().collect::<Vec<String>>()
    };
    let left_library = diff(&lb, &la);
    let joined_library = diff(&la, &lb);
    let joined_deleted = diff(&da, &db);
    let left_deleted = diff(&db, &da);
    let only = left_library == [record.to_owned()]
        && joined_library.is_empty()
        && joined_deleted == [record.to_owned()]
        && left_deleted.is_empty();
    let shorts = |v: &[String]| v.iter().map(|n| short(n).to_owned()).collect::<Vec<_>>();
    println!(
        "library {} -> {}, recently deleted {} -> {}",
        lb.len(),
        la.len(),
        db.len(),
        da.len()
    );
    println!(
        "left the library {:?}, joined it {:?}; joined Recently Deleted {:?}, left it {:?}",
        shorts(&left_library),
        shorts(&joined_library),
        shorts(&joined_deleted),
        shorts(&left_deleted)
    );
    println!(
        "{}",
        if only {
            "exactly this item moved to Recently Deleted"
        } else {
            "SOMETHING ELSE CHANGED: read the capture"
        }
    );
    let report = Report {
        record: record.to_owned(),
        sent_at_ms,
        before_asset: state_of(&asset),
        before_master: state_of(&master),
        request,
        outcome,
        after_asset: state_of(&after_asset),
        after_master: after_master.as_ref().map_or(Value::Null, state_of),
        library_before: lb.len(),
        library_after: la.len(),
        deleted_before: db.len(),
        deleted_after: da.len(),
        left_library,
        joined_library,
        joined_deleted,
        left_deleted,
        only_this_one_moved: only,
    };
    write_json(&run_dir.join("report.json"), &report)?;
    if answer.is_err() || !only {
        bail!("the move did not go as expected");
    }
    Ok(())
}

/// Stops at the first sign of a rejected session or throttling.
fn stop<T>(r: Result<T, PhotosError>) -> Result<T> {
    match r {
        Err(e) if e.is_session_problem() || e.is_throttling() => {
            Err(anyhow::anyhow!(e).context("stopping: session rejected or throttled"))
        }
        Err(e) => Err(e.into()),
        Ok(v) => Ok(v),
    }
}

async fn pause() {
    tokio::time::sleep(PAUSE).await;
}

// ---------------------------------------------------------------- capture

/// Writes every exchange in full to a private directory and prints one
/// masked line per exchange.
#[derive(Clone)]
struct Capture {
    dir: PathBuf,
    count: Arc<AtomicUsize>,
}

impl Capture {
    fn new(dir: &Path) -> Result<Self> {
        create_private_dir(dir)?;
        Ok(Self {
            dir: dir.to_owned(),
            count: Arc::new(AtomicUsize::new(0)),
        })
    }

    fn observer(&self) -> Observer {
        let me = self.clone();
        Arc::new(move |x: &Exchange<'_>| me.record(x))
    }

    fn record(&self, x: &Exchange<'_>) {
        let n = self.count.fetch_add(1, Ordering::SeqCst) + 1;
        let host = x.url.host_str().unwrap_or("");
        let shown = if host.contains("ckdatabasews") {
            "<ckdatabasews>"
        } else {
            "<host>"
        };
        println!(
            "--> #{n} [{}] {} {shown}{} => {} ({} bytes)",
            x.step,
            x.method,
            x.url.path().rsplit_once("/production").map_or("", |p| p.1),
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
        let name = format!("{n:04}-{}.json", x.step.replace('/', "_"));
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

fn unix_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn unix_now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| i64::try_from(d.as_millis()).unwrap_or(0))
        .unwrap_or(0)
}
