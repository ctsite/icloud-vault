//! Reads iCloud Shared Albums with a saved session and prints what Apple
//! answers, reduced to its structure: field names, types, counts, sizes and
//! pixel dimensions, never names, ids or contents.
//!
//! ```text
//! shared_albums_probe --state-dir DIR --capture-dir DIR --download-dir DIR zones
//! shared_albums_probe ... albums [--changes] [--view]
//! shared_albums_probe ... assets --album N [--all] [--page N] [--range START END]
//! shared_albums_probe ... download --album N --pick K [--kind KIND] [--range-test]
//! shared_albums_probe ... collection --zone N [--max-pages N] [--download]
//! shared_albums_probe ... summary RUN-DIR...      (offline)
//! shared_albums_probe ... inspect FILE [--checksum C] (offline)
//! ```
//!
//! `zones` lists the zones of the photo container's private and shared
//! databases (`zones/list`, then `changes/database` without a token) and
//! writes `zones.json`; `collection --zone N` reads row N's changes from the
//! start. `albums` lists the shared albums (`webgetalbumslist`) and writes
//! `albums.json`; `--album N` refers to row N. `--changes` also sends
//! `getchanges` and `--view` `webgetalbumview`, two reads another client's
//! code uses. `assets` counts an album's items and reads the first page (or
//! every page, or one range); `download` reads the item at position K and
//! downloads one of its files.
//!
//! The session is read from `DIR/session.json` (written by `auth_probe`) and
//! saved back after every run, because `/validate` renews its cookies. The
//! probe never signs in, and it only reads: no request it sends changes
//! anything in iCloud. It waits between requests, and it stops at the first
//! sign that the session was rejected or that Apple is throttling, leaving
//! `STOPPED` in the capture directory: no later run starts while it is
//! there. Requests of all runs are counted in `requests.log`; a run does not
//! go past `--budget`. Downloads are counted in `downloads.log`: at most
//! three, 50 MB in all, one per album or zone.
//!
//! Every response is written in full to the capture directory and the
//! downloads to the download directory. Both hold personal data: keep them
//! private (the probe creates them with mode 0700 and the files with 0600).
//!
//! `--stand-in URL` points the probe at `icv-stand-in --any-session
//! --shared-albums` instead of Apple, to try it out; it then neither reads
//! nor writes the saved session. Give it directories of its own: the
//! indexes and logs are kept in the capture directory as for Apple.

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
use icv_icloud::photos::records::Resource;
use icv_icloud::photos::{
    ByteRange, Database, FileChecksum, PhotosClient, PhotosError, Record, ResourceKind, SyncToken,
    ZoneCursor, ZoneId, ZoneKind,
};
use icv_icloud::shared_albums::{
    AlbumList, AssetCursor, AssetPage, SharedAlbum, SharedAlbumsClient, SharedAlbumsError,
    SharedItem,
};
use icv_icloud::{AccountLogin, AuthClient, Realm, SessionState};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// Pause between two requests.
const PAUSE: Duration = Duration::from_millis(400);
/// Downloads of all runs, at most.
const MAX_DOWNLOADS: usize = 3;
/// Bytes downloaded by all runs, at most.
const MAX_DOWNLOAD_BYTES: u64 = 50 * 1000 * 1000;

#[derive(Parser)]
struct Args {
    /// Where `session.json` is kept.
    #[arg(long)]
    state_dir: PathBuf,
    /// Where raw responses and the indexes are written.
    #[arg(long)]
    capture_dir: PathBuf,
    /// Where downloaded files are written.
    #[arg(long)]
    download_dir: PathBuf,
    /// The account is in mainland China.
    #[arg(long)]
    china: bool,
    /// Talk to a stand-in on this loopback address (`icv-stand-in
    /// --any-session --shared-albums`) instead of Apple, to try the probe,
    /// with a made-up session (the saved one is not read or written).
    #[arg(long, value_name = "URL")]
    stand_in: Option<String>,
    /// Requests of all runs (as `requests.log` counts them), at most.
    #[arg(long, default_value_t = 60)]
    budget: usize,
    #[command(subcommand)]
    command: Command,
}

#[derive(Clone, Copy, ValueEnum)]
enum Kind {
    Original,
    Medium,
    Small,
    Thumb,
    JpegMedium,
}

impl From<Kind> for ResourceKind {
    fn from(k: Kind) -> Self {
        match k {
            Kind::Original => Self::Original,
            Kind::Medium => Self::VideoMedium,
            Kind::Small => Self::VideoSmall,
            Kind::Thumb => Self::JpegThumb,
            Kind::JpegMedium => Self::JpegMedium,
        }
    }
}

#[derive(Subcommand)]
enum Command {
    /// `zones/list` and `changes/database` of both databases of the photo
    /// container; writes `zones.json`.
    Zones,
    /// `webgetalbumslist`; writes `albums.json`.
    Albums {
        /// Also `getchanges` without a change tag.
        #[arg(long)]
        changes: bool,
        /// Also `webgetalbumview` for every album.
        #[arg(long)]
        view: bool,
    },
    /// `webgetassetcount`, then `webgetassets`.
    Assets {
        /// Row of `albums.json`.
        #[arg(long)]
        album: usize,
        /// Every page, not only the first.
        #[arg(long)]
        all: bool,
        /// Items per page.
        #[arg(long, default_value_t = 100)]
        page: u64,
        /// One range instead: `offset` and `limit` as sent.
        #[arg(long, num_args = 2, value_names = ["START", "END"])]
        range: Option<Vec<u64>>,
    },
    /// Reads the item at a position and downloads one of its files.
    Download {
        #[arg(long)]
        album: usize,
        /// The item's position in the album.
        #[arg(long)]
        pick: u64,
        #[arg(long, value_enum, default_value_t = Kind::Original)]
        kind: Kind,
        /// Also request two ranges of the file and compare them.
        #[arg(long)]
        range_test: bool,
    },
    /// `changes/zone` of a `SharedCollection-` zone from the start.
    Collection {
        /// Row of `zones.json`.
        #[arg(long)]
        zone: usize,
        #[arg(long, default_value_t = 3)]
        max_pages: u64,
        /// Download the first file a record of it points to.
        #[arg(long)]
        download: bool,
    },
    /// Offline: what the captured responses of some runs hold.
    Summary { runs: Vec<PathBuf> },
    /// Offline: a file's kind, pixel size and checksum, as `download`
    /// reports them.
    Inspect {
        file: PathBuf,
        /// A `fileChecksum` to compare with.
        #[arg(long)]
        checksum: Option<String>,
    },
}

/// A row of `zones.json`.
#[derive(Clone, Serialize, Deserialize)]
struct ZoneRow {
    database: String,
    zone: ZoneId,
}

