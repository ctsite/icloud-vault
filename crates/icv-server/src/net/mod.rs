//! The listeners: plain HTTP always, HTTPS when configured, both serving
//! the same application.
//!
//! The network settings live in the catalog (setting `network`) and are
//! changed from the settings page. Applying new settings reopens only the
//! listeners whose port changed; when the new configuration cannot start
//! (a port in use, a bad certificate), the running listeners stay as they
//! are and the reason is returned. A connection on a listener that is
//! being replaced finishes its current request (the one that applied the
//! change, typically) before it closes.
//!
//! Environment variables override the stored settings, field by field, as
//! a way back in when a setting locks people out: `ICV_HTTP_PORT`,
//! `ICV_HTTPS` (`on`/`off`), `ICV_HTTPS_PORT`, `ICV_TLS_CERT`,
//! `ICV_TLS_KEY`, `ICV_HTTPS_REDIRECT` (`on`/`off`), `ICV_TRUSTED_PROXIES`
//! (comma-separated). `icloud-vault network reset` puts the stored settings
//! back to the defaults; a running server notices the change by itself.

pub mod client;
pub mod tls;

use std::net::{IpAddr, SocketAddr};
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock, RwLock};
use std::time::Duration;

use axum::Router;
use hyper_util::rt::{TokioExecutor, TokioIo, TokioTimer};
use hyper_util::server::graceful::GracefulShutdown;
use ipnet::IpNet;
use serde::{Deserialize, Serialize};
use tokio::net::TcpListener;
use tokio::sync::{Semaphore, watch};
use tokio_rustls::TlsAcceptor;
use utoipa::ToSchema;

use self::client::ConnInfo;
use self::tls::{CertError, CertResolver, CertificateInfo, FileStamp};
use crate::messages::{self as m, Message};

/// The catalog setting that holds [`NetworkSettings`].
pub const SETTING: &str = "network";
/// The HTTP port used when nothing else is set.
pub const DEFAULT_HTTP_PORT: u16 = 8484;
/// The HTTPS port used when nothing else is set.
pub const DEFAULT_HTTPS_PORT: u16 = 8485;

/// How the website is served. The ports are those the service listens on
/// inside its container; with Docker's bridge network the ports on the
/// host are chosen when the container is made.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(default, deny_unknown_fields, rename_all = "camelCase")]
pub struct NetworkSettings {
    /// The plain HTTP port. Always open (also for the health check).
    pub http_port: u16,
    pub https_enabled: bool,
    pub https_port: u16,
    /// The certificate chain (PEM), a path inside the container.
    pub certificate_path: Option<String>,
    /// The private key (PEM), a path inside the container.
    pub private_key_path: Option<String>,
    /// Answer plain HTTP requests with a redirect to HTTPS (except the
    /// health check).
    pub redirect_http_to_https: bool,
    /// Reverse proxies whose `X-Forwarded-For`, `-Proto` and `-Host`
    /// headers are believed: addresses or CIDR networks. Empty: none.
    pub trusted_proxies: Vec<String>,
}

impl Default for NetworkSettings {
    fn default() -> Self {
        Self {
            http_port: DEFAULT_HTTP_PORT,
            https_enabled: false,
            https_port: DEFAULT_HTTPS_PORT,
            certificate_path: None,
            private_key_path: None,
            redirect_http_to_https: false,
            trusted_proxies: Vec::new(),
        }
    }
}

/// Settings fixed by environment variables (a rescue path).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NetworkOverrides {
    pub http_port: Option<u16>,
    pub https_enabled: Option<bool>,
    pub https_port: Option<u16>,
    pub certificate_path: Option<String>,
    pub private_key_path: Option<String>,
    pub redirect_http_to_https: Option<bool>,
    pub trusted_proxies: Option<Vec<String>>,
}

fn env_var(name: &str) -> Option<String> {
    std::env::var(name)
        .ok()
        .map(|v| v.trim().to_owned())
        .filter(|v| !v.is_empty())
}

fn parse_bool(name: &str, v: &str) -> Result<bool, String> {
    match v.to_ascii_lowercase().as_str() {
        "1" | "true" | "yes" | "on" => Ok(true),
        "0" | "false" | "no" | "off" => Ok(false),
        _ => Err(format!("{name}={v:?} is not on or off")),
    }
}

fn parse_port(name: &str, v: &str) -> Result<u16, String> {
    v.parse::<u16>()
        .ok()
        .filter(|p| *p > 0)
        .ok_or_else(|| format!("{name}={v:?} is not a port (1-65535)"))
}

