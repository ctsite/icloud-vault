//! The HTTP server of icloud-vault: the website and its `/api/v1` JSON
//! API.
//!
//! * Listeners ([`net`]): plain HTTP, and HTTPS with a certificate from
//!   the settings page; changed settings reopen only what changed, a bad
//!   new setting keeps the old listeners, changed certificate files are
//!   picked up by themselves.
//! * Who is asking ([`auth`]): web sessions (cookie and CSRF token) and API
//!   tokens, resolved in one place into a principal and the catalog's
//!   `Viewer`; every read of photos goes through that `Viewer`.
//! * First-run setup ([`setup`]), sign-in with throttling and a second
//!   factor ([`totp`], [`password`]), users and roles, settings, the audit
//!   log and notifications ([`routes`]).
//! * Secrets ([`secrets`]): the master key and the sealed values,
//!   including the engine's iCloud sessions.
//! * iCloud accounts: linking an Apple ID and signing in again
//!   ([`link`], within the limits of [`apple_limits`]), backup folders
//!   ([`backup`]), syncs and their progress ([`sync`]), the engine's
//!   scheduler; notifications to the website and to external channels
//!   ([`notify`], [`channels`]) in the reader's language ([`i18n`]).
//! * Integrations: API tokens, annotations written back, webhooks signed
//!   and retried from the catalog's outbox ([`webhooks`]), events to pull
//!   ([`routes::integrations`]).
//! * Plumbing: problem documents ([`error`]), request ids, logs without
//!   secrets, body limits, timeouts, compression, security headers and a
//!   strict content security policy ([`headers`]), the website's static
//!   files ([`web`]), the OpenAPI description ([`routes::openapi`]).
//!
//! Catalog calls block; handlers run them on the blocking pool
//! ([`AppState::db`]).

pub mod apple_limits;
pub(crate) mod archive;
pub mod auth;
pub mod backup;
pub mod channels;
pub mod error;
pub mod extract;
pub mod files;
pub mod folders;
pub mod free_space;
pub mod headers;
pub mod i18n;
pub mod limit;
pub mod link;
pub(crate) mod media;
pub mod messages;
pub mod net;
pub mod notify;
pub mod passkeys;
pub mod password;
mod places;
pub mod ports;
mod reread;
pub mod routes;
pub mod secrets;
pub mod setup;
pub mod smtp;
pub mod state;
pub mod storage;
pub mod sync;
pub mod totp;
pub mod updates;
pub mod util;
pub mod web;
pub mod webauthn;
pub mod webhooks;
pub mod zip;

use std::net::SocketAddr;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use axum::Router;
use axum::extract::{DefaultBodyLimit, Request, State};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use http::{StatusCode, header};
use icv_catalog::{Actor, AuditEntry, Catalog};
use tokio::sync::{broadcast, watch};
use tower_http::compression::CompressionLayer;
use tower_http::request_id::{MakeRequestUuid, PropagateRequestIdLayer, SetRequestIdLayer};
use tower_http::sensitive_headers::SetSensitiveRequestHeadersLayer;
use tower_http::trace::TraceLayer;

pub use crate::error::{ApiError, Problem};
pub use crate::net::{Handover, NetworkOverrides, NetworkSettings};
pub use crate::password::PasswordParams;
pub use crate::secrets::{CatalogSessionStore, KeyRing, KeySource};
pub use crate::state::{
    AppState, AppleLimits, Audience, ServerEvent, ServerOptions, SessionLifetimes, SignInLimits,
    SyncParts,
};

use crate::limit::Limiter;
use crate::net::{ListenOptions, NetworkManager};
use crate::state::{Limits, Shared, StreamCounts};