impl ZoneRow {
    fn database(&self) -> Database {
        if self.database == "shared" {
            Database::Shared
        } else {
            Database::Private
        }
    }
}

#[tokio::main]
async fn main() -> Result<()> {
    let args = Args::parse();
    match &args.command {
        Command::Summary { runs } => return offline_summary(runs),
        Command::Inspect { file, checksum } => {
            let bytes = fs::read(file).with_context(|| format!("reading {}", file.display()))?;
            let sum = checksum.as_deref().map(FileChecksum::parse);
            if sum.as_ref().is_some_and(Option::is_none) {
                bail!("the checksum does not parse");
            }
            describe_file(&bytes, sum.flatten().as_ref(), None);
            return Ok(());
        }
        _ => {}
    }
    for dir in [&args.state_dir, &args.capture_dir, &args.download_dir] {
        create_private_dir(dir)?;
    }
    let stopped = args.capture_dir.join("STOPPED");
    if stopped.exists() {
        bail!(
            "an earlier run stopped on a session or throttling sign ({}); \
             look at it before probing again",
            stopped.display()
        );
    }
    let previous = requests_so_far(&args.capture_dir.join("requests.log"))?;
    println!("requests so far: {previous} of {}", args.budget);
    if previous >= args.budget {
        bail!("the request budget is used up");
    }

    let session_path = args.state_dir.join("session.json");
    let realm = match &args.stand_in {
        Some(base) if base.starts_with("http://127.0.0.1:") => Realm {
            auth: format!("{base}/appleauth/auth"),
            home: base.clone(),
            setup: format!("{base}/setup/ws/1"),
        },
        Some(_) => bail!("--stand-in takes a loopback address (http://127.0.0.1:PORT)"),
        None if args.china => Realm::china(),
        None => Realm::global(),
    };
    // A stand-in takes any session: a made-up one, never the saved one,
    // which is left as it is.
    let state = if args.stand_in.is_some() {
        SessionState::new()
    } else {
        load_state(&session_path)?
    };
    let mut run = format!("{}-{}", unix_now(), command_name(&args.command));
    while args.capture_dir.join(&run).exists() {
        run.push('+');
    }
    let capture = Capture::new(&args.capture_dir.join(&run), previous, args.budget)?;
    println!("run {run}");

    let mut auth = AuthClient::new(realm, state)?.with_observer(capture.observer());
    let result = run_command(&args, &mut auth, &capture, &run).await;
    if args.stand_in.is_none() {
        save_state(&session_path, &auth.state())?;
    }
    let requests = capture.count.load(Ordering::SeqCst);
    println!("requests: {requests}");
    append_line(
        &args.capture_dir.join("requests.log"),
        &format!("{run} {requests}"),
    )?;
    if let Err(e) = &result {
        if e.chain().any(|c| c.to_string().starts_with(STOP)) {
            append_line(&stopped, &format!("{run} {e:#}"))?;
        }
        println!("stopped: {e:#}");
    }
    result
}

fn command_name(c: &Command) -> &'static str {
    match c {
        Command::Zones => "zones",
        Command::Albums { .. } => "albums",
        Command::Assets { .. } => "assets",
        Command::Download { .. } => "download",
        Command::Collection { .. } => "collection",
        Command::Summary { .. } => "summary",
        Command::Inspect { .. } => "inspect",
    }
}

async fn run_command(
    args: &Args,
    auth: &mut AuthClient,
    capture: &Capture,
    run: &str,
) -> Result<()> {
    // What can be checked without Apple is checked first.
    let zones_path = args.capture_dir.join("zones.json");
    let albums_path = args.capture_dir.join("albums.json");
    let downloads_log = args.capture_dir.join("downloads.log");
    match &args.command {
        Command::Collection { zone, download, .. } => {
            zone_row(&zones_path, *zone)?;
            if *download {
                download_allowance(&downloads_log, &format!("zone:{zone}"), None)?;
            }
        }
        Command::Assets { album, .. } => {
            read_album(&albums_path, *album)?;
        }
        Command::Download { album, .. } => {
            read_album(&albums_path, *album)?;
            download_allowance(&downloads_log, &format!("album:{album}"), None)?;
        }
        _ => {}
    }
    capture.spend()?;
    // Any trouble with the session stops the probing.
    let login = auth
        .validate()
        .await
        .map_err(|e| anyhow::anyhow!(e).context(format!("{STOP}validate failed")))?;
    let Some(login) = login else {
        bail!("{STOP}the saved session is not valid; it has to be renewed with auth_probe");
    };
    if !login.is_trusted() {
        bail!("{STOP}the session is not fully signed in");
    }
    report_services(&login);
    match &args.command {
        Command::Zones => {
            let photos = auth
                .photos_client(&login)?
                .with_observer(capture.observer());
            zones(&photos, capture, &zones_path).await
        }
        Command::Collection {
            zone,
            max_pages,
            download,
        } => {
            let row = zone_row(&zones_path, *zone)?;
            let photos = auth
                .photos_client(&login)?
                .with_observer(capture.observer());
            let dir = args.download_dir.join(run);
            let target = format!("zone:{zone}");
            collection(
                &photos,
                capture,
                &row,
                *max_pages,
                download.then_some((dir.as_path(), downloads_log.as_path(), target.as_str())),
            )
            .await
        }
        Command::Albums { changes, view } => {
            let shared = auth
                .shared_albums_client(&login)?
                .with_observer(capture.observer());
            albums(&shared, capture, &albums_path, *changes, *view).await
        }
        Command::Assets {
            album,
            all,
            page,
            range,
        } => {
            let album = read_album(&albums_path, *album)?;
            let shared = auth
                .shared_albums_client(&login)?
                .with_observer(capture.observer());
            let range = range.as_ref().map(|r| (r[0], r[1]));
            assets(&shared, capture, &album, *all, *page, range).await
        }
        Command::Download {
            album,
            pick,
            kind,
            range_test,
        } => {
            let target = format!("album:{album}");
            let album = read_album(&albums_path, *album)?;
            let shared = auth
                .shared_albums_client(&login)?
                .with_observer(capture.observer());
            let dir = args.download_dir.join(run);
            download(
                &shared,
                capture,
                &album,
                *pick,
                (*kind).into(),
                *range_test,
                &dir,
                &downloads_log,
                &target,
            )
            .await
        }
        Command::Summary { .. } | Command::Inspect { .. } => unreachable!(),
    }
}

/// Marks an error that ends the probing until someone looks at it.
const STOP: &str = "stopping: ";

