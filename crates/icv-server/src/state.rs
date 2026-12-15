//! What every request handler shares.

use std::collections::HashSet;
use std::net::IpAddr;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use icv_catalog::{Catalog, SessionId, TokenId};
use tokio::sync::{broadcast, watch};

use crate::error::ApiError;
use crate::limit::Limiter;
use crate::net::{NetworkManager, NetworkOverrides};
use crate::password::{PasswordParams, Passwords};
use crate::secrets::KeyRing;
use crate::web::AssetSource;

/// How long an entered setup code is remembered for its pre-session.
const SETUP_ACCEPTED_FOR: Duration = Duration::from_secs(3600);

/// How long sessions last.
#[derive(Debug, Clone, Copy)]
pub struct SessionLifetimes {
    /// Signed out after this long without a request.
    pub idle: Duration,
    /// Signed out this long after signing in, used or not.
    pub absolute: Duration,
    /// Time to give the second factor after the password.
    pub mfa_pending: Duration,
    /// How long a confirmed password opens the hidden area.
    pub elevation: Duration,
    /// Signing in as someone else ends after this long without activity.
    pub acting_idle: Duration,
}

impl Default for SessionLifetimes {
    fn default() -> Self {
        Self {
            idle: Duration::from_secs(7 * 24 * 3600),
            absolute: Duration::from_secs(30 * 24 * 3600),
            mfa_pending: Duration::from_secs(10 * 60),
            elevation: Duration::from_secs(15 * 60),
            acting_idle: Duration::from_secs(60 * 60),
        }
    }
}

/// Sign-in throttling.
#[derive(Debug, Clone, Copy)]
pub struct SignInLimits {
    /// Failed sign-ins in a row that lock a user.
    pub lock_after: u32,
    /// How long the lock lasts.
    pub lock_for: Duration,
    /// Sign-in attempts per client address per `ip_window`.
    pub per_ip: u32,
    pub ip_window: Duration,
}

impl Default for SignInLimits {
    fn default() -> Self {
        Self {
            lock_after: 5,
            lock_for: Duration::from_secs(15 * 60),
            per_ip: 30,
            ip_window: Duration::from_secs(5 * 60),
        }
    }
}

/// Limits of linking Apple IDs and signing in to Apple again. Apple limits
/// how often an Apple ID may sign in and locks it after too many failures,
/// so the service counts every sign-in it starts (also across restarts) and
/// refuses rather than retries.
#[derive(Debug, Clone, Copy)]
pub struct AppleLimits {
    /// How long a linking flow lives before it is signed in.
    pub flow_lifetime: Duration,
    /// How long a signed-in flow waits for its options.
    pub options_lifetime: Duration,
    /// How long the code shown on the devices is accepted (Apple's is
    /// about five minutes).
    pub code_lifetime: Duration,
    /// Wrong codes that end the sign-in.
    pub wrong_codes: u32,
    /// The least time between two codes, and how many more may be sent.
    pub resend_after: Duration,
    pub resends: u32,
    /// Flows at a time, in all and per user.
    pub flows: usize,
    pub flows_per_user: usize,
    /// Sign-ins per Apple ID within `window`.
    pub per_apple_id: u32,
    /// Sign-ins of the whole service within `window`.
    pub per_instance: u32,
    pub window: Duration,
    /// Refused sign-ins per Apple ID within `wrong_password_window` (wrong
    /// passwords, and refusals with a code whose meaning is not known);
    /// then none until it has passed.
    pub wrong_passwords: u32,
    pub wrong_password_window: Duration,
    /// After Apple said the Apple ID is locked, or asked to slow down.
    pub after_locked: Duration,
    pub after_throttled: Duration,
    /// Sign-ins the service starts by itself (a stored password and the
    /// trust token, when the session ended) per account within this time.
    pub unattended_every: Duration,
}

