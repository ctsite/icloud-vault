//! `icloud-vault`: the command line of Vault for iCloud.
//!
//! Accounts live in the catalog (the database the server will use as
//! well), so the command line and a later `serve` share one source of
//! truth. Settings of the program itself come from flags, environment
//! variables and an optional file (see [`settings`]).
//!
//! Exit codes: 0 done; 1 error; 2 bad usage; 3 an account needs to be
//! signed in again (or has no session); 4 finished, but some files failed
//! or the account paused after repeated failures; 5 Apple throttled the
//! requests; 6 another sync or process is busy with the same data; 7 an
//! account in mirror mode waits for its deletions to be confirmed; 8
//! `verify` found damaged, missing or unreadable files; 9 a sync was
//! stopped (Ctrl-C or SIGTERM) at a safe point before it finished (the next
//! one carries on). `healthcheck` exits 0 when healthy and 1 otherwise.
//! `restore-check` has its own: 0 when everything passed, 1 when something
//! is missing or does not match, 2 when the copy cannot be used (see
//! [`restore_check`]).
//!
//! `serve` runs the website, its API and the scheduled syncs (the
//! container's command). The rescue commands (`setup-code`, `user`,
//! `super-admin`, `network`) work beside a running server: they do not take
//! the data folder's lock, and the server notices their changes.
//!
//! iCloud sessions are kept sealed in the catalog with the master key (see
//! `icv_server::secrets`); a session file linked with `account session
//! --link` stays where it is, and plain copies left by earlier versions are
//! moved into the catalog when first used.
//!
//! The program is installed under two names, `icloud-vault` and the short
//! `icv`; both are the same command line.

mod output;
mod restore_check;
mod serve;
mod settings;

use std::fs::File;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;

use anyhow::{Context, Result, anyhow, bail};
use clap::{Args, Parser, Subcommand};
use icv_catalog::{
    Account, AccountId, AccountUpdate, Actor, AssetId, Catalog, NewAccount, Realm, RunCause,
    RunStatus, VaultMode, VaultPolicy,
};
use icv_engine::{
    AccountOptions, Cancel, Engine, EngineConfig, EngineError, FileSessionStore, Filters,
    PurgeSelection, Schedule, SyncMode, SyncRequest, Template, Window,
};

use crate::settings::Settings;

/// The program's version: the release's (`ICV_BUILD_VERSION`, set when the
/// container image is built) or the crate's.
pub const VERSION: &str = match option_env!("ICV_BUILD_VERSION") {
    Some(v) if !v.is_empty() => v,
    _ => env!("CARGO_PKG_VERSION"),
};

/// The commit the program was built from (`ICV_BUILD_COMMIT`), or `unknown`.
pub const COMMIT: &str = match option_env!("ICV_BUILD_COMMIT") {
    Some(v) if !v.is_empty() => v,
    _ => "unknown",
};

/// When the program was built (`ICV_BUILD_DATE`, RFC 3339: the commit's
/// date in reproducible builds), if known.
pub const BUILT_AT: Option<&str> = match option_env!("ICV_BUILD_DATE") {
    Some(v) if !v.is_empty() => Some(v),
    _ => None,
};

/// Exit codes.
pub mod exit {
    pub const ERROR: u8 = 1;
    pub const NEEDS_REAUTH: u8 = 3;
    pub const PARTIAL: u8 = 4;
    pub const THROTTLED: u8 = 5;
    pub const BUSY: u8 = 6;
    pub const DELETIONS_HELD: u8 = 7;
    pub const DAMAGED: u8 = 8;
    pub const STOPPED: u8 = 9;
}

