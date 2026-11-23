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
}

impl Default for SessionLifetimes {
    fn default() -> Self {
        Self {
            idle: Duration::from_secs(7 * 24 * 3600),
            absolute: Duration::from_secs(30 * 24 * 3600),
            mfa_pending: Duration::from_secs(10 * 60),
            elevation: Duration::from_secs(15 * 60),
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

/// How the server is run.
#[derive(Clone)]
pub struct ServerOptions {
    /// The data folder: `setup-code`, `server.json`.
    pub data_dir: PathBuf,
    /// Address the listeners bind to.
    pub bind: IpAddr,
    /// Network settings fixed by environment variables.
    pub overrides: NetworkOverrides,
    /// Accept port 0 in the network settings (tests).
    pub allow_any_port: bool,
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
    /// Warn this many days before a certificate expires.
    pub certificate_warning_days: i64,
}

impl ServerOptions {
    pub fn new(data_dir: impl Into<PathBuf>) -> Self {
        Self {
            data_dir: data_dir.into(),
            bind: IpAddr::from([0, 0, 0, 0]),
            overrides: NetworkOverrides::default(),
            allow_any_port: false,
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
            certificate_warning_days: 30,
        }
    }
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
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum Touch {
    Session(SessionId),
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

    pub(crate) fn passwords(&self) -> &Passwords {
        &self.inner.passwords
    }

    pub(crate) fn limits(&self) -> &Limits {
        &self.inner.limits
    }

    /// Sends an event to the open streams it is meant for.
    pub fn publish(&self, event: ServerEvent) {
        let id = self
            .inner
            .event_id
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed)
            + 1;
        let _ = self.inner.events.send((id, event));
    }

    /// Remembers that the pre-session `token` entered the setup code.
    pub(crate) fn accept_setup(&self, token: &str) {
        let mut m = self
            .inner
            .setup_accepted
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let now = std::time::Instant::now();
        m.retain(|_, at| now.duration_since(*at) < SETUP_ACCEPTED_FOR);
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
        m.get(&crate::auth::session_hash(token))
            .is_some_and(|at| at.elapsed() < SETUP_ACCEPTED_FOR)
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