impl NetworkOverrides {
    /// Reads the `ICV_*` variables listed in the module documentation.
    pub fn from_env() -> Result<Self, String> {
        Self::from_lookup(env_var)
    }

    /// Reads the variables through `get` (for tests).
    pub fn from_lookup(get: impl Fn(&str) -> Option<String>) -> Result<Self, String> {
        Ok(Self {
            http_port: get("ICV_HTTP_PORT")
                .map(|v| parse_port("ICV_HTTP_PORT", &v))
                .transpose()?,
            https_enabled: get("ICV_HTTPS")
                .map(|v| parse_bool("ICV_HTTPS", &v))
                .transpose()?,
            https_port: get("ICV_HTTPS_PORT")
                .map(|v| parse_port("ICV_HTTPS_PORT", &v))
                .transpose()?,
            certificate_path: get("ICV_TLS_CERT"),
            private_key_path: get("ICV_TLS_KEY"),
            redirect_http_to_https: get("ICV_HTTPS_REDIRECT")
                .map(|v| parse_bool("ICV_HTTPS_REDIRECT", &v))
                .transpose()?,
            trusted_proxies: get("ICV_TRUSTED_PROXIES").map(|v| {
                v.split(',')
                    .map(|s| s.trim().to_owned())
                    .filter(|s| !s.is_empty())
                    .collect()
            }),
        })
    }

    /// `settings` with the overridden fields replaced.
    pub fn apply(&self, settings: &NetworkSettings) -> NetworkSettings {
        let mut s = settings.clone();
        if let Some(v) = self.http_port {
            s.http_port = v;
        }
        if let Some(v) = self.https_enabled {
            s.https_enabled = v;
        }
        if let Some(v) = self.https_port {
            s.https_port = v;
        }
        if let Some(v) = &self.certificate_path {
            s.certificate_path = Some(v.clone());
        }
        if let Some(v) = &self.private_key_path {
            s.private_key_path = Some(v.clone());
        }
        if let Some(v) = self.redirect_http_to_https {
            s.redirect_http_to_https = v;
        }
        if let Some(v) = &self.trusted_proxies {
            s.trusted_proxies = v.clone();
        }
        // HTTPS switched off from outside also ends the redirect to it.
        if self.https_enabled == Some(false) {
            s.redirect_http_to_https = false;
        }
        s
    }

    /// The names of the overridden fields.
    pub fn fields(&self) -> Vec<String> {
        let mut out = Vec::new();
        let mut add = |set: bool, name: &str| {
            if set {
                out.push(name.to_owned());
            }
        };
        add(self.http_port.is_some(), "httpPort");
        add(self.https_enabled.is_some(), "httpsEnabled");
        add(self.https_port.is_some(), "httpsPort");
        add(self.certificate_path.is_some(), "certificatePath");
        add(self.private_key_path.is_some(), "privateKeyPath");
        add(self.redirect_http_to_https.is_some(), "redirectHttpToHttps");
        add(self.trusted_proxies.is_some(), "trustedProxies");
        out
    }
}

/// The ports people use when they are other numbers than the ones the
/// service listens on (a host publishing `-p 9000:8484`):
/// `ICV_PUBLIC_HTTP_PORT` and `ICV_PUBLIC_HTTPS_PORT`. They only change the
/// addresses the service shows and the redirect to HTTPS.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PublicPorts {
    pub http: Option<u16>,
    pub https: Option<u16>,
}

impl PublicPorts {
    pub fn from_env() -> Result<Self, String> {
        Self::from_lookup(env_var)
    }

    /// Reads the variables through `get` (for tests).
    pub fn from_lookup(get: impl Fn(&str) -> Option<String>) -> Result<Self, String> {
        Ok(Self {
            http: get("ICV_PUBLIC_HTTP_PORT")
                .map(|v| parse_port("ICV_PUBLIC_HTTP_PORT", &v))
                .transpose()?,
            https: get("ICV_PUBLIC_HTTPS_PORT")
                .map(|v| parse_port("ICV_PUBLIC_HTTPS_PORT", &v))
                .transpose()?,
        })
    }
}

/// Why settings could not be applied.
#[derive(Debug, Clone, thiserror::Error)]
pub enum ApplyError {
    /// A setting is not acceptable.
    #[error("{field}: {code}")]
    Invalid {
        field: &'static str,
        code: &'static str,
        message: Message,
    },
    #[error("{0}")]
    Certificate(CertError),
    #[error("cannot listen on port {port} ({which}): {reason}")]
    Bind {
        which: &'static str,
        port: u16,
        in_use: bool,
        reason: String,
    },
}

