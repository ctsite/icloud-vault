//! Network and HTTPS settings (administrators): what runs, checking a
//! certificate, applying new settings without a restart.

use axum::Json;
use axum::extract::State;
use http::StatusCode;
use icv_catalog::AuditEntry;
use serde::{Deserialize, Serialize};
use serde_json::json;
use utoipa::ToSchema;

use crate::auth::Admin;
use crate::error::{ApiError, ApiResult, Problem};
use crate::extract::ApiJson;
use crate::net::client::ClientMeta;
use crate::net::tls::{self, CertificateInfo};
use crate::net::{NetSnapshot, NetworkProblem, NetworkSettings, SETTING};
use crate::routes::session::audit;
use crate::state::AppState;

/// One listener.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ListenerView {
    /// The port listened on (inside the container).
    pub port: u16,
    /// The address listened on.
    pub address: String,
    /// The port people use: `ICV_PUBLIC_HTTP_PORT` or
    /// `ICV_PUBLIC_HTTPS_PORT` when set, else `port`.
    pub public_port: u16,
}

/// What runs now.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct EffectiveNetwork {
    pub http: Option<ListenerView>,
    pub https: Option<ListenerView>,
    /// The certificate in use.
    pub certificate: Option<CertificateInfo>,
    pub redirect_http_to_https: bool,
    pub trusted_proxies: Vec<String>,
}

/// The network settings page.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct NetworkView {
    /// The saved settings (what the form edits).
    pub settings: NetworkSettings,
    /// What runs (saved settings with environment overrides).
    pub effective: EffectiveNetwork,
    /// Fields fixed by environment variables; changing them here has no
    /// effect until those are removed.
    pub overridden_by_environment: Vec<String>,
    /// Things that went wrong and still matter.
    pub problems: Vec<NetworkProblem>,
    /// How often the certificate files are checked for changes (seconds).
    pub certificate_check_seconds: u64,
    /// Warn this many days before the certificate expires.
    pub certificate_warning_days: i64,
    /// Addresses to reach the service with the settings in effect, from
    /// the host this page was opened with and the ports people use.
    pub urls: Vec<String>,
    /// The QNAP package runs the service: its manager changes the ports
    /// (`GET /settings/network/package`).
    pub installed_by_package: bool,
}

fn host_only(meta: &ClientMeta) -> String {
    let h = meta.host.clone().unwrap_or_else(|| meta.ip.to_string());
    match h.rfind(':') {
        Some(i) if !h[i..].contains(']') => h[..i].to_owned(),
        _ => h,
    }
}

fn view(
    state: &AppState,
    stored: NetworkSettings,
    snap: &NetSnapshot,
    meta: &ClientMeta,
) -> NetworkView {
    let host = host_only(meta);
    let mut urls = Vec::new();
    if let Some(p) = snap.public_https_port() {
        urls.push(if p == 443 {
            format!("https://{host}/")
        } else {
            format!("https://{host}:{p}/")
        });
    }
    if let Some(p) = snap.public_http_port()
        && snap.redirect_to.is_none()
    {
        urls.push(if p == 80 {
            format!("http://{host}/")
        } else {
            format!("http://{host}:{p}/")
        });
    }
    NetworkView {
        settings: stored,
        effective: EffectiveNetwork {
            http: snap.http_addr.map(|a| ListenerView {
                port: a.port(),
                address: a.ip().to_string(),
                public_port: snap.public_http_port().unwrap_or(a.port()),
            }),
            https: snap.https_addr.map(|a| ListenerView {
                port: a.port(),
                address: a.ip().to_string(),
                public_port: snap.public_https_port().unwrap_or(a.port()),
            }),
            certificate: snap.certificate.clone(),
            redirect_http_to_https: snap.redirect_to.is_some(),
            trusted_proxies: snap.effective.trusted_proxies.clone(),
        },
        overridden_by_environment: state.network().overrides().fields(),
        problems: snap.problems.clone(),
        certificate_check_seconds: state.options().watch_interval.as_secs(),
        certificate_warning_days: state.options().certificate_warning_days,
        urls,
        installed_by_package: crate::ports::manager(state).is_some(),
    }
}

async fn stored(state: &AppState) -> ApiResult<NetworkSettings> {
    Ok(state
        .db(|c| c.reader()?.setting::<NetworkSettings>(SETTING))
        .await?
        .unwrap_or_default())
}