impl Default for AppleLimits {
    fn default() -> Self {
        Self {
            flow_lifetime: Duration::from_secs(10 * 60),
            options_lifetime: Duration::from_secs(30 * 60),
            code_lifetime: Duration::from_secs(5 * 60),
            wrong_codes: 5,
            resend_after: Duration::from_secs(30),
            resends: 5,
            flows: 32,
            flows_per_user: 2,
            per_apple_id: 5,
            per_instance: 20,
            window: Duration::from_secs(3600),
            wrong_passwords: 2,
            wrong_password_window: Duration::from_secs(24 * 3600),
            after_locked: Duration::from_secs(24 * 3600),
            after_throttled: Duration::from_secs(15 * 60),
            unattended_every: Duration::from_secs(12 * 3600),
        }
    }
}

/// The sync engine the server drives, with the store of its sessions
/// (the same one the engine reads, so a new sign-in reaches it).
#[derive(Clone)]
pub struct SyncParts {
    pub engine: icv_engine::Engine,
    pub sessions: Arc<crate::secrets::CatalogSessionStore>,
}

/// How the server is run.
#[derive(Clone)]
pub struct ServerOptions {
    /// The data folder: `setup-code`, `server.json`.
    pub data_dir: PathBuf,
    /// Address the listeners bind to.
    pub bind: IpAddr,
    /// Network settings fixed by environment variables.
    pub overrides: NetworkOverrides,
    /// The ports people use where they differ from the listeners'
    /// (`ICV_PUBLIC_HTTP_PORT`, `ICV_PUBLIC_HTTPS_PORT`).
    pub public_ports: crate::net::PublicPorts,
    /// Accept port 0 in the network settings (tests).
    pub allow_any_port: bool,
    /// Listeners opened beforehand, used instead of binding their ports
    /// (tests).
    pub handover: crate::net::Handover,
    pub sessions: SessionLifetimes,
    pub sign_in: SignInLimits,
    /// Sessions kept per user; signing in again drops the least recently
    /// used beyond this.
    pub max_sessions_per_user: usize,
    pub password_params: PasswordParams,
    /// Passwords hashed at a time.
    pub password_concurrency: usize,
    /// How often the certificate files and the stored network settings are
    /// looked at.
    pub watch_interval: Duration,
    /// How long open requests may take to finish at shutdown or when a
    /// listener is replaced.
    pub grace: Duration,
    /// Seconds between heartbeats on event streams.
    pub stream_heartbeat: Duration,
    /// Event streams per user and in all.
    pub streams_per_user: usize,
    pub streams_total: usize,
    /// Requests that take longer are answered with 503 (event streams
    /// excepted).
    pub request_timeout: Duration,
    /// Largest request body.
    pub max_body: usize,
    pub max_connections: usize,
    /// The website's files; `None` uses those built into the program.
    pub assets: Option<Arc<dyn AssetSource>>,
    /// The program's version, shown in the API.
    pub version: String,
    /// The commit the program was built from (short hash), or `unknown`.
    pub commit: String,
    /// When the program was built (RFC 3339), if known.
    pub built_at: Option<String>,
    /// Warn this many days before a certificate expires.
    pub certificate_warning_days: i64,
    /// The engine and its session store; `None`: the server makes them
    /// (cache under the data folder, no media processing).
    pub sync: Option<SyncParts>,
    /// The scheduler's longest sleep between looks at the accounts.
    pub scheduler_recheck: Duration,
    /// When accounts' folders move.
    pub folder_moves: crate::folders::FolderMoveOptions,
    /// Apple's services somewhere else: a stand-in for tests and
    /// development. Set it with [`ServerOptions::use_stand_in`].
    pub apple_realm: Option<icv_icloud::Realm>,
    pub apple_limits: AppleLimits,
    /// The folders backup folders must stay inside (the backup roots the
    /// container mounts, `ICV_BACKUP_ROOTS`). Empty: any folder the
    /// administrators allow.
    pub backup_roots: Vec<PathBuf>,
    /// Certificate folders mounted into the container (besides the data
    /// folder), offered by the certificate file chooser.
    pub certificate_dirs: Vec<PathBuf>,
    /// Events kept for streams that reconnect.
    pub event_buffer: usize,
    /// How often the notification dispatcher looks for new notifications.
    pub notify_interval: Duration,
    /// How long one message to an external channel may take.
    pub channel_timeout: Duration,
    /// Stand-ins for Telegram's Bot API and mail servers' certificates
    /// (tests; only debug builds use it). Set it with
    /// [`ServerOptions::use_channel_stand_in`].
    pub channel_stand_in: Option<ChannelStandIn>,
    /// How often the webhook worker looks for new events and due
    /// deliveries (a test or a resend wakes it sooner).
    pub webhook_interval: Duration,
    /// How long one webhook request may take.
    pub webhook_timeout: Duration,
    /// How failed webhook deliveries are tried again.
    pub webhook_retry: icv_catalog::RetryPolicy,
    /// How long events are kept for pulls (and undelivered ones longer).
    pub event_retention: Duration,
    /// Update checks and upgrades.
    pub updates: crate::updates::UpdateOptions,
    /// ZIP archives written at a time, in all and per user or token.
    pub archives: usize,
    pub archives_per_caller: usize,
    /// What time it is. Sign-in, sessions, locks, challenges, linking
    /// flows and the schedules read it; tests move it instead of sleeping.
    pub clock: icv_catalog::time::Clock,
    /// Media jobs run between looks for new work.
    pub media_batch: usize,
    /// The website hears of finished media jobs at most this often per
    /// account.
    pub media_event_interval: Duration,
    /// How long the media loop sleeps when nothing is queued (a sync or a
    /// request wakes it sooner).
    pub media_idle_interval: Duration,
    /// Freeing iCloud space: its limits, countdown and waits.
    pub free_space: crate::free_space::FreeSpaceOptions,
    /// The disks: how often they are looked at.
    pub storage: crate::storage::StorageOptions,
}

