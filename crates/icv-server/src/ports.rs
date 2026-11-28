//! Changing the website's ports when the QNAP package runs the service
//! (docs/package-manager-protocol.md, "Port changes").
//!
//! The package passes the ports as `ICV_HTTP_PORT` and `ICV_HTTPS_PORT`,
//! so they are its configuration, not the website's stored settings. The
//! website asks for new ones; the service asks the package's manager to
//! prepare (it checks the ports on the NAS), answers the browser, pauses
//! its running syncs and lets the manager go on. The manager then stops
//! this container and creates it again with the new ports, or puts the old
//! one back when the new one does not come up. Whichever process runs
//! afterwards asks the manager how it ended and records that once: the
//! audit entry, the administrators' notification, the paused syncs.
//!
//! The record is a file under `<data>/port-changes/` (not the catalog, like
//! the upgrade journal), written by one process at a time: the one that
//! started the change until it hands over, then the one that runs after
//! the container was replaced. Records are kept for 30 days.

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;

use http::StatusCode;
use icv_catalog::{Actor, AuditEntry};
use serde::{Deserialize, Serialize};
use serde_json::json;
use utoipa::ToSchema;

use crate::auth::SessionAuth;
use crate::error::{ApiError, ApiResult};
use crate::messages::{self as m, Message, Notice};
use crate::routes::views::UserSummary;
use crate::state::AppState;
use crate::updates::install::{self, Manager};
use crate::updates::qpkg::{
    ManagerClient, ManagerError, ManagerNetwork, PortProblem, PortSet, PortsCheck, PortsJob,
    PortsJobFailure, PortsOrder, PortsWanted,
};
use crate::updates::record::{PausedAccount, StartedBy};
use crate::updates::store::write_atomic;
use crate::util::{now_ms, parse_rfc3339, rfc3339, rfc3339_opt};

/// The folder of the records, in the data folder.
pub const DIR: &str = "port-changes";
/// How long finished records are kept.
const KEEP_MS: i64 = 30 * 24 * 3600 * 1000;
/// Lines kept in a record's log.
const MAX_LOG: usize = 200;

/// How a port change stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum ChangeState {
    /// The manager accepted; the service pauses its syncs, then lets it go on.
    Starting,
    /// The manager creates the container again.
    Moving,
    Succeeded,
    /// The new container did not come up; the previous ports are back.
    RolledBack,
    /// Nothing changed.
    NotStarted,
}

impl ChangeState {
    pub fn finished(self) -> bool {
        matches!(self, Self::Succeeded | Self::RolledBack | Self::NotStarted)
    }
}

/// Why a port change ended without the new ports.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(default, rename_all = "camelCase")]
pub struct PortFailure {
    /// `port_in_use`, `health_timeout`, `out_of_memory`, `exited`,
    /// `manager_unreachable`, `cancelled` or `unknown`.
    pub reason: String,
    /// With `port_in_use`: `httpPort` or `httpsPort`.
    pub field: Option<String>,
    pub port: Option<u16>,
    /// With `port_in_use`: `qts`, `container` or `program`.
    pub by: Option<String>,
    pub name: Option<String>,
    /// With `health_timeout`.
    pub seconds: Option<u64>,
    /// With `exited`.
    pub exit_code: Option<i64>,
}

impl PortFailure {
    fn reason(reason: &str) -> Self {
        Self {
            reason: reason.to_owned(),
            ..Self::default()
        }
    }

    fn from_manager(f: Option<&PortsJobFailure>, fallback: &str) -> Self {
        let Some(f) = f else {
            return Self::reason(fallback);
        };
        let known = [
            "port_in_use",
            "health_timeout",
            "out_of_memory",
            "exited",
            "unknown",
        ];
        Self {
            reason: if known.contains(&f.reason.as_str()) {
                f.reason.clone()
            } else {
                "unknown".into()
            },
            field: f
                .field
                .clone()
                .filter(|x| x == "httpPort" || x == "httpsPort"),
            port: f.port,
            by: f.by.clone(),
            name: f.name.clone(),
            seconds: f.seconds,
            exit_code: f.exit_code,
        }
    }
}

