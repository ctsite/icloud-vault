//! The service's side of the QNAP package's protocol
//! (docs/package-manager-protocol.md). Upgrades: it asks the package's
//! manager to fetch the new image, backs up the database itself, then asks
//! the manager to replace the container, and relays the manager's progress
//! into the upgrade journal. Port changes ([`crate::ports`]): the same two
//! steps with new ports instead of a new image.

use std::time::Duration;

use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use super::install::Manager;

/// The protocol's version this service speaks.
pub const PROTOCOL: u32 = 1;

#[derive(Debug, thiserror::Error)]
pub enum ManagerError {
    #[error("the package's manager cannot be reached: {0}")]
    Unreachable(String),
    #[error("the package's manager refused: {status} {code}")]
    Refused {
        status: u16,
        code: String,
        body: Box<ManagerProblem>,
    },
    #[error("the package's manager answered something unreadable: {0}")]
    Invalid(String),
}

/// An error answer of the manager.
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ManagerProblem {
    pub code: String,
    /// `version_unsupported`: the oldest manager that can run the version.
    pub required_manager: Option<String>,
    pub detail: Option<String>,
    /// `port_in_use`, `invalid_port`: the port it is about.
    pub field: Option<String>,
    /// `port_in_use`: what uses it (`qts`, `container`, `program`).
    pub by: Option<String>,
    pub name: Option<String>,
    /// `invalid_port`: `out_of_range`, `same`, `reserved`.
    pub reason: Option<String>,
    pub min: Option<u32>,
    pub max: Option<u32>,
}

/// `GET /info`.
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ManagerInfo {
    pub protocol: u32,
    /// The package's own version.
    pub manager: String,
    /// The image versions it can run (SemVer requirement, `>=0.1.0, <0.3.0`).
    pub supported_images: String,
    /// What it does beyond upgrades (`ports`); a manager from before has
    /// none.
    #[serde(default)]
    pub capabilities: Vec<String>,
}

impl ManagerInfo {
    /// Whether it changes the website's ports.
    pub fn can_change_ports(&self) -> bool {
        self.protocol == PROTOCOL && self.capabilities.iter().any(|c| c == "ports")
    }
}

/// The four ports of a port change (`nas*` are `null` with its own address).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, Serialize, ToSchema)]
#[serde(default, rename_all = "camelCase")]
pub struct PortSet {
    /// The port Vault for iCloud listens on for HTTP.
    pub http_port: u16,
    pub https_port: u16,
    /// The NAS side of the mapping (the NAS's address only).
    pub nas_http_port: Option<u16>,
    pub nas_https_port: Option<u16>,
}

/// `GET /network`.
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ManagerNetwork {
    /// `nas` (the NAS's address, ports mapped) or `own` (its own address).
    pub mode: String,
    /// With `own`: `fixed` or `dhcp`.
    #[serde(default)]
    pub addressing: Option<String>,
    pub http_port: u16,
    pub https_port: u16,
    #[serde(default)]
    pub nas_http_port: Option<u16>,
    #[serde(default)]
    pub nas_https_port: Option<u16>,
    #[serde(default = "one")]
    pub min_port: u16,
    #[serde(default = "most")]
    pub max_port: u16,
    #[serde(default = "nas_floor")]
    pub min_nas_port: u16,
}

fn one() -> u16 {
    1
}

fn most() -> u16 {
    65535
}

fn nas_floor() -> u16 {
    1024
}

impl ManagerNetwork {
    pub fn ports(&self) -> PortSet {
        PortSet {
            http_port: self.http_port,
            https_port: self.https_port,
            nas_http_port: self.nas_http_port,
            nas_https_port: self.nas_https_port,
        }
    }
}

/// `POST /network/ports/check` and the ports of `POST /network/ports`.
#[derive(Debug, Clone, Copy, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PortsWanted {
    pub http_port: u16,
    pub https_port: u16,
}

/// One problem of a port check.
#[derive(Debug, Clone, Default, PartialEq, Deserialize, Serialize, ToSchema)]
#[serde(default, rename_all = "camelCase")]
pub struct PortProblem {
    /// `out_of_range`, `same`, `reserved` or `in_use`.
    pub code: String,
    /// `out_of_range`, `reserved`: the range allowed.
    pub min: Option<u32>,
    pub max: Option<u32>,
    /// `in_use`: `qts`, `container` or `program`.
    pub by: Option<String>,
    /// `in_use` by a container: its name.
    pub name: Option<String>,
}