/// Stops on a session problem or throttling; other errors are returned as
/// they are, for the caller to report.
fn stop_shared<T>(r: Result<T, SharedAlbumsError>) -> Result<Result<T, SharedAlbumsError>> {
    match r {
        Err(e) if e.is_session_problem() || e.is_throttling() => {
            Err(anyhow::anyhow!(e).context(format!("{STOP}session rejected or throttled")))
        }
        Err(SharedAlbumsError::Server { status, .. }) if matches!(status, 401 | 421 | 450) => {
            Err(anyhow::anyhow!("HTTP {status}").context(format!("{STOP}session rejected")))
        }
        other => Ok(other),
    }
}

fn stop_photos<T>(r: Result<T, PhotosError>) -> Result<Result<T, PhotosError>> {
    match r {
        Err(e) if e.is_session_problem() || e.is_throttling() => {
            Err(anyhow::anyhow!(e).context(format!("{STOP}session rejected or throttled")))
        }
        other => Ok(other),
    }
}

fn report_services(login: &AccountLogin) {
    let web = login.raw.get("webservices");
    let mut names: Vec<String> = Vec::new();
    for name in ["sharedstreams", "ckdatabasews"] {
        match web.and_then(|w| w.get(name)) {
            Some(ws) => {
                let host = ws
                    .get("url")
                    .and_then(Value::as_str)
                    .and_then(|u| url::Url::parse(u).ok())
                    .and_then(|u| u.host_str().map(mask_partition));
                names.push(format!(
                    "{name} [{} {:?} pcs {:?} keys {:?}]",
                    host.unwrap_or_default(),
                    ws.get("status").and_then(Value::as_str),
                    ws.get("pcsRequired").and_then(Value::as_bool),
                    ws.as_object().map(|o| o.keys().collect::<Vec<_>>())
                ));
            }
            None => names.push(format!("{name} [absent]")),
        }
    }
    println!("services: {}", names.join(", "));
    println!(
        "account: ADP {}, web access {:?}",
        login.adp_enabled, login.web_access_allowed
    );
}

// ---------------------------------------------------------------- zones

async fn zones(client: &PhotosClient, capture: &Capture, path: &Path) -> Result<()> {
    let mut rows: Vec<ZoneRow> = Vec::new();
    for db in [Database::Private, Database::Shared] {
        println!("== {} database", db.as_str());
        pause().await;
        capture.spend()?;
        let listed = match stop_photos(client.list_zones(db).await)? {
            Ok(z) => z,
            Err(e) => {
                println!("zones/list: {e}");
                Vec::new()
            }
        };
        println!("zones/list: {} zones", listed.len());
        for z in &listed {
            println!(
                "  [{}] {} kind {:?}, library {}, deleted {}, extra keys {:?}",
                rows.len(),
                zone_shape(&z.zone_id),
                z.zone_id.kind(),
                z.zone_id.is_library(),
                z.deleted,
                z.extra.keys().collect::<Vec<_>>()
            );
            rows.push(ZoneRow {
                database: db.as_str().to_owned(),
                zone: z.zone_id.clone(),
            });
        }
        pause().await;
        capture.spend()?;
        match stop_photos(client.database_changes(db, None).await)? {
            Ok(changes) => {
                println!(
                    "changes/database (no token): {} zones, moreComing {}, token {}",
                    changes.zones.len(),
                    changes.more_coming,
                    token_shape(changes.sync_token.as_ref())
                );
                for z in &changes.zones {
                    println!(
                        "  {} kind {:?}, token {}, deleted {}, extra keys {:?}, listed {}",
                        zone_shape(&z.zone_id),
                        z.zone_id.kind(),
                        token_shape(z.sync_token.as_ref()),
                        z.deleted,
                        z.extra.keys().collect::<Vec<_>>(),
                        listed
                            .iter()
                            .any(|l| l.zone_id.zone_name == z.zone_id.zone_name)
                    );
                }
            }
            Err(e) => println!("changes/database: {e}"),
        }
    }
    write_json(path, &rows)?;
    let collections = rows
        .iter()
        .filter(|r| r.zone.kind() == ZoneKind::SharedCollection)
        .count();
    println!(
        "zones.json: {} rows, {collections} SharedCollection- zones",
        rows.len()
    );
    Ok(())
}

async fn collection(
    client: &PhotosClient,
    capture: &Capture,
    row: &ZoneRow,
    max_pages: u64,
    download: Option<(&Path, &Path, &str)>,
) -> Result<()> {
    let db = row.database();
    println!(
        "== {} in the {} database",
        zone_shape(&row.zone),
        db.as_str()
    );
    let mut cursor = ZoneCursor::new(row.zone.clone(), None).with_results_limit(200);
    let mut all: Vec<Record> = Vec::new();
    while cursor.pages() < max_pages {
        pause().await;
        capture.spend()?;
        match stop_photos(client.next_changes(db, &mut cursor).await)? {
            Ok(Some(records)) => {
                println!(
                    "  page {}: {} records, caught up {}",
                    cursor.pages(),
                    records.len(),
                    cursor.is_caught_up()
                );
                all.extend(records);
            }
            Ok(None) => break,
            Err(e) => {
                println!("  changes/zone: {}", photos_error_shape(&e));
                break;
            }
        }
        if cursor.is_caught_up() {
            break;
        }
    }
    println!(
        "pages {}, records {}, caught up {}, token {}",
        cursor.pages(),
        all.len(),
        cursor.is_caught_up(),
        token_shape(cursor.token())
    );
    summarize(&all);
    let Some((dir, log, target)) = download else {
        return Ok(());
    };
    // The first file any record points to.
    let found = all.iter().find_map(|r| {
        r.fields.iter().find_map(|(name, v)| {
            let value = v.get("value")?;
            let url = value.get("downloadURL")?.as_str()?.to_owned();
            let sum = value
                .get("fileChecksum")
                .and_then(Value::as_str)
                .and_then(FileChecksum::parse);
            let size = value.get("size").and_then(Value::as_u64);
            Some((name.clone(), url, sum, size))
        })
    });
    let Some((field, url, sum, size)) = found else {
        println!("no record points to a file");
        return Ok(());
    };
    let budget = download_allowance(log, target, size)?;
    println!("download of field {field}: listed size {size:?}");
    create_private_dir(dir)?;
    let file = dir.join(format!("collection.{}", safe(&field)));
    pause().await;
    capture.spend()?;
    let got = match stop_photos(client.download(&url, None).await) {
        Ok(Ok(dl)) => fetch_to(dl, &file, budget, Some((log, target))).await?,
        // The attempt counts.
        Ok(Err(e)) => {
            append_line(log, &format!("{target} 0"))?;
            println!("download: {}", photos_error_shape(&e));
            return Ok(());
        }
        Err(stop) => {
            append_line(log, &format!("{target} 0"))?;
            return Err(stop);
        }
    };
    describe_file(&got, sum.as_ref(), size);
    Ok(())
}