impl ApplyError {
    fn invalid(field: &'static str, code: &'static str, message: Message) -> Self {
        Self::Invalid {
            field,
            code,
            message,
        }
    }

    /// A stable code for the API.
    pub fn code(&self) -> &'static str {
        match self {
            Self::Invalid { code, .. } => code,
            Self::Certificate(e) => e.code(),
            Self::Bind { in_use: true, .. } => "network.port_in_use",
            Self::Bind { .. } => "network.cannot_listen",
        }
    }

    /// The setting the problem is about.
    pub fn field(&self) -> &'static str {
        match self {
            Self::Invalid { field, .. } => field,
            Self::Certificate(e) => e.field(),
            Self::Bind { which: "https", .. } => "httpsPort",
            Self::Bind { .. } => "httpPort",
        }
    }

    /// What to tell people.
    pub fn message(&self) -> Message {
        match self {
            Self::Invalid { message, .. } => message.clone(),
            Self::Certificate(e) => e.message(),
            Self::Bind {
                port, in_use: true, ..
            } => Message::new(m::PORT_IN_USE).arg("port", *port),
            Self::Bind { port, .. } => Message::new(m::CANNOT_LISTEN).arg("port", *port),
        }
    }
}

/// A problem with the network that people should know about.
#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
pub struct NetworkProblem {
    /// A stable code, for example `network.startup_failed` or
    /// `tls.reload_failed`.
    pub code: String,
    /// An English message key.
    pub message: String,
    #[schema(value_type = Object)]
    pub args: serde_json::Map<String, serde_json::Value>,
    /// When it was noticed (RFC 3339).
    pub at: String,
}

/// What runs right now.
#[derive(Debug, Clone)]
pub struct NetSnapshot {
    /// The settings in effect (stored settings with overrides applied).
    pub effective: NetworkSettings,
    pub http_addr: Option<SocketAddr>,
    pub https_addr: Option<SocketAddr>,
    pub certificate: Option<CertificateInfo>,
    pub problems: Vec<NetworkProblem>,
    pub trusted: Vec<IpNet>,
    /// The HTTPS port to send plain HTTP requests to, when redirecting:
    /// the one people use.
    pub redirect_to: Option<u16>,
    /// The ports people use, where they differ from the listeners'.
    pub public: PublicPorts,
}

impl NetSnapshot {
    /// The HTTP port people use, while HTTP listens.
    pub fn public_http_port(&self) -> Option<u16> {
        self.http_addr.map(|a| self.public.http.unwrap_or(a.port()))
    }

    /// The HTTPS port people use, while HTTPS listens.
    pub fn public_https_port(&self) -> Option<u16> {
        self.https_addr
            .map(|a| self.public.https.unwrap_or(a.port()))
    }
}

struct Listener {
    /// The port asked for (0 means any).
    port: u16,
    addr: SocketAddr,
    stop: watch::Sender<bool>,
    task: tokio::task::JoinHandle<()>,
}

#[derive(Default)]
struct Running {
    http: Option<Listener>,
    https: Option<Listener>,
    cert_files: Option<(PathBuf, PathBuf, Option<FileStamp>, Option<FileStamp>)>,
    /// The stored settings last seen (to notice outside changes).
    last_stored: Option<Option<NetworkSettings>>,
}

/// Listeners opened beforehand and handed to the server by port (tests):
/// when the settings ask for a port found here, its listener is served
/// instead of binding the port again, so nothing else can take the port
/// in between choosing it and using it.
#[derive(Debug, Clone, Default)]
pub struct Handover(Arc<std::sync::Mutex<std::collections::HashMap<u16, std::net::TcpListener>>>);

impl Handover {
    fn map(
        &self,
    ) -> std::sync::MutexGuard<'_, std::collections::HashMap<u16, std::net::TcpListener>> {
        self.0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Opens a listener on any free port of `ip` and keeps it for the
    /// server; returns the port.
    pub fn reserve(&self, ip: IpAddr) -> std::io::Result<u16> {
        let l = std::net::TcpListener::bind(SocketAddr::new(ip, 0))?;
        let port = l.local_addr()?.port();
        self.map().insert(port, l);
        Ok(port)
    }

    /// Whether the listener for `port` is still waiting to be used.
    pub fn holds(&self, port: u16) -> bool {
        self.map().contains_key(&port)
    }