/// The network settings and what runs.
#[utoipa::path(get, path = "/api/v1/settings/network", tag = "settings",
    responses((status = 200, body = NetworkView), (status = 401, body = Problem), (status = 403, body = Problem)),
    security(("session" = [])))]
pub async fn get_network(
    State(state): State<AppState>,
    Admin(admin): Admin,
) -> ApiResult<Json<NetworkView>> {
    let s = stored(&state).await?;
    Ok(Json(view(
        &state,
        s,
        &state.network().snapshot(),
        &admin.meta,
    )))
}

/// A certificate and key to check.
#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct CertificateCheck {
    /// Path of the PEM certificate chain inside the container.
    pub certificate_path: String,
    /// Path of the PEM private key inside the container.
    pub private_key_path: String,
}

/// Reads a certificate and its key and says whether they can be used:
/// names, issuer, validity, and that the key belongs to the certificate.
/// Nothing is changed.
#[utoipa::path(post, path = "/api/v1/settings/network/validate", tag = "settings", request_body = CertificateCheck,
    responses(
        (status = 200, body = CertificateInfo),
        (status = 422, body = Problem, description = "`tls.certificate_invalid`; `fields.certificatePath` or `fields.privateKeyPath` says why: `tls.certificate_unreadable`, `tls.certificate_missing`, `tls.certificate_unparsable`, `tls.key_unreadable`, `tls.key_missing`, `tls.key_invalid`, `tls.key_mismatch` (on `privateKeyPath`), `tls.certificate_version`, `tls.certificate_explicit_curve`, `tls.certificate_expired`, `tls.certificate_not_yet_valid`, `tls.path_not_absolute`"),
    ), security(("session" = []), ("csrf" = [])))]
pub async fn validate_certificate(
    State(state): State<AppState>,
    _admin: Admin,
    ApiJson(req): ApiJson<CertificateCheck>,
) -> ApiResult<Json<CertificateInfo>> {
    let now = state.now_ms();
    let loaded = tokio::task::spawn_blocking(move || {
        tls::load(&req.certificate_path, &req.private_key_path, now)
    })
    .await?;
    match loaded {
        Ok(c) => Ok(Json(c.info)),
        Err(e) => Err(
            ApiError::new(StatusCode::UNPROCESSABLE_ENTITY, "tls.certificate_invalid")
                .detail(e.to_string())
                .field_message(e.field(), e.code(), e.message()),
        ),
    }
}

/// Saves and applies network settings. Only listeners whose port changed
/// are reopened; open requests finish. When the new settings cannot start
/// (`network.apply_failed`, the reason in `fields`), nothing is saved and
/// the previous listeners stay in use.
#[utoipa::path(put, path = "/api/v1/settings/network", tag = "settings", request_body = NetworkSettings,
    responses(
        (status = 200, body = NetworkView),
        (status = 409, body = Problem, description = "`network.apply_failed`; the field's code is `network.port_in_use`, `network.cannot_listen`, `network.port_invalid`, `network.ports_equal`, `network.path_required`, `network.redirect_needs_https`, `network.proxy_invalid` or a `tls.*` code"),
        (status = 422, body = Problem, description = "`validation.failed`"),
    ), security(("session" = []), ("csrf" = [])))]
pub async fn apply_network(
    State(state): State<AppState>,
    Admin(admin): Admin,
    ApiJson(req): ApiJson<NetworkSettings>,
) -> ApiResult<Json<NetworkView>> {
    let actor = admin.actor();
    let value = req.clone();
    let store_state = state.clone();
    let outcome = state
        .network()
        .apply_and_store(&req, || async move {
            let now = store_state.now_ms();
            store_state
                .db(move |c| c.writer()?.set_setting(&actor, SETTING, &value, now))
                .await
        })
        .await?;
    match outcome {
        Ok(snap) => {
            audit(
                &state,
                admin.actor(),
                AuditEntry::new("network.apply").detail(json!({
                    "http_port": snap.http_addr.map(|a| a.port()),
                    "https_port": snap.https_addr.map(|a| a.port()),
                    "redirect": snap.redirect_to.is_some(),
                })),
            )
            .await;
            Ok(Json(view(&state, req, &snap, &admin.meta)))
        }
        Err(e) => {
            audit(
                &state,
                admin.actor(),
                AuditEntry::new("network.apply_failed").detail(json!({ "reason": e.code() })),
            )
            .await;
            Err(ApiError::new(StatusCode::CONFLICT, "network.apply_failed")
                .detail(e.to_string())
                .field_message(e.field(), e.code(), e.message()))
        }
    }
}

