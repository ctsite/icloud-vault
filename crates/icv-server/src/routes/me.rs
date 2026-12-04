//! The signed-in user's own things: profile and preferences, password,
//! sessions, second factor.

use axum::Json;
use axum::extract::State;
use axum::response::{IntoResponse, Response};
use http::{StatusCode, header};
use icv_catalog::{AuditEntry, SessionId};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use zeroize::Zeroizing;

use crate::auth::{self, AnyUser, SessionAuth, SignedIn};
use crate::error::{ApiError, ApiResult, Problem};
use crate::extract::{ApiJson, ApiPath, OptionalJson, parse_id};
use crate::passkeys::{Confirmation, confirm};
use crate::routes::session::{audit, confirm_password, cookie, rotate};
use crate::routes::views::{
    Count, CurrentUser, NotificationPreferences, Preferences, StoredPreferences, Theme,
    check_language, current_user, display_name, double_option,
};
use crate::state::AppState;
use crate::totp;
use crate::util::rfc3339;

/// The signed-in user.
#[utoipa::path(get, path = "/api/v1/me", tag = "me",
    responses((status = 200, body = CurrentUser), (status = 401, body = Problem)),
    security(("session" = [])))]
pub async fn get_me(
    State(state): State<AppState>,
    AnyUser(s): AnyUser,
) -> ApiResult<Json<CurrentUser>> {
    Ok(Json(current_user(&state, s.user.id).await?))
}

/// A new display name.
#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct ProfileUpdate {
    pub display_name: String,
}

/// Changes the own display name.
#[utoipa::path(patch, path = "/api/v1/me", tag = "me", request_body = ProfileUpdate,
    responses((status = 200, body = CurrentUser), (status = 422, body = Problem)),
    security(("session" = []), ("csrf" = [])))]
pub async fn update_me(
    State(state): State<AppState>,
    SignedIn(s): SignedIn,
    ApiJson(req): ApiJson<ProfileUpdate>,
) -> ApiResult<Json<CurrentUser>> {
    let name = display_name(&req.display_name)
        .ok_or_else(|| ApiError::validation("displayName", "display_name.required"))?;
    let user = s.user.id;
    let now = state.now_ms();
    state
        .db(move |c| {
            c.writer()?
                .update_profile(user, Some(&name), None, None, now)
        })
        .await?;
    Ok(Json(current_user(&state, user).await?))
}

/// Changes to the preferences; missing fields stay.
#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct PreferencesUpdate {
    /// `zh-TW`, `en`, or null to follow the browser.
    #[serde(default, deserialize_with = "double_option")]
    #[schema(value_type = Option<String>)]
    pub language: Option<Option<String>>,
    pub theme: Option<Theme>,
    pub notifications: Option<NotificationPreferences>,
}

/// Changes the own language, theme or notification choices.
#[utoipa::path(patch, path = "/api/v1/me/preferences", tag = "me", request_body = PreferencesUpdate,
    responses((status = 200, body = Preferences), (status = 422, body = Problem)),
    security(("session" = []), ("csrf" = [])))]
pub async fn update_preferences(
    State(state): State<AppState>,
    AnyUser(s): AnyUser,
    ApiJson(req): ApiJson<PreferencesUpdate>,
) -> ApiResult<Json<Preferences>> {
    if let Some(l) = &req.language {
        check_language("language", l.as_deref())?;
    }
    let mut stored: StoredPreferences =
        serde_json::from_value(s.user.preferences.clone()).unwrap_or_default();
    if let Some(t) = req.theme {
        stored.theme = t;
    }
    if let Some(n) = req.notifications {
        stored.notifications = n;
    }
    let prefs = serde_json::to_value(&stored).map_err(ApiError::internal)?;
    let user = s.user.id;
    let language = req.language;
    let now = state.now_ms();
    let u = state
        .db(move |c| {
            c.writer()?.update_profile(
                user,
                None,
                language.as_ref().map(|l| l.as_deref()),
                Some(&prefs),
                now,
            )?;
            c.reader()?.user(user)
        })
        .await?
        .ok_or_else(ApiError::unauthenticated)?;
    Ok(Json(Preferences::of(&u)))
}

