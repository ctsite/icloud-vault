//! First-run setup: the setup code, then the first user, who becomes the
//! super administrator.

use axum::Json;
use axum::extract::State;
use axum::response::{IntoResponse, Response};
use http::{HeaderMap, StatusCode};
use icv_catalog::{Actor, AuditEntry, NewUser, Role};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use zeroize::Zeroizing;

use crate::auth::MaybeAuth;
use crate::error::{ApiError, ApiResult, Problem};
use crate::extract::ApiJson;
use crate::limit::ip_key;
use crate::net::client::ClientMeta;
use crate::routes::session::{SessionStateView, audit, cookie, start_session, state_view};
use crate::routes::views::{check_display_name, check_locale, check_username};
use crate::state::AppState;
use crate::util::now_ms;

/// Whether setup is due.
#[derive(Debug, Serialize, ToSchema)]
pub struct SetupStatus {
    pub required: bool,
}

/// Whether first-run setup is due.
#[utoipa::path(get, path = "/api/v1/setup", tag = "setup",
    responses((status = 200, body = SetupStatus)), security(()))]
pub async fn get_setup(State(state): State<AppState>) -> Json<SetupStatus> {
    Json(SetupStatus {
        required: state.inner.setup.current().is_some(),
    })
}

/// The setup code.
#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct SetupCodeRequest {
    pub code: String,
}

fn check_code(state: &AppState, meta: &ClientMeta, code: &str) -> ApiResult<()> {
    if state.inner.setup.current().is_none() {
        return Err(ApiError::conflict(
            "setup_done",
            "first-run setup is already done",
        ));
    }
    let limits = state.limits();
    let key = ip_key(meta.ip);
    limits
        .setup_ip
        .check(&key)
        .map_err(ApiError::rate_limited)?;
    limits
        .setup_all
        .check("all")
        .map_err(ApiError::rate_limited)?;
    if state.inner.setup.matches(code) {
        return Ok(());
    }
    let _ = limits.setup_ip.hit(&key);
    let _ = limits.setup_all.hit("all");
    Err(ApiError::new(StatusCode::FORBIDDEN, "invalid_setup_code"))
}

/// Checks the setup code (the first step of the setup page). Wrong codes
/// are limited per client address and in all.
#[utoipa::path(post, path = "/api/v1/setup/verify", tag = "setup", request_body = SetupCodeRequest,
    responses(
        (status = 204, description = "The code is right"),
        (status = 403, body = Problem, description = "`invalid_setup_code`"),
        (status = 409, body = Problem, description = "`setup_done`"),
        (status = 429, body = Problem, description = "`rate_limited`"),
    ), security(()))]
pub async fn verify_setup_code(
    State(state): State<AppState>,
    MaybeAuth(auth): MaybeAuth,
    ApiJson(req): ApiJson<SetupCodeRequest>,
) -> ApiResult<StatusCode> {
    check_code(&state, auth.meta(), &req.code)?;
    Ok(StatusCode::NO_CONTENT)
}

/// The first user.
#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct SetupRequest {
    pub code: String,
    pub username: String,
    pub display_name: String,
    pub password: String,
    /// `zh-TW` or `en`; null follows the browser.
    #[serde(default)]
    pub locale: Option<String>,
}

/// Creates the first user, the super administrator (who sees every
/// account's photos), and signs them in. Afterwards the setup routes
/// answer `setup_done`.
#[utoipa::path(post, path = "/api/v1/setup", tag = "setup", request_body = SetupRequest,
    responses(
        (status = 201, body = SessionStateView, description = "Created and signed in; sets the session cookie"),
        (status = 403, body = Problem, description = "`invalid_setup_code`"),
        (status = 409, body = Problem, description = "`setup_done`"),
        (status = 422, body = Problem, description = "`invalid_input`, `weak_password`"),
        (status = 429, body = Problem, description = "`rate_limited`"),
    ), security(()))]
pub async fn complete_setup(
    State(state): State<AppState>,
    MaybeAuth(auth): MaybeAuth,
    headers: HeaderMap,
    ApiJson(req): ApiJson<SetupRequest>,
) -> ApiResult<Response> {
    let meta = auth.meta().clone();
    check_code(&state, &meta, &req.code)?;
    let username = req.username.trim().to_owned();
    check_username(&username)?;
    check_display_name(&req.display_name)?;
    check_locale("locale", req.locale.as_deref())?;
    let password = Zeroizing::new(req.password);
    crate::password::check_new("password", &password, &[&username, &req.display_name])?;
    let hash = state.passwords().hash(password).await?;
    let display = req.display_name.trim().to_owned();
    let locale = req.locale.clone();
    let ip = meta.ip.to_string();
    let now = now_ms();
    let created = state
        .db(move |c| {
            c.writer()?.create_user(
                &Actor::system().with_ip(ip),
                &NewUser {
                    username: &username,
                    display_name: &display,
                    password_hash: Some(&hash),
                    role: Role::SuperAdmin,
                    locale: locale.as_deref(),
                    must_change_password: false,
                },
                now,
            )
        })
        .await;
    let user = match created {
        Ok(u) => u,
        Err(e) if e.code == "conflict" => {
            // Someone finished first.
            return Err(ApiError::conflict(
                "setup_done",
                "first-run setup is already done",
            ));
        }
        Err(e) => return Err(e),
    };
    state.inner.setup.finish();
    audit(
        &state,
        Actor::system().with_ip(meta.ip.to_string()),
        AuditEntry::new("setup.complete").target("user", user.get()),
    )
    .await;
    tracing::info!(user = user.get(), "first-run setup is done");
    let (token, _) = start_session(&state, user, false, &meta, &headers).await?;
    state
        .db(move |c| c.writer()?.record_login_success(user, now))
        .await?;
    let mut req = http::Request::new(());
    req.extensions_mut().insert(meta.clone());
    req.headers_mut().insert(
        http::header::COOKIE,
        http::HeaderValue::from_str(&format!(
            "{}={}",
            crate::auth::cookie_name(meta.https),
            token.as_str()
        ))
        .map_err(ApiError::internal)?,
    );
    let (mut parts, ()) = req.into_parts();
    let resolved = crate::auth::resolve(&mut parts, &state).await?;
    Ok((
        StatusCode::CREATED,
        [cookie(&state, &meta, &token, false)],
        Json(state_view(&state, &resolved)),
    )
        .into_response())
}