#[derive(Parser)]
#[command(
    name = "icloud-vault",
    version = VERSION,
    about = "Vault for iCloud: keeps iCloud photo libraries"
)]
struct Cli {
    /// The data folder: catalog, sessions, logs.
    #[arg(long, env = "ICV_DATA_DIR", default_value = "/data", global = true)]
    data_dir: PathBuf,
    /// Apple's renditions and derivatives (default: <data>/cache).
    #[arg(long, env = "ICV_CACHE_DIR", global = true)]
    cache_dir: Option<PathBuf>,
    /// A configuration file (default: <data>/icloud-vault.toml if present).
    #[arg(long, env = "ICV_CONFIG", global = true)]
    config: Option<PathBuf>,
    /// More log output (repeat for more).
    #[arg(short, long, action = clap::ArgAction::Count, global = true)]
    verbose: u8,
    /// Log as JSON lines.
    #[arg(long, env = "ICV_LOG_FORMAT", default_value = "text", global = true)]
    log_format: String,
    /// Print results as JSON.
    #[arg(long, global = true)]
    json: bool,
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
#[allow(clippy::large_enum_variant)]
enum Command {
    /// Add, show and configure iCloud accounts.
    #[command(subcommand)]
    Account(AccountCommand),
    /// Sync one account or all.
    Sync(SyncArgs),
    /// Accounts, last runs, queues.
    Status { account: Option<String> },
    /// Check written files against their recorded size and hash; damaged
    /// or missing ones are queued for download again.
    Verify {
        account: Option<String>,
        /// Only sizes, no hashing: missing files and wrong sizes are
        /// recorded, but a file of the right size is not counted as
        /// confirmed (files a check found missing or damaged are still read
        /// in full).
        #[arg(long)]
        quick: bool,
    },
    /// The vault's trash: photos removed from the vault, restorable until
    /// they are purged.
    #[command(subcommand)]
    Trash(TrashCommand),
    /// Photos that left iCloud recently and are not in the trash (they stay
    /// here), the most recent first.
    LeftIcloud {
        account: String,
        /// Within this many days.
        #[arg(long, default_value_t = 30)]
        days: u32,
        #[arg(long, default_value_t = 100)]
        limit: usize,
    },
    /// Accounts in mirror mode: deletions waiting for confirmation.
    #[command(subcommand)]
    Mirror(MirrorCommand),
    /// Move an account's files to where its layout template puts them.
    Rearrange {
        account: String,
        #[arg(long)]
        dry_run: bool,
    },
    /// Plan and run media work (metadata, thumbnails, previews, video).
    Media {
        account: Option<String>,
        /// At most this many jobs.
        #[arg(long)]
        max: Option<usize>,
    },
    /// Exit 0 when the running server answers (or, with no server
    /// running, when the catalog and the folders are usable).
    Healthcheck {
        /// Only a running server that answers counts (the container's
        /// health check: a server that has not started yet is not healthy).
        #[arg(long)]
        server: bool,
    },
    /// Run the website, its API and the scheduled syncs.
    Serve,
    /// Print the first-run setup code (while no administrator exists).
    SetupCode,
    /// Users of the website (rescue: works beside a running server).
    #[command(subcommand)]
    User(serve::UserCommand),
    /// The super administrator (rescue).
    #[command(subcommand)]
    SuperAdmin(serve::SuperAdminCommand),
    /// The website's ports and HTTPS (rescue: a running server applies
    /// changes by itself).
    #[command(subcommand)]
    Network(serve::NetworkCommand),
    /// Print the OpenAPI description of the HTTP API.
    Openapi,
    /// Rehearse a restore from a backup, read only: check that a copy of
    /// the data folder and of the account folders can be used. It checks
    /// the catalog's version (an older one is upgraded on a temporary
    /// copy), that the master key opens the saved Apple sign-ins (without
    /// contacting Apple), that each account's folders are there, and that
    /// every file is there with its recorded size, with the SHA-256 of a
    /// sample. It lists the problem files by path. Exit 0: everything
    /// passed; 1: something is missing or does not match; 2: the copy
    /// cannot be used.
    RestoreCheck(restore_check::RestoreCheckArgs),
    /// Replace this service's container with a new version (run by the
    /// service itself, in a short-lived container of the new image, during
    /// an upgrade from the website).
    #[command(hide = true)]
    UpgradeHelper {
        /// The upgrade, as recorded in the data folder.
        #[arg(long)]
        upgrade: String,
        /// The Docker socket.
        #[arg(long, default_value = "/var/run/docker.sock")]
        socket: PathBuf,
    },
}

#[derive(Subcommand)]
enum AccountCommand {
    /// Add an account (it is synced with `sync` once it has a session).
    Add {
        /// The name shown for it.
        #[arg(long)]
        name: String,
        #[arg(long)]
        apple_id: String,
        /// The account folder (inside a backup root, if any are set; new or
        /// empty): photos go in its `photos/`, iCloud Drive in `files/`,
        /// shared albums in `shared-albums/`.
        #[arg(long)]
        folder: Option<PathBuf>,
        /// Replaced by `--folder`.
        #[arg(long, hide = true)]
        backup_dir: Option<PathBuf>,
        #[arg(long, default_value = icv_engine::DEFAULT_TEMPLATE)]
        layout: String,
        /// An account of the mainland China realm.
        #[arg(long)]
        china: bool,
    },
    List {
        /// Show Apple IDs in full.
        #[arg(long)]
        reveal: bool,
    },
    Show {
        account: String,
        #[arg(long)]
        reveal: bool,
    },
    /// Change an account's settings.
    Configure(Box<ConfigureArgs>),
    /// Give an account a session (from a file kept elsewhere), or forget it.
    Session {
        account: String,
        /// Copy this session file into the data folder.
        #[arg(long, conflicts_with_all = ["link", "forget"])]
        import: Option<PathBuf>,
        /// Use this session file where it is, and write it back there.
        #[arg(long, conflicts_with_all = ["import", "forget"])]
        link: Option<PathBuf>,
        #[arg(long)]
        forget: bool,
    },
    /// Remove an account from the catalog (its files stay).
    Remove {
        account: String,
        #[arg(long)]
        yes: bool,
    },
    /// Where accounts keep their files, and the way back to the folders of
    /// earlier versions.
    #[command(subcommand)]
    Folders(FoldersCommand),
}

#[derive(Subcommand)]
enum FoldersCommand {
    /// Each account's folders and the last move of them.
    List,
    /// Move accounts back to the folders they had before this version
    /// moved them into account folders. Run it, with the service stopped,
    /// before going back to an earlier version.
    RestoreOldLayout {
        /// Only this account.
        #[arg(long)]
        account: Option<String>,
        /// Show what would move; move nothing.
        #[arg(long)]
        dry_run: bool,
    },
}

#[derive(Args)]
struct ConfigureArgs {
    account: String,
    #[arg(long)]
    name: Option<String>,
    /// The account folder is now here (moved by hand; nothing moves).
    #[arg(long, conflicts_with = "backup_dir")]
    folder: Option<PathBuf>,
    /// The photos folder of an account of the older layout is now here
    /// (moved by hand; nothing moves).
    #[arg(long)]
    backup_dir: Option<PathBuf>,
    #[arg(long)]
    layout: Option<String>,
    /// What iCloud deletions do here: `vault` (nothing is removed) or
    /// `mirror` (photos that left iCloud go to the vault's trash).
    #[arg(long)]
    mode: Option<String>,
    /// Mirror mode: days after a photo left iCloud before it goes to the
    /// trash (0: at once).
    #[arg(long)]
    mirror_after_days: Option<i64>,
    /// Days a photo stays in the vault's trash before it is purged.
    #[arg(long)]
    trash_days: Option<i64>,
    /// Confirms turning mirror mode on.
    #[arg(long)]
    yes: bool,
    #[arg(long)]
    originals: Option<bool>,
    #[arg(long)]
    edited: Option<bool>,
    #[arg(long)]
    live_videos: Option<bool>,
    #[arg(long)]
    raw_pairs: Option<bool>,
    #[arg(long)]
    renditions: Option<bool>,
    /// Download items that are in iCloud's Recently Deleted when first seen.
    #[arg(long)]
    recently_deleted: Option<bool>,
    /// Requests to iCloud at a time.
    #[arg(long)]
    concurrency: Option<usize>,
    #[arg(long)]
    mass_delete_min: Option<u64>,
    #[arg(long)]
    mass_delete_fraction: Option<f64>,
    #[arg(long)]
    mass_delete_guard: Option<bool>,
    /// Sync every this many minutes.
    #[arg(long)]
    every_minutes: Option<u32>,
    /// Sync on a cron schedule (five fields).
    #[arg(long)]
    cron: Option<String>,
    /// Only start syncs within HH:MM-HH:MM (repeatable).
    #[arg(long)]
    window: Vec<String>,
    #[arg(long)]
    no_windows: bool,
    #[arg(long)]
    scheduled: Option<bool>,
    #[arg(long)]
    enabled: Option<bool>,
    /// Download only items in this album (repeatable).
    #[arg(long)]
    filter_album: Vec<String>,
    #[arg(long)]
    filter_from: Option<String>,
    #[arg(long)]
    filter_to: Option<String>,
    /// `photo`, `video` or `live` (repeatable).
    #[arg(long)]
    filter_media: Vec<String>,
    #[arg(long)]
    filter_recent: Option<u64>,
    #[arg(long)]
    clear_filters: bool,
}

#[derive(Args)]
struct SyncArgs {
    /// The account (id or name); all enabled accounts without.
    account: Option<String>,
    /// List every library in full and compare.
    #[arg(long, conflicts_with = "dry_run")]
    full: bool,
    /// Show what a sync would do; change nothing.
    #[arg(long)]
    dry_run: bool,
    /// Bring the catalog up to date without downloading.
    #[arg(long)]
    no_download: bool,
    /// Stop at the first sign of throttling instead of waiting.
    #[arg(long)]
    stop_on_throttle: bool,
    /// Also run the media work afterwards (it is always planned).
    #[arg(long)]
    media: bool,
    /// Print where sample files would go (file names; dry runs only).
    #[arg(long)]
    show_paths: bool,
}

#[derive(Subcommand)]
enum TrashCommand {
    /// What is in an account's trash.
    List {
        account: String,
        #[arg(long, default_value_t = 100)]
        limit: usize,
    },
    /// Remove photos from the vault: they go to its trash.
    Add {
        account: String,
        #[arg(long, required = true)]
        asset: Vec<i64>,
    },
    /// Bring photos back from the trash.
    Restore {
        account: String,
        #[arg(long, required = true)]
        asset: Vec<i64>,
    },
    /// Purge photos from the trash now: their files are erased.
    Purge {
        account: String,
        #[arg(long, required = true)]
        asset: Vec<i64>,
        #[arg(long)]
        yes: bool,
    },
    /// Purge everything in the account's trash now.
    Empty {
        account: String,
        #[arg(long)]
        yes: bool,
    },
}

#[derive(Subcommand)]
enum MirrorCommand {
    /// What waits for confirmation.
    Held { account: String },
    /// Let the held photos go to the trash.
    Confirm { account: String },
    /// Keep the held photos for good instead.
    Dismiss { account: String },
}

/// The program: parses the command line, runs the command, returns the
/// exit code.
pub fn main() -> ExitCode {
    let cli = match Cli::try_parse() {
        Ok(c) => c,
        Err(e) => {
            let _ = e.print();
            return ExitCode::from(if e.use_stderr() { 2 } else { 0 });
        }
    };
    init_logging(cli.verbose, &cli.log_format);
    let rt = match tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
    {
        Ok(rt) => rt,
        Err(e) => {
            eprintln!("error: cannot start: {e}");
            return ExitCode::from(exit::ERROR);
        }
    };
    match rt.block_on(run(cli)) {
        Ok(code) => ExitCode::from(code),
        Err(e) => {
            eprintln!("error: {e:#}");
            let code = match e.downcast_ref::<EngineError>() {
                Some(EngineError::NeedsReauth | EngineError::NoSession) => exit::NEEDS_REAUTH,
                Some(EngineError::Throttled { .. }) => exit::THROTTLED,
                Some(EngineError::Busy) => exit::BUSY,
                _ => exit::ERROR,
            };
            ExitCode::from(code)
        }
    }
}

fn init_logging(verbose: u8, format: &str) {
    use tracing_subscriber::EnvFilter;
    let default = match verbose {
        0 => "warn,icv_engine=info,icv_server=info,icloud_vault=info,nom_exif=error",
        1 => "info,nom_exif=error",
        _ => "debug,hyper=info,reqwest=info,rustls=info",
    };
    let filter = std::env::var("ICV_LOG")
        .ok()
        .and_then(|f| EnvFilter::try_new(f).ok())
        .unwrap_or_else(|| EnvFilter::new(default));
    // Colours only on a terminal: container logs stay plain text.
    let builder = tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_ansi(std::io::IsTerminal::is_terminal(&std::io::stderr()))
        .with_writer(std::io::stderr);
    if format == "json" {
        builder.json().init();
    } else {
        builder.init();
    }
}

/// Holds the data folder's lock: one process changes the data at a time.
struct DataLock {
    _file: File,
}

fn lock(settings: &Settings) -> Result<DataLock> {
    std::fs::create_dir_all(&settings.data_dir)
        .with_context(|| format!("cannot create {}", settings.data_dir.display()))?;
    let path = settings.lock_path();
    let file = File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .open(&path)
        .with_context(|| format!("cannot open {}", path.display()))?;
    match file.try_lock() {
        Ok(()) => Ok(DataLock { _file: file }),
        Err(std::fs::TryLockError::WouldBlock) => Err(anyhow!(EngineError::Busy)
            .context("another icloud-vault process works on this data folder")),
        Err(std::fs::TryLockError::Error(e)) => {
            Err(anyhow!(e).context("cannot lock the data folder"))
        }
    }
}

/// Says when upgrading the catalog met rows that refer to rows that are not
/// there: the upgrade keeps them as they were (and adds none).
fn note_migration(catalog: &Catalog) {
    let m = catalog.migration();
    if m.broken_references > 0 {
        tracing::warn!(
            from = m.from,
            to = m.to,
            rows = m.broken_references,
            "the catalog has rows that refer to rows that are not there; the upgrade kept them as they were"
        );
    }
}

/// Notes this program's version in the catalog it works on, so that a
/// restore rehearsal with an older version can say which one a copy needs.
fn note_program(catalog: &Catalog) {
    let now = icv_catalog::time::now_ms();
    if let Err(e) = catalog
        .writer()
        .and_then(|mut w| w.note_program(VERSION, now))
    {
        tracing::warn!(error = %e, "cannot note the program's version in the catalog");
    }
}

/// The engine's settings from the program's.
fn engine_config(settings: &Settings, stop_on_throttle: bool) -> EngineConfig {
    let mut config = EngineConfig::new(&settings.cache_dir);
    config.allowed_roots = settings.backup_roots.clone();
    config.account_concurrency = settings.account_concurrency;
    config.global_downloads = settings.global_downloads;
    config.media_concurrency = settings.media_concurrency;
    config.stop_on_throttle = settings.stop_on_throttle || stop_on_throttle;
    // The program's own tests point it at a stand-in for iCloud. Only
    // debug builds listen, so a release never sends a session elsewhere.
    #[cfg(debug_assertions)]
    if let Ok(base) = std::env::var("ICV_TEST_ICLOUD_BASE") {
        match icv_engine::stand_in_realm(&base) {
            Ok(r) => config.realm_override = Some(r),
            Err(e) => tracing::error!(error = %e, "ICV_TEST_ICLOUD_BASE is ignored"),
        }
    }
    config
}

/// The media tools, as found on this host.
fn media_processor() -> icv_media::MediaProcessor {
    let p = icv_media::MediaProcessor::detect(icv_media::MediaConfig::default());
    for line in p.capabilities().summary() {
        tracing::info!("media tools: {line}");
    }
    if !p.capabilities().problems.is_empty() {
        tracing::warn!(
            problems = p.capabilities().problems.len(),
            "some media tools are missing; metadata is still read, derivatives wait"
        );
    }
    p
}

/// The master key (`ICV_SECRET_KEY_FILE`, `ICV_SECRET_KEY`, or
/// `<data>/secret.key`, made when nothing sealed exists yet).
fn master_key(settings: &Settings, catalog: &Catalog) -> Result<Arc<icv_server::KeyRing>> {
    let sealed = catalog.reader()?.sealed_secret_count()? > 0;
    let source = icv_server::KeySource::from_env(&settings.data_dir);
    Ok(Arc::new(icv_server::KeyRing::load(&source, sealed)?))
}

/// The iCloud sessions, sealed in the catalog.
fn session_store(
    settings: &Settings,
    catalog: &Catalog,
) -> Result<Arc<icv_server::CatalogSessionStore>> {
    let keys = master_key(settings, catalog)?;
    Ok(Arc::new(icv_server::CatalogSessionStore::new(
        catalog.clone(),
        keys,
        Some(&settings.sessions_dir()),
    )))
}

struct Ctx {
    settings: Settings,
    catalog: Catalog,
    json: bool,
}

impl Ctx {
    fn engine(&self, stop_on_throttle: bool) -> Result<Engine> {
        self.engine_with(stop_on_throttle, false)
    }

