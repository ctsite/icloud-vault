//! How this instance was installed, which decides who can upgrade it:
//!
//! * `qpkg`: the QNAP package created the container. It passes the address
//!   of its manager and a secret shared with it (`ICV_QPKG_MANAGER_URL`,
//!   `ICV_QPKG_TOKEN`); the manager replaces the container
//!   (docs/package-manager-protocol.md).
//! * `docker_socket`: the Docker socket is mounted at
//!   `/var/run/docker.sock`, it answers, and the service finds its own
//!   container through it, with the data folder mounted from outside: a
//!   short-lived helper container replaces this one.
//! * `manual`: anything else (or `ICV_UPGRADES=manual`): the website shows
//!   the commands to run on the host.

use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::Serialize;
use serde_json::Value;
use utoipa::ToSchema;

use super::docker::Docker;
use super::record::CodedMessage;
use crate::messages as m;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum InstallMode {
    Qpkg,
    DockerSocket,
    Manual,
}

/// The QNAP package's manager, as the package configured it.
#[derive(Debug, Clone)]
pub struct Manager {
    pub url: String,
    pub token: String,
}

/// This container, as Docker sees it.
#[derive(Debug, Clone)]
pub struct SelfContainer {
    pub id: String,
    pub name: String,
    /// The full inspection.
    pub inspect: Value,
}

/// What was found.
#[derive(Debug, Clone)]
pub struct Install {
    pub mode: InstallMode,
    /// Why upgrading from the website is not possible although it looked
    /// so (the socket is there but unusable, ...).
    pub problem: Option<CodedMessage>,
    pub manager: Option<Manager>,
    pub docker: Option<Docker>,
    pub container: Option<SelfContainer>,
}

impl Install {
    pub fn manual(problem: Option<CodedMessage>) -> Self {
        Self {
            mode: InstallMode::Manual,
            problem,
            manager: None,
            docker: None,
            container: None,
        }
    }
}

/// Where to look, and overrides for tests.
#[derive(Debug, Clone)]
pub struct InstallOptions {
    pub data_dir: PathBuf,
    pub socket: PathBuf,
    /// This container's id, when the caller knows it (tests); otherwise it
    /// is found from `/proc` and the host name.
    pub container_id: Option<String>,
    /// The package's manager, when the caller knows it (tests); otherwise
    /// from the environment.
    pub manager: Option<Manager>,
}

fn env(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|v| !v.trim().is_empty())
}

/// The package's manager, when the package configured one.
pub fn manager_from_env() -> Option<Manager> {
    let url = env("ICV_QPKG_MANAGER_URL")?;
    let token = env("ICV_QPKG_TOKEN").or_else(|| {
        env("ICV_QPKG_TOKEN_FILE")
            .and_then(|f| std::fs::read_to_string(f).ok())
            .map(|t| t.trim().to_owned())
            .filter(|t| !t.is_empty())
    })?;
    Some(Manager {
        url: url.trim().trim_end_matches('/').to_owned(),
        token,
    })
}

/// Looks at the environment, the socket and the container.
pub async fn detect(o: &InstallOptions) -> Install {
    if matches!(env("ICV_UPGRADES").as_deref(), Some("manual" | "off")) {
        return Install::manual(None);
    }
    if let Some(manager) = o.manager.clone().or_else(manager_from_env) {
        return Install {
            mode: InstallMode::Qpkg,
            problem: None,
            manager: Some(manager),
            docker: None,
            container: None,
        };
    }
    let Ok(meta) = std::fs::metadata(&o.socket) else {
        return Install::manual(None);
    };
    if !is_socket(&meta) {
        return Install::manual(None);
    }
    let docker = Docker::new(&o.socket);
    if let Err(e) = docker.ping().await {
        tracing::warn!(error = %e, "the Docker socket is mounted but cannot be used");
        return Install::manual(Some(CodedMessage::new(
            "install.socket_unusable",
            m::INSTALL_SOCKET_UNUSABLE,
        )));
    }
    let Some(container) = find_self(&docker, o.container_id.as_deref()).await else {
        return Install::manual(Some(CodedMessage::new(
            "install.container_unknown",
            m::INSTALL_CONTAINER_UNKNOWN,
        )));
    };
    if mount_source(&container.inspect, &o.data_dir).is_none() {
        let path = o.data_dir.display().to_string();
        return Install::manual(Some(
            CodedMessage::new("install.data_not_mounted", m::INSTALL_DATA_NOT_MOUNTED)
                .arg("path", path),
        ));
    }
    Install {
        mode: InstallMode::DockerSocket,
        problem: None,
        manager: None,
        docker: Some(docker),
        container: Some(container),
    }
}

#[cfg(unix)]
fn is_socket(meta: &std::fs::Metadata) -> bool {
    use std::os::unix::fs::FileTypeExt;
    meta.file_type().is_socket()
}

#[cfg(not(unix))]
fn is_socket(_meta: &std::fs::Metadata) -> bool {
    false
}

