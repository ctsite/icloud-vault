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
pub struct ListenerView {
    /// The port listened on (inside the container).
    pub port: u16,
    /// The address listened on.
    pub address: String,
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
    /// the host this page was opened with.
    pub urls: Vec<String>,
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
    if let Some(a) = snap.https_addr {
        urls.push(if a.port() == 443 {
            format!("https://{host}/")
        } else {
            format!("https://{host}:{}/", a.port())
        });
    }
    if let Some(a) = snap.http_addr
        && snap.redirect_to.is_none()
    {
        urls.push(if a.port() == 80 {
            format!("http://{host}/")
        } else {
            format!("http://{host}:{}/", a.port())
        });
    }
    NetworkView {
        settings: stored,
        effective: EffectiveNetwork {
            http: snap.http_addr.map(|a| ListenerView {
                port: a.port(),
                address: a.ip().to_string(),
            }),
            https: snap.https_addr.map(|a| ListenerView {
                port: a.port(),
                address: a.ip().to_string(),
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