/// A new password.
#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct ChangePasswordRequest {
    pub current_password: String,
    pub new_password: String,
}

/// What changing the password left as it was.
#[derive(Debug, Serialize, ToSchema)]
pub struct PasswordChanged {
    /// The passkeys that still sign in as this user (a new password does
    /// not remove them; they are removed in Settings and administration › Sign-in and security).
    pub passkeys: usize,
}

/// Changes the own password. Signs out every other session and gives this
/// one a new cookie (so the CSRF token changes too: read `GET /session`
/// again). Passkeys stay; the answer says how many, and the user is
/// notified when there are any.
#[utoipa::path(post, path = "/api/v1/me/password", tag = "me", request_body = ChangePasswordRequest,
    responses(
        (status = 200, body = PasswordChanged, description = "Changed; the session cookie is renewed"),
        (status = 422, body = Problem, description = "`validation.failed`: `currentPassword` `auth.password_incorrect`; `newPassword` `password.required`, `password.too_long`, `password.same_as_current`"),
        (status = 429, body = Problem, description = "`auth.locked`"),
    ),
    extensions(("x-while-impersonating" = json!("unavailable"))),
    security(("session" = []), ("csrf" = [])))]
pub async fn change_password(
    State(state): State<AppState>,
    AnyUser(s): AnyUser,
    ApiJson(req): ApiJson<ChangePasswordRequest>,
) -> ApiResult<Response> {
    let new = Zeroizing::new(req.new_password);
    crate::password::check_new("newPassword", &new)?;
    confirm_password(&state, &s, "currentPassword", req.current_password.clone()).await?;
    if *new == req.current_password {
        return Err(ApiError::validation(
            "newPassword",
            "password.same_as_current",
        ));
    }
    let hash = state.passwords().hash(new).await?;
    let actor = s.actor();
    let (user, keep) = (s.user.id, s.session.id);
    let now = state.now_ms();
    let who = s.user.clone();
    let passkeys = state
        .db(move |c| {
            {
                let mut w = c.writer()?;
                w.set_password_hash(&actor, user, &hash, false, now)?;
                w.delete_user_sessions(user, Some(keep))?;
            }
            crate::notify::after_password_change(c, &who, false, now)
        })
        .await?;
    let token = rotate(&state, &s, false, None).await?;
    Ok((
        StatusCode::OK,
        [(header::SET_COOKIE, cookie(&state, &s.meta, &token, false))],
        Json(PasswordChanged { passkeys }),
    )
        .into_response())
}

/// One of the own sessions.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SessionInfo {
    pub id: String,
    /// This browser's session.
    pub current: bool,
    pub created_at: String,
    pub last_seen_at: String,
    pub expires_at: String,
    pub ip: Option<String>,
    pub user_agent: Option<String>,
    /// How it signed in: `password`, `password_totp`,
    /// `password_recovery_code`, `passkey` or `setup` (addition; null for
    /// sessions from before this was kept).
    pub sign_in_method: Option<String>,
}

/// The own sessions (signed-in browsers), the current one included.
#[derive(Debug, Serialize, ToSchema)]
pub struct SessionList {
    pub items: Vec<SessionInfo>,
}

/// The own signed-in browsers.
#[utoipa::path(get, path = "/api/v1/me/sessions", tag = "me",
    responses((status = 200, body = SessionList)),
    extensions(("x-while-impersonating" = json!("unavailable"))),
    security(("session" = [])))]