// ---------------------------------------------------------------- albums

async fn albums(
    client: &SharedAlbumsClient,
    capture: &Capture,
    path: &Path,
    changes: bool,
    view: bool,
) -> Result<()> {
    pause().await;
    capture.spend()?;
    let raw = match stop_shared(client.albums_json().await)? {
        Ok(v) => v,
        Err(e) => {
            println!("webgetalbumslist: {}", shared_error_shape(&e));
            return Ok(());
        }
    };
    println!("webgetalbumslist: {}", keys_shape(&raw));
    let list = AlbumList::from_value(raw.clone());
    println!(
        "albums {}, skipped {}, rootctag {}, callerId {}, extra keys {:?}",
        list.albums.len(),
        list.skipped,
        opt_shape(list.root_ctag.as_deref()),
        opt_shape(list.caller_id.as_deref()),
        list.extra
            .keys()
            .filter(|k| !matches!(k.as_str(), "rootctag" | "callerId"))
            .collect::<Vec<_>>()
    );
    let service_host = url::Url::parse(client.account_base())
        .ok()
        .and_then(|u| u.host_str().map(str::to_owned));
    for (i, a) in list.albums.iter().enumerate() {
        println!("  [{i}] {}", album_line(a, service_host.as_deref()));
        println!("      keys {}", keys_shape(&a.raw));
    }
    let raws: Vec<Value> = list.albums.iter().map(|a| a.raw.clone()).collect();
    write_json(path, &raws)?;
    println!("albums.json: {} rows", raws.len());

    if changes {
        pause().await;
        capture.spend()?;
        match stop_shared(client.changes_json(None).await)? {
            Ok(v) => {
                println!("getchanges: {}", keys_shape(&v));
                for (k, x) in v.as_object().into_iter().flatten() {
                    if let Some(a) = x.as_array() {
                        println!("  {k}: {} entries", a.len());
                        let mut keys: BTreeMap<String, usize> = BTreeMap::new();
                        for e in a {
                            *keys.entry(keys_shape(e)).or_default() += 1;
                        }
                        for (shape, n) in keys {
                            println!("    x{n} {shape}");
                        }
                    }
                }
            }
            Err(e) => println!("getchanges: {}", shared_error_shape(&e)),
        }
    }
    if view && !list.albums.is_empty() {
        let guids: Vec<&str> = list.albums.iter().map(|a| a.guid.as_str()).collect();
        pause().await;
        capture.spend()?;
        match stop_shared(client.album_view_json(&guids).await)? {
            Ok(v) => println!("webgetalbumview: {}", shape(&v, None, 0)),
            Err(e) => println!("webgetalbumview: {}", shared_error_shape(&e)),
        }
    }
    Ok(())
}

fn album_line(a: &SharedAlbum, service_host: Option<&str>) -> String {
    let location = url::Url::parse(&a.location).ok();
    let host = location.as_ref().and_then(|u| u.host_str());
    let where_ = match (host, service_host) {
        (Some(h), Some(s)) if h == s => "the service's host".to_owned(),
        (Some(h), _) => format!("another host ({})", mask_partition(h)),
        _ => "no host".to_owned(),
    };
    let path = location
        .as_ref()
        .map_or(String::new(), |u| mask_path(u.path()));
    format!(
        "{:?}, at {where_} {path}, name {}, contributions {:?}, public {:?} (url {}), \
         web upload {:?}, created {}, ctag {}, owner {}",
        a.sharing,
        opt_shape(a.name.as_deref()),
        a.allow_contributions,
        a.public,
        a.public_url.is_some(),
        a.web_upload_supported,
        if a.created_ms.is_some() {
            "present"
        } else {
            "none"
        },
        opt_shape(a.ctag.as_deref()),
        opt_shape(a.owner_dsid.as_deref()),
    )
}

fn zone_row(path: &Path, row: usize) -> Result<ZoneRow> {
    let rows: Vec<ZoneRow> = read_json(path)?.context("run `zones` first")?;
    let found = rows.get(row).context("no such zone row")?;
    if found.zone.kind() != ZoneKind::SharedCollection {
        bail!("row {row} is not a SharedCollection- zone");
    }
    Ok(found.clone())
}

fn read_album(path: &Path, row: usize) -> Result<SharedAlbum> {
    let raws: Vec<Value> = read_json(path)?.context("run `albums` first")?;
    let raw = raws.get(row).context("no such album row")?;
    SharedAlbum::from_value(raw.clone()).context("the album row does not read as an album")
}

// ---------------------------------------------------------------- assets

async fn assets(
    client: &SharedAlbumsClient,
    capture: &Capture,
    album: &SharedAlbum,
    all: bool,
    page_size: u64,
    range: Option<(u64, u64)>,
) -> Result<()> {
    if let Some((start, end)) = range {
        pause().await;
        capture.spend()?;
        match stop_shared(client.assets(album, start, end).await)? {
            Ok(page) => {
                describe_page(&page);
                summarize(&page_records(&page));
                describe_items(&page.items);
            }
            Err(e) => println!("webgetassets {start}..{end}: {}", shared_error_shape(&e)),
        }
        return Ok(());
    }
    pause().await;
    capture.spend()?;
    let total = match stop_shared(client.asset_count_json(album).await)? {
        Ok(v) => {
            println!("webgetassetcount: {}", shape(&v, None, 0));
            v.get("albumassetcount")
                .and_then(|n| n.as_u64().or_else(|| n.as_str()?.parse().ok()))
                .unwrap_or(0)
        }
        Err(e) => {
            println!("webgetassetcount: {}", shared_error_shape(&e));
            return Ok(());
        }
    };
    println!("items: {total}");
    let mut cursor = AssetCursor::new(total).with_page_size(page_size.max(1));
    let mut items: Vec<SharedItem> = Vec::new();
    let mut records: Vec<Record> = Vec::new();
    while let Some((start, end)) = cursor.next_range() {
        pause().await;
        capture.spend()?;
        let page = match stop_shared(client.assets(album, start, end).await)? {
            Ok(p) => p,
            Err(e) => {
                println!("webgetassets {start}..{end}: {}", shared_error_shape(&e));
                break;
            }
        };
        cursor.apply(&page);
        describe_page(&page);
        records.extend(page_records(&page));
        items.extend(page.items);
        if !all {
            break;
        }
    }
    summarize(&records);
    describe_items(&items);
    Ok(())
}

fn page_records(page: &AssetPage) -> Vec<Record> {
    page.items
        .iter()
        .flat_map(|i| [i.master.clone(), i.asset.clone()])
        .collect()
}

