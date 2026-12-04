//! First-run setup: the setup code (remembered with the browser's
//! pre-session), then the first user, who becomes the super administrator.

use axum::Json;
use axum::extract::State;
use axum::response::Response;
use http::{HeaderMap, StatusCode};
use icv_catalog::{Actor, AuditEntry, NewUser, Role};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use zeroize::Zeroizing;

use crate::auth::{Auth, MaybeAuth};
use crate::error::{ApiError, ApiResult, Problem};
use crate::extract::ApiJson;
use crate::limit::ip_key;
use crate::routes::session::{SessionView, answer_with_session, audit, start_session};
use crate::routes::views::{display_name, username};
use crate::state::AppState;

/// Which step of setup the browser is on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum SetupStep {
    /// Enter the setup code.
    Code,
    /// Create the first administrator.
    Admin,
    /// Setup is complete.
    Done,
}

/// Where setup stands for this browser.
#[derive(Debug, Serialize, ToSchema)]
pub struct SetupStatus {
    pub step: SetupStep,
}

fn pre_session(auth: &Auth) -> Option<&str> {
    match auth {
        Auth::Anonymous(a) => a.token.as_deref().map(String::as_str),
        _ => None,
    }
}

fn step(state: &AppState, auth: &Auth) -> SetupStep {
    if state.inner.setup.current().is_none() {
        SetupStep::Done
    } else if pre_session(auth).is_some_and(|t| state.setup_accepted(t)) {
        SetupStep::Admin
    } else {
        SetupStep::Code
    }
}

/// Which step of first-run setup this browser is on.
#[utoipa::path(get, path = "/api/v1/setup", tag = "setup",
    responses((status = 200, body = SetupStatus)), security(()))]
pub async fn get_setup(
    State(state): State<AppState>,
    MaybeAuth(auth): MaybeAuth,
) -> Json<SetupStatus> {
    Json(SetupStatus {
        step: step(&state, &auth),
    })
}

/// The setup code.
#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct SetupCodeRequest {
    pub code: String,
}

/// Checks the setup code (printed in the service's log and kept in
/// `<data>/setup-code`); the browser's pre-session remembers it for an
/// hour. Case, spaces and dashes do not matter. Wrong codes are limited
/// per client address and in all.
#[utoipa::path(post, path = "/api/v1/setup/code", tag = "setup", request_body = SetupCodeRequest,
    responses(
        (status = 200, body = SetupStatus, description = "The code is right: `step` is `admin`"),
        (status = 400, body = Problem, description = "`setup.code_invalid`"),
        (status = 409, body = Problem, description = "`setup.already_complete`"),
        (status = 429, body = Problem, description = "`rate_limited`"),
    ), security(("csrf" = [])))]
pub async fn verify_setup_code(
    State(state): State<AppState>,
    MaybeAuth(auth): MaybeAuth,
    ApiJson(req): ApiJson<SetupCodeRequest>,
) -> ApiResult<Json<SetupStatus>> {
    if state.inner.setup.current().is_none() {
        return Err(ApiError::new(
            StatusCode::CONFLICT,
            "setup.already_complete",
        ));
    }
    let limits = state.limits();
    let key = ip_key(auth.meta().ip);
    limits
        .setup_ip
        .check(&key)
        .map_err(ApiError::rate_limited)?;
    limits
        .setup_all
        .check("all")
        .map_err(ApiError::rate_limited)?;
    // An unsafe request without a pre-session never gets here (CSRF).
    let Some(token) = pre_session(&auth) else {
        return Err(ApiError::new(StatusCode::FORBIDDEN, "setup.code_required"));
    };
    if !state.inner.setup.matches(&req.code) {
        let _ = limits.setup_ip.hit(&key);
        let _ = limits.setup_all.hit("all");
        return Err(ApiError::new(StatusCode::BAD_REQUEST, "setup.code_invalid"));
    }
    state.accept_setup(token);
    Ok(Json(SetupStatus {
        step: SetupStep::Admin,
    }))
}