impl ServerOptions {
    pub fn new(data_dir: impl Into<PathBuf>) -> Self {
        Self {
            data_dir: data_dir.into(),
            bind: IpAddr::from([0, 0, 0, 0]),
            overrides: NetworkOverrides::default(),
            public_ports: crate::net::PublicPorts::default(),
            allow_any_port: false,
            handover: crate::net::Handover::default(),
            sessions: SessionLifetimes::default(),
            sign_in: SignInLimits::default(),
            max_sessions_per_user: 20,
            password_params: PasswordParams::default(),
            password_concurrency: 2,
            watch_interval: Duration::from_secs(5),
            grace: Duration::from_secs(10),
            stream_heartbeat: Duration::from_secs(15),
            streams_per_user: 8,
            streams_total: 256,
            request_timeout: Duration::from_secs(30),
            max_body: 1024 * 1024,
            max_connections: 1024,
            assets: None,
            version: env!("CARGO_PKG_VERSION").to_owned(),
            commit: "unknown".to_owned(),
            built_at: None,
            certificate_warning_days: 30,
            sync: None,
            scheduler_recheck: Duration::from_secs(60),
            folder_moves: crate::folders::FolderMoveOptions::default(),
            apple_realm: None,
            apple_limits: AppleLimits::default(),
            backup_roots: Vec::new(),
            certificate_dirs: Vec::new(),
            event_buffer: 512,
            notify_interval: Duration::from_secs(1),
            channel_timeout: Duration::from_secs(10),
            channel_stand_in: None,
            webhook_interval: Duration::from_secs(2),
            webhook_timeout: Duration::from_secs(10),
            webhook_retry: icv_catalog::RetryPolicy::default(),
            event_retention: Duration::from_secs(30 * 24 * 3600),
            updates: crate::updates::UpdateOptions::default(),
            archives: 4,
            archives_per_caller: 2,
            clock: icv_catalog::time::Clock::system(),
            media_batch: 16,
            media_event_interval: Duration::from_secs(10),
            media_idle_interval: Duration::from_secs(60),
            free_space: crate::free_space::FreeSpaceOptions::default(),
            storage: crate::storage::StorageOptions::default(),
        }
    }