fn describe_page(page: &AssetPage) {
    println!(
        "  webgetassets {}..{}: {} records, {} items, {} unpaired, extra keys {:?}",
        page.start,
        page.end,
        page.records,
        page.items.len(),
        page.unpaired,
        page.extra.keys().collect::<Vec<_>>()
    );
}

/// What the items hold: their files, contributors, likes and positions.
fn describe_items(items: &[SharedItem]) {
    if items.is_empty() {
        return;
    }
    let now = unix_now() as i64;
    let mut files: BTreeMap<String, (usize, u64, u64)> = BTreeMap::new();
    let mut dims: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    let mut facts: BTreeMap<String, usize> = BTreeMap::new();
    let mut contributors: BTreeSet<String> = BTreeSet::new();
    let mut expiry: BTreeSet<i64> = BTreeSet::new();
    let mut fact = |k: &str| *facts.entry(k.to_owned()).or_default() += 1;
    for (i, it) in items.iter().enumerate() {
        let c = it.contribution();
        if let Some(who) = &c.contributed_by {
            contributors.insert(who.clone());
        }
        if c.asset_position.is_some_and(|p| p == it.position as i64) {
            fact("assetPosition is the position");
        } else if c.asset_position.is_some() {
            fact("assetPosition differs from the position");
        }
        if c.like_count.is_some() {
            fact("like count");
        }
        if c.batch_group.is_some() {
            fact("batch group");
        }
        let master = it.master_view();
        if master.filename.is_some() {
            fact("file name");
        }
        if master.original_creation_date.is_some() {
            fact("original creation date");
        }
        if it.asset_view().duration_ms.is_some() {
            fact("duration");
        }
        for r in it.resources() {
            let key = format!(
                "{} {}",
                r.kind.prefix(),
                r.file_type.as_deref().unwrap_or("?")
            );
            let e = files.entry(key.clone()).or_default();
            e.0 += 1;
            e.1 += r.size().unwrap_or(0);
            e.2 = e.2.max(r.size().unwrap_or(0));
            if let (Some(w), Some(h)) = (r.width, r.height) {
                dims.entry(key).or_default().insert(format!("{w}x{h}"));
            }
            if r.file.size == Some(0) {
                fact(&format!("{} size 0", r.kind.prefix()));
            }
            if r.file.wrapping_key.is_none() {
                fact(&format!("{} no wrapping key", r.kind.prefix()));
            }
            if r.file
                .file_checksum
                .as_deref()
                .and_then(FileChecksum::parse)
                .is_some()
            {
                fact(&format!("{} checksum parses", r.kind.prefix()));
            }
            if let Some(e) = it.url_expires_at(r.kind) {
                expiry.insert((e - now) / 60);
            }
            if let Some(url) = r.file.download_url.as_deref()
                && i == 0
            {
                println!("  first item's {} URL: {}", r.kind.prefix(), url_shape(url));
            }
        }
    }
    println!(
        "items {}, distinct contributors {}",
        items.len(),
        contributors.len()
    );
    for (k, (n, total, max)) in &files {
        println!(
            "  {k}: x{n}, {total} bytes, largest {max}, sizes in pixels {:?}",
            dims.get(k).map(|d| d.iter().take(6).collect::<Vec<_>>())
        );
    }
    for (k, n) in &facts {
        println!("  {k}: x{n}");
    }
    println!(
        "  URLs expire in (minutes): {:?}",
        expiry.iter().take(5).collect::<Vec<_>>()
    );
}

// ---------------------------------------------------------------- download

#[allow(clippy::too_many_arguments)]
async fn download(
    client: &SharedAlbumsClient,
    capture: &Capture,
    album: &SharedAlbum,
    pick: u64,
    kind: ResourceKind,
    range_test: bool,
    dir: &Path,
    log: &Path,
    target: &str,
) -> Result<()> {
    pause().await;
    capture.spend()?;
    let page = match stop_shared(client.assets(album, pick, pick + 1).await)? {
        Ok(p) => p,
        Err(e) => {
            println!("webgetassets: {}", shared_error_shape(&e));
            return Ok(());
        }
    };
    describe_page(&page);
    let item = page.items.first().context("no item at that position")?;
    let resource: Resource = item
        .resource(kind)
        .with_context(|| format!("the item has no {}", kind.prefix()))?;
    let url = resource
        .file
        .download_url
        .clone()
        .context("the file has no download URL")?;
    let sum = item.checksum(kind);
    println!(
        "{}: type {:?}, listed size {:?} (file size field {:?}), listed pixels {:?}x{:?}, checksum {}, URL {}",
        kind.prefix(),
        resource.file_type,
        resource.size(),
        resource.file_size,
        resource.width,
        resource.height,
        sum.as_ref().map_or("none", |_| "parses"),
        url_shape(&url)
    );
    let allowance = download_allowance(log, target, resource.size())?;
    create_private_dir(dir)?;
    let file = dir.join(format!("item.{}", kind.prefix()));
    pause().await;
    capture.spend()?;
    let dl = match stop_shared(client.download(&url, None).await) {
        Ok(Ok(dl)) => dl,
        // The attempt counts.
        Ok(Err(e)) => {
            append_line(log, &format!("{target} 0"))?;
            println!("download: {}", shared_error_shape(&e));
            return Ok(());
        }
        Err(stop) => {
            append_line(log, &format!("{target} 0"))?;
            return Err(stop);
        }
    };
    println!(
        "download: status {}, content type {:?}, length {:?}, headers {:?}",
        dl.status,
        dl.content_type,
        dl.content_length,
        dl.headers.keys().map(|k| k.as_str()).collect::<Vec<_>>()
    );
    let got = fetch_to(dl, &file, allowance, Some((log, target))).await?;
    describe_file(&got, sum.as_ref(), resource.size());
    if range_test && got.len() > 4096 {
        let len = got.len() as u64;
        for (start, end) in [(0, 1023), (len - 1024, len - 1)] {
            pause().await;
            capture.spend()?;
            let range = ByteRange {
                start,
                end: Some(end),
            };
            match stop_shared(client.download(&url, Some(range)).await)? {
                Ok(dl) => {
                    let (status, offset, total) = (dl.status, dl.offset, dl.total_size);
                    let part =
                        fetch_to(dl, &dir.join(format!("range-{start}")), 4096, None).await?;
                    let same = got.get(start as usize..=end as usize) == Some(&part[..]);
                    println!(
                        "  range {start}-{end}: status {status}, offset {offset}, total {total:?}, \
                         {} bytes, same as the file {same}",
                        part.len()
                    );
                }
                Err(e) => println!("  range {start}-{end}: {}", shared_error_shape(&e)),
            }
        }
    }
    Ok(())
}