/// The first user.
#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct CreateFirstAdminRequest {
    /// 2 to 32 characters of `a-z 0-9 . _ -`; stored in lower case.
    pub username: String,
    pub display_name: String,
    pub password: String,
}

/// Creates the first user, the super administrator (who sees every
/// account's photos), and signs them in. Needs the setup code first.
#[utoipa::path(post, path = "/api/v1/setup/admin", tag = "setup", request_body = CreateFirstAdminRequest,
    responses(
        (status = 201, body = SessionView, description = "Created and signed in; sets the session cookie"),
        (status = 403, body = Problem, description = "`setup.code_required`"),
        (status = 409, body = Problem, description = "`setup.already_complete`"),
        (status = 422, body = Problem, description = "`validation.failed`: `username.invalid`, `display_name.required`, `password.required`, `password.too_long`"),
    ), security(("csrf" = [])))]
pub async fn create_first_admin(
    State(state): State<AppState>,
    MaybeAuth(auth): MaybeAuth,
    headers: HeaderMap,
    ApiJson(req): ApiJson<CreateFirstAdminRequest>,
) -> ApiResult<Response> {
    if state.inner.setup.current().is_none() {
        return Err(ApiError::new(
            StatusCode::CONFLICT,
            "setup.already_complete",
        ));
    }
    if !pre_session(&auth).is_some_and(|t| state.setup_accepted(t)) {
        return Err(ApiError::new(StatusCode::FORBIDDEN, "setup.code_required"));
    }
    let meta = auth.meta().clone();
    let name = username(&req.username);
    let display = display_name(&req.display_name);
    let mut problem = ApiError::new(StatusCode::UNPROCESSABLE_ENTITY, "validation.failed");
    if name.is_none() {
        problem = problem.field("username", "username.invalid");
    }
    if display.is_none() {
        problem = problem.field("displayName", "display_name.required");
    }
    if let Err(e) = crate::password::check_new("password", &req.password) {
        problem.fields.extend(e.fields);
    }
    let (Some(name), Some(display)) = (name, display) else {
        return Err(problem);
    };
    if !problem.fields.is_empty() {
        return Err(problem);
    }
    let hash = state.passwords().hash(Zeroizing::new(req.password)).await?;
    let ip = meta.ip.to_string();
    let now = state.now_ms();
    let created = state
        .db(move |c| {
            c.writer()?.create_user(
                &Actor::system().with_ip(ip),
                &NewUser {
                    username: &name,
                    display_name: &display,
                    password_hash: Some(&hash),
                    role: Role::SuperAdmin,
                    locale: None,
                    must_change_password: false,
                },
                now,
            )
        })
        .await;
    let user = match created {
        Ok(u) => u,
        // Someone finished first.
        Err(e) if e.code == "conflict" => {
            return Err(ApiError::new(
                StatusCode::CONFLICT,
                "setup.already_complete",
            ));
        }
        Err(e) => return Err(e),
    };
    state.inner.setup.finish();
    state
        .inner
        .setup_accepted
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clear();
    audit(
        &state,
        Actor::system().with_ip(meta.ip.to_string()),
        AuditEntry::new("setup.complete").target("user", user.get()),
    )
    .await;
    tracing::info!(user = user.get(), "first-run setup is done");
    crate::adopt_ownerless_accounts(&state).await;
    // What went wrong before anyone could be told (accounts added from the
    // host, syncing before first-run setup) is told now.
    match state
        .db(move |c| c.writer()?.deliver_unaddressed_notifications(user))
        .await
    {
        Ok(0) => {}
        Ok(n) => tracing::info!(
            notifications = n,
            "gave the super administrator what happened before setup"
        ),
        Err(e) => {
            tracing::warn!(error = %e.code, "cannot deliver the notifications from before setup")
        }
    }
    let session = start_session(&state, user, false, &meta, &headers, "setup", None).await?;
    state
        .db(move |c| c.writer()?.record_login_success(user, now))
        .await?;
    answer_with_session(&state, &meta, &session, false, StatusCode::CREATED).await
}