/// What the QNAP package's manager says about the ports: whether it can
/// change them, how they are mapped on the NAS, and the latest change. It
/// asks the manager with a short timeout; `reachable` is false when it
/// does not answer.
#[utoipa::path(get, path = "/api/v1/settings/network/package", tag = "settings",
    responses(
        (status = 200, body = crate::ports::PackageNetwork),
        (status = 409, body = Problem, description = "`network.not_packaged`"),
    ), security(("session" = [])))]
pub async fn get_package_network(
    State(state): State<AppState>,
    _admin: Admin,
) -> ApiResult<Json<crate::ports::PackageNetwork>> {
    crate::ports::package(&state).await.map(Json)
}

/// Asks the QNAP package's manager whether the ports can be used (the NAS
/// side, when it follows). Nothing changes.
#[utoipa::path(post, path = "/api/v1/settings/network/ports/check", tag = "settings",
    request_body = crate::ports::PortsRequest,
    responses(
        (status = 200, body = crate::ports::PortCheck),
        (status = 409, body = Problem, description = "`network.not_packaged`, `network.ports_unsupported`"),
        (status = 503, body = Problem, description = "`network.manager_unreachable`"),
    ), security(("session" = []), ("csrf" = [])))]
pub async fn check_ports(
    State(state): State<AppState>,
    _admin: Admin,
    ApiJson(req): ApiJson<crate::ports::PortsRequest>,
) -> ApiResult<Json<crate::ports::PortCheck>> {
    crate::ports::check(&state, req).await.map(Json)
}

/// Changes the ports through the QNAP package: its manager creates the
/// container again with them (the website is away meanwhile) and puts the
/// previous one back when the new one does not come up. Answers once the
/// manager accepted; `GET /settings/network/ports/{id}` follows it.
#[utoipa::path(post, path = "/api/v1/settings/network/ports", tag = "settings",
    request_body = crate::ports::PortsRequest,
    responses(
        (status = 202, body = crate::ports::PortChange),
        (status = 409, body = Problem, description = "`network.manager_busy`, `network.ports_unchanged`, `network.port_unavailable` (the field's code: `network.nas_port_in_use`, `network.nas_port_reserved`, `network.port_invalid`, `network.ports_equal`), `network.ports_unsupported`, `network.not_packaged`"),
        (status = 503, body = Problem, description = "`network.manager_unreachable`"),
    ), security(("session" = []), ("csrf" = [])))]
pub async fn change_ports(
    State(state): State<AppState>,
    Admin(admin): Admin,
    ApiJson(req): ApiJson<crate::ports::PortsRequest>,
) -> ApiResult<axum::response::Response> {
    use axum::response::IntoResponse;
    let change = crate::ports::start(&state, &admin, req).await?;
    Ok((StatusCode::ACCEPTED, Json(change)).into_response())
}

/// A port change: while it moves, with the manager's step.
#[utoipa::path(get, path = "/api/v1/settings/network/ports/{id}", tag = "settings",
    params(("id" = String, Path, description = "The change's id")),
    responses(
        (status = 200, body = crate::ports::PortChange),
        (status = 404, body = Problem),
    ), security(("session" = [])))]
pub async fn get_port_change(
    State(state): State<AppState>,
    _admin: Admin,
    crate::extract::ApiPath(id): crate::extract::ApiPath<String>,
) -> ApiResult<Json<crate::ports::PortChange>> {
    crate::ports::get(&state, &id).await.map(Json)
}

/// One entry of a folder.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct FileEntry {
    pub name: String,
    pub path: String,
    /// `folder` or `file`.
    pub kind: String,
    /// Files only.
    pub size_bytes: Option<u64>,
    /// Files only.
    pub modified_at: Option<String>,
}