/// Bytes this download may take, or an error if the download limits are
/// reached or this album or zone already had its download.
fn download_allowance(log: &Path, target: &str, size: Option<u64>) -> Result<u64> {
    let text = fs::read_to_string(log).unwrap_or_default();
    let mut count = 0;
    let mut bytes = 0u64;
    for line in text.lines() {
        let mut parts = line.split_whitespace();
        let (Some(t), Some(n)) = (parts.next(), parts.next()) else {
            continue;
        };
        if t == target {
            bail!("{target} already had its download");
        }
        count += 1;
        bytes += n.parse::<u64>().unwrap_or(0);
    }
    if count >= MAX_DOWNLOADS {
        bail!("{count} downloads already; no more");
    }
    let left = MAX_DOWNLOAD_BYTES.saturating_sub(bytes);
    if size.is_some_and(|s| s > left) {
        bail!("the file is larger than the {left} bytes left to download; pick a smaller kind");
    }
    Ok(left)
}

/// Writes a download to a file (0600), stopping at `max` bytes. With a
/// log, the bytes received are counted there against `target`, also when
/// the download breaks off.
async fn fetch_to(
    dl: icv_icloud::photos::Download,
    path: &Path,
    max: u64,
    log: Option<(&Path, &str)>,
) -> Result<Vec<u8>> {
    let mut out = Vec::new();
    let result = receive(dl, &mut out, max).await;
    if let Some((log, target)) = log {
        append_line(log, &format!("{target} {}", out.len()))?;
    }
    result?;
    let mut f = OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(true)
        .mode(0o600)
        .open(path)?;
    f.write_all(&out)?;
    Ok(out)
}

async fn receive(mut dl: icv_icloud::photos::Download, out: &mut Vec<u8>, max: u64) -> Result<()> {
    while let Some(chunk) = dl.chunk().await? {
        out.extend_from_slice(&chunk);
        if out.len() as u64 > max {
            bail!("the download went past {max} bytes; stopped");
        }
    }
    Ok(())
}

fn describe_file(bytes: &[u8], sum: Option<&FileChecksum>, listed: Option<u64>) {
    println!(
        "file: {} bytes (listed {listed:?}), starts with {:?}, pixels {}, checksum matches {:?}",
        bytes.len(),
        signature(bytes),
        pixel_size(bytes).map_or("unknown".into(), |(w, h, how)| format!("{w}x{h} ({how})")),
        sum.and_then(|s| s.matches(bytes))
    );
}

/// The file's kind, from its first bytes.
fn signature(b: &[u8]) -> String {
    if b.starts_with(&[0xFF, 0xD8, 0xFF]) {
        "JPEG".into()
    } else if b.starts_with(b"\x89PNG") {
        "PNG".into()
    } else if b.starts_with(b"GIF8") {
        "GIF".into()
    } else if b.len() >= 12 && &b[4..8] == b"ftyp" {
        format!("ftyp {}", String::from_utf8_lossy(&b[8..12]))
    } else {
        format!("{:02x?}", &b[..b.len().min(8)])
    }
}