pub async fn list_sessions(
    State(state): State<AppState>,
    SignedIn(s): SignedIn,
) -> ApiResult<Json<SessionList>> {
    let user = s.user.id;
    let list = state.db(move |c| c.reader()?.sessions(user)).await?;
    let now = state.now_ms();
    Ok(Json(SessionList {
        items: list
            .into_iter()
            .filter(|x| !x.mfa_pending && x.expires_at > now)
            .map(|x| SessionInfo {
                id: x.id.to_string(),
                current: x.id == s.session.id,
                created_at: rfc3339(x.created_at),
                last_seen_at: rfc3339(x.last_seen_at),
                expires_at: rfc3339(x.expires_at),
                ip: x.ip,
                user_agent: x.user_agent,
                sign_in_method: x.sign_in_method,
            })
            .collect(),
    }))
}

/// Signs out every other session.
#[utoipa::path(delete, path = "/api/v1/me/sessions", tag = "me",
    responses((status = 200, body = Count)),
    extensions(("x-while-impersonating" = json!("unavailable"))),
    security(("session" = []), ("csrf" = [])))]
pub async fn revoke_other_sessions(
    State(state): State<AppState>,
    SignedIn(s): SignedIn,
) -> ApiResult<Json<Count>> {
    let (user, keep) = (s.user.id, s.session.id);
    let n = state
        .db(move |c| c.writer()?.delete_user_sessions(user, Some(keep)))
        .await?;
    audit(
        &state,
        s.actor(),
        AuditEntry::new("auth.sessions_revoke").target("user", user.get()),
    )
    .await;
    Ok(Json(Count { count: n as u64 }))
}

/// Signs out one of the own sessions (the current one signs this browser
/// out).
#[utoipa::path(delete, path = "/api/v1/me/sessions/{id}", tag = "me",
    params(("id" = String, Path)),
    responses((status = 204), (status = 404, body = Problem)),
    extensions(("x-while-impersonating" = json!("unavailable"))),
    security(("session" = []), ("csrf" = [])))]
pub async fn revoke_session(
    State(state): State<AppState>,
    SignedIn(s): SignedIn,
    ApiPath(id): ApiPath<String>,
) -> ApiResult<Response> {
    let id = parse_id("id", &id).map_err(|_| ApiError::not_found())?;
    let user = s.user.id;
    let sid = SessionId::new(id);
    let gone = state
        .db(move |c| c.writer()?.delete_user_session(user, sid))
        .await?;
    if !gone {
        return Err(ApiError::not_found());
    }
    audit(
        &state,
        s.actor(),
        AuditEntry::new("auth.session_revoke").target("session", id),
    )
    .await;
    if sid == s.session.id {
        return Ok((
            StatusCode::NO_CONTENT,
            [(header::SET_COOKIE, auth::clear_session_cookie(s.meta.https))],
        )
            .into_response());
    }
    Ok(StatusCode::NO_CONTENT.into_response())
}

/// What an authenticator app needs. `secret` is shown during set-up only.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct TotpSetup {
    /// The secret in base32, for typing in.
    pub secret: String,
    /// The `otpauth://` URI to show as a QR code.
    pub otpauth_uri: String,
}

/// Whether the session signed in or confirmed it's the user recently.
pub(crate) fn recently_proven(state: &AppState, s: &SessionAuth) -> bool {
    let now = state.now_ms();
    let window = i64::try_from(state.options().sessions.elevation.as_millis()).unwrap_or(i64::MAX);
    s.session.created_at > now - window || s.session.elevated_until.is_some_and(|t| t > now)
}

