//! About and updates: the version, new releases, and upgrading from the
//! website (administrators). See [`crate::updates`].

use axum::Json;
use axum::extract::State;
use axum::response::{IntoResponse, Response};
use http::StatusCode;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::auth::Admin;
use crate::error::{ApiError, ApiResult, Problem};
use crate::extract::ApiJson;
use crate::state::AppState;
use crate::updates::record::UpgradeView;
use crate::updates::{self, UpdateStatus};

/// What runs, whether a newer release exists, the latest upgrade. Starts a
/// check in the background when automatic checks are on and the last one
/// is more than six hours old.
#[utoipa::path(get, path = "/api/v1/updates", tag = "updates",
    responses((status = 200, body = UpdateStatus), (status = 401, body = Problem), (status = 403, body = Problem)),
    security(("session" = [])))]
pub async fn get_updates(State(state): State<AppState>, _admin: Admin) -> Json<UpdateStatus> {
    updates::check_if_due(&state).await;
    Json(updates::status(&state).await)
}

/// Asks GitHub now. A failure shows as `checkError`, not as an error status.
#[utoipa::path(post, path = "/api/v1/updates/check", tag = "updates",
    responses((status = 200, body = UpdateStatus), (status = 403, body = Problem)),
    security(("session" = []), ("csrf" = [])))]
pub async fn check_updates(State(state): State<AppState>, _admin: Admin) -> Json<UpdateStatus> {
    updates::check_now(&state).await;
    Json(updates::status(&state).await)
}

/// A version.
#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct VersionRequest {
    pub version: String,
}

/// No reminders for this version (for every administrator); a newer one
/// reminds again.
#[utoipa::path(post, path = "/api/v1/updates/skip", tag = "updates", request_body = VersionRequest,
    responses((status = 200, body = UpdateStatus), (status = 409, body = Problem)),
    security(("session" = []), ("csrf" = [])))]
pub async fn skip_version(
    State(state): State<AppState>,
    Admin(admin): Admin,
    ApiJson(req): ApiJson<VersionRequest>,
) -> ApiResult<Json<UpdateStatus>> {
    updates::skip(&state, &admin, req.version.trim()).await?;
    Ok(Json(updates::status(&state).await))
}

/// Reminds about the skipped version again.
#[utoipa::path(delete, path = "/api/v1/updates/skip", tag = "updates",
    responses((status = 200, body = UpdateStatus), (status = 403, body = Problem)),
    security(("session" = []), ("csrf" = [])))]
pub async fn unskip_version(
    State(state): State<AppState>,
    Admin(admin): Admin,
) -> Json<UpdateStatus> {
    updates::unskip(&state, &admin).await;
    Json(updates::status(&state).await)
}

/// No reminders for seven days (for every administrator).
#[utoipa::path(post, path = "/api/v1/updates/remind-later", tag = "updates",
    responses((status = 200, body = UpdateStatus), (status = 403, body = Problem)),
    security(("session" = []), ("csrf" = [])))]
pub async fn remind_later(State(state): State<AppState>, _admin: Admin) -> Json<UpdateStatus> {
    updates::remind_later(&state);
    Json(updates::status(&state).await)
}

/// Starts an upgrade to the available version. The work goes on in the
/// background; `GET /upgrade` follows it, also across the restart.
#[utoipa::path(post, path = "/api/v1/upgrade", tag = "updates", request_body = VersionRequest,
    responses((status = 202, body = UpgradeView), (status = 409, body = Problem), (status = 503, body = Problem)),
    security(("session" = []), ("csrf" = [])))]
pub async fn start_upgrade(
    State(state): State<AppState>,
    Admin(admin): Admin,
    ApiJson(req): ApiJson<VersionRequest>,
) -> ApiResult<Response> {
    let view = updates::start_upgrade(&state, &admin, req.version.trim()).await?;
    Ok((StatusCode::ACCEPTED, Json(view)).into_response())
}

/// The latest upgrade.
#[derive(Debug, Serialize, ToSchema)]
pub struct UpgradeAnswer {
    pub upgrade: Option<UpgradeView>,
}

/// The latest upgrade, running or finished.
#[utoipa::path(get, path = "/api/v1/upgrade", tag = "updates",
    responses((status = 200, body = UpgradeAnswer), (status = 403, body = Problem)),
    security(("session" = [])))]
pub async fn get_upgrade(State(state): State<AppState>, _admin: Admin) -> Json<UpgradeAnswer> {
    Json(UpgradeAnswer {
        upgrade: updates::latest_upgrade(&state),
    })
}

/// An upgrade's log.
#[derive(Debug, Serialize, ToSchema)]
pub struct UpgradeLog {
    /// English, one entry per line, each starting with its time.
    pub lines: Vec<String>,
}

/// The latest upgrade's whole log.
#[utoipa::path(get, path = "/api/v1/upgrade/log", tag = "updates",
    responses((status = 200, body = UpgradeLog), (status = 404, body = Problem)),
    security(("session" = [])))]
pub async fn get_upgrade_log(
    State(state): State<AppState>,
    _admin: Admin,
) -> ApiResult<Json<UpgradeLog>> {
    let lines = updates::latest_log(&state).ok_or_else(ApiError::not_found)?;
    Ok(Json(UpgradeLog { lines }))
}