    /// Sends Telegram messages to a stand-in at `telegram_api` (loopback
    /// only) and trusts `smtp_roots` for mail servers' certificates
    /// instead of the system's. Only debug builds accept it.
    pub fn use_channel_stand_in(
        &mut self,
        telegram_api: &str,
        smtp_roots: Vec<rustls::pki_types::CertificateDer<'static>>,
    ) -> Result<(), String> {
        if !cfg!(debug_assertions) {
            return Err("stand-ins for channels are accepted only by debug builds".into());
        }
        let loopback = reqwest::Url::parse(telegram_api)
            .ok()
            .and_then(|u| {
                u.host_str()
                    .and_then(|h| h.trim_matches(['[', ']']).parse::<IpAddr>().ok())
            })
            .is_some_and(|ip| ip.is_loopback());
        if !loopback {
            return Err("the Telegram stand-in must be on a loopback address".into());
        }
        self.channel_stand_in = Some(ChannelStandIn {
            telegram_api: telegram_api.trim_end_matches('/').to_owned(),
            smtp_roots,
        });
        Ok(())
    }

    /// Sends everything meant for Apple to a stand-in at `base` instead
    /// (only debug builds, only on loopback; see
    /// [`icv_engine::stand_in_realm`]).
    pub fn use_stand_in(&mut self, base: &str) -> Result<(), icv_engine::EngineError> {
        self.apple_realm = Some(icv_engine::stand_in_realm(base)?);
        Ok(())
    }
}

/// Stand-ins for what notification channels reach (tests).
#[derive(Clone)]
pub struct ChannelStandIn {
    /// Telegram's Bot API, on a loopback address.
    pub telegram_api: String,
    /// The certificates mail servers are trusted by.
    pub smtp_roots: Vec<rustls::pki_types::CertificateDer<'static>>,
}

/// An event for the open event streams.
#[derive(Debug, Clone)]
pub struct ServerEvent {
    pub audience: Audience,
    /// The SSE event name.
    pub event: String,
    pub data: serde_json::Value,
}

/// Who an event is for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Audience {
    User(icv_catalog::UserId),
    Administrators,
    Everyone,
    /// Those who may see or manage the account: its owner and viewers,
    /// the administrators.
    Account(icv_catalog::AccountId),
    /// Those who see the account's files: its owner, its viewers with
    /// files, the super administrator.
    AccountFiles(icv_catalog::AccountId),
}

pub(crate) struct Limits {
    pub sign_in_ip: Limiter,
    /// Failed sign-ins by username (also names that do not exist, so they
    /// look the same).
    pub sign_in_name: Limiter,
    pub setup_ip: Limiter,
    pub setup_all: Limiter,
    pub mfa: Limiter,
    pub strength_ip: Limiter,
    /// Passkey options asked for by a signed-in session (registration and
    /// confirmation).
    pub passkey_options: Limiter,
}

