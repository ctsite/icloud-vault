//! The health check, the API description, who a caller is, and the
//! password strength estimate.

use axum::Json;
use axum::extract::State;
use axum::response::{IntoResponse, Response};
use http::{HeaderValue, StatusCode, header};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::auth::{Caller, MaybeAuth};
use crate::error::{ApiError, ApiResult, Problem};
use crate::extract::ApiJson;
use crate::limit::ip_key;
use crate::password::Strength;
use crate::routes::views::{RoleView, UserView};
use crate::state::AppState;

/// The service's health.
#[derive(Debug, Serialize, ToSchema)]
pub struct Health {
    /// `ok`, or `unavailable` (with status 503).
    pub status: String,
    pub version: String,
}

/// Whether the service works (for the container's health check). Answers
/// over plain HTTP even when HTTP is redirected to HTTPS.
#[utoipa::path(get, path = "/api/v1/health", tag = "meta",
    responses((status = 200, body = Health), (status = 503, body = Health)), security(()))]
pub async fn get_health(State(state): State<AppState>) -> Response {
    let ok = state.db(|c| c.reader()?.has_admin()).await.is_ok();
    let body = Health {
        status: if ok { "ok" } else { "unavailable" }.into(),
        version: state.options().version.clone(),
    };
    let status = if ok {
        StatusCode::OK
    } else {
        StatusCode::SERVICE_UNAVAILABLE
    };
    (status, Json(body)).into_response()
}

/// The OpenAPI description of this API.
#[utoipa::path(get, path = "/api/v1/openapi.json", tag = "meta",
    responses((status = 200, content_type = "application/json", description = "OpenAPI 3.1")),
    security(()))]
pub async fn get_openapi(State(state): State<AppState>) -> Response {
    let text = state.inner.openapi.get().cloned().unwrap_or_default();
    let mut r = text.into_response();
    r.headers_mut().insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/json"),
    );
    r
}

/// An API token, as it sees itself.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct TokenView {
    pub id: String,
    pub name: String,
    /// `catalog:read`, `files:read`, `annotations:write`.
    pub scopes: Vec<String>,
    pub namespace: Option<String>,
    pub expires_at: Option<String>,
}

/// Who the caller is.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct WhoAmI {
    /// `user` (a web session) or `token`.
    pub kind: String,
    pub user: Option<UserView>,
    pub role: Option<RoleView>,
    pub token: Option<TokenView>,
    /// The iCloud accounts whose photos the caller may see now.
    pub accounts: Vec<String>,
}

/// Who the caller is and which iCloud accounts it may see: a signed-in
/// user, or an API token (`Authorization: Bearer icv_...`).
#[utoipa::path(get, path = "/api/v1/whoami", tag = "meta",
    responses((status = 200, body = WhoAmI), (status = 401, body = Problem)),
    security(("session" = []), ("bearer" = [])))]
pub async fn whoami(State(state): State<AppState>, caller: Caller) -> ApiResult<Json<WhoAmI>> {
    let viewer = caller
        .viewer()
        .cloned()
        .ok_or_else(ApiError::unauthenticated)?;
    let token_id = match &caller {
        Caller::Token(t) => Some(t.token),
        Caller::User(_) => None,
    };
    let (accounts, token) = state
        .db(move |c| {
            let r = c.reader()?;
            let accounts = r.visible_accounts(&viewer)?;
            let token = match token_id {
                Some(id) => r.api_tokens()?.into_iter().find(|t| t.id == id),
                None => None,
            };
            Ok((accounts, token))
        })
        .await?;
    let accounts = accounts.into_iter().map(|a| a.to_string()).collect();
    Ok(Json(match caller {
        Caller::User(s) => WhoAmI {
            kind: "user".into(),
            role: Some(s.user.role.into()),
            user: Some((&s.user).into()),
            token: None,
            accounts,
        },
        Caller::Token(_) => {
            let t = token.ok_or_else(ApiError::unauthenticated)?;
            WhoAmI {
                kind: "token".into(),
                user: None,
                role: None,
                token: Some(TokenView {
                    id: t.id.to_string(),
                    name: t.name,
                    scopes: t.scopes.iter().map(|s| s.as_str().to_owned()).collect(),
                    namespace: t.namespace,
                    expires_at: crate::util::rfc3339_opt(t.expires_at),
                }),
                accounts,
            }
        }
    }))
}

/// A password to estimate.
#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct StrengthRequest {
    pub password: String,
    /// Words the password should not be built on (username, name).
    #[serde(default)]
    pub context: Vec<String>,
}

/// Estimates a password's strength (advice; the rule is only the length of
/// at least 12 characters). Limited per client address.
#[utoipa::path(post, path = "/api/v1/password/strength", tag = "meta", request_body = StrengthRequest,
    responses((status = 200, body = Strength), (status = 429, body = Problem)), security(()))]
pub async fn password_strength(
    State(state): State<AppState>,
    MaybeAuth(auth): MaybeAuth,
    ApiJson(req): ApiJson<StrengthRequest>,
) -> ApiResult<Json<Strength>> {
    state
        .limits()
        .strength_ip
        .hit(&ip_key(auth.meta().ip))
        .map_err(ApiError::rate_limited)?;
    let out = tokio::task::spawn_blocking(move || {
        let password = zeroize::Zeroizing::new(req.password);
        let context: Vec<&str> = req.context.iter().take(8).map(String::as_str).collect();
        crate::password::strength(&password, &context)
    })
    .await?;
    Ok(Json(out))
}