/// Why the server could not start.
#[derive(Debug, thiserror::Error)]
pub enum StartError {
    #[error(transparent)]
    Catalog(#[from] icv_catalog::Error),
    #[error("the data folder: {0}")]
    Io(#[from] std::io::Error),
    #[error("TLS: {0}")]
    Tls(#[from] rustls::Error),
    #[error("cannot listen: {0}")]
    Network(#[from] net::ApplyError),
    #[error("a background task failed: {0}")]
    Task(String),
}

/// A running server.
pub struct RunningServer {
    state: AppState,
    shutdown: watch::Sender<bool>,
    tasks: Vec<tokio::task::JoinHandle<()>>,
    scheduler: Option<tokio::task::JoinHandle<()>>,
}

impl RunningServer {
    pub fn state(&self) -> &AppState {
        &self.state
    }

    /// The plain HTTP listener's address.
    pub fn http_addr(&self) -> Option<SocketAddr> {
        self.state.network().snapshot().http_addr
    }

    /// The HTTPS listener's address, when HTTPS runs.
    pub fn https_addr(&self) -> Option<SocketAddr> {
        self.state.network().snapshot().https_addr
    }

    /// The first-run setup code, while setup is due.
    pub fn setup_code(&self) -> Option<String> {
        self.state.inner.setup.current()
    }

    /// Stops accepting connections, ends the event streams, and gives open
    /// requests the grace period to finish.
    pub async fn shutdown(self) {
        let _ = self.shutdown.send(true);
        // Runs stop at their next safe point.
        self.state.inner.stop.cancel();
        self.state.network().shutdown().await;
        if let Some(s) = self.scheduler
            && tokio::time::timeout(Duration::from_secs(30), s)
                .await
                .is_err()
        {
            tracing::warn!("the running syncs did not stop in time");
        }
        self.state.stop_manual_runs(Duration::from_secs(30)).await;
        self.state
            .inner
            .free_space
            .wait_for_runs(Duration::from_secs(30))
            .await;
        for t in self.tasks {
            t.abort();
        }
        tracing::info!("the server stopped");
    }

    /// Stops at once, as if the process were killed: nothing is waited
    /// for (tests of what a restart finds).
    pub fn abandon(self) {
        let _ = self.shutdown.send(true);
        for t in self.tasks {
            t.abort();
        }
        if let Some(s) = self.scheduler {
            s.abort();
        }
    }
}

/// Starts the server: listeners, background checks. `keys` seal and open
/// the secrets.
pub async fn start(
    catalog: Catalog,
    keys: Arc<KeyRing>,
    options: ServerOptions,
) -> Result<RunningServer, StartError> {
    let catalog = catalog.with_clock(options.clock.clone());
    let cat = catalog.clone();
    let now = options.clock.now_ms();
    let (needs_setup, stored, notices_after) = tokio::task::spawn_blocking(move || {
        let (needs_setup, stored) = {
            let r = cat.reader()?;
            (
                r.super_admin()?.is_none(),
                r.setting::<NetworkSettings>(net::SETTING)?,
            )
        };
        // Where notifications start going out, before anything here can
        // write one: a dispatcher that looked later would skip those
        // written in between on a first start.
        let notices_after = notify::starting_point(&cat, now)?;
        Ok::<_, icv_catalog::Error>((needs_setup, stored, notices_after))
    })
    .await
    .map_err(|e| StartError::Task(e.to_string()))??;
    let setup = setup::SetupCode::prepare(&options.data_dir, needs_setup)?;
    let network = Arc::new(NetworkManager::new(ListenOptions {
        bind: options.bind,
        overrides: options.overrides.clone(),
        allow_any_port: options.allow_any_port,
        grace: options.grace,
        max_connections: options.max_connections,
        runtime_file: Some(options.data_dir.join("server.json")),
        handover: options.handover.clone(),
        public: options.public_ports,
    })?);
    let (shutdown_tx, shutdown_rx) = watch::channel(false);
    let (events, _) = broadcast::channel(1024);
    let sign_in = options.sign_in;
    let sync = match options.sync.clone() {
        Some(s) => s,
        None => default_sync(&catalog, &keys, &options),
    };
    // Whatever a stopped program left claimed or running is put back
    // before anything runs.
    let recovery = sync
        .engine
        .recover()
        .await
        .map_err(|e| StartError::Task(e.to_string()))?;
    if recovery.runs_interrupted > 0 || recovery.downloads_requeued > 0 {
        tracing::info!(
            runs = recovery.runs_interrupted,
            downloads = recovery.downloads_requeued,
            "picked up after an earlier stop"
        );
    }
    // Ids keep growing across restarts, so a stream that comes back with
    // an id from before is told to reload.
    let first_event_id = u64::try_from(util::now_ms())
        .unwrap_or(0)
        .saturating_mul(1000);
    let mut scheduler = icv_engine::Scheduler::new(sync.engine.clone());
    scheduler.recheck = options.scheduler_recheck;
    scheduler.clock = options.clock.clone();
    let scheduler = Arc::new(scheduler);
    let state = AppState {
        inner: Arc::new(Shared {
            catalog,
            keys,
            passwords: password::Passwords::new(
                options.password_params,
                options.password_concurrency,
            ),
            limits: Limits {
                sign_in_ip: Limiter::new(
                    sign_in.per_ip,
                    sign_in.ip_window,
                    sign_in.ip_window,
                    10_000,
                )
                .clocked(options.clock.clone()),
                sign_in_name: Limiter::new(
                    sign_in.lock_after,
                    sign_in.lock_for,
                    sign_in.lock_for,
                    10_000,
                )
                .clocked(options.clock.clone()),
                setup_ip: Limiter::new(
                    10,
                    Duration::from_secs(900),
                    Duration::from_secs(900),
                    10_000,
                )
                .clocked(options.clock.clone()),
                setup_all: Limiter::new(
                    100,
                    Duration::from_secs(3600),
                    Duration::from_secs(3600),
                    16,
                )
                .clocked(options.clock.clone()),
                mfa: Limiter::new(
                    5,
                    Duration::from_secs(900),
                    Duration::from_secs(900),
                    10_000,
                )
                .clocked(options.clock.clone()),
                strength_ip: Limiter::new(
                    120,
                    Duration::from_secs(60),
                    Duration::from_secs(60),
                    10_000,
                )
                .clocked(options.clock.clone()),
                // Ten options in five minutes; the eleventh is refused.
                passkey_options: Limiter::new(
                    11,
                    Duration::from_secs(300),
                    Duration::from_secs(300),
                    10_000,
                )
                .clocked(options.clock.clone()),
            },
            network: network.clone(),
            setup,
            assets: options
                .assets
                .clone()
                .unwrap_or_else(|| Arc::new(web::MemoryAssets::embedded())),
            events,
            event_id: std::sync::atomic::AtomicU64::new(first_event_id),
            first_event_id,
            evicted: std::sync::atomic::AtomicU64::new(0),
            setup_accepted: Mutex::new(Default::default()),
            shutdown: shutdown_rx,
            streams: Mutex::new(StreamCounts::default()),
            touching: Mutex::new(Default::default()),
            cert_warned: Mutex::new(Default::default()),
            openapi: OnceLock::new(),
            engine: sync.engine.clone(),
            sessions: sync.sessions.clone(),
            scheduler: scheduler.clone(),
            hub: sync::SyncHub::default(),
            free_space: free_space::FreeSpaceHub::default(),
            challenges: passkeys::Challenges::default(),
            flows: link::Flows::default(),
            recent: Mutex::new(Default::default()),
            access_generation: std::sync::atomic::AtomicU64::new(0),
            stop: icv_engine::Cancel::new(),
            updates: updates::Updates::new(&options.data_dir),
            ports: ports::Ports::new(&options.data_dir),
            archives: archive::ArchiveSlots::new(options.archives, options.archives_per_caller),
            tickets: routes::downloads::Tickets::default(),
            file_tickets: routes::files::FileTickets::default(),
            media_nudged: Mutex::new(Default::default()),
            media_wake: tokio::sync::Notify::new(),
            media_changed: Mutex::new(Default::default()),
            webhook_wake: tokio::sync::Notify::new(),
            storage_wake: tokio::sync::Notify::new(),
            folders: folders::Mover::new(options.clock.now_ms()),
            options,
        }),
    };
    apple_limits::prune(&state).await;
    network.set_app(app(&state));
    network.start(stored).await?;
    adopt_ownerless_accounts(&state).await;
    // Free-space runs a stopped program left end as they are.
    free_space::recover(&state).await;
    // The roots administrators allowed count for the engine too.
    if let Ok(Some(stored)) = state
        .db(|c| c.reader()?.setting::<Vec<String>>(backup::SETTING))
        .await
    {
        backup::share_with_engine(&state, &stored);
    }
    let watcher = tokio::spawn(watch_loop(state.clone(), shutdown_tx.subscribe()));
    let forwarder = tokio::spawn(sync::forward_engine_events(state.clone()));
    let dispatcher = tokio::spawn(notify::dispatch_loop(state.clone(), notices_after));
    let sweeper = tokio::spawn(link::sweep_loop(state.clone()));
    // Update checks, and finishing an upgrade that the restart interrupted.
    let upgrades = tokio::spawn(updates::background_loop(state.clone()));
    // A port change that the restart interrupted (the QNAP package).
    let port_changes = tokio::spawn(ports::background_loop(state.clone()));
    // Thumbnails, previews and playable video, made in the background.
    let media = tokio::spawn(media::run(state.clone()));
    // Webhooks: new events out, failed ones again later.
    let webhooks = tokio::spawn(webhooks::delivery_loop(state.clone()));
    // Accounts' folders: the moves after an upgrade, and those people ask
    // for.
    let folder_moves = tokio::spawn(folders::run(state.clone()));
    // Places of items no sync named (after an upgrade, with new place data).
    let places = tokio::spawn(places::run(state.clone()));
    // Who is in each photo, from the kept records (after an upgrade).
    let reread = tokio::spawn(reread::run(state.clone()));
    // The disks: the capacity forecast and its notices.
    let storage = tokio::spawn(storage::run(state.clone()));
    let sched = {
        let (s, stop) = (scheduler, state.inner.stop.clone());
        tokio::spawn(async move {
            if let Err(e) = s.run(stop).await {
                tracing::error!(error = %e, "the scheduler stopped");
            }
        })
    };
    Ok(RunningServer {
        state,
        shutdown: shutdown_tx,
        tasks: vec![
            watcher,
            forwarder,
            dispatcher,
            sweeper,
            upgrades,
            port_changes,
            media,
            webhooks,
            places,
            reread,
            folder_moves,
            storage,
        ],
        scheduler: Some(sched),
    })
}

/// An engine over the catalog when the caller brings none: its cache in
/// the data folder, no media processing.
fn default_sync(catalog: &Catalog, keys: &Arc<KeyRing>, options: &ServerOptions) -> SyncParts {
    let sessions = Arc::new(CatalogSessionStore::new(
        catalog.clone(),
        keys.clone(),
        None,
    ));
    let mut config = icv_engine::EngineConfig::new(options.data_dir.join("cache"));
    config.allowed_roots = options.backup_roots.clone();
    config.realm_override = options.apple_realm.clone();
    let engine = icv_engine::Engine::new(catalog.clone(), config, sessions.clone(), None);
    SyncParts { engine, sessions }
}

/// The whole application: the API, the website, and the layers around
/// them.
fn app(state: &AppState) -> Router {
    let (api, doc) = routes::api().split_for_parts();
    let _ = state
        .inner
        .openapi
        .set(doc.to_json().unwrap_or_else(|_| "{}".into()));
    let unavailable = Arc::new(routes::unavailable_while_acting(&doc));
    let opts = state.options();
    api.route_layer(middleware::from_fn_with_state(
        (state.clone(), unavailable),
        routes::while_acting,
    ))
    .method_not_allowed_fallback(method_not_allowed)
    .fallback(fallback)
    .layer(middleware::from_fn_with_state(state.clone(), setup_gate))
    .layer(middleware::from_fn_with_state(state.clone(), timeout))
    .layer(DefaultBodyLimit::max(opts.max_body))
    .layer(middleware::from_fn_with_state(
        state.clone(),
        net::client::client_meta,
    ))
    .layer(CompressionLayer::new().compress_when(compressible))
    .layer(middleware::from_fn_with_state(
        state.clone(),
        headers::security_headers,
    ))
    .layer(
        TraceLayer::new_for_http().make_span_with(|req: &http::Request<axum::body::Body>| {
            let id = req
                .headers()
                .get("x-request-id")
                .and_then(|v| v.to_str().ok())
                .unwrap_or("");
            // The path only: queries could carry values worth hiding.
            tracing::debug_span!("request", method = %req.method(), path = %req.uri().path(), id)
        }),
    )
    .layer(PropagateRequestIdLayer::x_request_id())
    .layer(SetRequestIdLayer::x_request_id(MakeRequestUuid))
    .layer(SetSensitiveRequestHeadersLayer::new([
        header::AUTHORIZATION,
        header::COOKIE,
        http::HeaderName::from_static("x-csrf-token"),
    ]))
    .with_state(state.clone())
}

/// Only text is compressed: JSON, the website's scripts, styles and
/// documents. Photos, videos and archives are compressed already (and a
/// byte range of a compressed answer would mean nothing). Answers that have
/// no content (304, 204, 1xx) are never compressed: compressing their empty
/// body yields a few bytes, which HTTP/2 sends as a DATA frame that clients
/// reject as a protocol error.
fn compressible(
    status: StatusCode,
    _: http::Version,
    headers: &http::HeaderMap,
    _: &http::Extensions,
) -> bool {
    if status == StatusCode::NOT_MODIFIED
        || status == StatusCode::NO_CONTENT
        || status.is_informational()
    {
        return false;
    }
    if status == StatusCode::PARTIAL_CONTENT || headers.contains_key(header::CONTENT_RANGE) {
        return false;
    }
    let Some(t) = headers
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
    else {
        return false;
    };
    let t = t.split(';').next().unwrap_or("").trim();
    let text = t.starts_with("text/") && t != "text/event-stream";
    let small = headers
        .get(header::CONTENT_LENGTH)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.parse::<u64>().ok())
        .is_some_and(|n| n < 32);
    !small
        && (text
            || matches!(
                t,
                "application/json"
                    | "application/problem+json"
                    | "application/javascript"
                    | "application/manifest+json"
                    | "image/svg+xml"
            ))
}

async fn method_not_allowed() -> ApiError {
    ApiError::new(StatusCode::METHOD_NOT_ALLOWED, "request.method_not_allowed")
}

async fn fallback(state: State<AppState>, req: Request) -> Response {
    let path = req.uri().path();
    if path == "/api" || path.starts_with("/api/") {
        return ApiError::not_found().into_response();
    }
    let (parts, _) = req.into_parts();
    web::serve(state, parts.method, parts.uri, parts.headers).await
}

/// Before first-run setup only the session, setup, health, the API
/// description, the instance's name and the password estimate answer;
/// everything else says `setup.code_required`.
async fn setup_gate(State(state): State<AppState>, req: Request, next: Next) -> Response {
    let path = req.uri().path();
    let open = !path.starts_with("/api/")
        || matches!(
            path,
            "/api/v1/session"
                | "/api/v1/setup"
                | "/api/v1/health"
                | "/api/v1/openapi.json"
                | "/api/v1/instance"
                | "/api/v1/password/strength"
        )
        || path.starts_with("/api/v1/setup/");
    if open || state.inner.setup.current().is_none() {
        return next.run(req).await;
    }
    ApiError::new(StatusCode::FORBIDDEN, "setup.code_required").into_response()
}

/// Answers 503 when a request takes too long. The event stream is not
/// affected: its answer starts at once and the body then flows.
async fn timeout(State(state): State<AppState>, req: Request, next: Next) -> Response {
    match tokio::time::timeout(state.options().request_timeout, next.run(req)).await {
        Ok(r) => r,
        Err(_) => ApiError::new(StatusCode::SERVICE_UNAVAILABLE, "unavailable")
            .detail("the request took too long")
            .into_response(),
    }
}

/// Looks at the certificate files and the stored network settings, warns
/// about expiring certificates, and removes ended sessions.
/// Accounts added from the command line have no owner; once there is a
/// super administrator, they become theirs (audited as a grant by the
/// system), so every account the website shows has an owner.
pub(crate) async fn adopt_ownerless_accounts(state: &AppState) {
    let now = util::now_ms();
    let adopted = state
        .db(move |c| {
            let r = c.reader()?;
            let Some(sa) = r.super_admin()? else {
                return Ok(Vec::new());
            };
            let ownerless: Vec<_> = r
                .accounts()?
                .into_iter()
                .filter(|a| a.owner.is_none())
                .map(|a| a.id)
                .collect();
            let mut w = c.writer()?;
            for a in &ownerless {
                w.grant_access(
                    &icv_catalog::Actor::system(),
                    *a,
                    sa.id,
                    icv_catalog::AccessRole::Owner,
                    now,
                )?;
            }
            Ok(ownerless)
        })
        .await;
    match adopted {
        Ok(ids) if !ids.is_empty() => {
            tracing::info!(
                accounts = ids.len(),
                "accounts without an owner now belong to the super administrator"
            );
            state.access_changed();
            for id in ids {
                state.account_updated(id);
            }
        }
        Ok(_) => {}
        Err(e) => {
            tracing::warn!(error = %e.code, "could not give accounts without an owner to the super administrator")
        }
    }
}

async fn watch_loop(state: AppState, mut shutdown: watch::Receiver<bool>) {
    let mut tick = tokio::time::interval(state.options().watch_interval);
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    let mut last_prune = 0i64;
    let mut last_idle_sweep = 0i64;
    loop {
        tokio::select! {
            _ = tick.tick() => {}
            _ = shutdown.changed() => return,
        }
        if let Some(r) = state.network().check_certificate_files().await {
            match r {
                Ok(info) => {
                    record(
                        &state,
                        AuditEntry::new("network.certificate_reloaded").detail(serde_json::json!({
                            "not_after": info.not_after,
                            "fingerprint": info.fingerprint_sha256,
                        })),
                    )
                    .await;
                }
                Err(e) => {
                    notify_admins(
                        &state,
                        "tls.reload_failed",
                        "error",
                        messages::Notice::new(
                            messages::NOTE_TLS_RELOAD_TITLE,
                            Some(messages::TLS_RELOAD_FAILED),
                        ),
                        Some(e.to_string()),
                    )
                    .await;
                }
            }
        }
        let load = || async {
            state
                .db(|c| c.reader()?.setting::<NetworkSettings>(net::SETTING))
                .await
                .ok()
        };
        if let Some(Err(e)) = state.network().reconcile(load).await {
            notify_admins(
                &state,
                "network.change_failed",
                "error",
                messages::Notice::new(
                    messages::NOTE_NETWORK_TITLE,
                    Some(messages::NETWORK_CHANGE_FAILED),
                ),
                Some(e.to_string()),
            )
            .await;
        }
        if let Some(cert) = state.network().snapshot().certificate.clone()
            && cert.days_left <= state.options().certificate_warning_days
        {
            let domain = cert.names.first().cloned().unwrap_or_default();
            notify_admins(
                &state,
                "tls.expiring",
                "warning",
                messages::Notice::new(
                    messages::tls_expiry_title(cert.days_left),
                    Some(messages::NOTE_TLS_EXPIRING_BODY),
                )
                .arg("domain", domain)
                .arg("days", cert.days_left)
                .arg("expiresAt", cert.not_after.clone()),
                Some(cert.fingerprint_sha256.clone()),
            )
            .await;
        }
        let now = state.now_ms();
        if now - last_prune > 3_600_000 {
            last_prune = now;
            let _ = state.db(move |c| c.writer()?.prune_sessions(now)).await;
        }
        // Signing in as someone ends after a while without activity, also
        // when no request comes to notice it.
        if now - last_idle_sweep >= 60_000 {
            last_idle_sweep = now;
            let idle = state.options().sessions.acting_idle;
            let seen_before =
                now.saturating_sub(i64::try_from(idle.as_millis()).unwrap_or(i64::MAX));
            let minutes = i64::try_from(idle.as_secs() / 60).unwrap_or(0);
            let _ = state
                .db(move |c| {
                    if c.reader()?.idle_acting(seen_before)? {
                        c.writer()?.end_idle_acting(seen_before, minutes, now)?;
                    }
                    Ok(())
                })
                .await;
        }
        state.network().watched();
    }
}

async fn record(state: &AppState, entry: AuditEntry<'static>) {
    let now = util::now_ms();
    let _ = state
        .db(move |c| c.writer()?.record_audit(&Actor::system(), &entry, now))
        .await;
}

/// Notifies the administrators, once per `dedupe` key per run. The
/// notification is stored as its message keys and arguments.
pub(crate) async fn notify_admins(
    state: &AppState,
    code: &'static str,
    severity: &'static str,
    notice: messages::Notice,
    dedupe: Option<String>,
) {
    if let Some(key) = dedupe {
        let mut warned = state
            .inner
            .cert_warned
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if !warned.insert(format!("{code}:{key}")) {
            return;
        }
    }
    debug_assert!(
        notice.missing().is_empty(),
        "{code}: {:?}",
        notice.missing()
    );
    let now = util::now_ms();
    let payload = notice.to_value();
    // The dispatcher sends it on (event stream, external channels).
    let _ = state
        .db(move |c| c.writer()?.notify_admins(code, severity, &payload, now))
        .await;
}

/// The OpenAPI description, as pretty JSON (for `icloud-vault openapi`).
pub fn openapi_json() -> String {
    routes::openapi()
        .to_pretty_json()
        .unwrap_or_else(|_| "{}".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use http_body_util::BodyExt;
    use tower::ServiceExt;

    /// An answer without content stays without content, whatever the
    /// client accepts: a compressed empty body is not empty, and HTTP/2
    /// sends it as a DATA frame after the 304.
    #[tokio::test]
    async fn answers_without_content_are_not_compressed() {
        for status in [StatusCode::NOT_MODIFIED, StatusCode::NO_CONTENT] {
            let app = Router::new()
                .route(
                    "/",
                    axum::routing::get(move || async move {
                        (status, [(header::CONTENT_TYPE, "text/html; charset=utf-8")])
                    }),
                )
                .layer(CompressionLayer::new().compress_when(compressible));
            for encoding in ["br", "gzip"] {
                let res = app
                    .clone()
                    .oneshot(
                        http::Request::get("/")
                            .header(header::ACCEPT_ENCODING, encoding)
                            .body(axum::body::Body::empty())
                            .unwrap(),
                    )
                    .await
                    .unwrap();
                assert_eq!(res.status(), status);
                assert!(
                    res.headers().get(header::CONTENT_ENCODING).is_none(),
                    "{status} {encoding}"
                );
                let body = res.into_body().collect().await.unwrap().to_bytes();
                assert!(body.is_empty(), "{status} {encoding}: {body:?}");
            }
        }
    }

    #[test]
    fn text_is_compressed_and_empty_answers_are_not() {
        let mut text = http::HeaderMap::new();
        text.insert(
            header::CONTENT_TYPE,
            http::HeaderValue::from_static("text/javascript; charset=utf-8"),
        );
        let ext = http::Extensions::new();
        let v = http::Version::HTTP_2;
        assert!(compressible(StatusCode::OK, v, &text, &ext));
        for status in [
            StatusCode::NOT_MODIFIED,
            StatusCode::NO_CONTENT,
            StatusCode::CONTINUE,
            StatusCode::PARTIAL_CONTENT,
        ] {
            assert!(!compressible(status, v, &text, &ext), "{status}");
        }
    }
}