/// The ports after a change, as a check works them out.
#[derive(Debug, Clone, Copy, Default, Deserialize, Serialize)]
#[serde(default, rename_all = "camelCase")]
pub struct PortsAfter {
    #[serde(flatten)]
    pub ports: PortSet,
    /// A port people use changes, so the address does.
    pub address_changes: bool,
}

/// The answer of `POST /network/ports/check`.
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(default, rename_all = "camelCase")]
pub struct PortsCheck {
    pub ok: bool,
    /// By field (`httpPort`, `httpsPort`).
    pub problems: std::collections::BTreeMap<String, PortProblem>,
    pub result: PortsAfter,
}

/// `POST /network/ports`.
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PortsOrder {
    pub id: String,
    pub http_port: u16,
    pub https_port: u16,
    pub health_timeout_seconds: u64,
    pub stop_timeout_seconds: u64,
}

/// `GET /network/ports/{id}`.
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(default, rename_all = "camelCase")]
pub struct PortsJob {
    pub id: String,
    /// `ready`, `running`, `succeeded`, `rolled_back`, `failed`,
    /// `cancelled`.
    pub state: String,
    /// `check`, `stop`, `start`, `verify`, `rollback`.
    pub step: Option<String>,
    pub from: Option<PortSet>,
    pub to: Option<PortSet>,
    pub stopped_at: Option<String>,
    pub restarted_at: Option<String>,
    pub failure: Option<PortsJobFailure>,
    pub log: Vec<String>,
}

impl PortsJob {
    pub fn finished(&self) -> bool {
        matches!(
            self.state.as_str(),
            "succeeded" | "rolled_back" | "failed" | "cancelled"
        )
    }
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize, Serialize)]
#[serde(default, rename_all = "camelCase")]
pub struct PortsJobFailure {
    /// `port_in_use`, `health_timeout`, `out_of_memory`, `exited`,
    /// `unknown`.
    pub reason: String,
    pub field: Option<String>,
    pub port: Option<u16>,
    pub by: Option<String>,
    pub name: Option<String>,
    pub seconds: Option<u64>,
    pub exit_code: Option<i64>,
}

/// `POST /upgrades`.
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpgradeOrder {
    pub id: String,
    pub from: String,
    pub to: String,
    pub image: String,
    pub health_timeout_seconds: u64,
    pub stop_timeout_seconds: u64,
}

/// `GET /upgrades/{id}`.
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ManagerJob {
    pub id: String,
    /// `preparing`, `ready`, `running`, `succeeded`, `rolled_back`,
    /// `cancelled`, `failed`.
    pub state: String,
    /// `download`, `stop`, `start`, `verify`, `rollback`.
    pub step: Option<String>,
    pub step_started_at: Option<String>,
    pub download: Option<JobDownload>,
    pub restarted_at: Option<String>,
    pub failure: Option<JobFailure>,
    pub log: Vec<String>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(default, rename_all = "camelCase")]
pub struct JobDownload {
    pub done_bytes: u64,
    pub total_bytes: u64,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(default, rename_all = "camelCase")]
pub struct JobFailure {
    /// `download_failed`, `health_timeout`, `out_of_memory`, `exited`,
    /// `unknown`.
    pub reason: String,
    pub seconds: Option<u64>,
    pub free_bytes: Option<u64>,
    pub exit_code: Option<i64>,
}

/// A client of the manager.
#[derive(Clone)]
pub struct ManagerClient {
    base: String,
    token: String,
    http: reqwest::Client,
}

impl ManagerClient {
    pub fn new(m: &Manager) -> Self {
        Self::with_timeout(m, Duration::from_secs(20))
    }

    /// For questions asked while a page waits: a few seconds at most.
    pub fn quick(m: &Manager) -> Self {
        Self::with_timeout(m, Duration::from_secs(4))
    }

    fn with_timeout(m: &Manager, timeout: Duration) -> Self {
        let http = reqwest::Client::builder()
            .user_agent("icloud-vault")
            .timeout(timeout)
            .connect_timeout(timeout.min(Duration::from_secs(5)))
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .unwrap_or_default();
        Self {
            base: m.url.trim_end_matches('/').to_owned(),
            token: m.token.clone(),
            http,
        }
    }