/// A port change as kept in the data folder (format 1; later versions
/// keep reading it).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Record {
    pub format: u32,
    pub id: String,
    pub from: PortSet,
    pub to: PortSet,
    pub started_at: i64,
    pub started_by: Option<StartedBy>,
    pub state: ChangeState,
    /// The manager's step while moving, as last seen.
    #[serde(default)]
    pub step: Option<String>,
    #[serde(default)]
    pub paused_accounts: Vec<PausedAccount>,
    /// When the manager was told to go on.
    #[serde(default)]
    pub handed_over_at: Option<i64>,
    #[serde(default)]
    pub stopped_at: Option<i64>,
    #[serde(default)]
    pub restarted_at: Option<i64>,
    #[serde(default)]
    pub finished_at: Option<i64>,
    #[serde(default)]
    pub failure: Option<PortFailure>,
    /// The audit entry, notification and paused syncs are done.
    #[serde(default)]
    pub settled_at: Option<i64>,
    #[serde(default)]
    pub log: Vec<String>,
}

impl Record {
    fn push_log(&mut self, line: &str) {
        self.log.push(format!("{} {line}", rfc3339(now_ms())));
        if self.log.len() > MAX_LOG {
            let extra = self.log.len() - MAX_LOG;
            self.log.drain(..extra);
        }
    }
}

/// A port change, as the website shows it.
#[derive(Debug, Clone, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PortChange {
    pub id: String,
    pub state: ChangeState,
    /// The manager's step while `moving`: `check`, `stop`, `start`,
    /// `verify`, `rollback`.
    pub step: Option<String>,
    pub from: PortSet,
    pub to: PortSet,
    pub started_at: String,
    pub started_by: Option<UserSummary>,
    /// When the website went away.
    pub stopped_at: Option<String>,
    /// When it came back (the new container, or the old one).
    pub restarted_at: Option<String>,
    pub finished_at: Option<String>,
    /// How long the website was away.
    pub down_seconds: Option<u64>,
    /// Syncs paused for the change (continued afterwards).
    pub paused_syncs: usize,
    pub failure: Option<PortFailure>,
    /// English, one entry per line, each starting with its time: the
    /// service's and the manager's.
    pub log: Vec<String>,
}

impl PortChange {
    pub fn of(r: &Record) -> Self {
        Self {
            id: r.id.clone(),
            state: r.state,
            step: if r.state == ChangeState::Moving {
                r.step.clone()
            } else {
                None
            },
            from: r.from,
            to: r.to,
            started_at: rfc3339(r.started_at),
            started_by: r.started_by.as_ref().map(|s| UserSummary {
                id: s.id.clone(),
                username: s.username.clone(),
                display_name: s.display_name.clone(),
                avatar_color: s.avatar_color,
            }),
            stopped_at: rfc3339_opt(r.stopped_at),
            restarted_at: rfc3339_opt(r.restarted_at),
            finished_at: rfc3339_opt(r.finished_at),
            down_seconds: match (r.stopped_at, r.restarted_at) {
                (Some(a), Some(b)) if b >= a => u64::try_from((b - a + 500) / 1000).ok(),
                _ => None,
            },
            paused_syncs: r.paused_accounts.len(),
            failure: r.failure.clone(),
            log: r.log.clone(),
        }
    }
}

/// The records on disk.
#[derive(Clone)]
pub struct Journal {
    dir: PathBuf,
}

impl Journal {
    pub fn new(data_dir: &Path) -> Self {
        Self {
            dir: data_dir.join(DIR),
        }
    }

    fn valid_id(id: &str) -> bool {
        id.len() > 1
            && id.len() <= 64
            && id.starts_with('p')
            && id[1..].bytes().all(|b| b.is_ascii_digit())
    }

    pub fn new_id(now_ms: i64) -> String {
        format!("p{now_ms}")
    }

    fn path(&self, id: &str) -> PathBuf {
        self.dir.join(format!("{id}.json"))
    }

    pub fn load(&self, id: &str) -> Option<Record> {
        if !Self::valid_id(id) {
            return None;
        }
        let bytes = std::fs::read(self.path(id)).ok()?;
        serde_json::from_slice::<Record>(&bytes)
            .ok()
            .filter(|r| r.format == 1 && r.id == id)
    }

    pub fn save(&self, r: &Record) -> std::io::Result<()> {
        std::fs::create_dir_all(&self.dir)?;
        let bytes = serde_json::to_vec_pretty(r).map_err(std::io::Error::other)?;
        write_atomic(&self.path(&r.id), &bytes)
    }