    /// An engine; with `media`, one that also plans and runs media work
    /// (the tools are looked for).
    fn engine_with(&self, stop_on_throttle: bool, media: bool) -> Result<Engine> {
        let config = engine_config(&self.settings, stop_on_throttle);
        // The backup roots administrators allowed on the website.
        if let Ok(Some(roots)) = self
            .catalog
            .reader()
            .and_then(|r| r.setting::<Vec<String>>(icv_server::backup::SETTING))
        {
            *config
                .added_roots
                .write()
                .unwrap_or_else(std::sync::PoisonError::into_inner) =
                roots.into_iter().map(PathBuf::from).collect();
        }
        let media = (media && self.settings.media).then(media_processor);
        Ok(Engine::new(
            self.catalog.clone(),
            config,
            self.session_store()?,
            media,
        ))
    }

    /// The iCloud sessions, sealed in the catalog.
    fn session_store(&self) -> Result<Arc<icv_server::CatalogSessionStore>> {
        session_store(&self.settings, &self.catalog)
    }

    fn account(&self, word: &str) -> Result<Account> {
        let r = self.catalog.reader()?;
        if let Ok(id) = word.parse::<i64>()
            && let Some(a) = r.account(AccountId::new(id))?
        {
            return Ok(a);
        }
        let all = r.accounts()?;
        let mut found: Vec<Account> = all
            .into_iter()
            .filter(|a| a.display_name.eq_ignore_ascii_case(word))
            .collect();
        match found.len() {
            1 => Ok(found.remove(0)),
            0 => bail!("no account {word:?}"),
            _ => bail!("more than one account is called {word:?}; use its id"),
        }
    }
}

async fn run(cli: Cli) -> Result<u8> {
    // A copy of a data folder, not this container's: no settings, no lock,
    // nothing opened to write.
    if let Command::RestoreCheck(args) = &cli.command {
        return Ok(restore_check::run(args, cli.json));
    }
    let settings = Settings::load(
        &cli.data_dir,
        cli.cache_dir.as_deref(),
        cli.config.as_deref(),
    )?;
    match cli.command {
        Command::Healthcheck { server } => return Ok(healthcheck(&settings, server)),
        Command::Openapi => {
            println!("{}", icv_server::openapi_json());
            return Ok(0);
        }
        Command::Serve => return serve::serve(settings).await,
        Command::SetupCode => return serve::setup_code(&settings, cli.json),
        Command::User(c) => return serve::user(&settings, c),
        Command::SuperAdmin(c) => return serve::super_admin(&settings, c),
        Command::Network(c) => return serve::network(&settings, c, cli.json),
        Command::UpgradeHelper { upgrade, socket } => {
            let o = icv_server::updates::helper::HelperOptions::new(&settings.data_dir, socket);
            let outcome = icv_server::updates::helper::run(o, &upgrade).await?;
            tracing::info!(?outcome, "the upgrade helper is done");
            return Ok(0);
        }
        _ => {}
    }
    let read_only = matches!(
        cli.command,
        Command::Status { .. }
            | Command::Account(
                AccountCommand::List { .. }
                    | AccountCommand::Show { .. }
                    | AccountCommand::Folders(FoldersCommand::List)
            )
            | Command::Trash(TrashCommand::List { .. })
            | Command::LeftIcloud { .. }
            | Command::Mirror(MirrorCommand::Held { .. })
    );
    let held = if read_only {
        None
    } else {
        Some(lock(&settings)?)
    };
    if read_only && !settings.catalog_path().exists() {
        bail!("no catalog at {}", settings.catalog_path().display());
    }
    let catalog = Catalog::open(settings.catalog_path())
        .with_context(|| format!("cannot open {}", settings.catalog_path().display()))?;
    note_migration(&catalog);
    if held.is_some() {
        note_program(&catalog);
    }
    let ctx = Ctx {
        settings,
        catalog,
        json: cli.json,
    };
    match cli.command {
        Command::Account(c) => account_command(&ctx, c).await,
        Command::Sync(args) => sync(&ctx, args).await,
        Command::Status { account } => output::status(&ctx, account.as_deref()),
        Command::Verify { account, quick } => {
            let engine = ctx.engine(false)?;
            engine.recover().await?;
            let id = account.map(|a| ctx.account(&a)).transpose()?.map(|a| a.id);
            let r = engine.verify(id, quick).await?;
            output::print(&ctx, &r, || {
                let sizes = if quick {
                    format!(
                        ", {} of the right size (sizes only: not counted as confirmed)",
                        r.size_matched
                    )
                } else {
                    String::new()
                };
                let mut line = format!(
                    "checked {} files: {} ok{sizes}, {} missing, {} wrong size, {} wrong hash, {} unreadable; {} queued again, {} no longer in iCloud (cannot be downloaded again)",
                    r.checked,
                    r.ok,
                    r.missing,
                    r.wrong_size,
                    r.wrong_hash,
                    r.unreadable,
                    r.requeued,
                    r.unrecoverable
                );
                if r.changed > 0 {
                    line.push_str(&format!(
                        "; {} changed while being checked (not recorded)",
                        r.changed
                    ));
                }
                if r.outdated > 0 {
                    line.push_str(&format!(
                        "; {} older than iCloud's version (not put back)",
                        r.outdated
                    ));
                }
                line
            });
            Ok(if r.requeued + r.unrecoverable + r.unreadable > 0 {
                exit::DAMAGED
            } else {
                0
            })
        }
        Command::Trash(c) => trash(&ctx, c).await,
        Command::Mirror(c) => mirror(&ctx, c).await,
        Command::LeftIcloud {
            account,
            days,
            limit,
        } => {
            let a = ctx.account(&account)?;
            let since = icv_catalog::time::now_ms() - i64::from(days) * 86_400_000;
            let items = ctx
                .catalog
                .reader()?
                .left_icloud_of_account(a.id, since, limit)?;
            let rows: Vec<_> = items
                .iter()
                .map(|(id, _, at, state)| {
                    serde_json::json!({"asset": id, "left_icloud_at": at, "icloud_state": state})
                })
                .collect();
            output::print(&ctx, &rows, || output::left_icloud(&items, days));
            Ok(0)
        }
        Command::Rearrange { account, dry_run } => {
            let a = ctx.account(&account)?;
            let engine = ctx.engine(false)?;
            engine.recover().await?;
            let r = engine.rearrange(a.id, dry_run).await?;
            output::print(&ctx, &r, || {
                format!(
                    "{} files: {} {}, {} already in place, {} missing, {} failed",
                    r.checked,
                    r.moved,
                    if dry_run { "would move" } else { "moved" },
                    r.unchanged,
                    r.missing,
                    r.failed
                )
            });
            Ok(if r.failed > 0 { exit::PARTIAL } else { 0 })
        }
        Command::Media { account, max } => {
            let engine = ctx.engine_with(false, true)?;
            engine.recover().await?;
            let accounts: Vec<AccountId> = match account {
                Some(a) => vec![ctx.account(&a)?.id],
                None => ctx
                    .catalog
                    .reader()?
                    .accounts()?
                    .into_iter()
                    .map(|a| a.id)
                    .collect(),
            };
            let mut planned = icv_engine::MediaReport::default();
            for a in accounts {
                let p = engine.plan_media(a).await?;
                planned.assets_planned += p.assets_planned;
                planned.apple_derivatives += p.apple_derivatives;
                planned.jobs_queued += p.jobs_queued;
            }
            let cancel = Cancel::new();
            let ran = engine.run_media_jobs(max, cancel).await?;
            let both = serde_json::json!({"planned": planned, "ran": ran});
            output::print(&ctx, &both, || {
                format!(
                    "planned {} items ({} of Apple's renditions used, {} jobs queued); ran {} jobs: {} failed, {} wait for tools, {} metadata read",
                    planned.assets_planned,
                    planned.apple_derivatives,
                    planned.jobs_queued,
                    ran.jobs_done + ran.jobs_failed + ran.jobs_waiting_for_tools,
                    ran.jobs_failed,
                    ran.jobs_waiting_for_tools,
                    ran.metadata_read
                )
            });
            Ok(if ran.jobs_failed > 0 {
                exit::PARTIAL
            } else {
                0
            })
        }
        Command::Healthcheck { .. }
        | Command::Openapi
        | Command::Serve
        | Command::SetupCode
        | Command::User(_)
        | Command::SuperAdmin(_)
        | Command::Network(_)
        | Command::UpgradeHelper { .. }
        | Command::RestoreCheck(_) => unreachable!(),
    }
}

fn healthcheck(settings: &Settings, server_only: bool) -> u8 {
    let running = serve::server_health(settings);
    if running.is_none() && server_only {
        println!("unhealthy: no server runs here yet");
        return 1;
    }
    if let Some(result) = running {
        return match result {
            Ok(()) => {
                println!("ok");
                0
            }
            Err(e) => {
                println!("unhealthy: {e:#}");
                1
            }
        };
    }
    let check = || -> Result<()> {
        let path = settings.catalog_path();
        if !path.exists() {
            bail!("no catalog");
        }
        let cat = Catalog::open(&path)?;
        cat.reader()?.accounts()?;
        for dir in [&settings.data_dir, &settings.cache_dir] {
            std::fs::create_dir_all(dir)?;
            let probe = dir.join(format!(".healthcheck-{}", std::process::id()));
            std::fs::write(&probe, b"ok")?;
            std::fs::remove_file(&probe)?;
        }
        Ok(())
    };
    match check() {
        Ok(()) => {
            println!("ok");
            0
        }
        Err(e) => {
            println!("unhealthy: {e:#}");
            1
        }
    }
}

/// Moves accounts back to the folders they had before this version moved
/// them into account folders (the move after the upgrade recorded them):
/// the accounts moved last go back first.
async fn restore_old_layout(ctx: &Ctx, account: Option<&str>, dry_run: bool) -> Result<u8> {
    use icv_catalog::{Folders, MoveCause, MoveState, NewFolderMove};
    let r = ctx.catalog.reader()?;
    let accounts = match account {
        Some(a) => vec![ctx.account(a)?],
        None => r.accounts()?,
    };
    let mut plans = Vec::new();
    let mut skipped = Vec::new();
    for a in accounts {
        let moves = r.folder_moves(a.id)?;
        let upgrade = moves
            .iter()
            .filter(|m| m.cause == MoveCause::Upgrade && m.state == MoveState::Done)
            .max_by_key(|m| m.id.get());
        let open = moves.iter().find(|m| m.state.is_open());
        let why = match (&a.base_dir, upgrade, open) {
            (None, _, _) => Some("already in the older layout"),
            (_, _, Some(m)) if m.state == MoveState::Stuck => {
                Some("its last move stopped half way; put its folders right first")
            }
            (Some(_), None, _) => Some("linked with this version: earlier versions do not know it"),
            _ => None,
        };
        if let Some(why) = why {
            skipped.push((a, why));
            continue;
        }
        let up = upgrade.cloned().expect("checked above");
        let mut to = Folders {
            base: None,
            photos: up.from.photos.clone(),
            files: up.from.files.clone(),
        };
        // Files turned on since: they stay in the account folder (an earlier
        // version knows no files folder for this account).
        if to.files.is_none()
            && let Some(f) = &a.files_dir
            && std::fs::read_dir(f).is_ok_and(|mut d| d.next().is_some())
        {
            to.files = Some(f.clone());
        }
        plans.push((a, up, to, open.cloned()));
    }
    plans.sort_by_key(|(_, up, _, _)| std::cmp::Reverse((up.plan_seq, up.id.get())));
    for (a, why) in &skipped {
        println!("{:>4}  {:<16} skipped: {why}", a.id.get(), a.display_name);
    }
    for (a, _, to, _) in &plans {
        println!(
            "{:>4}  {:<16} {} -> photos {}{}",
            a.id.get(),
            a.display_name,
            a.base_dir.as_deref().unwrap_or_default(),
            to.photos,
            to.files
                .as_deref()
                .map(|f| format!(", files {f}"))
                .unwrap_or_default()
        );
        // Shared albums have no place in the older layout: their folder
        // stays where it is, an earlier version does not know it, and a
        // later move into this account folder takes it back as it is.
        if let Some(dir) = a.shared_albums_dir()
            && std::fs::read_dir(&dir).is_ok_and(|mut d| d.next().is_some())
        {
            println!(
                "{:>4}  {:<16} shared albums stay in {dir}; earlier versions do not know them, \
                 and upgrading again keeps them there as this account's shared albums",
                a.id.get(),
                a.display_name,
            );
        }
    }
    if dry_run || plans.is_empty() {
        return Ok(0);
    }
    let engine = ctx.engine(false)?;
    let mut failed = 0;
    for (a, up, to, open) in plans {
        // A move that was under way when the service stopped ends first.
        if let Some(m) = open
            && m.state != MoveState::Waiting
        {
            engine.run_folder_move(m.id).await?;
        }
        let now = icv_catalog::time::now_ms();
        let id = match ctx.catalog.writer()?.request_folder_move(
            &Actor::system(),
            &NewFolderMove {
                account: a.id,
                cause: MoveCause::Restore,
                to,
                to_custom: false,
                plan_seq: up.plan_seq,
                plan_group: up.plan_group,
                not_before: 0,
                owner_before: None,
                owner_after: None,
            },
            now,
        ) {
            Ok(id) => id,
            Err(e) => {
                println!("{:>4}  {:<16} not moved: {e}", a.id.get(), a.display_name);
                failed += 1;
                continue;
            }
        };
        match engine.run_folder_move(id).await? {
            icv_engine::MoveOutcome::Done => {
                println!("{:>4}  {:<16} moved back", a.id.get(), a.display_name);
            }
            icv_engine::MoveOutcome::Failed(r) => {
                println!(
                    "{:>4}  {:<16} not moved ({}: {}); nothing changed",
                    a.id.get(),
                    a.display_name,
                    r.code,
                    r.args
                );
                failed += 1;
            }
            icv_engine::MoveOutcome::Stuck(r) => {
                println!(
                    "{:>4}  {:<16} stopped half way and could not be undone ({}: {})",
                    a.id.get(),
                    a.display_name,
                    r.code,
                    r.args
                );
                failed += 1;
            }
        }
    }
    if failed > 0 {
        println!(
            "{failed} accounts did not move back; earlier versions cannot use them as they are"
        );
        return Ok(1);
    }
    println!(
        "done; now put back the database copied before the upgrade and start the earlier version"
    );
    Ok(0)
}

fn parse_mode(text: &str) -> Result<VaultMode> {
    VaultMode::parse(text).map_err(|_| anyhow!("the mode is `vault` or `mirror`"))
}

async fn account_command(ctx: &Ctx, c: AccountCommand) -> Result<u8> {
    let now = icv_catalog::time::now_ms();
    match c {
        AccountCommand::Add {
            name,
            apple_id,
            folder,
            backup_dir,
            layout,
            china,
        } => {
            if backup_dir.is_some() {
                bail!(
                    "--backup-dir is replaced by --folder: the account folder, which holds \
                     photos/, files/ and shared-albums/"
                );
            }
            let folder =
                folder.ok_or_else(|| anyhow!("--folder is required: the account folder"))?;
            Template::parse(&layout)?;
            let engine = ctx.engine(false)?;
            engine.config().check_backup_dir(&folder)?;
            let dir = folder
                .to_str()
                .ok_or_else(|| anyhow!("the account folder must be UTF-8"))?;
            if std::fs::read_dir(&folder).is_ok_and(|mut d| d.next().is_some()) || folder.is_file()
            {
                bail!("{} exists and is not empty", folder.display());
            }
            if !ctx.catalog.reader()?.account_folder_free(dir, None)? {
                bail!("{} overlaps another account's folders", folder.display());
            }
            let existed = folder.exists();
            let subs = [
                icv_catalog::PHOTOS_SUBFOLDER,
                icv_catalog::FILES_SUBFOLDER,
                icv_catalog::SHARED_ALBUMS_SUBFOLDER,
            ];
            // Taken back when the account is not made.
            let unmake = || {
                for sub in subs {
                    let _ = std::fs::remove_dir(folder.join(sub));
                }
                if !existed {
                    let _ = std::fs::remove_dir(&folder);
                }
            };
            for sub in subs {
                if let Err(e) = std::fs::create_dir_all(folder.join(sub)) {
                    unmake();
                    return Err(e)
                        .with_context(|| format!("cannot make {}", folder.join(sub).display()));
                }
            }
            let made = ctx.catalog.writer()?.create_unowned_account(
                &Actor::system(),
                &NewAccount {
                    display_name: &name,
                    apple_id: &apple_id,
                    realm: if china { Realm::China } else { Realm::Global },
                    // Chosen here, not the default of an owner: it stays
                    // where it is when an owner is set.
                    folder: icv_catalog::AccountFolder::Account { dir, custom: true },
                    layout_template: &layout,
                    schedule: serde_json::to_value(Schedule::default())?,
                    filters: serde_json::json!({}),
                    options: serde_json::json!({}),
                    save_password: false,
                },
                now,
            );
            let id = match made {
                Ok(id) => id,
                Err(e) => {
                    unmake();
                    return Err(e.into());
                }
            };
            output::print(ctx, &serde_json::json!({"account": id}), || {
                format!(
                    "added account {id}; give it a session with `icloud-vault account session {id} --import <file>`"
                )
            });
            Ok(0)
        }
        AccountCommand::List { reveal } => output::accounts(ctx, reveal),
        AccountCommand::Show { account, reveal } => {
            let a = ctx.account(&account)?;
            output::account(ctx, &a, reveal)
        }
        AccountCommand::Configure(args) => configure(ctx, *args),
        AccountCommand::Folders(FoldersCommand::List) => output::folders(ctx),
        AccountCommand::Folders(FoldersCommand::RestoreOldLayout { account, dry_run }) => {
            restore_old_layout(ctx, account.as_deref(), dry_run).await
        }
        AccountCommand::Session {
            account,
            import,
            link,
            forget,
        } => {
            let a = ctx.account(&account)?;
            let files = FileSessionStore::new(ctx.settings.sessions_dir())?;
            if let Some(f) = import {
                let text = std::fs::read_to_string(absolute(&f)?)
                    .with_context(|| format!("cannot read {}", f.display()))?;
                let state: icv_icloud::SessionState = serde_json::from_str(&text)
                    .map_err(|_| anyhow!("{} is not a session file", f.display()))?;
                ctx.session_store()?.import(a.id, &state)?;
                println!("session imported (sealed in the catalog)");
            } else if let Some(f) = link {
                files.link(a.id, &absolute(&f)?)?;
                println!("session linked; it is read and written in place");
            } else if forget {
                ctx.session_store()?.forget(a.id)?;
                println!("session forgotten");
            } else {
                use icv_engine::SessionStore;
                let has = ctx.session_store()?.load(a.id)?.is_some();
                println!(
                    "session: {}{}",
                    if has { "stored" } else { "none" },
                    if files.is_linked(a.id) {
                        " (linked)"
                    } else {
                        ""
                    }
                );
            }
            Ok(0)
        }
        AccountCommand::Remove { account, yes } => {
            let a = ctx.account(&account)?;
            if !yes {
                bail!("removing an account drops its catalog rows; pass --yes (files stay)");
            }
            ctx.catalog
                .writer()?
                .delete_account(&Actor::system(), a.id, now)?;
            // The sealed session went with the account's rows.
            FileSessionStore::new(ctx.settings.sessions_dir())?.remove(a.id)?;
            println!("account {} removed; its files were not touched", a.id);
            Ok(0)
        }
    }
}

fn absolute(p: &Path) -> Result<PathBuf> {
    Ok(if p.is_absolute() {
        p.to_path_buf()
    } else {
        std::env::current_dir()?.join(p)
    })
}

fn configure(ctx: &Ctx, a: ConfigureArgs) -> Result<u8> {
    let acct = ctx.account(&a.account)?;
    let now = icv_catalog::time::now_ms();
    let mut options: AccountOptions =
        serde_json::from_value(acct.options.clone()).unwrap_or_default();
    let mut filters: Filters = serde_json::from_value(acct.filters.clone()).unwrap_or_default();
    let mut schedule: Schedule = serde_json::from_value(acct.schedule.clone()).unwrap_or_default();
    let v = &mut options.versions;
    let before_versions = *v;
    for (field, value) in [
        (&mut v.originals, a.originals),
        (&mut v.edited, a.edited),
        (&mut v.live_videos, a.live_videos),
        (&mut v.raw_pairs, a.raw_pairs),
        (&mut v.renditions, a.renditions),
        (&mut v.recently_deleted, a.recently_deleted),
    ] {
        if let Some(x) = value {
            *field = x;
        }
    }
    if let Some(c) = a.concurrency {
        options.concurrency = Some(c.max(1));
    }
    if let Some(m) = a.mass_delete_min {
        options.mass_deletion.min_items = m;
    }
    if let Some(f) = a.mass_delete_fraction {
        if !(0.0..=1.0).contains(&f) {
            bail!("the fraction is between 0 and 1");
        }
        options.mass_deletion.fraction = f;
    }
    if let Some(g) = a.mass_delete_guard {
        options.mass_deletion.enabled = g;
    }
    if a.clear_filters {
        filters = Filters::default();
    }
    if !a.filter_album.is_empty() {
        filters.albums = a.filter_album.clone();
    }
    if a.filter_from.is_some() {
        filters.from = a.filter_from.clone();
    }
    if a.filter_to.is_some() {
        filters.to = a.filter_to.clone();
    }
    if !a.filter_media.is_empty() {
        filters.media = a.filter_media.clone();
    }
    if a.filter_recent.is_some() {
        filters.recent = a.filter_recent;
    }
    if let Some(m) = a.every_minutes {
        schedule.every_minutes = Some(m);
        schedule.cron = None;
    }
    if let Some(c) = &a.cron {
        schedule.cron = Some(c.clone());
    }
    if a.no_windows {
        schedule.windows.clear();
    }
    for w in &a.window {
        let (start, end) = w
            .split_once('-')
            .ok_or_else(|| anyhow!("a window is HH:MM-HH:MM"))?;
        schedule.windows.push(Window {
            start: start.into(),
            end: end.into(),
        });
    }
    if let Some(s) = a.scheduled {
        schedule.enabled = s;
    }
    schedule.validate()?;
    if let Some(l) = &a.layout {
        Template::parse(l)?;
    }
    let checked = |d: &PathBuf| -> Result<String> {
        let engine = ctx.engine(false)?;
        engine.config().check_backup_dir(d)?;
        Ok(d.to_str().ok_or_else(|| anyhow!("not UTF-8"))?.to_owned())
    };
    let backup = a.backup_dir.as_ref().map(checked).transpose()?;
    let base = a.folder.as_ref().map(checked).transpose()?;
    if (backup.is_some() || base.is_some())
        && ctx
            .catalog
            .reader()?
            .latest_folder_move(acct.id)?
            .is_some_and(|m| m.state.is_open())
    {
        bail!("this account's folders are moving (see `account folders list`)");
    }
    let policy = VaultPolicy {
        mode: a
            .mode
            .as_deref()
            .map(parse_mode)
            .transpose()?
            .unwrap_or(acct.policy.mode),
        mirror_after_days: a.mirror_after_days.unwrap_or(acct.policy.mirror_after_days),
        trash_days: a.trash_days.unwrap_or(acct.policy.trash_days),
    };
    if policy.mode == VaultMode::Mirror && acct.policy.mode != VaultMode::Mirror && !a.yes {
        bail!(
            "in mirror mode, photos that leave iCloud from now on go to the vault's trash \
             ({} days later) and are erased {} days after that; photos that already left \
             iCloud stay. Pass --yes to turn it on",
            policy.mirror_after_days,
            policy.trash_days
        );
    }
    let filters_changed = serde_json::to_value(&filters)? != acct.filters;
    let mut w = ctx.catalog.writer()?;
    w.update_account(
        &Actor::system(),
        acct.id,
        &AccountUpdate {
            display_name: a.name.as_deref(),
            backup_dir: backup.as_deref(),
            base_dir: base.as_deref(),
            layout_template: a.layout.as_deref(),
            schedule: Some(serde_json::to_value(&schedule)?),
            filters: Some(serde_json::to_value(&filters)?),
            options: Some(serde_json::to_value(&options)?),
            save_password: None,
            enabled: a.enabled,
            ..AccountUpdate::default()
        },
        now,
    )?;
    if policy != acct.policy {
        w.set_vault_policy(&Actor::system(), acct.id, &policy, now)?;
    }
    // Files skipped by a version or a filter that is now wanted are queued
    // again (the sync applies the filter anew); files no longer wanted
    // stop waiting. Apple's larger still and smaller video are only taken
    // where the medium ones are missing (the catalog checks).
    use icv_catalog::FileKind as K;
    let (b, a2) = (before_versions, options.versions);
    let kinds: &[(K, bool, bool)] = &[
        (K::Original, b.originals, a2.originals),
        (K::OriginalAlt, b.raw_pairs, a2.raw_pairs),
        (K::LiveVideo, b.live_videos, a2.live_videos),
        (K::Full, b.edited, a2.edited),
        (K::VideoFull, b.edited, a2.edited),
        (K::Sidecar, b.edited, a2.edited),
        (
            K::LiveVideoEdited,
            b.edited && b.live_videos,
            a2.edited && a2.live_videos,
        ),
        (K::Thumb, b.renditions, a2.renditions),
        (K::Medium, b.renditions, a2.renditions),
        (K::VideoMedium, b.renditions, a2.renditions),
        (K::Large, b.renditions, a2.renditions),
        (K::VideoSmall, b.renditions, a2.renditions),
    ];
    for &(kind, was, wanted) in kinds {
        if was != wanted || (filters_changed && wanted) {
            w.set_kind_wanted(acct.id, kind, wanted, now)?;
        }
    }
    drop(w);
    println!("account {} updated", acct.id);
    Ok(0)
}

async fn sync(ctx: &Ctx, args: SyncArgs) -> Result<u8> {
    // Media work is planned by every sync (when enabled in the settings);
    // `--media` also runs it.
    let engine = ctx.engine_with(args.stop_on_throttle, !args.dry_run)?;
    let recovery = engine.recover().await?;
    if recovery.runs_interrupted > 0 || recovery.downloads_requeued > 0 {
        tracing::info!(
            runs = recovery.runs_interrupted,
            downloads = recovery.downloads_requeued,
            "picked up after an earlier stop"
        );
    }
    let accounts: Vec<Account> = match &args.account {
        Some(a) => vec![ctx.account(a)?],
        None => ctx
            .catalog
            .reader()?
            .accounts()?
            .into_iter()
            .filter(|a| a.enabled)
            .collect(),
    };
    if accounts.is_empty() {
        bail!("no account to sync; add one with `icloud-vault account add`");
    }
    let mode = if args.dry_run {
        SyncMode::DryRun
    } else if args.full {
        SyncMode::Full
    } else {
        SyncMode::Auto
    };
    // Ctrl-C and SIGTERM stop the runs at a safe point.
    let cancel = Cancel::new();
    {
        let cancel = cancel.clone();
        tokio::spawn(async move {
            wait_for_signal().await;
            tracing::warn!("stopping at the next safe point");
            cancel.cancel();
        });
    }
    let mut code = 0u8;
    for a in accounts {
        if cancel.is_cancelled() {
            break;
        }
        let req = SyncRequest {
            cause: RunCause::Manual,
            mode,
            download: !args.no_download,
            cancel: Some(cancel.clone()),
            started_by: None,
        };
        let report = match engine.sync_account(a.id, req).await {
            Ok(r) => r,
            Err(e) => {
                eprintln!("account {}: {e}", a.id);
                code = code.max(match e {
                    EngineError::Busy => exit::BUSY,
                    _ => exit::ERROR,
                });
                continue;
            }
        };
        output::sync_report(ctx, &a, &report, args.show_paths);
        let c = match report.status {
            RunStatus::Succeeded if report.deletions.awaiting_confirmation => exit::DELETIONS_HELD,
            RunStatus::Succeeded if report.downloads.failed > 0 => exit::PARTIAL,
            RunStatus::Succeeded => 0,
            RunStatus::Cancelled => exit::STOPPED,
            _ => match report.error.as_deref() {
                Some(e)
                    if e == EngineError::NeedsReauth.to_string()
                        || e == EngineError::NoSession.to_string() =>
                {
                    exit::NEEDS_REAUTH
                }
                Some(e) if e.starts_with("Apple is throttling") => exit::THROTTLED,
                Some(e) if e.starts_with("paused after") => exit::PARTIAL,
                _ => exit::ERROR,
            },
        };
        code = code.max(c);
        // The sync planned the media work; run it now when asked (the
        // server runs it in the background).
        if args.media && report.status == RunStatus::Succeeded && mode != SyncMode::DryRun {
            let r = engine.run_media_jobs(None, cancel.clone()).await?;
            output::print(ctx, &r, || {
                format!(
                    "media: {} jobs run, {} failed, {} wait for tools, {} metadata read",
                    r.jobs_done + r.jobs_failed + r.jobs_waiting_for_tools,
                    r.jobs_failed,
                    r.jobs_waiting_for_tools,
                    r.metadata_read
                )
            });
        }
    }
    Ok(code)
}

pub(crate) async fn wait_for_signal() {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{SignalKind, signal};
        let mut term = match signal(SignalKind::terminate()) {
            Ok(s) => s,
            Err(_) => {
                let _ = tokio::signal::ctrl_c().await;
                return;
            }
        };
        tokio::select! {
            _ = tokio::signal::ctrl_c() => {}
            _ = term.recv() => {}
        }
    }
    #[cfg(not(unix))]
    {
        let _ = tokio::signal::ctrl_c().await;
    }
}

