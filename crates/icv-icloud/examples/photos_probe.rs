//! Reads an iCloud Photos library with a saved session and prints what
//! Apple answers, reduced to its structure: field names, types, counts and
//! sizes, never values.
//!
//! ```text
//! photos_probe --state-dir DIR --capture-dir DIR --download-dir DIR discover
//! photos_probe ... list --index CPLAssetAndMasterByAssetDateWithoutHiddenOrDeleted --ranked
//! photos_probe ... changes [--fresh] [--max-pages N]
//! photos_probe ... db-changes
//! photos_probe ... lookup --names-file FILE
//! photos_probe ... summary CAPTURE_RUN...
//! photos_probe ... plan CAPTURE_RUN... --out PLAN
//! photos_probe ... download --plan PLAN
//! photos_probe ... errors --known-file FILE
//! ```
//!
//! A full pass over a library: `discover`, `changes --fresh` (or `list` of
//! the asset index), then `summary` and `plan` over the capture directories
//! of those runs (offline), then `download` with the plan. After the library
//! changes, `db-changes` and `changes` without `--fresh` show the delta from
//! the stored tokens.
//!
//! The session is read from `DIR/session.json` (written by `auth_probe`) and
//! saved back after every run, because `/validate` renews its cookies. The
//! probe never signs in: if the session is not valid it stops.
//!
//! Every response is written in full to the capture directory and the
//! downloads to the download directory. Both hold personal data: keep them
//! private (the probe creates them with mode 0700 and the files with 0600).
//! The probe stops at the first sign that the session was rejected or that
//! Apple is throttling, and it waits between requests.

use std::collections::{BTreeMap, BTreeSet};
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
use icv_icloud::photos::records::{Change, Resource, ResourceKind};
use icv_icloud::photos::wire::{QueryRequest, ZoneChangesQuery};
use icv_icloud::photos::{
    ByteRange, Database, FileChecksum, PhotosClient, PhotosError, QueryCursor, Record,
    RequestParams, SyncToken, ZoneCursor, ZoneId, classify,
};
use icv_icloud::{AuthClient, Realm, SessionState};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

/// Pause between two requests of a walk.
const PAUSE: Duration = Duration::from_millis(300);