    /// The ids on disk, oldest first.
    fn ids(&self) -> Vec<String> {
        let mut ids: Vec<(i64, String)> = std::fs::read_dir(&self.dir)
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|e| {
                let name = e.file_name().to_string_lossy().into_owned();
                let id = name.strip_suffix(".json")?.to_owned();
                if !Self::valid_id(&id) {
                    return None;
                }
                Some((id[1..].parse().ok()?, id))
            })
            .collect();
        ids.sort();
        ids.into_iter().map(|(_, id)| id).collect()
    }

    pub fn latest(&self) -> Option<Record> {
        self.ids().iter().rev().find_map(|id| self.load(id))
    }

    /// Removes settled records older than 30 days.
    fn prune(&self, now: i64) {
        for id in self.ids() {
            if let Some(r) = self.load(&id)
                && r.settled_at.is_some()
                && now - r.finished_at.unwrap_or(r.started_at) > KEEP_MS
            {
                let _ = std::fs::remove_file(self.path(&id));
            }
        }
    }
}

/// What the running server keeps about port changes.
pub(crate) struct Ports {
    journal: Journal,
    /// One start at a time.
    starting: tokio::sync::Mutex<()>,
    /// The change this process prepares (before handing over).
    preparing: Mutex<Option<String>>,
    /// Wakes the watcher.
    wake: tokio::sync::Notify,
    /// The package's manager, as configured (looked up once).
    manager: std::sync::OnceLock<Option<Manager>>,
}

impl Ports {
    pub(crate) fn new(data_dir: &Path) -> Self {
        Self {
            journal: Journal::new(data_dir),
            starting: tokio::sync::Mutex::new(()),
            preparing: Mutex::new(None),
            wake: tokio::sync::Notify::new(),
            manager: std::sync::OnceLock::new(),
        }
    }

    fn preparing(&self) -> Option<String> {
        self.preparing
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    /// Clears the change being prepared, if it is still `id`.
    fn done_preparing(&self, id: &str) {
        let mut p = self
            .preparing
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if p.as_deref() == Some(id) {
            *p = None;
        }
    }

    fn set_preparing(&self, id: Option<String>) {
        *self
            .preparing
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = id;
    }
}

fn ports(state: &AppState) -> &Ports {
    &state.inner.ports
}

fn configured(state: &AppState) -> &Option<Manager> {
    ports(state).manager.get_or_init(|| {
        state
            .options()
            .updates
            .manager
            .clone()
            .or_else(install::manager_from_env)
    })
}

/// The package's manager, when the package runs the service.
pub(crate) fn manager(state: &AppState) -> Option<Manager> {
    configured(state).clone()
}

/// Whether the QNAP package runs the service.
pub(crate) fn packaged(state: &AppState) -> bool {
    configured(state).is_some()
}

/// Whether a port change is under way (an upgrade waits for it).
pub(crate) fn busy(state: &AppState) -> bool {
    ports(state).starting.try_lock().is_err()
        || ports(state).preparing().is_some()
        || ports(state)
            .journal
            .latest()
            .is_some_and(|r| r.settled_at.is_none())
}

fn not_packaged() -> ApiError {
    ApiError::new(StatusCode::CONFLICT, "network.not_packaged")
}

fn unreachable_error() -> ApiError {
    ApiError::new(
        StatusCode::SERVICE_UNAVAILABLE,
        "network.manager_unreachable",
    )
}

fn unsupported() -> ApiError {
    ApiError::new(StatusCode::CONFLICT, "network.ports_unsupported")
}

fn manager_busy() -> ApiError {
    ApiError::new(StatusCode::CONFLICT, "network.manager_busy")
}

// ------------------------------------------------------------ the package

/// What the manager says about the network (`GET /network`).
#[derive(Debug, Clone, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PackagePorts {
    /// `nas` (the NAS's address, ports mapped) or `own` (its own address).
    pub mode: String,
    /// With `own`: `fixed` or `dhcp`.
    pub addressing: Option<String>,
    pub http_port: u16,
    pub https_port: u16,
    /// The NAS side of the mapping; null with `own`.
    pub nas_http_port: Option<u16>,
    pub nas_https_port: Option<u16>,
    pub min_port: u16,
    pub max_port: u16,
    /// The NAS side may follow only to this port or higher.
    pub min_nas_port: u16,
}

impl From<ManagerNetwork> for PackagePorts {
    fn from(n: ManagerNetwork) -> Self {
        let own = n.mode == "own";
        Self {
            mode: if own { "own" } else { "nas" }.into(),
            addressing: if own {
                n.addressing
                    .filter(|a| a == "fixed" || a == "dhcp")
                    .or(Some("fixed".into()))
            } else {
                None
            },
            http_port: n.http_port,
            https_port: n.https_port,
            nas_http_port: if own { None } else { n.nas_http_port },
            nas_https_port: if own { None } else { n.nas_https_port },
            min_port: n.min_port,
            max_port: n.max_port,
            min_nas_port: n.min_nas_port,
        }
    }
}