fn assets(ids: Vec<i64>) -> Vec<AssetId> {
    ids.into_iter().map(AssetId::new).collect()
}

async fn trash(ctx: &Ctx, c: TrashCommand) -> Result<u8> {
    match c {
        TrashCommand::List { account, limit } => {
            let a = ctx.account(&account)?;
            let items = ctx.catalog.reader()?.trash(a.id, limit)?;
            output::print(ctx, &items, || output::trash(&a, &items));
            Ok(0)
        }
        TrashCommand::Add { account, asset } => {
            let a = ctx.account(&account)?;
            let engine = ctx.engine(false)?;
            let n = engine.trash(&Actor::system(), a.id, assets(asset)).await?;
            let days = a.policy.trash_days;
            output::print(ctx, &serde_json::json!({ "trashed": n }), || {
                format!("{n} photos moved to the trash (purged after {days} days)")
            });
            Ok(0)
        }
        TrashCommand::Restore { account, asset } => {
            let a = ctx.account(&account)?;
            let engine = ctx.engine(false)?;
            let n = engine
                .restore(&Actor::system(), a.id, assets(asset))
                .await?;
            output::print(ctx, &serde_json::json!({ "restored": n }), || {
                format!("{n} photos restored from the trash")
            });
            Ok(0)
        }
        TrashCommand::Purge {
            account,
            asset,
            yes,
        } => purge(ctx, &account, PurgeSelection::Assets(assets(asset)), yes).await,
        TrashCommand::Empty { account, yes } => {
            purge(ctx, &account, PurgeSelection::All, yes).await
        }
    }
}