#[derive(Parser)]
struct Args {
    /// Where `session.json` is kept.
    #[arg(long)]
    state_dir: PathBuf,
    /// Where raw responses are written.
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
enum Db {
    Private,
    Shared,
}

impl From<Db> for Database {
    fn from(db: Db) -> Self {
        match db {
            Db::Private => Database::Private,
            Db::Shared => Database::Shared,
        }
    }
}

#[derive(Subcommand)]
enum Command {
    /// Zones, database changes, indexing state and index counts.
    Discover,
    /// Walk a `records/query` index with its continuation marker.
    List {
        #[arg(long)]
        index: String,
        #[arg(long, value_enum, default_value = "private")]
        db: Db,
        #[arg(long, default_value = "PrimarySync")]
        zone: String,
        /// File holding a `parentId` filter (albums of a folder, items of an
        /// album).
        #[arg(long)]
        parent_file: Option<PathBuf>,
        /// Add the `startRank` / `direction` filters the asset indexes use.
        #[arg(long)]
        ranked: bool,
        /// Extra `FIELD=VALUE` string filters, for example
        /// `smartAlbum=SCREENSHOT`.
        #[arg(long = "eq")]
        equals: Vec<String>,
        #[arg(long, default_value_t = 200)]
        limit: u32,
        #[arg(long, default_value_t = 1000)]
        max_pages: u64,
        /// Label for the capture files.
        #[arg(long)]
        label: Option<String>,
    },
    /// Walk `changes/zone` from the stored token (or from the beginning).
    Changes {
        #[arg(long, value_enum, default_value = "private")]
        db: Db,
        #[arg(long, default_value = "PrimarySync")]
        zone: String,
        /// Ignore the stored token and walk the whole history.
        #[arg(long)]
        fresh: bool,
        #[arg(long, default_value_t = 200)]
        limit: u32,
        #[arg(long, default_value_t = 2000)]
        max_pages: u64,
        /// Start from the token in this file instead of the stored one.
        #[arg(long)]
        token_file: Option<PathBuf>,
        /// Do not store the tokens of this walk.
        #[arg(long)]
        no_store: bool,
    },
    /// `changes/database` with the stored database token.
    DbChanges {
        #[arg(long, value_enum, default_value = "private")]
        db: Db,
    },
    /// `records/lookup` for the record names listed in a file (one per line).
    Lookup {
        #[arg(long)]
        names_file: PathBuf,
        /// Ask only for these fields (comma-separated).
        #[arg(long)]
        desired_keys: Option<String>,
        #[arg(long, value_enum, default_value = "private")]
        db: Db,
        #[arg(long, default_value = "PrimarySync")]
        zone: String,
    },
    /// Download the resources a plan file names.
    Download {
        #[arg(long)]
        plan: PathBuf,
    },
    /// A few requests that are expected to fail, to see the error shapes.
    Errors {
        /// File holding the name of a record that exists in the primary zone.
        #[arg(long)]
        known_file: PathBuf,
    },
    /// Offline: what the records captured by earlier runs contain (no
    /// requests).
    Summary {
        /// Capture directories of `list`, `changes` or `lookup` runs.
        runs: Vec<PathBuf>,
    },
    /// Offline: write a download plan with the smallest file of every
    /// resource kind and file type, plus one large video (no requests).
    Plan {
        /// Capture directories of `list`, `changes` or `lookup` runs.
        runs: Vec<PathBuf>,
        /// Where to write the plan.
        #[arg(long)]
        out: PathBuf,
        /// Upper bound for the planned bytes in total.
        #[arg(long, default_value_t = 400_000_000)]
        budget: u64,
        /// Also plan every original, not only the smallest of each type.
        #[arg(long)]
        all_originals: bool,
    },
}

/// One entry of a download plan.
#[derive(Deserialize)]
struct PlanItem {
    label: String,
    #[serde(default = "default_zone")]
    zone: String,
    record: String,
    /// For example `resOriginalRes`.
    field: String,
    /// Also try ranged requests on this file.
    #[serde(default)]
    range_test: bool,
    /// Also interrupt a download of this file part way and resume it.
    #[serde(default)]
    resume_test: bool,
}

fn default_zone() -> String {
    "PrimarySync".into()
}

#[derive(Default, Serialize, Deserialize)]
struct Tokens {
    #[serde(default)]
    zones: BTreeMap<String, SyncToken>,
    #[serde(default)]
    databases: BTreeMap<String, SyncToken>,
}

#[tokio::main]
async fn main() -> Result<()> {
    let args = Args::parse();
    for dir in [&args.state_dir, &args.capture_dir, &args.download_dir] {
        create_private_dir(dir)?;
    }
    match &args.command {
        Command::Summary { runs } => return offline_summary(runs),
        Command::Plan {
            runs,
            out,
            budget,
            all_originals,
        } => return offline_plan(runs, out, *budget, *all_originals),
        _ => {}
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
    let result = run_command(&args, &mut auth, &capture).await;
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
        Command::Changes { .. } => "changes",
        Command::DbChanges { .. } => "db-changes",
        Command::Lookup { .. } => "lookup",
        Command::Download { .. } => "download",
        Command::Errors { .. } => "errors",
        Command::Summary { .. } => "summary",
        Command::Plan { .. } => "plan",
    }
}

async fn run_command(args: &Args, auth: &mut AuthClient, capture: &Capture) -> Result<()> {
    let Some(login) = auth.validate().await? else {
        bail!("the saved session is not valid; it has to be renewed with auth_probe");
    };
    if !login.is_trusted() {
        bail!("the session is not fully signed in");
    }
    let ck = login.ckdatabasews.as_ref().context("no ckdatabasews")?;
    println!(
        "ckdatabasews: status {:?}, pcsRequired {:?}, ADP {}, web access {:?}",
        ck.status, ck.pcs_required, login.adp_enabled, login.web_access_allowed
    );
    let client = auth
        .photos_client(&login)?
        .with_observer(capture.observer());
    let tokens_path = args.capture_dir.join("tokens.json");

    match &args.command {
        Command::Discover => discover(&client).await,
        Command::List {
            index,
            db,
            zone,
            parent_file,
            ranked,
            equals,
            limit,
            max_pages,
            label,
        } => {
            capture.set_label(label.as_deref().unwrap_or(index));
            let mut request = QueryRequest::new(ZoneId::named(zone), index.clone());
            if *ranked {
                request = request
                    .filter(icv_icloud::photos::wire::Filter::equals_int("startRank", 0))
                    .filter(icv_icloud::photos::wire::Filter::equals_string(
                        "direction",
                        "ASCENDING",
                    ));
            }
            for eq in equals {
                let (field, value) = eq.split_once('=').context("--eq takes FIELD=VALUE")?;
                request = request.filter(icv_icloud::photos::wire::Filter::equals_string(
                    field, value,
                ));
            }
            if let Some(file) = parent_file {
                let parent = fs::read_to_string(file)?;
                request = request.filter(icv_icloud::photos::wire::Filter::equals_string(
                    "parentId",
                    parent.trim(),
                ));
            }
            request.results_limit = Some(*limit);
            list(&client, (*db).into(), request, *max_pages).await
        }
        Command::Changes {
            db,
            zone,
            fresh,
            limit,
            max_pages,
            token_file,
            no_store,
        } => {
            let mut tokens: Tokens = read_json(&tokens_path)?.unwrap_or_default();
            let key = format!("{}/{zone}", Database::from(*db).as_str());
            let start = if *fresh {
                None
            } else if let Some(file) = token_file {
                Some(SyncToken::new(fs::read_to_string(file)?.trim()))
            } else {
                tokens.zones.get(&key).cloned()
            };
            let no_store = *no_store;
            println!(
                "changes/zone from {}",
                if start.is_some() {
                    "the stored token"
                } else {
                    "the beginning"
                }
            );
            let cursor = ZoneCursor::new(ZoneId::named(zone), start).with_results_limit(*limit);
            changes(&client, (*db).into(), cursor, *max_pages, |token| {
                if no_store {
                    return Ok(());
                }
                tokens.zones.insert(key.clone(), token.clone());
                write_json(&tokens_path, &tokens)
            })
            .await
        }
        Command::DbChanges { db } => {
            let mut tokens: Tokens = read_json(&tokens_path)?.unwrap_or_default();
            let db: Database = (*db).into();
            let key = db.as_str().to_owned();
            let start = tokens.databases.get(&key).cloned();
            println!(
                "changes/database {}",
                if start.is_some() {
                    "with the stored token"
                } else {
                    "without a token"
                }
            );
            let resp = client.database_changes(db, start.as_ref()).await?;
            println!(
                "  zones {}, moreComing {}, token {} (same as before: {})",
                resp.zones.len(),
                resp.more_coming,
                token_shape(resp.sync_token.as_ref()),
                resp.sync_token.is_some() && resp.sync_token == start
            );
            for z in &resp.zones {
                println!(
                    "  zone {} token {}",
                    zone_shape(&z.zone_id),
                    token_shape(z.sync_token.as_ref())
                );
            }
            if let Some(token) = resp.sync_token {
                tokens.databases.insert(key, token);
                write_json(&tokens_path, &tokens)?;
            }
            Ok(())
        }
        Command::Lookup {
            names_file,
            db,
            zone,
            desired_keys,
        } => {
            let desired: Option<Vec<String>> = desired_keys
                .as_deref()
                .map(|k| k.split(',').map(|s| s.trim().to_owned()).collect());
            let text = fs::read_to_string(names_file)?;
            let names: Vec<&str> = text
                .lines()
                .map(str::trim)
                .filter(|l| !l.is_empty())
                .collect();
            let records = client
                .lookup((*db).into(), &ZoneId::named(zone), &names, desired)
                .await?;
            println!("lookup: asked {}, got {}", names.len(), records.len());
            summarize(&records);
            Ok(())
        }
        Command::Download { plan } => download(&client, plan, &args.download_dir).await,
        Command::Errors { known_file } => {
            let known = fs::read_to_string(known_file)?;
            errors(&client, auth, &login, known.trim(), capture).await
        }
        Command::Summary { .. } | Command::Plan { .. } => unreachable!("handled offline"),
    }
}

// ---------------------------------------------------------------- discover

async fn discover(client: &PhotosClient) -> Result<()> {
    for db in [Database::Private, Database::Shared] {
        println!("== {} database", db.as_str());
        let zones = match stop_on_session(client.list_zones(db).await)? {
            Ok(z) => z,
            Err(e) => {
                println!("zones/list: {e}");
                Vec::new()
            }
        };
        println!("zones/list: {} zones", zones.len());
        for z in &zones {
            println!(
                "  {} deleted {} extra keys {:?}",
                zone_shape(&z.zone_id),
                z.deleted,
                z.extra.keys().collect::<Vec<_>>()
            );
        }
        pause().await;
        let changes = stop_on_session(client.database_changes(db, None).await)??;
        println!(
            "changes/database (no token): {} zones, moreComing {}, token {}",
            changes.zones.len(),
            changes.more_coming,
            token_shape(changes.sync_token.as_ref())
        );
        for z in &changes.zones {
            println!(
                "  {} token {} deleted {} extra keys {:?}",
                zone_shape(&z.zone_id),
                token_shape(z.sync_token.as_ref()),
                z.deleted,
                z.extra.keys().collect::<Vec<_>>()
            );
        }
        pause().await;
        for z in zones.iter().filter(|z| z.zone_id.is_library()) {
            let state = stop_on_session(client.indexing_state(db, &z.zone_id).await)??;
            println!("  {} indexing {:?}", zone_shape(&z.zone_id), state);
            pause().await;
            for index in COUNT_INDEXES {
                match stop_on_session(client.count(db, &z.zone_id, index).await)? {
                    Ok(n) => println!("    count {index}: {n}"),
                    Err(e) => println!("    count {index}: error {e}"),
                }
                pause().await;
            }
        }
    }
    Ok(())
}

const COUNT_INDEXES: &[&str] = &[
    "CPLAssetByAssetDateWithoutHiddenOrDeleted",
    "CPLAssetHiddenByAssetDate",
    "CPLAssetDeletedByExpungedDate",
    "CPLAssetInSmartAlbumByAssetDate:Favorite",
    "CPLAssetInSmartAlbumByAssetDate:Video",
    "CPLAssetInSmartAlbumByAssetDate:Live",
    "CPLAssetInSmartAlbumByAssetDate:Screenshot",
    "CPLAssetInSmartAlbumByAssetDate:Panorama",
    "CPLAssetInSmartAlbumByAssetDate:Slomo",
    "CPLAssetInSmartAlbumByAssetDate:Timelapse",
    "CPLAssetBurstStackAssetByAssetDate",
];

// ---------------------------------------------------------------- list

async fn list(
    client: &PhotosClient,
    db: Database,
    request: QueryRequest,
    max_pages: u64,
) -> Result<()> {
    let mut cursor = QueryCursor::new(request);
    let mut all = Vec::new();
    while cursor.pages() < max_pages {
        let Some(records) = stop_on_session(client.next_page(db, &mut cursor).await)?? else {
            break;
        };
        println!("  page {}: {} records", cursor.pages(), records.len());
        all.extend(records);
        if cursor.is_done() {
            break;
        }
        pause().await;
    }
    println!(
        "pages {}, done {}, records {}, zone token {}",
        cursor.pages(),
        cursor.is_done(),
        all.len(),
        token_shape(cursor.sync_token())
    );
    summarize(&all);
    Ok(())
}

// ---------------------------------------------------------------- changes

async fn changes(
    client: &PhotosClient,
    db: Database,
    mut cursor: ZoneCursor,
    max_pages: u64,
    mut store: impl FnMut(&SyncToken) -> Result<()>,
) -> Result<()> {
    let mut all = Vec::new();
    let mut empty = 0u64;
    while cursor.pages() < max_pages {
        let Some(records) = stop_on_session(client.next_changes(db, &mut cursor).await)?? else {
            break;
        };
        if records.is_empty() {
            empty += 1;
        }
        if cursor.pages() <= 5 || cursor.pages().is_multiple_of(20) || cursor.is_caught_up() {
            println!(
                "  page {}: {} records, caught up {}",
                cursor.pages(),
                records.len(),
                cursor.is_caught_up()
            );
        }
        all.extend(records);
        if let Some(token) = cursor.token() {
            store(token)?;
        }
        if cursor.is_caught_up() {
            break;
        }
        pause().await;
    }
    println!(
        "pages {}, empty pages {empty}, records {}, caught up {}, token {}",
        cursor.pages(),
        all.len(),
        cursor.is_caught_up(),
        token_shape(cursor.token())
    );
    summarize(&all);
    if cursor.is_caught_up() {
        // Once more with the caught-up token: what "no change" looks like.
        pause().await;
        let token = cursor.token().cloned();
        let page = stop_on_session(
            client
                .zone_changes(
                    db,
                    ZoneChangesQuery {
                        zone_id: cursor.zone().clone(),
                        sync_token: token.clone(),
                        results_limit: Some(200),
                        desired_keys: None,
                    },
                )
                .await,
        )??;
        println!(
            "again with the caught-up token: {} records, moreComing {}, token unchanged {}",
            page.records.len(),
            page.more_coming,
            page.sync_token == token
        );
    }
    Ok(())
}

// ---------------------------------------------------------------- download

async fn download(client: &PhotosClient, plan: &Path, dir: &Path) -> Result<()> {
    let items: Vec<PlanItem> = serde_json::from_str(&fs::read_to_string(plan)?)?;
    let mut by_zone: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    for item in &items {
        by_zone.entry(&item.zone).or_default().push(&item.record);
    }
    // Fresh records right before downloading: the URLs expire.
    let mut records: BTreeMap<String, Record> = BTreeMap::new();
    for (zone, names) in by_zone {
        let names: Vec<&str> = names
            .into_iter()
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect();
        let found = stop_on_session(
            client
                .lookup(Database::Private, &ZoneId::named(zone), &names, None)
                .await,
        )??;
        for r in found {
            records.insert(r.record_name.clone(), r);
        }
        pause().await;
    }
    let looked_up = unix_now();
    let mut report = Vec::new();
    for item in &items {
        let Some(record) = records.get(&item.record) else {
            println!("{}: record not returned", item.label);
            continue;
        };
        let Some(res) = record.field(&item.field) else {
            println!("{}: no field {}", item.label, item.field);
            continue;
        };
        let res = res.value;
        let url = res
            .get("downloadURL")
            .and_then(Value::as_str)
            .context("no downloadURL")?;
        let size = res.get("size").and_then(Value::as_u64);
        let expires = url::Url::parse(url)
            .ok()
            .and_then(|u| {
                u.query_pairs()
                    .find(|(k, _)| k == "e")
                    .map(|(_, v)| v.into_owned())
            })
            .and_then(|e| e.parse::<u64>().ok());
        println!(
            "{}: size {:?}, URL valid for {:?} s after the lookup, braces in URL {}",
            item.label,
            size,
            expires.map(|e| e as i64 - looked_up as i64),
            url.contains("${f}")
        );
        let path = dir.join(&item.label);
        let started = std::time::Instant::now();
        let checksum = res
            .get("fileChecksum")
            .and_then(Value::as_str)
            .and_then(FileChecksum::parse);
        let (bytes, sha256, verified, dl) =
            fetch_checked(client, url, None, &path, checksum.as_ref()).await?;
        println!(
            "  full: HTTP {}, content-type {:?}, content-length {:?}, total {:?}, written {bytes}, \
             size matches {}, {:.1} s, accept-ranges {:?}, fileChecksum type {:?} verified {:?}",
            dl.status,
            dl.content_type,
            dl.content_length,
            dl.total_size,
            Some(bytes) == size,
            started.elapsed().as_secs_f64(),
            dl.headers
                .get("accept-ranges")
                .and_then(|v| v.to_str().ok()),
            checksum.as_ref().map(FileChecksum::kind),
            verified,
        );
        let mut entry = json!({
            "label": item.label, "field": item.field, "size": size, "written": bytes,
            "status": dl.status, "content_type": dl.content_type, "sha256": sha256,
            "fileChecksum": res.get("fileChecksum"), "referenceChecksum": res.get("referenceChecksum"),
            "checksum_verified": verified,
            "fileType": record.string(&item.field.replace("Res", "FileType")),
            "url_valid_s": expires.map(|e| e as i64 - looked_up as i64),
            "headers": header_names(&dl.headers),
        });
        if item.range_test && bytes > 300 {
            let full = fs::read(&path)?;
            let mut results = Vec::new();
            for (name, range) in [
                ("bytes=0-", ByteRange::from(0)),
                (
                    "bytes=100-199",
                    ByteRange {
                        start: 100,
                        end: Some(199),
                    },
                ),
                ("bytes=(size-64)-", ByteRange::from(bytes - 64)),
            ] {
                pause().await;
                let part_path = dir.join(format!("{}.part", item.label));
                match fetch_to(client, url, Some(range), &part_path).await {
                    Ok((n, _, d)) => {
                        let part = fs::read(&part_path)?;
                        let start = d.offset as usize;
                        let same = full.get(start..start + part.len()) == Some(&part[..]);
                        println!(
                            "  {name}: HTTP {}, offset {}, total {:?}, received {n}, content-range {:?}, \
                             bytes match the full file {same}",
                            d.status,
                            d.offset,
                            d.total_size,
                            d.headers.get("content-range").and_then(|v| v.to_str().ok()),
                        );
                        results.push(
                            json!({"range": name, "status": d.status, "offset": d.offset,
                            "total": d.total_size, "received": n, "match": same}),
                        );
                    }
                    Err(e) => {
                        println!("  {name}: {e}");
                        results.push(json!({"range": name, "error": e.to_string()}));
                    }
                }
                let _ = fs::remove_file(&part_path);
            }
            entry["ranges"] = json!(results);
        }
        if item.resume_test && bytes > 1024 {
            pause().await;
            entry["resume"] = resume_test(
                client,
                url,
                &dir.join(format!("{}.resume", item.label)),
                bytes,
                &sha256,
                checksum.as_ref(),
            )
            .await?;
        }
        report.push(entry);
        pause().await;
    }
    write_json(&dir.join("report.json"), &report)?;
    println!("report written ({} items)", report.len());
    Ok(())
}

/// Downloads about 40 % of a file, drops the connection, then asks for the
/// rest with a Range request and checks the joined file.
async fn resume_test(
    client: &PhotosClient,
    url: &str,
    path: &Path,
    size: u64,
    full_sha256: &str,
    checksum: Option<&FileChecksum>,
) -> Result<Value> {
    let cut = size * 2 / 5;
    let mut file = OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(true)
        .mode(0o600)
        .open(path)?;
    let mut first = stop_on_session(client.download(url, None).await)??;
    let mut got = 0u64;
    while got < cut {
        let Some(chunk) = first.chunk().await? else {
            break;
        };
        file.write_all(&chunk)?;
        got += chunk.len() as u64;
    }
    drop(first);
    pause().await;
    let mut rest = stop_on_session(client.download(url, Some(ByteRange::from(got))).await)??;
    let status = rest.status;
    let offset = rest.offset;
    let mut more = 0u64;
    while let Some(chunk) = rest.chunk().await? {
        file.write_all(&chunk)?;
        more += chunk.len() as u64;
    }
    file.sync_all()?;
    drop(file);
    let joined = fs::read(path)?;
    let sha = hex(&Sha256::digest(&joined));
    let verified = checksum.and_then(|c| c.matches(&joined));
    println!(
        "  resume: stopped after {got} of {size} bytes, resumed with HTTP {status} at offset {offset}, \
         received {more}, joined size matches {}, same SHA-256 as the full download {}, \
         fileChecksum verified {verified:?}",
        joined.len() as u64 == size,
        sha == full_sha256,
    );
    let _ = fs::remove_file(path);
    Ok(
        json!({"stopped_at": got, "status": status, "offset": offset, "received": more,
        "size_matches": joined.len() as u64 == size, "same_sha256": sha == full_sha256,
        "checksum_verified": verified}),
    )
}

async fn fetch_to(
    client: &PhotosClient,
    url: &str,
    range: Option<ByteRange>,
    path: &Path,
) -> Result<(u64, String, icv_icloud::photos::Download)> {
    let (n, sha, _, dl) = fetch_checked(client, url, range, path, None).await?;
    Ok((n, sha, dl))
}

/// Downloads to `path`, hashing with SHA-256 and, when given, checking the
/// record's `fileChecksum` on the way.
async fn fetch_checked(
    client: &PhotosClient,
    url: &str,
    range: Option<ByteRange>,
    path: &Path,
    checksum: Option<&FileChecksum>,
) -> Result<(u64, String, Option<bool>, icv_icloud::photos::Download)> {
    let mut dl = stop_on_session(client.download(url, range).await)??;
    let mut file = OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(true)
        .mode(0o600)
        .open(path)?;
    let mut hasher = Sha256::new();
    let mut verifier = checksum.and_then(FileChecksum::verifier);
    let mut n = 0u64;
    while let Some(chunk) = dl.chunk().await? {
        hasher.update(&chunk);
        if let Some(v) = verifier.as_mut() {
            v.update(&chunk);
        }
        file.write_all(&chunk)?;
        n += chunk.len() as u64;
    }
    file.sync_all()?;
    Ok((n, hex(&hasher.finalize()), verifier.map(|v| v.finish()), dl))
}

// ---------------------------------------------------------------- errors

async fn errors(
    client: &PhotosClient,
    auth: &mut AuthClient,
    login: &icv_icloud::AccountLogin,
    known: &str,
    capture: &Capture,
) -> Result<()> {
    let db = Database::Private;
    let show = |what: &str, r: Result<String, PhotosError>| match r {
        Ok(s) => println!("{what}: ok, {s}"),
        Err(e) => println!("{what}: {e}"),
    };
    let garbage = SyncToken::new("AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA==");
    let r = client
        .zone_changes(
            db,
            ZoneChangesQuery {
                zone_id: ZoneId::primary(),
                sync_token: Some(garbage.clone()),
                results_limit: Some(10),
                desired_keys: None,
            },
        )
        .await
        .map(|z| format!("{} records", z.records.len()));
    show("changes/zone with a made-up token", stop_on_session(r)?);
    pause().await;
    let r = client
        .zone_changes(
            db,
            ZoneChangesQuery {
                zone_id: ZoneId::primary(),
                sync_token: Some(SyncToken::new("")),
                results_limit: Some(10),
                desired_keys: None,
            },
        )
        .await
        .map(|z| format!("{} records, moreComing {}", z.records.len(), z.more_coming));
    show("changes/zone with an empty token", stop_on_session(r)?);
    pause().await;
    let r = client
        .database_changes(db, Some(&garbage))
        .await
        .map(|z| format!("{} zones", z.zones.len()));
    show("changes/database with a made-up token", stop_on_session(r)?);
    pause().await;
    let r = client
        .zone_changes(
            db,
            ZoneChangesQuery {
                zone_id: ZoneId::named("NoSuchZone"),
                sync_token: None,
                results_limit: Some(10),
                desired_keys: None,
            },
        )
        .await
        .map(|z| format!("{} records", z.records.len()));
    show(
        "changes/zone of a zone that does not exist",
        stop_on_session(r)?,
    );
    pause().await;
    let r = client
        .query(db, &QueryRequest::new(ZoneId::primary(), "NoSuchIndex"))
        .await
        .map(|q| format!("{} records", q.records.len()));
    show("records/query of an unknown index", stop_on_session(r)?);
    pause().await;
    let r = client
        .lookup(db, &ZoneId::primary(), &["no-such-record"], None)
        .await
        .map(|rs| {
            rs.iter()
                .map(|r| {
                    format!(
                        "record error {:?} reason present {}",
                        r.server_error_code,
                        r.reason.is_some()
                    )
                })
                .collect::<Vec<_>>()
                .join("; ")
        });
    show(
        "records/lookup of a name that does not exist",
        stop_on_session(r)?,
    );
    pause().await;
    let r = client
        .download(
            "https://cvws.icloud-content.com/B/AAAAAAAAAAAAAAAAAAAAAAAAAAAA/${f}?o=AAAA&v=1&x=3&a=AAAA&e=1&fl=&r=AAAA&k=AAAA&ckc=com.apple.photos.cloud&ckz=PrimarySync&p=1&s=AAAA",
            None,
        )
        .await
        .map(|d| format!("HTTP {} length {:?}", d.status, d.content_length));
    show("download of a made-up URL", stop_on_session(r)?);
    pause().await;
    // A known record with fewer query parameters than the web client sends.
    for (what, params) in [
        (
            "records/lookup without any query parameter",
            RequestParams::default(),
        ),
        (
            "records/lookup with only remapEnums and getCurrentSyncToken",
            RequestParams {
                remap_enums: true,
                get_current_sync_token: true,
                ..RequestParams::default()
            },
        ),
    ] {
        let mut c = auth.photos_client(login)?.with_observer(capture.observer());
        c.set_params(params);
        let r = c
            .lookup(db, &ZoneId::primary(), &[known], None)
            .await
            .map(|rs| {
                format!(
                    "{} records, types {:?}, errors {:?}",
                    rs.len(),
                    rs.iter().map(|r| r.record_type.clone()).collect::<Vec<_>>(),
                    rs.iter()
                        .map(|r| r.server_error_code.clone())
                        .collect::<Vec<_>>()
                )
            });
        show(what, stop_on_session(r)?);
        pause().await;
    }
    Ok(())
}

/// Stops the probe on a rejected session or on throttling; passes other
/// results through.
fn stop_on_session<T>(r: Result<T, PhotosError>) -> Result<Result<T, PhotosError>> {
    match r {
        Err(e) if e.is_session_problem() || e.is_throttling() => {
            Err(anyhow::anyhow!(e).context("stopping: session rejected or throttled"))
        }
        other => Ok(other),
    }
}

// ---------------------------------------------------------------- summaries

/// Prints record types, deletions and, per record type, every field with its
/// type and how many records carry it.
fn summarize(records: &[Record]) {
    let mut types: BTreeMap<String, usize> = BTreeMap::new();
    let mut fields: BTreeMap<String, BTreeMap<String, usize>> = BTreeMap::new();
    let mut deleted = 0;
    let mut errors = 0;
    for r in records {
        let t = r.record_type.clone().unwrap_or_else(|| "<none>".into());
        *types.entry(t.clone()).or_default() += 1;
        deleted += usize::from(r.deleted);
        errors += usize::from(r.server_error_code.is_some());
        let per_type = fields.entry(t).or_default();
        for (name, value) in &r.fields {
            let kind = value.get("type").and_then(Value::as_str).unwrap_or("?");
            let null = value.get("value").is_none_or(Value::is_null);
            let key = format!("{name}: {kind}{}", if null { " (null)" } else { "" });
            *per_type.entry(key).or_default() += 1;
        }
    }
    println!("record types: {types:?}; deleted: {deleted}; record errors: {errors}");
    for (t, f) in fields {
        println!("  {t}: {} distinct fields", f.len());
        for (name, n) in f {
            println!("    {name} x{n}");
        }
    }
}

fn zone_shape(z: &ZoneId) -> String {
    let name = if z.zone_name.len() > 20 {
        // Mask the UUID part of names like SharedSync-<UUID>.
        let cut = z.zone_name.find('-').map_or(0, |i| i + 1);
        format!("{}<{} more>", &z.zone_name[..cut], z.zone_name.len() - cut)
    } else {
        z.zone_name.clone()
    };
    format!(
        "{name} (owner {}, type {:?})",
        z.owner_record_name
            .as_ref()
            .map_or("none".to_owned(), |o| format!(
                "<{} bytes, starts with {:?}>",
                o.len(),
                o.chars().next()
            )),
        z.zone_type
    )
}

fn token_shape(t: Option<&SyncToken>) -> String {
    t.map_or("none".into(), |t| format!("<{} bytes>", t.as_str().len()))
}

fn header_names(h: &reqwest::header::HeaderMap) -> Vec<String> {
    h.keys().map(|k| k.as_str().to_owned()).collect()
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

async fn pause() {
    tokio::time::sleep(PAUSE).await;
}

// ---------------------------------------------------------------- offline

/// The latest version of every record found in the given capture
/// directories, with the zone it came from.
fn captured_records(runs: &[PathBuf]) -> Result<Vec<(String, Record)>> {
    let mut latest: BTreeMap<String, (String, Record)> = BTreeMap::new();
    for run in runs {
        let mut files: Vec<PathBuf> = fs::read_dir(run)?
            .filter_map(|e| e.ok().map(|e| e.path()))
            .filter(|p| p.extension().is_some_and(|x| x == "json"))
            .collect();
        files.sort();
        for file in files {
            let entry: Value = serde_json::from_str(&fs::read_to_string(&file)?)?;
            let request_zone = entry
                .pointer("/request/zoneID/zoneName")
                .and_then(Value::as_str)
                .unwrap_or("PrimarySync")
                .to_owned();
            let response = &entry["response"];
            let mut found: Vec<(String, &Value)> = Vec::new();
            if let Some(records) = response.get("records").and_then(Value::as_array) {
                found.extend(records.iter().map(|r| (request_zone.clone(), r)));
            }
            for zone in response
                .get("zones")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
            {
                let name = zone
                    .pointer("/zoneID/zoneName")
                    .and_then(Value::as_str)
                    .unwrap_or("PrimarySync")
                    .to_owned();
                for r in zone
                    .get("records")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                {
                    found.push((name.clone(), r));
                }
            }
            for (zone, raw) in found {
                if let Ok(record) = serde_json::from_value::<Record>(raw.clone())
                    && record.server_error_code.is_none()
                    && !record.record_name.is_empty()
                {
                    latest.insert(record.record_name.clone(), (zone, record));
                }
            }
        }
    }
    Ok(latest.into_values().collect())
}

/// Counts what the captured records contain, without showing values.
fn offline_summary(runs: &[PathBuf]) -> Result<()> {
    let records = captured_records(runs)?;
    let mut kinds: BTreeMap<String, usize> = BTreeMap::new();
    let mut facts: BTreeMap<String, usize> = BTreeMap::new();
    let mut resources: BTreeMap<String, (usize, u64, u64, u64, u64)> = BTreeMap::new();
    let mut fact = |k: String| *facts.entry(k).or_default() += 1;
    let mut res = |owner: &str, r: &Resource| {
        let key = format!(
            "{owner} {:?} {}",
            r.kind,
            r.file_type.as_deref().unwrap_or("<no type>")
        );
        let e = resources
            .entry(key)
            .or_insert((0, u64::MAX, 0, u64::MAX, 0));
        e.0 += 1;
        let long_edge = r.width.unwrap_or(0).max(r.height.unwrap_or(0));
        e.1 = e.1.min(long_edge);
        e.2 = e.2.max(long_edge);
        let size = r.size().unwrap_or(0);
        e.3 = e.3.min(size);
        e.4 = e.4.max(size);
    };
    for (_, r) in &records {
        match classify(r) {
            Change::Asset(a) => {
                *kinds.entry("CPLAsset".into()).or_default() += 1;
                for (name, set) in [
                    ("favorite", a.favorite),
                    ("hidden", a.hidden),
                    ("trashed", a.trashed),
                    ("expunged", a.expunged),
                    ("caption", a.caption.is_some()),
                    ("description", a.description.is_some()),
                    ("keywords", !a.keywords.is_empty()),
                    ("location", a.location.is_some()),
                    ("time zone offset", a.time_zone_offset.is_some()),
                    ("time zone name", a.time_zone_name.is_some()),
                    ("burst", a.burst_id.is_some()),
                    ("duration > 0", a.duration_ms.is_some_and(|d| d > 0)),
                    ("master ref", a.master.is_some()),
                ] {
                    if set {
                        fact(format!("asset: {name}"));
                    }
                }
                fact(format!(
                    "asset: subtype {:?} / v2 {:?}",
                    a.subtype, a.subtype_v2
                ));
                fact(format!("asset: HDR type {:?}", a.hdr_type));
                fact(format!("asset: orientation {:?}", a.orientation));
                if let Some(adj) = &a.adjustment {
                    fact(format!(
                        "asset: adjustment {} by {:?}, render type {:?}",
                        adj.kind, adj.creator, adj.render_type
                    ));
                }
                for r in &a.resources {
                    res("asset", r);
                }
            }
            Change::Master(m) => {
                *kinds.entry("CPLMaster".into()).or_default() += 1;
                fact(format!("master: itemType {:?}", m.item_type));
                if m.filename.is_some() {
                    fact("master: file name".into());
                }
                for r in &m.resources {
                    res("master", r);
                    if let Some(c) = r.file.checksum() {
                        fact(format!("checksum type 0x{:02x}", c.kind()));
                    }
                    if r.fingerprint.is_some() && r.fingerprint == r.file.file_checksum {
                        fact("fingerprint equals fileChecksum".into());
                    } else if r.fingerprint.is_some() {
                        fact("fingerprint differs from fileChecksum".into());
                    }
                    if r.kind == ResourceKind::Original {
                        if r.fingerprint.as_deref() == Some(m.record_name.as_str()) {
                            fact("master name equals original fingerprint".into());
                        }
                        if r.file.file_checksum.as_deref() == Some(m.record_name.as_str()) {
                            fact("master name equals original fileChecksum".into());
                        }
                    }
                }
            }
            Change::Album(a) => {
                *kinds.entry("CPLAlbum".into()).or_default() += 1;
                fact(format!(
                    "album: kind {:?}, internal {}, named {}",
                    a.kind,
                    a.is_internal(),
                    a.name.is_some()
                ));
            }
            Change::Membership(m) => {
                *kinds.entry("CPLContainerRelation".into()).or_default() += 1;
                if m.key_asset {
                    fact("membership: key asset".into());
                }
            }
            Change::Person(p) => {
                *kinds.entry("CPLPerson".into()).or_default() += 1;
                fact(format!(
                    "person: display name {}, full name {}, type {:?}, verified {:?}, detection {:?}",
                    p.display_name.is_some(),
                    p.full_name.is_some(),
                    p.person_type,
                    p.verified_type,
                    p.detection_type
                ));
            }
            Change::FaceCrop(c) => {
                *kinds.entry("CPLFaceCrop".into()).or_default() += 1;
                if let Some(r) = &c.image {
                    res("face crop", r);
                }
            }
            Change::LibraryInfo(i) => {
                *kinds.entry("CPLLibraryInfo".into()).or_default() += 1;
                println!("library counts: {:?}", i.counts);
            }
            Change::Purged { record_name } => {
                let membership =
                    icv_icloud::photos::records::membership_from_name(&record_name).is_some();
                *kinds
                    .entry(format!("purged (membership {membership})"))
                    .or_default() += 1;
            }
            Change::Other { record_type } => *kinds.entry(record_type).or_default() += 1,
            Change::Unavailable { code, .. } => {
                *kinds.entry(format!("record error {code}")).or_default() += 1;
            }
        }
    }
    println!("records: {}; by kind: {kinds:?}", records.len());
    for (k, n) in facts {
        println!("  {k}: {n}");
    }
    println!("resources (count, long edge min..max px, size min..max bytes):");
    for (k, (n, emin, emax, smin, smax)) in resources {
        println!("  {k}: {n}, {emin}..{emax} px, {smin}..{smax} bytes");
    }
    Ok(())
}

/// Picks files to download: the smallest of every (record type, resource
/// kind, file type), the largest video under 300 MB and, if asked, every
/// original, within `budget`. The largest planned original also gets the
/// resume test.
fn offline_plan(runs: &[PathBuf], out: &Path, budget: u64, all_originals: bool) -> Result<()> {
    let records = captured_records(runs)?;
    struct Pick {
        zone: String,
        record: String,
        owner: &'static str,
        kind: ResourceKind,
        file_type: String,
        size: u64,
    }
    let mut picks: Vec<Pick> = Vec::new();
    for (zone, r) in &records {
        let (owner, resources) = match classify(r) {
            Change::Asset(a) => ("asset", a.resources),
            Change::Master(m) => ("master", m.resources),
            Change::FaceCrop(c) => ("facecrop", c.image.into_iter().collect()),
            _ => continue,
        };
        for res in resources {
            if res.file.download_url.is_none() {
                continue;
            }
            picks.push(Pick {
                zone: zone.clone(),
                record: r.record_name.clone(),
                owner,
                kind: res.kind,
                file_type: res.file_type.clone().unwrap_or_default(),
                size: res.size().unwrap_or(0),
            });
        }
    }
    let mut chosen: BTreeMap<(String, ResourceKind, String), &Pick> = BTreeMap::new();
    for p in &picks {
        let key = (p.owner.to_owned(), p.kind, p.file_type.clone());
        if chosen.get(&key).is_none_or(|c| p.size < c.size) {
            chosen.insert(key, p);
        }
    }
    let large_video = picks
        .iter()
        .filter(|p| {
            p.kind == ResourceKind::Original
                && (p.file_type.contains("movie") || p.file_type.contains("mpeg-4"))
        })
        .filter(|p| p.size <= 300_000_000)
        .max_by_key(|p| p.size);
    let mut wanted: Vec<(String, &Pick)> = chosen
        .iter()
        .map(|((owner, kind, file_type), p)| {
            (
                format!("{owner}-{kind:?}-{}", file_type.replace(['.', '/'], "_")),
                *p,
            )
        })
        .collect();
    if let Some(p) = large_video {
        wanted.push((
            format!("large-video-{}", p.file_type.replace(['.', '/'], "_")),
            p,
        ));
    }
    if all_originals {
        for (i, p) in picks
            .iter()
            .filter(|p| p.kind == ResourceKind::Original)
            .enumerate()
        {
            wanted.push((
                format!(
                    "original-{:02}-{}",
                    i + 1,
                    p.file_type.replace(['.', '/'], "_")
                ),
                p,
            ));
        }
    }
    let mut seen: BTreeSet<(String, ResourceKind)> = BTreeSet::new();
    wanted.retain(|(_, p)| seen.insert((p.record.clone(), p.kind)));
    let resume = wanted
        .iter()
        .filter(|(_, p)| p.kind == ResourceKind::Original)
        .max_by_key(|(_, p)| p.size)
        .map(|(label, _)| label.clone());
    let mut plan = Vec::new();
    let mut total = 0u64;
    let mut ranged: BTreeSet<String> = BTreeSet::new();
    for (label, p) in &wanted {
        if total + p.size > budget {
            println!("  skipped {label}: over the budget");
            continue;
        }
        total += p.size;
        let range_test = p.kind == ResourceKind::Original && ranged.insert(p.file_type.clone());
        let resume_test = resume.as_deref() == Some(label.as_str());
        println!(
            "  {label}: {} bytes{}{}",
            p.size,
            if range_test { ", range tests" } else { "" },
            if resume_test { ", resume test" } else { "" }
        );
        plan.push(json!({
            "label": label, "zone": p.zone, "record": p.record,
            "field": format!("{}Res", p.kind.prefix()),
            "range_test": range_test, "resume_test": resume_test,
        }));
    }
    write_json(out, &plan)?;
    println!("plan: {} files, {total} bytes", plan.len());
    Ok(())
}

// ---------------------------------------------------------------- capture

/// Writes every exchange in full to a private directory and prints one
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
        let shown_host = if host.contains("ckdatabasews") {
            "<ckdatabasews>"
        } else if host.starts_with('p') && host.contains('-') {
            "<partition host>"
        } else {
            host
        };
        let path = if host.contains("icloud-content") {
            "<download path>"
        } else {
            x.url.path()
        };
        println!(
            "--> #{n} [{}] {} {shown_host}{path} => {} ({} bytes)",
            x.step,
            x.method,
            x.status.as_u16(),
            x.body.len()
        );
        // Captures stay private, but cookie values are left out anyway.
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
            x.step.replace('/', "_"),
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