    fn take(&self, port: u16) -> Option<std::net::TcpListener> {
        if port == 0 {
            return None;
        }
        self.map().remove(&port)
    }
}

/// Knobs of the listeners.
#[derive(Debug, Clone)]
pub struct ListenOptions {
    pub bind: IpAddr,
    pub overrides: NetworkOverrides,
    /// Accept port 0 (any free port), for tests.
    pub allow_any_port: bool,
    /// How long replaced listeners and shutdown wait for open requests.
    pub grace: Duration,
    /// Connections served at a time per listener.
    pub max_connections: usize,
    /// Where `server.json` (the ports in use, for the health check) goes.
    pub runtime_file: Option<PathBuf>,
    /// Listeners handed over instead of binding their ports (tests).
    pub handover: Handover,
    /// The ports people use, where they differ.
    pub public: PublicPorts,
}

/// Owns the listeners.
pub struct NetworkManager {
    options: ListenOptions,
    resolver: Arc<CertResolver>,
    acceptor: TlsAcceptor,
    app: OnceLock<Router>,
    running: tokio::sync::Mutex<Running>,
    snapshot: RwLock<Arc<NetSnapshot>>,
    /// Listeners still accepting connections (replaced ones included,
    /// until they close).
    accepting: Arc<std::sync::atomic::AtomicUsize>,
    /// Completed rounds of the watcher (certificate files, stored
    /// settings, expiry warnings).
    watch_rounds: std::sync::atomic::AtomicU64,
}

impl NetworkManager {
    pub fn new(options: ListenOptions) -> Result<Self, rustls::Error> {
        let resolver = Arc::new(CertResolver::default());
        let acceptor = TlsAcceptor::from(Arc::new(tls::server_config(resolver.clone())?));
        Ok(Self {
            options,
            resolver,
            acceptor,
            app: OnceLock::new(),
            running: tokio::sync::Mutex::new(Running::default()),
            snapshot: RwLock::new(Arc::new(NetSnapshot {
                effective: NetworkSettings::default(),
                http_addr: None,
                https_addr: None,
                certificate: None,
                problems: Vec::new(),
                trusted: Vec::new(),
                redirect_to: None,
                public: PublicPorts::default(),
            })),
            accepting: Arc::new(std::sync::atomic::AtomicUsize::new(0)),
            watch_rounds: std::sync::atomic::AtomicU64::new(0),
        })
    }

    /// How many listeners accept connections now: the current ones, and
    /// replaced ones until their socket is closed.
    pub fn accepting(&self) -> usize {
        self.accepting.load(std::sync::atomic::Ordering::SeqCst)
    }

    /// How many rounds the watcher finished (certificate files, stored
    /// settings, expiry warnings), whether anything changed or not: a
    /// round that starts after a change has seen it once this grows by two.
    pub fn watch_rounds(&self) -> u64 {
        self.watch_rounds.load(std::sync::atomic::Ordering::SeqCst)
    }

    /// Counts a finished round of the watcher.
    pub(crate) fn watched(&self) {
        self.watch_rounds
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    }

    /// The application the listeners serve. Set once, before starting.
    pub fn set_app(&self, app: Router) {
        let _ = self.app.set(app);
    }

    pub fn overrides(&self) -> &NetworkOverrides {
        &self.options.overrides
    }