/// Ids this process's container may have: from the cgroup (version 1),
/// from the mounts Docker makes (`/var/lib/docker/containers/<id>/...`,
/// also with cgroup version 2), and the host name (Docker's default host
/// name is the id's first 12 characters).
pub fn self_candidates(cgroup: &str, mountinfo: &str, hostname: Option<&str>) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut add = |id: &str| {
        if !id.is_empty() && !out.iter().any(|x| x == id) {
            out.push(id.to_owned());
        }
    };
    let hex64 = |s: &str| s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit());
    for line in cgroup.lines() {
        for part in line.rsplit(['/', ':']) {
            let part = part.strip_prefix("docker-").unwrap_or(part);
            let part = part.strip_suffix(".scope").unwrap_or(part);
            if hex64(part) {
                add(part);
            }
        }
    }
    for line in mountinfo.lines() {
        if let Some(pos) = line.find("/containers/") {
            let rest = &line[pos + "/containers/".len()..];
            let id = rest.split('/').next().unwrap_or("");
            if hex64(id) {
                add(id);
            }
        }
    }
    if let Some(h) = hostname {
        let h = h.trim();
        if h.len() >= 12 && h.bytes().all(|b| b.is_ascii_hexdigit()) {
            add(h);
        }
    }
    out
}

async fn find_self(docker: &Docker, known: Option<&str>) -> Option<SelfContainer> {
    let candidates = match known {
        Some(id) => vec![id.to_owned()],
        None => {
            let cgroup = std::fs::read_to_string("/proc/self/cgroup").unwrap_or_default();
            let mountinfo = std::fs::read_to_string("/proc/self/mountinfo").unwrap_or_default();
            let hostname = std::fs::read_to_string("/etc/hostname")
                .ok()
                .or_else(|| std::env::var("HOSTNAME").ok());
            self_candidates(&cgroup, &mountinfo, hostname.as_deref())
        }
    };
    for c in candidates {
        match docker.inspect_container(&c).await {
            Ok(Some(v)) => {
                let id = v.get("Id").and_then(Value::as_str).unwrap_or("").to_owned();
                let name = v
                    .get("Name")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .trim_start_matches('/')
                    .to_owned();
                if !id.is_empty() && !name.is_empty() {
                    return Some(SelfContainer {
                        id,
                        name,
                        inspect: v,
                    });
                }
            }
            Ok(None) => {}
            Err(e) => tracing::debug!(error = %e, "inspecting a candidate for this container"),
        }
    }
    None
}

/// Where the container's `dest` comes from: a bind mount's host path or a
/// volume's name, from the inspection's `Mounts`.
pub fn mount_source(inspect: &Value, dest: &Path) -> Option<Mount> {
    let dest = dest.to_str()?;
    inspect
        .get("Mounts")?
        .as_array()?
        .iter()
        .find(|m| m.get("Destination").and_then(Value::as_str) == Some(dest))
        .and_then(|m| {
            let kind = m.get("Type").and_then(Value::as_str).unwrap_or("");
            let source = match kind {
                "volume" => m.get("Name").and_then(Value::as_str)?,
                "bind" => m.get("Source").and_then(Value::as_str)?,
                _ => return None,
            };
            Some(Mount {
                kind: kind.to_owned(),
                source: source.to_owned(),
                destination: dest.to_owned(),
            })
        })
}

/// A mount of the container.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mount {
    pub kind: String,
    pub source: String,
    pub destination: String,
}

impl Mount {
    /// As a `Binds` entry.
    pub fn bind(&self) -> String {
        format!("{}:{}", self.source, self.destination)
    }
}

/// Detection is cheap but not free: its result is kept for a minute.
pub const CACHE_FOR: Duration = Duration::from_secs(60);

#[cfg(test)]
mod tests {
    use super::*;

    const ID: &str = "0e01ea2349db18d6dec2c5951b7d1e1071dfceed1a3897b20c4ead251872c545";

    #[test]
    fn candidates_from_cgroups_mounts_and_host_name() {
        let v1 = format!("12:memory:/docker/{ID}\n11:cpu:/docker/{ID}\n");
        assert_eq!(self_candidates(&v1, "", None), vec![ID]);
        let v2 = format!("0::/system.slice/docker-{ID}.scope\n");
        assert_eq!(self_candidates(&v2, "", None), vec![ID]);
        let mi = format!(
            "1203 1185 0:41 /var/lib/docker/containers/{ID}/hostname /etc/hostname rw - ext4 /dev/sda rw\n"
        );
        assert_eq!(self_candidates("0::/\n", &mi, None), vec![ID]);
        assert_eq!(
            self_candidates("", "", Some("0e01ea2349db\n")),
            vec!["0e01ea2349db"]
        );
        assert!(self_candidates("", "", Some("my-host")).is_empty());
    }

    #[test]
    fn the_data_folders_source() {
        let v = serde_json::json!({"Mounts": [
            {"Type": "bind", "Source": "/share/x/data", "Destination": "/data"},
            {"Type": "volume", "Name": "abc", "Source": "/var/lib/docker/volumes/abc/_data", "Destination": "/cache"},
            {"Type": "tmpfs", "Destination": "/tmp"}
        ]});
        assert_eq!(
            mount_source(&v, Path::new("/data")).unwrap().bind(),
            "/share/x/data:/data"
        );
        assert_eq!(
            mount_source(&v, Path::new("/cache")).unwrap().bind(),
            "abc:/cache"
        );
        assert!(mount_source(&v, Path::new("/tmp")).is_none());
        assert!(mount_source(&v, Path::new("/photos")).is_none());
    }
}