/// Starts (or starts again) setting up the second factor. Needs a recent
/// proof: a sign-in or `POST /session/elevate` within the last 15 minutes,
/// or the password or a passkey in the body; otherwise
/// `auth.reauth_required`. A second factor already set up must be turned
/// off first.
#[utoipa::path(post, path = "/api/v1/me/totp/setup", tag = "me", request_body(content = Option<Confirmation>, description = "Optional: the password or a passkey, when the session is not recent"),
    responses(
        (status = 200, body = TotpSetup),
        (status = 401, body = Problem, description = "`passkey.not_registered`, `passkey.invalid`"),
        (status = 403, body = Problem, description = "`auth.reauth_required`"),
        (status = 409, body = Problem, description = "`totp.already_enabled`, `passkey.challenge_expired`"),
        (status = 422, body = Problem, description = "`fields.password.code = auth.password_incorrect`"),
    ),
    extensions(("x-while-impersonating" = json!("unavailable"))),
    security(("session" = []), ("csrf" = [])))]
pub async fn start_totp(
    State(state): State<AppState>,
    AnyUser(s): AnyUser,
    OptionalJson(req): OptionalJson<Confirmation>,
) -> ApiResult<Json<TotpSetup>> {
    if s.user.totp_enabled {
        return Err(ApiError::new(StatusCode::CONFLICT, "totp.already_enabled"));
    }
    match req {
        Some(c) => {
            confirm(&state, &s, "password", c).await?;
        }
        None if recently_proven(&state, &s) => {}
        None => return Err(ApiError::new(StatusCode::FORBIDDEN, "auth.reauth_required")),
    }
    let secret = Zeroizing::new(totp::new_secret());
    let sealed = state
        .keys()
        .seal(&crate::secrets::totp_context(s.user.id), &secret[..]);
    let user = s.user.id;
    let now = state.now_ms();
    state
        .db(move |c| {
            c.writer()?
                .set_totp_secret(user, &sealed.blob, &sealed.key_id, now)
        })
        .await
        .map_err(|e| {
            if e.code == "conflict" {
                ApiError::new(StatusCode::CONFLICT, "totp.already_enabled")
            } else {
                e
            }
        })?;
    let issuer = crate::routes::settings::instance_name(&state).await?;
    Ok(Json(TotpSetup {
        secret: totp::encode_secret(&secret[..]),
        otpauth_uri: totp::provisioning_uri(&secret[..], &issuer, &s.user.username),
    }))
}

/// A code from the authenticator app.
#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct TotpEnableRequest {
    pub code: String,
}

/// Recovery codes, shown once. Each signs in once instead of a code.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct RecoveryCodes {
    pub recovery_codes: Vec<String>,
}

async fn new_recovery_codes(
    state: &AppState,
    user: icv_catalog::UserId,
) -> ApiResult<RecoveryCodes> {
    let codes = totp::new_recovery_codes();
    let hashes: Vec<Vec<u8>> = codes.iter().map(|c| totp::recovery_code_hash(c)).collect();
    let now = state.now_ms();
    state
        .db(move |c| c.writer()?.replace_recovery_codes(user, &hashes, now))
        .await?;
    Ok(RecoveryCodes {
        recovery_codes: codes,
    })
}

/// Turns the second factor on with a first code; answers the recovery
/// codes.
#[utoipa::path(post, path = "/api/v1/me/totp/enable", tag = "me", request_body = TotpEnableRequest,
    responses(
        (status = 200, body = RecoveryCodes),
        (status = 409, body = Problem, description = "`totp.already_enabled`, `totp.setup_expired` (not started)"),
        (status = 422, body = Problem, description = "`fields.code.code = auth.totp_invalid`"),
        (status = 429, body = Problem, description = "`rate_limited`"),
    ),
    extensions(("x-while-impersonating" = json!("unavailable"))),
    security(("session" = []), ("csrf" = [])))]