    /// What runs right now.
    pub fn snapshot(&self) -> Arc<NetSnapshot> {
        self.snapshot
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    fn update(&self, f: impl FnOnce(&mut NetSnapshot)) {
        let mut guard = self
            .snapshot
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut next = (**guard).clone();
        f(&mut next);
        *guard = Arc::new(next);
    }

    /// Notes a problem (replacing one with the same code).
    pub fn add_problem(&self, code: &str, message: Message) {
        let at = crate::util::rfc3339(crate::util::now_ms());
        self.update(|s| {
            s.problems.retain(|p| p.code != code);
            s.problems.push(NetworkProblem {
                code: code.to_owned(),
                message: message.message,
                args: message.args,
                at,
            });
        });
    }

    fn clear_problems(&self, codes: &[&str]) {
        self.update(|s| s.problems.retain(|p| !codes.contains(&p.code.as_str())));
    }

    /// Checks settings (after overrides) without applying them.
    pub fn validate(&self, s: &NetworkSettings) -> Result<Vec<IpNet>, ApplyError> {
        let port_ok = |p: u16| p > 0 || self.options.allow_any_port;
        let invalid = ApplyError::invalid;
        if !port_ok(s.http_port) {
            return Err(invalid(
                "httpPort",
                "network.port_invalid",
                Message::new(m::PORT_INVALID),
            ));
        }
        if s.https_enabled {
            if !port_ok(s.https_port) {
                return Err(invalid(
                    "httpsPort",
                    "network.port_invalid",
                    Message::new(m::PORT_INVALID),
                ));
            }
            if s.https_port == s.http_port && s.http_port != 0 {
                return Err(invalid(
                    "httpsPort",
                    "network.ports_equal",
                    Message::new(m::PORTS_EQUAL),
                ));
            }
            for (field, p) in [
                ("certificatePath", &s.certificate_path),
                ("privateKeyPath", &s.private_key_path),
            ] {
                match p.as_deref() {
                    Some(p) if Path::new(p).is_absolute() => {}
                    Some(_) => {
                        return Err(invalid(
                            field,
                            "tls.path_not_absolute",
                            Message::new(m::PATH_NOT_ABSOLUTE),
                        ));
                    }
                    None => {
                        return Err(invalid(
                            field,
                            "network.path_required",
                            Message::new(m::PATH_REQUIRED),
                        ));
                    }
                }
            }
        } else if s.redirect_http_to_https {
            return Err(invalid(
                "redirectHttpToHttps",
                "network.redirect_needs_https",
                Message::new(m::REDIRECT_NEEDS_HTTPS),
            ));
        }
        client::parse_proxies(&s.trusted_proxies).map_err(|value| {
            invalid(
                "trustedProxies",
                "network.proxy_invalid",
                Message::new(m::PROXY_INVALID).arg("value", value),
            )
        })
    }

    /// Applies `stored` (with the environment's overrides): opens what is
    /// new, then closes what was replaced. On error nothing changes.
    pub async fn apply(&self, stored: &NetworkSettings) -> Result<Arc<NetSnapshot>, ApplyError> {
        let mut running = self.running.lock().await;
        self.apply_locked(&mut running, stored).await
    }

    async fn apply_locked(
        &self,
        running: &mut Running,
        stored: &NetworkSettings,
    ) -> Result<Arc<NetSnapshot>, ApplyError> {
        let eff = self.options.overrides.apply(stored);
        let trusted = self.validate(&eff)?;
        let cert = if eff.https_enabled {
            let (c, k) = (
                eff.certificate_path.clone().unwrap_or_default(),
                eff.private_key_path.clone().unwrap_or_default(),
            );
            let loaded =
                tokio::task::spawn_blocking(move || tls::load(&c, &k, crate::util::now_ms()))
                    .await
                    .map_err(|e| {
                        ApplyError::Certificate(CertError::CertInvalid {
                            path: String::new(),
                            reason: e.to_string(),
                        })
                    })?
                    .map_err(ApplyError::Certificate)?;
            Some(loaded)
        } else {
            None
        };
        let keep_http = running
            .http
            .as_ref()
            .is_some_and(|l| l.port == eff.http_port);
        let new_http = if keep_http {
            None
        } else {
            Some(self.bind("http", eff.http_port).await?)
        };
        let keep_https = eff.https_enabled
            && running
                .https
                .as_ref()
                .is_some_and(|l| l.port == eff.https_port);
        let new_https = if eff.https_enabled && !keep_https {
            Some(self.bind("https", eff.https_port).await?)
        } else {
            None
        };

        // Everything opened: switch over.
        let app = self.app.get().cloned().unwrap_or_default();
        if let Some(c) = &cert {
            self.resolver.set(Some(c.key.clone()));
        }
        let mut retired = Vec::new();
        if let Some(l) = new_http {
            let started = self.spawn(l, eff.http_port, false, app.clone());
            retired.extend(running.http.replace(started));
        }
        if let Some(l) = new_https {
            let started = self.spawn(l, eff.https_port, true, app);
            retired.extend(running.https.replace(started));
        }
        if !eff.https_enabled {
            retired.extend(running.https.take());
            self.resolver.set(None);
        }
        for old in retired {
            let _ = old.stop.send(true);
        }
        running.cert_files = cert.as_ref().map(|_| {
            let c = PathBuf::from(eff.certificate_path.clone().unwrap_or_default());
            let k = PathBuf::from(eff.private_key_path.clone().unwrap_or_default());
            let (sc, sk) = (tls::stamp(&c), tls::stamp(&k));
            (c, k, sc, sk)
        });
        let http_addr = running.http.as_ref().map(|l| l.addr);
        let https_addr = running.https.as_ref().map(|l| l.addr);
        let public = self.options.public;
        let redirect_to = (eff.https_enabled && eff.redirect_http_to_https)
            .then(|| https_addr.map(|a| public.https.unwrap_or(a.port())))
            .flatten();
        self.update(|s| {
            s.effective = eff.clone();
            s.http_addr = http_addr;
            s.https_addr = https_addr;
            s.certificate = cert.map(|c| c.info);
            s.trusted = trusted;
            s.redirect_to = redirect_to;
            s.public = public;
            s.problems.retain(|p| {
                !matches!(
                    p.code.as_str(),
                    "network.change_failed" | "network.startup_failed" | "tls.reload_failed"
                )
            });
        });
        self.write_runtime_file();
        Ok(self.snapshot())
    }

    async fn bind(&self, which: &'static str, port: u16) -> Result<TcpListener, ApplyError> {
        if let Some(l) = self.options.handover.take(port) {
            let handed = l
                .set_nonblocking(true)
                .and_then(|()| TcpListener::from_std(l));
            return handed.map_err(|e| ApplyError::Bind {
                which,
                port,
                in_use: false,
                reason: e.to_string(),
            });
        }
        TcpListener::bind(SocketAddr::new(self.options.bind, port))
            .await
            .map_err(|e| ApplyError::Bind {
                which,
                port,
                in_use: e.kind() == std::io::ErrorKind::AddrInUse,
                reason: e.to_string(),
            })
    }

    fn spawn(&self, listener: TcpListener, port: u16, tls: bool, app: Router) -> Listener {
        let addr = listener
            .local_addr()
            .unwrap_or_else(|_| SocketAddr::new(self.options.bind, port));
        let (stop, stop_rx) = watch::channel(false);
        let acceptor = tls.then(|| self.acceptor.clone());
        let accepting = self.accepting.clone();
        accepting.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let task = tokio::spawn(serve(
            listener,
            acceptor,
            app,
            stop_rx,
            self.options.grace,
            self.options.max_connections,
            accepting,
        ));
        tracing::info!(%addr, tls, "listening");
        Listener {
            port,
            addr,
            stop,
            task,
        }
    }

    /// Starts with the stored settings. When they cannot start, notes why
    /// and falls back: first to the same settings without HTTPS (a bad
    /// certificate should not take the website down), then to the defaults
    /// (with overrides): plain HTTP on the default port. Errors only when
    /// that fails too.
    pub async fn start(
        &self,
        stored: Option<NetworkSettings>,
    ) -> Result<Arc<NetSnapshot>, ApplyError> {
        let mut running = self.running.lock().await;
        running.last_stored = Some(stored.clone());
        let wanted = stored.unwrap_or_default();
        let first = match self.apply_locked(&mut running, &wanted).await {
            Ok(s) => return Ok(s),
            Err(e) => e,
        };
        tracing::error!(error = %first, "the saved network settings cannot start");
        let mut plain = wanted.clone();
        plain.https_enabled = false;
        plain.redirect_http_to_https = false;
        if let Err(e) = self.apply_locked(&mut running, &plain).await {
            tracing::error!(error = %e, "plain HTTP cannot start either; using the defaults");
            self.apply_locked(&mut running, &NetworkSettings::default())
                .await?;
        }
        drop(running);
        self.add_problem(
            "network.startup_failed",
            Message::new(m::NETWORK_STARTUP_FAILED),
        );
        Ok(self.snapshot())
    }

    /// Applies the stored settings if they changed since last seen (for
    /// changes made outside the website, such as `network reset`). Returns
    /// the outcome when something was tried. `load` reads the stored
    /// settings (`None` when they cannot be read); it runs while no other
    /// change can, so a change the website stores meanwhile is never
    /// undone by a read from before it.
    pub async fn reconcile<F, Fut>(&self, load: F) -> Option<Result<Arc<NetSnapshot>, ApplyError>>
    where
        F: FnOnce() -> Fut,
        Fut: std::future::Future<Output = Option<Option<NetworkSettings>>>,
    {
        let mut running = self.running.lock().await;
        let stored = load().await?;
        if running.last_stored.as_ref() == Some(&stored) {
            return None;
        }
        running.last_stored = Some(stored.clone());
        let r = self
            .apply_locked(&mut running, &stored.unwrap_or_default())
            .await;
        drop(running);
        if let Err(e) = &r {
            tracing::warn!(error = %e, "changed network settings could not be applied");
            self.add_problem(
                "network.change_failed",
                Message::new(m::NETWORK_CHANGE_FAILED),
            );
        }
        Some(r)
    }

    /// Applies settings from the website, and records them as seen once
    /// stored: `store` runs while no other change can start.
    pub async fn apply_and_store<F, Fut, E>(
        &self,
        settings: &NetworkSettings,
        store: F,
    ) -> Result<Result<Arc<NetSnapshot>, ApplyError>, E>
    where
        F: FnOnce() -> Fut,
        Fut: std::future::Future<Output = Result<(), E>>,
    {
        let mut running = self.running.lock().await;
        let r = self.apply_locked(&mut running, settings).await;
        if r.is_ok() {
            store().await?;
            running.last_stored = Some(Some(settings.clone()));
        }
        Ok(r)
    }

    /// Reloads the certificate when its files changed. Returns the new
    /// certificate, or why the changed files cannot be used (the old
    /// certificate stays).
    pub async fn check_certificate_files(&self) -> Option<Result<CertificateInfo, CertError>> {
        let mut running = self.running.lock().await;
        let (cert, key, old_c, old_k) = running.cert_files.clone()?;
        let (c2, k2) = (cert.clone(), key.clone());
        let (new_c, new_k) =
            tokio::task::spawn_blocking(move || (tls::stamp(&c2), tls::stamp(&k2)))
                .await
                .ok()?;
        if new_c == old_c && new_k == old_k {
            return None;
        }
        running.cert_files = Some((cert.clone(), key.clone(), new_c, new_k));
        let (cs, ks) = (cert.display().to_string(), key.display().to_string());
        let loaded =
            tokio::task::spawn_blocking(move || tls::load(&cs, &ks, crate::util::now_ms()))
                .await
                .ok()?;
        drop(running);
        match loaded {
            Ok(c) => {
                self.resolver.set(Some(c.key.clone()));
                let info = c.info.clone();
                self.update(|s| s.certificate = Some(c.info));
                self.clear_problems(&["tls.reload_failed"]);
                tracing::info!(not_after = %info.not_after, "reloaded the TLS certificate");
                Some(Ok(info))
            }
            Err(e) => {
                tracing::warn!(error = %e, "the changed certificate files cannot be used; keeping the old certificate");
                self.add_problem("tls.reload_failed", Message::new(m::TLS_RELOAD_FAILED));
                Some(Err(e))
            }
        }
    }

    /// Stops every listener; open requests get `grace` to finish.
    pub async fn shutdown(&self) {
        let mut running = self.running.lock().await;
        let listeners: Vec<Listener> = running
            .http
            .take()
            .into_iter()
            .chain(running.https.take())
            .collect();
        for l in &listeners {
            let _ = l.stop.send(true);
        }
        for l in listeners {
            let _ = l.task.await;
        }
        if let Some(f) = &self.options.runtime_file {
            let _ = std::fs::remove_file(f);
        }
    }

    fn write_runtime_file(&self) {
        let Some(path) = &self.options.runtime_file else {
            return;
        };
        let s = self.snapshot();
        let body = serde_json::json!({
            "pid": std::process::id(),
            "http_port": s.http_addr.map(|a| a.port()),
            "http_address": s.http_addr.map(|a| a.ip().to_string()),
            "https_port": s.https_addr.map(|a| a.port()),
            "public_http_port": s.public_http_port(),
            "public_https_port": s.public_https_port(),
            "updated_at": crate::util::rfc3339(crate::util::now_ms()),
        });
        if let Err(e) = icv_engine::session::write_private(path, body.to_string().as_bytes()) {
            tracing::warn!(error = %e, "cannot write the runtime file");
        }
    }
}

/// Accepts connections until told to stop, then lets open ones finish.
async fn serve(
    listener: TcpListener,
    tls: Option<TlsAcceptor>,
    app: Router,
    mut stop: watch::Receiver<bool>,
    grace: Duration,
    max_connections: usize,
    accepting: Arc<std::sync::atomic::AtomicUsize>,
) {
    let graceful = GracefulShutdown::new();
    let permits = Arc::new(Semaphore::new(max_connections.max(1)));
    loop {
        let permit = tokio::select! {
            p = permits.clone().acquire_owned() => match p { Ok(p) => p, Err(_) => break },
            _ = stop.changed() => break,
        };
        let (stream, peer) = tokio::select! {
            r = listener.accept() => match r {
                Ok(x) => x,
                Err(e) => {
                    tracing::debug!(error = %e, "accept failed");
                    tokio::time::sleep(Duration::from_millis(50)).await;
                    continue;
                }
            },
            _ = stop.changed() => break,
        };
        let watcher = graceful.watcher();
        let app = app.clone();
        let tls = tls.clone();
        tokio::spawn(async move {
            let _permit = permit;
            let info = ConnInfo {
                peer,
                tls: tls.is_some(),
            };
            match tls {
                Some(acceptor) => {
                    match tokio::time::timeout(Duration::from_secs(10), acceptor.accept(stream))
                        .await
                    {
                        Ok(Ok(s)) => serve_conn(TokioIo::new(s), app, info, watcher).await,
                        Ok(Err(e)) => tracing::debug!(%peer, error = %e, "TLS handshake failed"),
                        Err(_) => tracing::debug!(%peer, "TLS handshake timed out"),
                    }
                }
                None => serve_conn(TokioIo::new(stream), app, info, watcher).await,
            }
        });
    }
    drop(listener);
    accepting.fetch_sub(1, std::sync::atomic::Ordering::SeqCst);
    if tokio::time::timeout(grace, graceful.shutdown())
        .await
        .is_err()
    {
        tracing::debug!("connections still open after the grace period");
    }
}

async fn serve_conn<I>(
    io: I,
    app: Router,
    info: ConnInfo,
    watcher: hyper_util::server::graceful::Watcher,
) where
    I: hyper::rt::Read + hyper::rt::Write + Unpin + Send + 'static,
{
    use tower::ServiceExt;
    let svc = hyper::service::service_fn(move |mut req: http::Request<hyper::body::Incoming>| {
        req.extensions_mut().insert(info);
        app.clone().oneshot(req.map(axum::body::Body::new))
    });
    let mut builder = hyper_util::server::conn::auto::Builder::new(TokioExecutor::new());
    builder
        .http1()
        .timer(TokioTimer::new())
        .header_read_timeout(Duration::from_secs(20));
    builder.http2().timer(TokioTimer::new());
    let conn = builder.serve_connection(io, svc).into_owned();
    if let Err(e) = watcher.watch(conn).await {
        tracing::debug!(error = %e, "connection ended with an error");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn overrides_win_field_by_field() {
        let env = |k: &str| match k {
            "ICV_HTTP_PORT" => Some("9000".to_owned()),
            "ICV_HTTPS" => Some("off".to_owned()),
            "ICV_TRUSTED_PROXIES" => Some("10.0.0.0/8, 192.0.2.1".to_owned()),
            _ => None,
        };
        let o = NetworkOverrides::from_lookup(env).unwrap();
        let stored = NetworkSettings {
            http_port: 1234,
            https_enabled: true,
            redirect_http_to_https: true,
            certificate_path: Some("/data/tls/c.pem".into()),
            private_key_path: Some("/data/tls/k.pem".into()),
            ..NetworkSettings::default()
        };
        let eff = o.apply(&stored);
        assert_eq!(eff.http_port, 9000);
        assert!(!eff.https_enabled);
        assert!(!eff.redirect_http_to_https);
        assert_eq!(eff.trusted_proxies, vec!["10.0.0.0/8", "192.0.2.1"]);
        assert_eq!(
            o.fields(),
            vec!["httpPort", "httpsEnabled", "trustedProxies"]
        );
        assert!(
            NetworkOverrides::from_lookup(|k| (k == "ICV_HTTP_PORT").then(|| "0".into())).is_err()
        );
        assert!(
            NetworkOverrides::from_lookup(|k| (k == "ICV_HTTPS").then(|| "maybe".into())).is_err()
        );
    }

    #[test]
    fn public_ports_are_ports() {
        let p = PublicPorts::from_lookup(|k| match k {
            "ICV_PUBLIC_HTTP_PORT" => Some("9000".into()),
            _ => None,
        })
        .unwrap();
        assert_eq!(
            p,
            PublicPorts {
                http: Some(9000),
                https: None
            }
        );
        assert!(
            PublicPorts::from_lookup(|k| (k == "ICV_PUBLIC_HTTPS_PORT").then(|| "70000".into()))
                .is_err()
        );
    }

    #[test]
    fn stored_settings_reject_unknown_fields() {
        assert!(
            serde_json::from_str::<NetworkSettings>(r#"{"httpPort": 80, "bogus": 1}"#).is_err()
        );
        let s: NetworkSettings = serde_json::from_str(r#"{"httpPort": 80}"#).unwrap();
        assert_eq!(s.https_port, DEFAULT_HTTPS_PORT);
    }
}