pub(crate) struct Shared {
    pub catalog: Catalog,
    pub keys: Arc<KeyRing>,
    pub options: ServerOptions,
    pub passwords: Passwords,
    pub limits: Limits,
    pub network: Arc<NetworkManager>,
    pub setup: crate::setup::SetupCode,
    pub assets: Arc<dyn AssetSource>,
    pub events: broadcast::Sender<(u64, ServerEvent)>,
    /// The id of the last event sent.
    pub event_id: std::sync::atomic::AtomicU64,
    /// Pre-sessions (by token hash) that entered the right setup code, and
    /// when.
    pub setup_accepted: Mutex<std::collections::HashMap<Vec<u8>, std::time::Instant>>,
    pub shutdown: watch::Receiver<bool>,
    pub streams: Mutex<StreamCounts>,
    /// Sessions and tokens whose last use is being written (writes are
    /// not repeated while one is under way).
    pub touching: Mutex<HashSet<Touch>>,
    /// Notifications already sent this run (to send each once).
    pub cert_warned: Mutex<HashSet<String>>,
    /// The OpenAPI description as JSON.
    pub openapi: std::sync::OnceLock<String>,
    pub engine: icv_engine::Engine,
    pub sessions: Arc<crate::secrets::CatalogSessionStore>,
    pub scheduler: Arc<icv_engine::Scheduler>,
    pub hub: crate::sync::SyncHub,
    /// The free-space runs this process drives.
    pub free_space: crate::free_space::FreeSpaceHub,
    /// Passkey challenges issued and not used yet.
    pub challenges: crate::passkeys::Challenges,
    pub flows: crate::link::Flows,
    /// Events kept for streams that reconnect (not the progress events,
    /// which the next one replaces).
    pub recent: Mutex<std::collections::VecDeque<(u64, ServerEvent)>>,
    /// The id of the newest event dropped from `recent` (0: none).
    pub evicted: std::sync::atomic::AtomicU64,
    /// The id the events of this run of the server start after.
    pub first_event_id: u64,
    /// Grows whenever who may see which account changes; streams then
    /// look again.
    pub access_generation: std::sync::atomic::AtomicU64,
    /// Stops the background work (scheduler, runs, dispatcher).
    pub stop: icv_engine::Cancel,
    pub updates: crate::updates::Updates,
    /// Port changes through the QNAP package.
    pub ports: crate::ports::Ports,
    /// ZIP archives being written.
    pub archives: crate::archive::ArchiveSlots,
    /// Tickets for archives of files (the backup of iCloud Drive).
    pub file_tickets: crate::routes::files::FileTickets,
    /// Tickets for archives of several items.
    pub tickets: crate::routes::downloads::Tickets,
    /// Items whose rendition was asked for and was not there.
    pub media_nudged: Mutex<HashSet<icv_catalog::AssetId>>,
    /// Wakes the media loop.
    pub media_wake: tokio::sync::Notify,
    /// Accounts with media jobs finished since the website last heard.
    pub media_changed: Mutex<HashSet<icv_catalog::AccountId>>,
    /// Wakes the webhook worker (a test or a resend was queued).
    pub webhook_wake: tokio::sync::Notify,
    /// Wakes the look at the disks (a sync ended).
    pub storage_wake: tokio::sync::Notify,
    /// Moving accounts' folders.
    pub folders: crate::folders::Mover,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum Touch {
    Session(SessionId),
    /// Activity while signed in as someone.
    Acting(SessionId),
    Token(TokenId),
}

#[derive(Default)]
pub(crate) struct StreamCounts {
    pub total: usize,
    pub per_user: std::collections::HashMap<icv_catalog::UserId, usize>,
}

/// The state of the server. Cheap to clone.
#[derive(Clone)]
pub struct AppState {
    pub(crate) inner: Arc<Shared>,
}

impl AppState {
    pub fn catalog(&self) -> &Catalog {
        &self.inner.catalog
    }

    pub fn keys(&self) -> &Arc<KeyRing> {
        &self.inner.keys
    }

    pub fn options(&self) -> &ServerOptions {
        &self.inner.options
    }

    pub fn network(&self) -> &NetworkManager {
        &self.inner.network
    }

    /// The clock time windows are judged by.
    pub fn clock(&self) -> &icv_catalog::time::Clock {
        &self.options().clock
    }

    /// Milliseconds since the Unix epoch, by [`AppState::clock`].
    pub fn now_ms(&self) -> i64 {
        self.options().clock.now_ms()
    }