/// `GET /settings/network/package`.
#[derive(Debug, Clone, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PackageNetwork {
    /// The manager answered.
    pub reachable: bool,
    /// Its capabilities include `ports`.
    pub can_change_ports: bool,
    /// The package's version, when it answered.
    pub manager_version: Option<String>,
    /// Without `ports`: the newest package release the update check
    /// knows, when it is newer than the one installed.
    pub required_package: Option<String>,
    /// When it answered and can change ports.
    pub network: Option<PackagePorts>,
    /// The latest port change (kept 30 days).
    pub change: Option<PortChange>,
}

pub(crate) async fn package(state: &AppState) -> ApiResult<PackageNetwork> {
    let Some(m) = manager(state) else {
        return Err(not_packaged());
    };
    let change = ports(state).journal.latest().map(|r| PortChange::of(&r));
    let client = ManagerClient::quick(&m);
    let info = match client.info().await {
        Ok(i) => i,
        Err(e) => {
            tracing::info!(error = %e, "the package's manager did not answer");
            return Ok(PackageNetwork {
                reachable: false,
                can_change_ports: false,
                manager_version: None,
                required_package: None,
                network: None,
                change,
            });
        }
    };
    let can = info.can_change_ports();
    let required_package = if can {
        None
    } else {
        crate::updates::newest_package_release(state).filter(|v| {
            crate::updates::release::compare(v, &info.manager) == std::cmp::Ordering::Greater
        })
    };
    let network = if can {
        match client.network().await {
            Ok(n) => Some(PackagePorts::from(n)),
            Err(e) => {
                tracing::info!(error = %e, "the package's manager did not say how the network is");
                return Ok(PackageNetwork {
                    reachable: false,
                    can_change_ports: true,
                    manager_version: Some(info.manager),
                    required_package: None,
                    network: None,
                    change,
                });
            }
        }
    } else {
        None
    };
    Ok(PackageNetwork {
        reachable: true,
        can_change_ports: can,
        manager_version: Some(info.manager),
        required_package,
        network,
        change,
    })
}

/// The ports asked for.
#[derive(Debug, Clone, Copy, Deserialize, ToSchema)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct PortsRequest {
    pub http_port: u16,
    pub https_port: u16,
}

/// The ports after a change.
#[derive(Debug, Clone, Copy, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PortsAfterView {
    pub http_port: u16,
    pub https_port: u16,
    pub nas_http_port: Option<u16>,
    pub nas_https_port: Option<u16>,
    /// A port people use changes.
    pub address_changes: bool,
}

/// `POST /settings/network/ports/check`.
#[derive(Debug, Clone, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PortCheck {
    pub ok: bool,
    /// By field: `httpPort`, `httpsPort`.
    pub problems: std::collections::BTreeMap<String, PortProblem>,
    pub result: PortsAfterView,
}

impl From<PortsCheck> for PortCheck {
    fn from(c: PortsCheck) -> Self {
        let problems: std::collections::BTreeMap<String, PortProblem> = c
            .problems
            .into_iter()
            .filter(|(k, _)| k == "httpPort" || k == "httpsPort")
            .collect();
        Self {
            ok: problems.is_empty(),
            problems,
            result: PortsAfterView {
                http_port: c.result.ports.http_port,
                https_port: c.result.ports.https_port,
                nas_http_port: c.result.ports.nas_http_port,
                nas_https_port: c.result.ports.nas_https_port,
                address_changes: c.result.address_changes,
            },
        }
    }
}

/// The manager's view of the ports, for a request that needs it to change
/// them.
async fn ready_manager(state: &AppState) -> ApiResult<(Manager, ManagerClient)> {
    let Some(m) = manager(state) else {
        return Err(not_packaged());
    };
    let client = ManagerClient::quick(&m);
    let info = client.info().await.map_err(|e| {
        tracing::info!(error = %e, "the package's manager did not answer");
        unreachable_error()
    })?;
    if !info.can_change_ports() {
        return Err(unsupported());
    }
    Ok((m, client))
}

pub(crate) async fn check(state: &AppState, wanted: PortsRequest) -> ApiResult<PortCheck> {
    let (_, client) = ready_manager(state).await?;
    let c = client
        .check_ports(&PortsWanted {
            http_port: wanted.http_port,
            https_port: wanted.https_port,
        })
        .await
        .map_err(|e| match e {
            ManagerError::Refused { status: 404, .. } => unsupported(),
            e => {
                tracing::info!(error = %e, "the package's manager did not check the ports");
                unreachable_error()
            }
        })?;
    Ok(PortCheck::from(c))
}