/// A folder's entries, for choosing a certificate or key file.
#[derive(Debug, Serialize, ToSchema)]
pub struct FileListing {
    /// The folder listed; null for the list of allowed folders.
    pub path: Option<String>,
    /// Null at an allowed folder (and for the list).
    pub parent: Option<String>,
    /// The allowed folders: the data folder and the certificate folders
    /// mounted into the container (`ICV_CERT_DIRS`).
    pub roots: Vec<String>,
    /// Folders first, then files, by name.
    pub entries: Vec<FileEntry>,
}

/// Which folder to list.
#[derive(Debug, Deserialize, utoipa::IntoParams)]
#[serde(deny_unknown_fields)]
#[into_params(parameter_in = Query)]
pub struct FilesQuery {
    /// An absolute path under an allowed folder; none for the allowed
    /// folders themselves.
    pub path: Option<String>,
}

/// The folders certificates may come from, as they really are (symbolic
/// links resolved); those that do not exist are left out.
fn file_roots(state: &AppState) -> Vec<std::path::PathBuf> {
    let o = state.options();
    let mut out: Vec<std::path::PathBuf> = Vec::new();
    for r in std::iter::once(&o.data_dir).chain(o.certificate_dirs.iter()) {
        if let Ok(real) = std::fs::canonicalize(r)
            && real.is_dir()
            && !out.contains(&real)
        {
            out.push(real);
        }
    }
    out
}

fn outside() -> ApiError {
    ApiError::new(StatusCode::FORBIDDEN, "files.outside_allowed")
}

/// Lists a folder for the certificate file chooser (blocking: on the
/// blocking pool).
fn list_files(roots: &[std::path::PathBuf], path: Option<&str>) -> ApiResult<FileListing> {
    use std::path::{Component, Path, PathBuf};
    let shown = |p: &Path| p.display().to_string();
    let inside = |p: &Path| roots.iter().any(|r| p.starts_with(r));
    let entry = |name: String, path: &Path, meta: &std::fs::Metadata| FileEntry {
        name,
        path: shown(path),
        kind: if meta.is_dir() { "folder" } else { "file" }.into(),
        size_bytes: meta.is_file().then_some(meta.len()),
        modified_at: meta
            .is_file()
            .then(|| meta.modified().ok())
            .flatten()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .and_then(|d| i64::try_from(d.as_millis()).ok())
            .map(crate::util::rfc3339),
    };
    let root_names: Vec<String> = roots.iter().map(|r| shown(r)).collect();
    let Some(path) = path.map(str::trim).filter(|p| !p.is_empty()) else {
        let mut entries = Vec::new();
        for r in roots {
            if let Ok(m) = std::fs::metadata(r) {
                entries.push(entry(shown(r), r, &m));
            }
        }
        return Ok(FileListing {
            path: None,
            parent: None,
            roots: root_names,
            entries,
        });
    };
    let asked = Path::new(path);
    // An absolute path of plain names: no `.`, `..` or anything odd.
    if !asked.is_absolute()
        || path.chars().any(char::is_control)
        || asked
            .components()
            .any(|c| !matches!(c, Component::RootDir | Component::Normal(_)))
    {
        return Err(outside());
    }
    let asked: PathBuf = asked.components().collect();
    // Where it really is (links followed): it must stay inside too.
    let real = match std::fs::canonicalize(&asked) {
        Ok(r) => r,
        Err(_) if inside(&asked) => return Err(ApiError::not_found()),
        Err(_) => return Err(outside()),
    };
    if !inside(&asked) || !inside(&real) {
        return Err(outside());
    }
    if !real.is_dir() {
        return Err(ApiError::not_found());
    }
    let mut folders = Vec::new();
    let mut files = Vec::new();
    for e in std::fs::read_dir(&real).map_err(|_| ApiError::not_found())? {
        let Ok(e) = e else { continue };
        let name = e.file_name().to_string_lossy().into_owned();
        let p = asked.join(&name);
        // A link is listed only when it leads to something inside.
        let Ok(target) = std::fs::canonicalize(e.path()) else {
            continue;
        };
        if !inside(&target) {
            continue;
        }
        let Ok(meta) = std::fs::metadata(&target) else {
            continue;
        };
        if meta.is_dir() {
            folders.push(entry(name, &p, &meta));
        } else if meta.is_file() {
            files.push(entry(name, &p, &meta));
        }
    }
    folders.sort_by(|a, b| a.name.cmp(&b.name));
    files.sort_by(|a, b| a.name.cmp(&b.name));
    folders.extend(files);
    let parent = if roots.contains(&asked) {
        None
    } else {
        asked.parent().map(shown)
    };
    Ok(FileListing {
        path: Some(shown(&asked)),
        parent,
        roots: root_names,
        entries: folders,
    })
}