    pub(crate) fn passwords(&self) -> &Passwords {
        &self.inner.passwords
    }

    pub(crate) fn limits(&self) -> &Limits {
        &self.inner.limits
    }

    /// Sends an event to the open streams it is meant for, and keeps it
    /// (unless it is progress) for streams that reconnect.
    pub fn publish(&self, event: ServerEvent) {
        let mut recent = self
            .inner
            .recent
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        // Under the lock, so ids enter the buffer in order.
        let id = self
            .inner
            .event_id
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst)
            + 1;
        if event.event != "sync.progress" && event.event != "free_space.progress" {
            recent.push_back((id, event.clone()));
            while recent.len() > self.options().event_buffer.max(1) {
                if let Some((gone, _)) = recent.pop_front() {
                    self.inner
                        .evicted
                        .store(gone, std::sync::atomic::Ordering::SeqCst);
                }
            }
        }
        let _ = self.inner.events.send((id, event));
    }

    /// ZIP archives being written now.
    pub fn archives_running(&self) -> usize {
        self.inner.archives.running()
    }

    /// Linking flows under way.
    pub fn flows_len(&self) -> usize {
        self.inner.flows.len()
    }

    /// The sync engine.
    pub fn engine(&self) -> &icv_engine::Engine {
        &self.inner.engine
    }

    pub fn scheduler(&self) -> &Arc<icv_engine::Scheduler> {
        &self.inner.scheduler
    }

    /// Who may see which account changed: streams look again.
    pub(crate) fn access_changed(&self) {
        self.inner
            .access_generation
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    }

    /// Apple's hosts for an account's realm (or the stand-in).
    pub(crate) fn realm(&self, realm: icv_catalog::Realm) -> icv_icloud::Realm {
        if let Some(r) = &self.options().apple_realm {
            return r.clone();
        }
        match realm {
            icv_catalog::Realm::China => icv_icloud::Realm::china(),
            icv_catalog::Realm::Global => icv_icloud::Realm::global(),
        }
    }

    /// Remembers that the pre-session `token` entered the setup code.
    pub(crate) fn accept_setup(&self, token: &str) {
        let mut m = self
            .inner
            .setup_accepted
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let now = self.clock().instant();
        m.retain(|_, at| now.saturating_duration_since(*at) < SETUP_ACCEPTED_FOR);
        if m.len() < 1000 {
            m.insert(crate::auth::session_hash(token), now);
        }
    }

    /// Whether the pre-session `token` entered the setup code recently.
    pub(crate) fn setup_accepted(&self, token: &str) -> bool {
        let m = self
            .inner
            .setup_accepted
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let now = self.clock().instant();
        m.get(&crate::auth::session_hash(token))
            .is_some_and(|at| now.saturating_duration_since(*at) < SETUP_ACCEPTED_FOR)
    }

    /// Runs a catalog call on the blocking pool.
    pub async fn db<T: Send + 'static>(
        &self,
        f: impl FnOnce(&Catalog) -> icv_catalog::Result<T> + Send + 'static,
    ) -> Result<T, ApiError> {
        let cat = self.inner.catalog.clone();
        Ok(tokio::task::spawn_blocking(move || f(&cat)).await??)
    }

    /// Writes a use (session or token) once at a time and without making
    /// the request wait.
    pub(crate) fn touch(
        &self,
        what: Touch,
        f: impl FnOnce(&Catalog) -> icv_catalog::Result<()> + Send + 'static,
    ) {
        {
            let mut t = self
                .inner
                .touching
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if !t.insert(what) {
                return;
            }
        }
        let state = self.clone();
        tokio::task::spawn_blocking(move || {
            if let Err(e) = f(&state.inner.catalog) {
                tracing::debug!(error = %e, "cannot record the last use");
            }
            state
                .inner
                .touching
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .remove(&what);
        });
    }
}