pub async fn enable_totp(
    State(state): State<AppState>,
    AnyUser(s): AnyUser,
    ApiJson(req): ApiJson<TotpEnableRequest>,
) -> ApiResult<Json<RecoveryCodes>> {
    if s.user.totp_enabled {
        return Err(ApiError::new(StatusCode::CONFLICT, "totp.already_enabled"));
    }
    let key = format!("enrol:{}", s.user.id);
    state
        .limits()
        .mfa
        .check(&key)
        .map_err(ApiError::rate_limited)?;
    let user = s.user.id;
    let keys = state.keys().clone();
    let now = state.now_ms();
    let outcome = state
        .db(move |c| {
            let Some(secret) = c.reader()?.totp_secret(user)? else {
                return Ok(Err("totp.setup_expired"));
            };
            let Ok(plain) = keys.open(
                &crate::secrets::totp_context(user),
                &secret.secret,
                &secret.key_id,
            ) else {
                return Ok(Err("totp.setup_expired"));
            };
            match totp::verify(&plain, &req.code, now) {
                Some(step) if c.writer()?.use_totp_step(user, step, now)? => Ok(Ok(())),
                _ => Ok(Err("auth.totp_invalid")),
            }
        })
        .await?;
    match outcome {
        Ok(()) => {
            state.limits().mfa.clear(&key);
            audit(
                &state,
                s.actor(),
                AuditEntry::new("user.totp_enable").target("user", user.get()),
            )
            .await;
            Ok(Json(new_recovery_codes(&state, user).await?))
        }
        Err("totp.setup_expired") => Err(ApiError::new(StatusCode::CONFLICT, "totp.setup_expired")),
        Err(_) => {
            let _ = state.limits().mfa.hit(&key);
            Err(ApiError::validation("code", "auth.totp_invalid"))
        }
    }
}

/// Turns the own second factor off (needs the password or a passkey).
#[utoipa::path(post, path = "/api/v1/me/totp/disable", tag = "me", request_body = Confirmation,
    responses(
        (status = 204),
        (status = 401, body = Problem, description = "`passkey.not_registered`, `passkey.invalid`"),
        (status = 409, body = Problem, description = "`totp.not_enabled`, `passkey.challenge_expired`"),
        (status = 422, body = Problem, description = "`fields.password.code = auth.password_incorrect`"),
    ),
    extensions(("x-while-impersonating" = json!("unavailable"))),
    security(("session" = []), ("csrf" = [])))]
pub async fn disable_totp(
    State(state): State<AppState>,
    SignedIn(s): SignedIn,
    ApiJson(req): ApiJson<Confirmation>,
) -> ApiResult<StatusCode> {
    if !s.user.totp_enabled {
        return Err(ApiError::new(StatusCode::CONFLICT, "totp.not_enabled"));
    }
    confirm(&state, &s, "password", req).await?;
    let actor = s.actor();
    let user = s.user.id;
    let now = state.now_ms();
    state
        .db(move |c| c.writer()?.remove_totp(&actor, user, now))
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Replaces the recovery codes (needs the password or a passkey); the old
/// ones stop working.
#[utoipa::path(post, path = "/api/v1/me/totp/recovery-codes", tag = "me", request_body = Confirmation,
    responses(
        (status = 200, body = RecoveryCodes),
        (status = 401, body = Problem, description = "`passkey.not_registered`, `passkey.invalid`"),
        (status = 409, body = Problem, description = "`totp.not_enabled`, `passkey.challenge_expired`"),
        (status = 422, body = Problem, description = "`fields.password.code = auth.password_incorrect`"),
    ),
    extensions(("x-while-impersonating" = json!("unavailable"))),
    security(("session" = []), ("csrf" = [])))]
pub async fn regenerate_recovery_codes(
    State(state): State<AppState>,
    SignedIn(s): SignedIn,
    ApiJson(req): ApiJson<Confirmation>,
) -> ApiResult<Json<RecoveryCodes>> {
    if !s.user.totp_enabled {
        return Err(ApiError::new(StatusCode::CONFLICT, "totp.not_enabled"));
    }
    confirm(&state, &s, "password", req).await?;
    audit(
        &state,
        s.actor(),
        AuditEntry::new("user.recovery_codes_replace").target("user", s.user.id.get()),
    )
    .await;
    Ok(Json(new_recovery_codes(&state, s.user.id).await?))
}