// ---------------------------------------------------------------- start

/// A refusal of `POST /network/ports`, as the website gets it.
fn refused(e: ManagerError, wanted: PortsRequest) -> ApiError {
    let ManagerError::Refused { status, code, body } = e else {
        tracing::info!(error = %e, "the package's manager did not answer");
        return unreachable_error();
    };
    let field = body
        .field
        .clone()
        .filter(|f| f == "httpPort" || f == "httpsPort")
        .unwrap_or_else(|| "httpsPort".into());
    let port = if field == "httpPort" {
        wanted.http_port
    } else {
        wanted.https_port
    };
    let unavailable = || ApiError::new(StatusCode::CONFLICT, "network.port_unavailable");
    match (status, code.as_str()) {
        (409, "busy") => manager_busy(),
        (409, "unchanged") => ApiError::new(StatusCode::CONFLICT, "network.ports_unchanged"),
        (409, "port_in_use") => unavailable().field_message(
            &field,
            "network.nas_port_in_use",
            Message::new(m::NAS_PORT_IN_USE)
                .arg("port", port)
                .arg("by", body.by.clone().unwrap_or_else(|| "program".into()))
                .arg("name", body.name.clone()),
        ),
        (422, "invalid_port") => match body.reason.as_deref() {
            Some("same") => unavailable().field(&field, "network.ports_equal"),
            Some("reserved") => unavailable().field_message(
                &field,
                "network.nas_port_reserved",
                Message::new(m::NAS_PORT_RESERVED)
                    .arg("min", body.min.unwrap_or(1024))
                    .arg("max", body.max.unwrap_or(65535)),
            ),
            _ => unavailable().field(&field, "network.port_invalid"),
        },
        (404, _) => unsupported(),
        _ => {
            tracing::warn!(
                status,
                code,
                "the package's manager refused the port change"
            );
            unreachable_error()
        }
    }
}

/// Starts a port change (administrators). Answers once the manager has
/// accepted it; pausing the syncs and letting the manager go on follow in
/// the background.
pub(crate) async fn start(
    state: &AppState,
    who: &SessionAuth,
    wanted: PortsRequest,
) -> ApiResult<PortChange> {
    let Ok(_one) = ports(state).starting.try_lock() else {
        return Err(manager_busy());
    };
    let (_m, client) = ready_manager(state).await?;
    if crate::updates::upgrade_busy(state)
        || ports(state).preparing().is_some()
        || ports(state)
            .journal
            .latest()
            .is_some_and(|r| r.settled_at.is_none())
    {
        return Err(manager_busy());
    }
    let current = client.network().await.map_err(|e| {
        tracing::info!(error = %e, "the package's manager did not say how the network is");
        unreachable_error()
    })?;
    let now = now_ms();
    let id = Journal::new_id(now);
    let o = &state.options().updates;
    let job = client
        .order_ports(&PortsOrder {
            id: id.clone(),
            http_port: wanted.http_port,
            https_port: wanted.https_port,
            health_timeout_seconds: o.health_timeout.as_secs(),
            stop_timeout_seconds: o.stop_timeout.as_secs(),
        })
        .await
        .map_err(|e| refused(e, wanted))?;
    let from = current.ports();
    let to = job.to.unwrap_or_else(|| follow(&current, wanted));
    let mut record = Record {
        format: 1,
        id: id.clone(),
        from,
        to,
        started_at: now,
        started_by: Some(StartedBy {
            id: who.user.id.to_string(),
            username: who.user.username.clone(),
            display_name: who.user.display_name.clone(),
            avatar_color: UserSummary::from(&who.user).avatar_color,
        }),
        state: ChangeState::Starting,
        step: None,
        paused_accounts: Vec::new(),
        handed_over_at: None,
        stopped_at: None,
        restarted_at: None,
        finished_at: None,
        failure: None,
        settled_at: None,
        log: Vec::new(),
    };
    record.push_log(&format!(
        "Asked the QNAP package to change the ports: HTTP {} to {}, HTTPS {} to {}",
        from.http_port, to.http_port, from.https_port, to.https_port
    ));
    let j = &ports(state).journal;
    j.prune(now);
    j.save(&record).map_err(ApiError::internal)?;
    ports(state).set_preparing(Some(id.clone()));
    crate::routes::session::audit(
        state,
        who.actor(),
        AuditEntry::new("network.ports_change").detail(json!({
            "change": id,
            "from": {"httpPort": from.http_port, "httpsPort": from.https_port},
            "to": {"httpPort": to.http_port, "httpsPort": to.https_port},
        })),
    )
    .await;
    let view = PortChange::of(&record);
    let st = state.clone();
    tokio::spawn(async move {
        let id = record.id.clone();
        hand_over(&st, record).await;
        ports(&st).done_preparing(&id);
        ports(&st).wake.notify_one();
    });
    Ok(view)
}