/// Width and height read from a JPEG, PNG, GIF, HEIF or MPEG-4/QuickTime
/// header, and where they were found.
fn pixel_size(b: &[u8]) -> Option<(u64, u64, &'static str)> {
    if b.starts_with(&[0xFF, 0xD8]) {
        return jpeg_size(b);
    }
    if b.starts_with(b"\x89PNG") && b.len() >= 24 {
        return Some((u64::from(be32(&b[16..])), u64::from(be32(&b[20..])), "IHDR"));
    }
    if b.starts_with(b"GIF8") && b.len() >= 10 {
        let w = u16::from_le_bytes([b[6], b[7]]);
        let h = u16::from_le_bytes([b[8], b[9]]);
        return Some((u64::from(w), u64::from(h), "GIF"));
    }
    let mut best: Option<(u64, u64, &'static str)> = None;
    boxes(b, 0, &mut best);
    best
}

fn be32(b: &[u8]) -> u32 {
    u32::from_be_bytes([b[0], b[1], b[2], b[3]])
}

fn jpeg_size(b: &[u8]) -> Option<(u64, u64, &'static str)> {
    let mut i = 2;
    while i + 4 <= b.len() {
        if b[i] != 0xFF {
            return None;
        }
        let marker = b[i + 1];
        if marker == 0xFF {
            i += 1;
            continue;
        }
        let len = usize::from(u16::from_be_bytes([b[i + 2], b[i + 3]]));
        let is_sof = matches!(marker, 0xC0..=0xCF) && !matches!(marker, 0xC4 | 0xC8 | 0xCC);
        if is_sof && i + 9 <= b.len() {
            let h = u16::from_be_bytes([b[i + 5], b[i + 6]]);
            let w = u16::from_be_bytes([b[i + 7], b[i + 8]]);
            return Some((u64::from(w), u64::from(h), "SOF"));
        }
        i += 2 + len;
    }
    None
}

/// Walks ISO base media boxes for `ispe` (HEIF) and `tkhd` (video) sizes,
/// keeping the largest.
fn boxes(b: &[u8], depth: usize, best: &mut Option<(u64, u64, &'static str)>) {
    let mut i = 0;
    while i + 8 <= b.len() && depth < 8 {
        let mut size = be32(&b[i..]) as usize;
        let kind = &b[i + 4..i + 8];
        let mut header = 8;
        if size == 1 && i + 16 <= b.len() {
            size = u64::from_be_bytes(b[i + 8..i + 16].try_into().unwrap_or([0; 8])) as usize;
            header = 16;
        } else if size == 0 {
            size = b.len() - i;
        }
        if size < header || i + size > b.len() {
            return;
        }
        let body = &b[i + header..i + size];
        let mut found = |w: u64, h: u64, how: &'static str| {
            if w > 0 && h > 0 && best.is_none_or(|(bw, bh, _)| w * h > bw * bh) {
                *best = Some((w, h, how));
            }
        };
        match kind {
            b"moov" | b"trak" | b"mdia" | b"iprp" | b"ipco" => boxes(body, depth + 1, best),
            b"meta" if body.len() > 4 => boxes(&body[4..], depth + 1, best),
            b"ispe" if body.len() >= 12 => {
                found(
                    u64::from(be32(&body[4..])),
                    u64::from(be32(&body[8..])),
                    "ispe",
                );
            }
            b"tkhd" if !body.is_empty() => {
                let at = if body[0] == 1 { 88 } else { 76 };
                if body.len() >= at + 8 {
                    found(
                        u64::from(be32(&body[at..]) >> 16),
                        u64::from(be32(&body[at + 4..]) >> 16),
                        "tkhd",
                    );
                }
            }
            _ => {}
        }
        i += size;
    }
}

// ---------------------------------------------------------------- shapes

/// Prints record types and, per record type, every field with its type and
/// how many records carry it.
fn summarize(records: &[Record]) {
    let mut types: BTreeMap<String, usize> = BTreeMap::new();
    let mut fields: BTreeMap<String, BTreeMap<String, usize>> = BTreeMap::new();
    let mut tops: BTreeMap<String, usize> = BTreeMap::new();
    // The shapes of values that are objects (an `ASSETID`, a `REFERENCE`)
    // and of the record keys besides the fields (`pluginFields`).
    let mut inner: BTreeMap<String, usize> = BTreeMap::new();
    let mut deleted = 0;
    for r in records {
        let t = r.record_type.clone().unwrap_or_else(|| "<none>".into());
        *types.entry(t.clone()).or_default() += 1;
        deleted += usize::from(r.deleted);
        for (k, v) in &r.extra {
            *tops.entry(k.clone()).or_default() += 1;
            if v.is_object() {
                *inner
                    .entry(format!("{t} {k} {}", keys_shape(v)))
                    .or_default() += 1;
            }
        }
        let per_type = fields.entry(t.clone()).or_default();
        for (name, value) in &r.fields {
            let kind = value.get("type").and_then(Value::as_str).unwrap_or("?");
            let null = value.get("value").is_none_or(Value::is_null);
            let key = format!("{name}: {kind}{}", if null { " (null)" } else { "" });
            *per_type.entry(key).or_default() += 1;
            if let Some(v) = value.get("value").filter(|v| v.is_object()) {
                let shape = format!("{kind} {}", keys_shape(v));
                *inner.entry(shape).or_default() += 1;
            }
            let other: Vec<&String> = value
                .as_object()
                .into_iter()
                .flat_map(|o| o.keys())
                .filter(|k| !matches!(k.as_str(), "type" | "value"))
                .collect();
            if !other.is_empty() {
                *inner
                    .entry(format!("{t} field keys besides type and value {other:?}"))
                    .or_default() += 1;
            }
        }
    }
    println!("record types: {types:?}; deleted: {deleted}; other record keys: {tops:?}");
    for (t, f) in fields {
        println!("  {t}: {} distinct fields", f.len());
        for (name, n) in f {
            println!("    {name} x{n}");
        }
    }
    for (shape, n) in inner {
        println!("  x{n} {shape}");
    }
}

fn zone_shape(z: &ZoneId) -> String {
    let name = match z.zone_name.find('-') {
        // Mask the UUID part of names like SharedCollection-<UUID>.
        Some(cut) if z.zone_name.len() > 20 => {
            format!(
                "{}-<{} more>",
                &z.zone_name[..cut],
                z.zone_name.len() - cut - 1
            )
        }
        _ if z.zone_name.len() > 20 => format!("<{} chars>", z.zone_name.len()),
        _ => z.zone_name.clone(),
    };
    format!(
        "{name} (owner {}, type {:?})",
        z.owner_record_name
            .as_ref()
            .map_or("none".to_owned(), |o| format!("<{} bytes>", o.len())),
        z.zone_type
    )
}

fn token_shape(t: Option<&SyncToken>) -> String {
    t.map_or("none".into(), |t| format!("<{} bytes>", t.as_str().len()))
}

fn opt_shape(s: Option<&str>) -> String {
    match s {
        None => "none".into(),
        Some(s) if s.bytes().all(|b| b.is_ascii_digit()) => format!("<{} digits>", s.len()),
        Some(s) => format!("<{} chars>", s.chars().count()),
    }
}

fn photos_error_shape(e: &PhotosError) -> String {
    match e {
        PhotosError::Server {
            status,
            code,
            reason,
            ..
        } => mask_words(&format!("HTTP {status}, code {code:?}, reason {reason:?}")),
        other => mask_words(&format!("{other}")),
    }
}

fn shared_error_shape(e: &SharedAlbumsError) -> String {
    match e {
        SharedAlbumsError::Server {
            status,
            code,
            reason,
            ..
        } => mask_words(&format!("HTTP {status}, code {code:?}, reason {reason:?}")),
        SharedAlbumsError::WrongPartition { host, .. } => {
            format!("HTTP 330, host {:?}", host.as_deref().map(mask_partition))
        }
        other => mask_words(&format!("{other}")),
    }
}

/// Text with every word that holds a digit (or is long) replaced by its
/// length: server messages can name records, zones or accounts.
fn mask_words(text: &str) -> String {
    text.split(' ')
        .map(|w| {
            if w.len() > 24 || w.bytes().any(|b| b.is_ascii_digit()) && !is_status_word(w) {
                format!("<{}>", w.len())
            } else {
                w.to_owned()
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// HTTP statuses and counts as this probe writes them (`500,`, `(HTTP`).
fn is_status_word(w: &str) -> bool {
    let digits: String = w.chars().filter(char::is_ascii_digit).collect();
    digits.len() <= 3
        && w.chars()
            .all(|c| c.is_ascii_digit() || matches!(c, ',' | ')' | '(' | ':' | 's'))
}

/// An object key, unless it looks like an id, a number or a date.
fn mask_key(k: &str) -> String {
    if k.len() > 24 || k.bytes().any(|b| b.is_ascii_digit()) {
        format!("<key {}>", k.len())
    } else {
        k.to_owned()
    }
}

/// A download URL without its host's partition, its path or its values.
fn url_shape(url: &str) -> String {
    let Ok(u) = url::Url::parse(url) else {
        return format!("<{} chars, not a URL>", url.len());
    };
    let query: Vec<String> = u
        .query_pairs()
        .map(|(k, v)| {
            if k == "e" {
                let left = v.parse::<i64>().map_or(String::from("?"), |e| {
                    format!("{} min", (e - unix_now() as i64) / 60)
                });
                format!("e=<in {left}>")
            } else {
                format!("{}=<{}>", mask_key(&k), v.len())
            }
        })
        .collect();
    let path: Vec<String> = u
        .path()
        .split('/')
        .map(|seg| {
            if seg.is_empty() {
                String::new()
            } else {
                format!("<{}>", seg.len())
            }
        })
        .collect();
    format!(
        "{}://{}{} ? {}",
        u.scheme(),
        u.host_str().map(mask_partition).unwrap_or_default(),
        path.join("/"),
        query.join("&")
    )
}

/// A path with numbers and tokens replaced by their lengths; words (lower
/// case letters, dots, dashes) are kept.
fn mask_path(path: &str) -> String {
    path.split('/')
        .map(|seg| {
            let word = seg
                .bytes()
                .all(|b| b.is_ascii_lowercase() || matches!(b, b'.' | b'-' | b'_'));
            if seg.is_empty() || word || (seg.len() <= 2 && seg.bytes().all(|b| b.is_ascii_digit()))
            {
                seg.to_owned()
            } else if seg.bytes().all(|b| b.is_ascii_digit()) {
                format!("<{} digits>", seg.len())
            } else {
                format!("<{}>", seg.len())
            }
        })
        .collect::<Vec<_>>()
        .join("/")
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
                    format!("{}:{t}", mask_key(k))
                })
                .collect();
            format!("{{{}}}", parts.join(","))
        }
        _ => "<not an object>".into(),
    }
}

/// A JSON value with strings reduced to their length and numbers left out
/// (except a few keys whose values say nothing about the user's albums),
/// and keys that look like ids masked.
fn shape(v: &Value, key: Option<&str>, depth: usize) -> String {
    const SHOWN: &[&str] = &[
        "type",
        "status",
        "errorCode",
        "error",
        "serverErrorCode",
        "reason",
        "errorReason",
        "message",
        "errorMessage",
        "sharingtype",
        "allowcontributions",
        "ispublic",
        "iswebuploadsupported",
        "albumassetcount",
    ];
    const NUMBERS: &[&str] = &[
        "albumassetcount",
        "status",
        "errorCode",
        "retryAfter",
        "size",
    ];
    match v {
        Value::String(s) if key.is_some_and(|k| SHOWN.contains(&k)) && s.len() < 60 => {
            format!("{:?}", mask_words(s))
        }
        Value::Number(n) if key.is_some_and(|k| NUMBERS.contains(&k)) => n.to_string(),
        Value::Number(_) => "<num>".into(),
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
                .map(|(k, x)| format!("{}: {}", mask_key(k), shape(x, Some(k), depth + 1)))
                .collect();
            format!("{{{}}}", parts.join(", "))
        }
        other => other.to_string(),
    }
}