/// The folders and files directly in a folder under the data folder or a
/// mounted certificate folder, for choosing the certificate and key files;
/// without `path`, the allowed folders themselves. Nothing about a file's
/// content is read. Links are followed only where they stay inside.
#[utoipa::path(get, path = "/api/v1/settings/network/files", tag = "settings",
    params(FilesQuery),
    responses(
        (status = 200, body = FileListing),
        (status = 403, body = Problem, description = "`files.outside_allowed`, `auth.forbidden`"),
        (status = 404, body = Problem, description = "No such folder"),
    ), security(("session" = [])))]
pub async fn list_certificate_files(
    State(state): State<AppState>,
    _admin: Admin,
    crate::extract::ApiQuery(q): crate::extract::ApiQuery<FilesQuery>,
) -> ApiResult<Json<FileListing>> {
    let roots = file_roots(&state);
    tokio::task::spawn_blocking(move || list_files(&roots, q.path.as_deref()))
        .await?
        .map(Json)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_chooser_lists_only_inside_the_allowed_folders() {
        let dir = tempfile_dir();
        let root = std::fs::canonicalize(&dir).unwrap();
        std::fs::create_dir_all(root.join("tls/live")).unwrap();
        std::fs::write(root.join("tls/cert.pem"), "x").unwrap();
        std::fs::write(root.join("tls/a-key.pem"), "yy").unwrap();
        let outside_dir = root.parent().unwrap().join(format!(
            "{}-out",
            root.file_name().unwrap().to_string_lossy()
        ));
        std::fs::create_dir_all(&outside_dir).unwrap();
        std::fs::write(outside_dir.join("secret"), "s").unwrap();
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(&outside_dir, root.join("tls/away")).unwrap();
            std::os::unix::fs::symlink(root.join("tls/cert.pem"), root.join("tls/live/cert.pem"))
                .unwrap();
        }
        let roots = vec![root.clone()];
        let top = list_files(&roots, None).unwrap();
        assert_eq!(top.path, None);
        assert_eq!(top.entries[0].kind, "folder");
        let tls = list_files(&roots, Some(&root.join("tls").display().to_string())).unwrap();
        let names: Vec<&str> = tls.entries.iter().map(|e| e.name.as_str()).collect();
        // Folders first, then files by name; the link out is left out.
        assert_eq!(names, ["live", "a-key.pem", "cert.pem"]);
        assert_eq!(tls.entries[1].size_bytes, Some(2));
        assert!(tls.entries[0].size_bytes.is_none());
        assert_eq!(
            tls.parent.as_deref(),
            Some(root.display().to_string().as_str())
        );
        // A link inside, to a file inside: listed.
        let live = list_files(&roots, Some(&root.join("tls/live").display().to_string())).unwrap();
        assert_eq!(live.entries[0].name, "cert.pem");
        let at_root = list_files(&roots, Some(&root.display().to_string())).unwrap();
        assert!(at_root.parent.is_none());
        // Outside, through `..`, through a link out, relative: refused.
        for bad in [
            outside_dir.display().to_string(),
            format!("{}/tls/../../x", root.display()),
            root.join("tls/away").display().to_string(),
            "tls".to_owned(),
            "/etc".to_owned(),
        ] {
            let e = list_files(&roots, Some(&bad)).unwrap_err();
            assert_eq!(e.code, "files.outside_allowed", "{bad}");
        }
        // Inside but missing, or a file: not found.
        for missing in [root.join("nope"), root.join("tls/cert.pem")] {
            let e = list_files(&roots, Some(&missing.display().to_string())).unwrap_err();
            assert_eq!(e.code, "not_found", "{}", missing.display());
        }
        let _ = std::fs::remove_dir_all(&outside_dir);
        let _ = std::fs::remove_dir_all(&root);
    }

    fn tempfile_dir() -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!(
            "icv-files-{}-{}",
            std::process::id(),
            crate::util::random_token()
        ));
        std::fs::create_dir_all(&d).unwrap();
        d
    }
}