async fn purge(ctx: &Ctx, account: &str, selection: PurgeSelection, yes: bool) -> Result<u8> {
    let a = ctx.account(account)?;
    if !yes {
        bail!("purging erases the photos' files for good; pass --yes");
    }
    let engine = ctx.engine(false)?;
    engine.recover().await?;
    let r = engine.purge(&Actor::system(), a.id, selection).await?;
    output::print(ctx, &r, || {
        format!(
            "purged {} photos from the trash, erased {} files",
            r.purged, r.files_removed
        )
    });
    Ok(0)
}

async fn mirror(ctx: &Ctx, c: MirrorCommand) -> Result<u8> {
    match c {
        MirrorCommand::Held { account } => {
            let a = ctx.account(&account)?;
            let now = icv_catalog::time::now_ms();
            let before = a.policy.mirror_before(now).unwrap_or(now);
            let s = ctx.catalog.reader()?.mirror_summary(a.id, before)?;
            output::print(ctx, &s, || {
                format!(
                    "{} photos that left iCloud are due for the trash, of {} in the library; {}",
                    s.due,
                    s.library_items,
                    if s.held_at.is_some() {
                        "waiting for confirmation (`mirror confirm` or `mirror dismiss`)"
                    } else {
                        "not waiting"
                    }
                )
            });
            Ok(if s.held_at.is_some() {
                exit::DELETIONS_HELD
            } else {
                0
            })
        }
        MirrorCommand::Confirm { account } => {
            let a = ctx.account(&account)?;
            let engine = ctx.engine(false)?;
            engine.recover().await?;
            let r = engine.confirm_deletions(&Actor::system(), a.id).await?;
            output::print(ctx, &r, || {
                format!("{} photos moved to the trash", r.mirrored)
            });
            Ok(0)
        }
        MirrorCommand::Dismiss { account } => {
            let a = ctx.account(&account)?;
            let engine = ctx.engine(false)?;
            engine.recover().await?;
            let n = engine.dismiss_deletions(&Actor::system(), a.id).await?;
            output::print(ctx, &serde_json::json!({ "kept": n }), || {
                format!("{n} photos kept for good")
            });
            Ok(0)
        }
    }
}