/// The ports after the change by the protocol's rule (when the manager's
/// answer does not say).
fn follow(n: &ManagerNetwork, wanted: PortsRequest) -> PortSet {
    let side = |service: u16, nas: Option<u16>, new: u16| match nas {
        Some(x) if x == service && n.mode == "nas" => Some(new),
        other => other,
    };
    PortSet {
        http_port: wanted.http_port,
        https_port: wanted.https_port,
        nas_http_port: side(n.http_port, n.nas_http_port, wanted.http_port),
        nas_https_port: side(n.https_port, n.nas_https_port, wanted.https_port),
    }
}

/// Pauses the syncs and lets the manager go on; on failure, puts things
/// back and records that nothing changed.
async fn hand_over(state: &AppState, mut record: Record) {
    let j = ports(state).journal.clone();
    // The browser gets its answer first.
    tokio::time::sleep(Duration::from_millis(250)).await;
    record.paused_accounts = crate::updates::pause_syncs(state).await;
    if !record.paused_accounts.is_empty() {
        let n = record.paused_accounts.len();
        record.push_log(&format!("Paused {n} running syncs at a safe point"));
    }
    save(&j, &record);
    let Some(m) = manager(state) else {
        return not_started(state, record, PortFailure::reason("manager_unreachable")).await;
    };
    let client = ManagerClient::new(&m);
    match client.proceed_ports(&record.id).await {
        Ok(job) => {
            record.handed_over_at = Some(now_ms());
            record.state = ChangeState::Moving;
            record.step = job.step.clone().or(Some("stop".into()));
            record.push_log("The QNAP package creates the container again with the new ports");
            save(&j, &record);
            ports(state).done_preparing(&record.id);
        }
        Err(e) => {
            tracing::warn!(error = %e, "the package's manager did not go on with the port change");
            let reason = match &e {
                ManagerError::Refused { code, .. } if code == "wrong_state" => "cancelled",
                _ => "manager_unreachable",
            };
            let _ = client.cancel_ports(&record.id).await;
            not_started(state, record, PortFailure::reason(reason)).await;
        }
    }
}

async fn not_started(state: &AppState, mut record: Record, failure: PortFailure) {
    // Final from here: a new change may start once this one is recorded.
    ports(state).done_preparing(&record.id);
    record.push_log(&format!(
        "The port change did not start ({}); nothing changed",
        failure.reason
    ));
    record.state = ChangeState::NotStarted;
    record.failure = Some(failure);
    record.finished_at = Some(now_ms());
    save(&ports(state).journal, &record);
    settle(state, record).await;
}

fn save(j: &Journal, r: &Record) {
    if let Err(e) = j.save(r) {
        tracing::warn!(error = %e, "cannot write the port change's record");
    }
}

// ----------------------------------------------------------- following

/// One port change, with what the manager says now while it is moving.
pub(crate) async fn get(state: &AppState, id: &str) -> ApiResult<PortChange> {
    let Some(r) = ports(state).journal.load(id) else {
        return Err(ApiError::not_found());
    };
    let mut view = PortChange::of(&r);
    if r.state == ChangeState::Moving
        && let Some(m) = manager(state)
        && let Ok(job) = ManagerClient::quick(&m).ports_job(id).await
    {
        if job.step.is_some() {
            view.step.clone_from(&job.step);
        }
        if let Some(t) = job.stopped_at.as_deref().and_then(parse_rfc3339) {
            view.stopped_at = Some(rfc3339(t));
        }
    }
    Ok(view)
}

