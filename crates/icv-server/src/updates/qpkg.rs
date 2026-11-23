//! The service's side of the QNAP package's upgrade protocol
//! (docs/package-manager-protocol.md): it asks the package's manager to
//! fetch the new image, backs up the database itself, then asks the
//! manager to replace the container, and relays the manager's progress
//! into the upgrade journal.

use std::time::Duration;

use serde::{Deserialize, Serialize};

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
        body: ManagerProblem,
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
        let http = reqwest::Client::builder()
            .user_agent("icloud-vault")
            .timeout(Duration::from_secs(20))
            .connect_timeout(Duration::from_secs(5))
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
                body,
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
        };
        assert!(supports(&info, "0.2.5"));
        assert!(supports(&info, "0.2.0-beta.1"));
        assert!(!supports(&info, "0.3.0"));
        assert!(!supports(&info, "nonsense"));
    }
}