    async fn send<T: for<'de> Deserialize<'de>>(
        &self,
        req: reqwest::RequestBuilder,
    ) -> Result<T, ManagerError> {
        let res = req
            .bearer_auth(&self.token)
            .header("Accept", "application/json")
            .header("X-Icloud-Vault-Protocol", PROTOCOL.to_string())
            .send()
            .await
            .map_err(|e| ManagerError::Unreachable(e.without_url().to_string()))?;
        let status = res.status().as_u16();
        let bytes = res
            .bytes()
            .await
            .map_err(|e| ManagerError::Unreachable(e.without_url().to_string()))?;
        if !(200..300).contains(&status) {
            let body: ManagerProblem = serde_json::from_slice(&bytes).unwrap_or_default();
            return Err(ManagerError::Refused {
                status,
                code: body.code.clone(),
                body: Box::new(body),
            });
        }
        serde_json::from_slice(&bytes).map_err(|e| ManagerError::Invalid(e.to_string()))
    }

    pub async fn info(&self) -> Result<ManagerInfo, ManagerError> {
        self.send(self.http.get(format!("{}/info", self.base)))
            .await
    }

    pub async fn order(&self, o: &UpgradeOrder) -> Result<ManagerJob, ManagerError> {
        self.send(self.http.post(format!("{}/upgrades", self.base)).json(o))
            .await
    }

    pub async fn job(&self, id: &str) -> Result<ManagerJob, ManagerError> {
        self.send(self.http.get(format!("{}/upgrades/{id}", self.base)))
            .await
    }

    pub async fn proceed(&self, id: &str) -> Result<ManagerJob, ManagerError> {
        self.send(
            self.http
                .post(format!("{}/upgrades/{id}/proceed", self.base))
                .json(&serde_json::json!({})),
        )
        .await
    }

    pub async fn cancel(&self, id: &str) -> Result<ManagerJob, ManagerError> {
        self.send(self.http.delete(format!("{}/upgrades/{id}", self.base)))
            .await
    }

    pub async fn network(&self) -> Result<ManagerNetwork, ManagerError> {
        self.send(self.http.get(format!("{}/network", self.base)))
            .await
    }

    pub async fn check_ports(&self, p: &PortsWanted) -> Result<PortsCheck, ManagerError> {
        self.send(
            self.http
                .post(format!("{}/network/ports/check", self.base))
                .json(p),
        )
        .await
    }

    pub async fn order_ports(&self, o: &PortsOrder) -> Result<PortsJob, ManagerError> {
        self.send(
            self.http
                .post(format!("{}/network/ports", self.base))
                .json(o),
        )
        .await
    }

    pub async fn ports_job(&self, id: &str) -> Result<PortsJob, ManagerError> {
        self.send(self.http.get(format!("{}/network/ports/{id}", self.base)))
            .await
    }

    pub async fn proceed_ports(&self, id: &str) -> Result<PortsJob, ManagerError> {
        self.send(
            self.http
                .post(format!("{}/network/ports/{id}/proceed", self.base))
                .json(&serde_json::json!({})),
        )
        .await
    }

    pub async fn cancel_ports(&self, id: &str) -> Result<PortsJob, ManagerError> {
        self.send(
            self.http
                .delete(format!("{}/network/ports/{id}", self.base)),
        )
        .await
    }
}

/// Whether the manager can run `version`.
pub fn supports(info: &ManagerInfo, version: &str) -> bool {
    let (Ok(req), Some(v)) = (
        semver::VersionReq::parse(&info.supported_images),
        super::release::parse_version(version),
    ) else {
        return false;
    };
    // A pre-release counts as its release for the range.
    let mut plain = v.clone();
    plain.pre = semver::Prerelease::EMPTY;
    req.matches(&v) || req.matches(&plain)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn supported_ranges() {
        let info = ManagerInfo {
            protocol: 1,
            manager: "1.2.0".into(),
            supported_images: ">=0.1.0, <0.3.0".into(),
            capabilities: Vec::new(),
        };
        assert!(supports(&info, "0.2.5"));
        assert!(supports(&info, "0.2.0-beta.1"));
        assert!(!supports(&info, "0.3.0"));
        assert!(!supports(&info, "nonsense"));
    }

    #[test]
    fn a_manager_from_before_port_changes_still_reads() {
        let info: ManagerInfo = serde_json::from_str(
            r#"{"protocol": 1, "manager": "0.1.0", "supportedImages": ">=0.1.0, <0.2.0"}"#,
        )
        .unwrap();
        assert!(info.capabilities.is_empty());
        assert!(!info.can_change_ports());
        let info: ManagerInfo = serde_json::from_str(
            r#"{"protocol": 1, "manager": "0.2.0", "supportedImages": ">=0.1.0", "capabilities": ["ports", "later"]}"#,
        )
        .unwrap();
        assert!(info.can_change_ports());
    }
}