/// Looks at the latest port change once; returns whether it is still
/// under way.
pub(crate) async fn watch_once(state: &AppState) -> bool {
    let j = ports(state).journal.clone();
    let Some(mut r) = j.latest() else {
        return false;
    };
    if r.settled_at.is_some() {
        return false;
    }
    if r.state.finished() {
        settle(state, r).await;
        return false;
    }
    if r.handed_over_at.is_none() {
        if ports(state).preparing().as_deref() == Some(r.id.as_str()) {
            return true;
        }
        // The process that started it stopped before handing over.
        if let Some(m) = manager(state) {
            let _ = ManagerClient::new(&m).cancel_ports(&r.id).await;
        }
        r.push_log("The service stopped before the port change could go on");
        r.state = ChangeState::NotStarted;
        r.failure = Some(PortFailure::reason("cancelled"));
        r.finished_at = Some(now_ms());
        save(&j, &r);
        settle(state, r).await;
        return false;
    }
    let Some(m) = manager(state) else {
        decide_alone(state, r).await;
        return false;
    };
    match ManagerClient::new(&m).ports_job(&r.id).await {
        Ok(job) => {
            if !job.finished() {
                let step = job.step.clone();
                let stopped = job.stopped_at.as_deref().and_then(parse_rfc3339);
                if step != r.step || (stopped.is_some() && r.stopped_at.is_none()) {
                    r.step = step;
                    r.stopped_at = r.stopped_at.or(stopped);
                    save(&j, &r);
                }
                return true;
            }
            finish_from_job(state, r, &job).await;
            false
        }
        Err(e) => {
            // A manager silent this long after taking over (ten minutes, as
            // for upgrades) leaves the outcome to the ports this process
            // listens on.
            let since = r.handed_over_at.unwrap_or(r.started_at);
            let gone = i64::try_from(state.options().updates.runner_gone_after.as_millis())
                .unwrap_or(60_000)
                .saturating_mul(10);
            if now_ms() - since > gone {
                tracing::warn!(error = %e, "the package's manager stopped answering about the port change");
                decide_alone(state, r).await;
                return false;
            }
            true
        }
    }
}

async fn finish_from_job(state: &AppState, mut r: Record, job: &PortsJob) {
    let now = now_ms();
    r.stopped_at = job
        .stopped_at
        .as_deref()
        .and_then(parse_rfc3339)
        .or(r.stopped_at);
    r.restarted_at = job
        .restarted_at
        .as_deref()
        .and_then(parse_rfc3339)
        .or(r.restarted_at);
    if let Some(to) = job.to {
        r.to = to;
    }
    for line in job.log.iter().take(MAX_LOG) {
        if !r.log.contains(line) {
            r.log.push(line.clone());
        }
    }
    match job.state.as_str() {
        "succeeded" => {
            r.state = ChangeState::Succeeded;
            r.restarted_at = r.restarted_at.or(Some(now));
        }
        "rolled_back" => {
            r.state = ChangeState::RolledBack;
            r.failure = Some(PortFailure::from_manager(job.failure.as_ref(), "unknown"));
            r.restarted_at = r.restarted_at.or(Some(now));
        }
        "failed" if r.stopped_at.is_some() => {
            r.state = ChangeState::RolledBack;
            r.failure = Some(PortFailure::from_manager(job.failure.as_ref(), "unknown"));
        }
        "cancelled" => {
            r.state = ChangeState::NotStarted;
            r.failure = Some(PortFailure::reason("cancelled"));
        }
        _ => {
            r.state = ChangeState::NotStarted;
            r.failure = Some(PortFailure::from_manager(job.failure.as_ref(), "unknown"));
        }
    }
    r.finished_at = Some(now);
    save(&ports(state).journal, &r);
    settle(state, r).await;
}

/// The manager is gone: the ports this process listens on say how it
/// ended.
async fn decide_alone(state: &AppState, mut r: Record) {
    let snap = state.network().snapshot();
    let http = snap.http_addr.map(|a| a.port());
    let on_new = http == Some(r.to.http_port)
        && (snap.https_addr.is_none()
            || snap.https_addr.map(|a| a.port()) == Some(r.to.https_port))
        && (r.to.http_port != r.from.http_port || r.to.https_port != r.from.https_port);
    let now = now_ms();
    if on_new {
        r.push_log("The QNAP package stopped answering; the service runs on the new ports, so the change counts as done");
        r.state = ChangeState::Succeeded;
    } else {
        r.push_log("The QNAP package stopped answering; the service runs on the previous ports");
        r.state = ChangeState::RolledBack;
        r.failure = Some(PortFailure::reason("unknown"));
    }
    r.restarted_at = r.restarted_at.or(Some(now));
    r.finished_at = Some(now);
    save(&ports(state).journal, &r);
    settle(state, r).await;
}