fn safe(s: &str) -> String {
    s.chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .collect()
}

async fn pause() {
    tokio::time::sleep(PAUSE).await;
}

// ---------------------------------------------------------------- offline

/// What the captured responses of some runs hold: per step the response
/// shapes, and the records of every `webgetassets` and `changes/zone`.
fn offline_summary(runs: &[PathBuf]) -> Result<()> {
    let mut steps: BTreeMap<String, BTreeMap<String, usize>> = BTreeMap::new();
    let mut albums: BTreeMap<String, usize> = BTreeMap::new();
    let mut records: Vec<Record> = Vec::new();
    for run in runs {
        let mut files: Vec<PathBuf> = fs::read_dir(run)
            .with_context(|| format!("reading {}", run.display()))?
            .filter_map(|e| e.ok().map(|e| e.path()))
            .filter(|p| p.extension().is_some_and(|x| x == "json"))
            .collect();
        files.sort();
        for file in files {
            let entry: Value = serde_json::from_str(&fs::read_to_string(&file)?)?;
            let step = entry["step"].as_str().unwrap_or("?").to_owned();
            let status = entry["status"].as_u64().unwrap_or(0);
            let response = &entry["response"];
            let key = if step == "download" {
                format!("HTTP {status}")
            } else {
                format!("HTTP {status} {}", top_keys(response))
            };
            *steps
                .entry(step.clone())
                .or_default()
                .entry(key)
                .or_default() += 1;
            for a in response
                .get("albums")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
            {
                *albums.entry(keys_shape(a)).or_default() += 1;
            }
            let mut found: Vec<&Value> = Vec::new();
            if let Some(r) = response.get("records").and_then(Value::as_array) {
                found.extend(r);
            }
            for zone in response
                .get("zones")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
            {
                found.extend(
                    zone.get("records")
                        .and_then(Value::as_array)
                        .into_iter()
                        .flatten(),
                );
            }
            for raw in found {
                if let Ok(r) = serde_json::from_value::<Record>(raw.clone()) {
                    records.push(r);
                }
            }
        }
    }
    for (step, shapes) in &steps {
        println!("{step}:");
        for (shape, n) in shapes {
            println!("  x{n} {shape}");
        }
    }
    println!("album shapes:");
    for (shape, n) in &albums {
        println!("  x{n} {shape}");
    }
    summarize(&records);
    Ok(())
}

fn top_keys(v: &Value) -> String {
    match v {
        Value::Object(o) => format!(
            "{{{}}}",
            o.iter()
                .map(|(k, x)| {
                    let k = mask_key(k);
                    match x {
                        Value::Array(a) => format!("{k}:arr{}", a.len()),
                        Value::Object(_) => format!("{k}:obj"),
                        Value::String(_) => format!("{k}:str"),
                        Value::Number(_) => format!("{k}:num"),
                        Value::Bool(_) => format!("{k}:bool"),
                        Value::Null => format!("{k}:null"),
                    }
                })
                .collect::<Vec<_>>()
                .join(",")
        ),
        Value::String(s) => format!("<text {} bytes>", s.len()),
        other => format!("<{}>", keys_shape(other)),
    }
}

// ---------------------------------------------------------------- capture

/// Writes every exchange in full (cookie values left out), prints one
/// masked line per exchange, and keeps to the request budget.
#[derive(Clone)]
struct Capture {
    dir: PathBuf,
    count: Arc<AtomicUsize>,
    previous: usize,
    budget: usize,
}

impl Capture {
    fn new(dir: &Path, previous: usize, budget: usize) -> Result<Self> {
        create_private_dir(dir)?;
        Ok(Self {
            dir: dir.to_owned(),
            count: Arc::new(AtomicUsize::new(0)),
            previous,
            budget,
        })
    }

    /// Called before every request.
    fn spend(&self) -> Result<()> {
        if self.previous + self.count.load(Ordering::SeqCst) >= self.budget {
            bail!("the request budget ({}) is used up", self.budget);
        }
        Ok(())
    }

    fn observer(&self) -> Observer {
        let me = self.clone();
        Arc::new(move |x: &Exchange<'_>| me.record(x))
    }

    fn record(&self, x: &Exchange<'_>) {
        let n = self.count.fetch_add(1, Ordering::SeqCst) + 1;
        let host = x.url.host_str().unwrap_or("");
        let path = if x.step == "download" {
            "<download path>".to_owned()
        } else {
            mask_path(x.url.path())
        };
        println!(
            "--> #{n} [{}] {} {}{path} => {} ({} bytes)",
            x.step,
            x.method,
            mask_partition(host),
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
        let name = format!("{n:04}-{}.json", x.step.replace(['/', ' '], "_"));
        let _ = write_json(&self.dir.join(name), &entry);
    }
}

// ---------------------------------------------------------------- files

fn requests_so_far(log: &Path) -> Result<usize> {
    let text = match fs::read_to_string(log) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(0),
        Err(e) => return Err(e.into()),
    };
    Ok(text
        .lines()
        .filter_map(|l| l.split_whitespace().last()?.parse::<usize>().ok())
        .sum())
}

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