/// Records the outcome once: audit entry, notification, paused syncs.
async fn settle(state: &AppState, mut r: Record) {
    if r.settled_at.is_some() {
        return;
    }
    r.settled_at = Some(now_ms());
    if let Err(e) = ports(state).journal.save(&r) {
        tracing::warn!(error = %e, "cannot write the port change's record");
        return;
    }
    let detail = json!({
        "change": r.id,
        "outcome": r.state,
        "from": {"httpPort": r.from.http_port, "httpsPort": r.from.https_port},
        "to": {"httpPort": r.to.http_port, "httpsPort": r.to.https_port},
        "reason": r.failure.as_ref().map(|f| f.reason.clone()),
    });
    if r.state == ChangeState::Succeeded {
        tracing::info!(
            http = r.to.http_port,
            https = r.to.https_port,
            "the ports changed"
        );
        crate::routes::session::audit(
            state,
            Actor::system(),
            AuditEntry::new("network.ports_changed").detail(detail),
        )
        .await;
        let n = Notice::new(
            m::NOTE_PORTS_CHANGED_TITLE,
            Some(m::NOTE_PORTS_CHANGED_BODY),
        )
        .arg("http", r.to.http_port)
        .arg("https", r.to.https_port);
        crate::notify_admins(state, "network.ports_changed", "success", n, None).await;
    } else {
        tracing::warn!(
            reason = r.failure.as_ref().map_or("unknown", |f| f.reason.as_str()),
            "the ports did not change"
        );
        crate::routes::session::audit(
            state,
            Actor::system(),
            AuditEntry::new("network.ports_rolled_back").detail(detail),
        )
        .await;
        let n = Notice::new(
            m::NOTE_PORTS_ROLLED_BACK_TITLE,
            Some(m::NOTE_PORTS_ROLLED_BACK_BODY),
        )
        .arg("http", r.from.http_port)
        .arg("https", r.from.https_port);
        crate::notify_admins(state, "network.ports_rolled_back", "error", n, None).await;
    }
    crate::updates::resume_accounts(state, &r.paused_accounts, true).await;
}

/// Follows an unfinished port change: often while one is under way,
/// slowly otherwise.
pub(crate) async fn background_loop(state: AppState) {
    loop {
        let active = watch_once(&state).await;
        let wait = if active {
            state.options().updates.watch_every
        } else {
            Duration::from_secs(30)
        };
        tokio::select! {
            () = tokio::time::sleep(wait) => {}
            () = ports(&state).wake.notified() => {}
            () = state.inner.stop.cancelled() => return,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record(id: &str) -> Record {
        Record {
            format: 1,
            id: id.into(),
            from: PortSet {
                http_port: 8484,
                https_port: 8485,
                nas_http_port: Some(8484),
                nas_https_port: Some(8485),
            },
            to: PortSet {
                http_port: 8484,
                https_port: 9443,
                nas_http_port: Some(8484),
                nas_https_port: Some(9443),
            },
            started_at: 1_764_000_000_000,
            started_by: None,
            state: ChangeState::Moving,
            step: Some("verify".into()),
            paused_accounts: Vec::new(),
            handed_over_at: Some(1_764_000_001_000),
            stopped_at: Some(1_764_000_002_000),
            restarted_at: Some(1_764_000_050_000),
            finished_at: None,
            failure: None,
            settled_at: None,
            log: Vec::new(),
        }
    }

    #[test]
    fn records_round_trip_and_only_their_ids_are_read() {
        let dir = std::env::temp_dir().join(format!(
            "icv-ports-{}-{}",
            std::process::id(),
            crate::util::random_token()
        ));
        let j = Journal::new(&dir);
        assert!(j.latest().is_none());
        j.save(&record("p1764000000000")).unwrap();
        j.save(&record("p1764000000900")).unwrap();
        assert_eq!(j.latest().unwrap().id, "p1764000000900");
        for bad in ["../x", "u1", "p", "p12a", ""] {
            assert!(j.load(bad).is_none(), "{bad}");
        }
        let v = PortChange::of(&j.load("p1764000000000").unwrap());
        assert_eq!(v.down_seconds, Some(48));
        assert_eq!(v.step.as_deref(), Some("verify"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_nas_side_follows_only_when_it_was_the_same_number() {
        let n = ManagerNetwork {
            mode: "nas".into(),
            addressing: None,
            http_port: 8484,
            https_port: 8485,
            nas_http_port: Some(9000),
            nas_https_port: Some(8485),
            min_port: 1,
            max_port: 65535,
            min_nas_port: 1024,
        };
        let after = follow(
            &n,
            PortsRequest {
                http_port: 8080,
                https_port: 9443,
            },
        );
        assert_eq!(after.nas_http_port, Some(9000));
        assert_eq!(after.nas_https_port, Some(9443));
    }
}
