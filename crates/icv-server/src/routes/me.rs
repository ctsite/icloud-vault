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

use crate::auth::{self, AnyUser, SignedIn};
use crate::error::{ApiError, ApiResult, Problem};
use crate::extract::{ApiJson, ApiPath};
use crate::routes::session::{SessionStateView, audit, confirm_password, renew};
use crate::routes::views::{
    Count, PasswordConfirmation, SuperAdminView, UserView, check_display_name, check_locale,
    double_option,
};
use crate::state::AppState;
use crate::totp;
use crate::util::{now_ms, rfc3339, rfc3339_opt};

/// Light, dark, or as the system.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum Theme {
    #[default]
    System,
    Light,
    Dark,
}

/// Which notifications a user wants (in the notification centre and on
/// the external channels).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(default)]
pub struct NotificationPreferences {
    /// An iCloud account needs signing in again, or its syncs keep failing.
    pub account_problems: bool,
    /// Each finished sync.
    pub sync_reports: bool,
    /// System matters (administrators): certificates, disk space, updates.
    pub system: bool,
}

impl Default for NotificationPreferences {
    fn default() -> Self {
        Self {
            account_problems: true,
            sync_reports: false,
            system: true,
        }
    }
}

/// Personal settings.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(default)]
pub struct Preferences {
    pub theme: Theme,
    pub notifications: NotificationPreferences,
}

/// The signed-in user.
#[derive(Debug, Serialize, ToSchema)]
pub struct MeView {
    pub user: UserView,
    pub preferences: Preferences,
    /// Who sees every account's photos (the website says so).
    pub super_admin: Option<SuperAdminView>,
    /// Until when the hidden area is open.
    pub elevated_until: Option<String>,
}

async fn me_view(state: &AppState, s: &auth::SessionAuth) -> ApiResult<MeView> {
    let user = s.user.id;
    let (u, sa) = state
        .db(move |c| {
            let r = c.reader()?;
            Ok((r.user(user)?, r.super_admin()?))
        })
        .await?;
    let u = u.ok_or_else(ApiError::unauthenticated)?;
    let now = now_ms();
    Ok(MeView {
        preferences: serde_json::from_value(u.preferences.clone()).unwrap_or_default(),
        user: (&u).into(),
        super_admin: sa.map(Into::into),
        elevated_until: rfc3339_opt(s.session.elevated_until.filter(|t| *t > now)),
    })
}

/// The signed-in user, with preferences.
#[utoipa::path(get, path = "/api/v1/me", tag = "me",
    responses((status = 200, body = MeView), (status = 401, body = Problem)),
    security(("session" = [])))]
pub async fn get_me(State(state): State<AppState>, AnyUser(s): AnyUser) -> ApiResult<Json<MeView>> {
    Ok(Json(me_view(&state, &s).await?))
}

/// Changes to the own profile; missing fields stay.
#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct MeUpdate {
    pub display_name: Option<String>,
    /// `zh-TW`, `en`, or null to follow the browser.
    #[serde(default, deserialize_with = "double_option")]
    #[schema(value_type = Option<String>)]
    pub locale: Option<Option<String>>,
    pub preferences: Option<Preferences>,
}

/// Changes the own display name, language or preferences.
#[utoipa::path(patch, path = "/api/v1/me", tag = "me", request_body = MeUpdate,
    responses((status = 200, body = MeView), (status = 422, body = Problem)),
    security(("session" = []), ("csrf" = [])))]
pub async fn update_me(
    State(state): State<AppState>,
    SignedIn(s): SignedIn,
    ApiJson(req): ApiJson<MeUpdate>,
) -> ApiResult<Json<MeView>> {
    if let Some(n) = &req.display_name {
        check_display_name(n)?;
    }
    if let Some(l) = &req.locale {
        check_locale("locale", l.as_deref())?;
    }
    let user = s.user.id;
    let name = req.display_name.map(|n| n.trim().to_owned());
    let locale = req.locale;
    let prefs = req
        .preferences
        .map(|p| serde_json::to_value(p).map_err(ApiError::internal))
        .transpose()?;
    let now = now_ms();
    state
        .db(move |c| {
            c.writer()?.update_profile(
                user,
                name.as_deref(),
                locale.as_ref().map(|l| l.as_deref()),
                prefs.as_ref(),
                now,
            )
        })
        .await?;
    Ok(Json(me_view(&state, &s).await?))
}

/// A new password.
#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct PasswordChange {
    pub current_password: String,
    pub new_password: String,
}

/// Changes the own password. Signs out every other session and renews
/// this one.
#[utoipa::path(post, path = "/api/v1/me/password", tag = "me", request_body = PasswordChange,
    responses(
        (status = 200, body = SessionStateView, description = "Changed; the session cookie is renewed"),
        (status = 403, body = Problem, description = "`wrong_password`"),
        (status = 422, body = Problem, description = "`weak_password`"),
    ), security(("session" = []), ("csrf" = [])))]
pub async fn change_password(
    State(state): State<AppState>,
    AnyUser(s): AnyUser,
    ApiJson(req): ApiJson<PasswordChange>,
) -> ApiResult<Response> {
    let new = Zeroizing::new(req.new_password);
    confirm_password(&state, &s, req.current_password.clone()).await?;
    crate::password::check_new(
        "new_password",
        &new,
        &[&s.user.username, &s.user.display_name],
    )?;
    if *new == req.current_password {
        return Err(ApiError::invalid(
            "new_password",
            "unchanged",
            "choose a new password",
        ));
    }
    let hash = state.passwords().hash(new).await?;
    let actor = s.actor();
    let (user, keep) = (s.user.id, s.session.id);
    let now = now_ms();
    state
        .db(move |c| {
            let mut w = c.writer()?;
            w.set_password_hash(&actor, user, &hash, false, now)?;
            w.delete_user_sessions(user, Some(keep))?;
            Ok(())
        })
        .await?;
    renew(&state, &s, false, None).await
}

/// One of the own sessions.
#[derive(Debug, Serialize, ToSchema)]
pub struct SessionView {
    pub id: i64,
    /// This browser's session.
    pub current: bool,
    pub created_at: String,
    pub last_seen_at: String,
    pub expires_at: String,
    pub ip: Option<String>,
    pub user_agent: Option<String>,
}

/// The own sessions (signed-in browsers), the current one included.
#[utoipa::path(get, path = "/api/v1/me/sessions", tag = "me",
    responses((status = 200, body = Vec<SessionView>)), security(("session" = [])))]
pub async fn list_sessions(
    State(state): State<AppState>,
    SignedIn(s): SignedIn,
) -> ApiResult<Json<Vec<SessionView>>> {
    let user = s.user.id;
    let list = state.db(move |c| c.reader()?.sessions(user)).await?;
    let now = now_ms();
    Ok(Json(
        list.into_iter()
            .filter(|x| !x.mfa_pending && x.expires_at > now)
            .map(|x| SessionView {
                id: x.id.get(),
                current: x.id == s.session.id,
                created_at: rfc3339(x.created_at),
                last_seen_at: rfc3339(x.last_seen_at),
                expires_at: rfc3339(x.expires_at),
                ip: x.ip,
                user_agent: x.user_agent,
            })
            .collect(),
    ))
}

/// Signs out every other session.
#[utoipa::path(delete, path = "/api/v1/me/sessions", tag = "me",
    responses((status = 200, body = Count)), security(("session" = []), ("csrf" = [])))]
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
    params(("id" = i64, Path)),
    responses((status = 204), (status = 404, body = Problem)),
    security(("session" = []), ("csrf" = [])))]
pub async fn revoke_session(
    State(state): State<AppState>,
    SignedIn(s): SignedIn,
    ApiPath(id): ApiPath<i64>,
) -> ApiResult<Response> {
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
pub struct TotpEnrollment {
    /// The secret in base32, for typing in.
    pub secret: String,
    /// The `otpauth://` URI to show as a QR code.
    pub otpauth_uri: String,
    pub algorithm: String,
    pub digits: u32,
    pub period: i64,
}

/// Starts setting up the second factor (needs the password). Confirm it
/// with a first code. A second factor already set up must be removed
/// first.
#[utoipa::path(post, path = "/api/v1/me/totp", tag = "me", request_body = PasswordConfirmation,
    responses(
        (status = 200, body = TotpEnrollment),
        (status = 403, body = Problem, description = "`wrong_password`"),
        (status = 409, body = Problem, description = "`totp_already_enabled`"),
    ), security(("session" = []), ("csrf" = [])))]
pub async fn start_totp(
    State(state): State<AppState>,
    AnyUser(s): AnyUser,
    ApiJson(req): ApiJson<PasswordConfirmation>,
) -> ApiResult<Json<TotpEnrollment>> {
    if s.user.totp_enabled {
        return Err(ApiError::conflict(
            "totp_already_enabled",
            "remove the second factor first",
        ));
    }
    confirm_password(&state, &s, req.password).await?;
    let secret = Zeroizing::new(totp::new_secret());
    let sealed = state
        .keys()
        .seal(&crate::secrets::totp_context(s.user.id), &secret[..]);
    let user = s.user.id;
    let now = now_ms();
    state
        .db(move |c| {
            c.writer()?
                .set_totp_secret(user, &sealed.blob, &sealed.key_id, now)
        })
        .await
        .map_err(|e| {
            if e.code == "conflict" {
                ApiError::conflict("totp_already_enabled", "remove the second factor first")
            } else {
                e
            }
        })?;
    let issuer = crate::routes::settings::instance_name(&state).await?;
    Ok(Json(TotpEnrollment {
        secret: totp::encode_secret(&secret[..]),
        otpauth_uri: totp::provisioning_uri(&secret[..], &issuer, &s.user.username),
        algorithm: "SHA1".into(),
        digits: totp::DIGITS,
        period: totp::PERIOD_SECONDS,
    }))
}

/// A code from the authenticator app.
#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct TotpCode {
    pub code: String,
}

/// Recovery codes, shown once. Each signs in once instead of a code.
#[derive(Debug, Serialize, ToSchema)]
pub struct RecoveryCodes {
    pub codes: Vec<String>,
}

async fn new_recovery_codes(
    state: &AppState,
    user: icv_catalog::UserId,
) -> ApiResult<RecoveryCodes> {
    let codes = totp::new_recovery_codes();
    let hashes: Vec<Vec<u8>> = codes.iter().map(|c| totp::recovery_code_hash(c)).collect();
    let now = now_ms();
    state
        .db(move |c| c.writer()?.replace_recovery_codes(user, &hashes, now))
        .await?;
    Ok(RecoveryCodes { codes })
}

/// Confirms the second factor with a first code; answers the recovery
/// codes.
#[utoipa::path(post, path = "/api/v1/me/totp/confirm", tag = "me", request_body = TotpCode,
    responses(
        (status = 200, body = RecoveryCodes),
        (status = 401, body = Problem, description = "`invalid_code`"),
        (status = 409, body = Problem, description = "`totp_already_enabled`, `totp_not_enabled` (not started)"),
    ), security(("session" = []), ("csrf" = [])))]
pub async fn confirm_totp(
    State(state): State<AppState>,
    AnyUser(s): AnyUser,
    ApiJson(req): ApiJson<TotpCode>,
) -> ApiResult<Json<RecoveryCodes>> {
    if s.user.totp_enabled {
        return Err(ApiError::conflict(
            "totp_already_enabled",
            "the second factor is already set up",
        ));
    }
    let key = format!("enrol:{}", s.user.id);
    state
        .limits()
        .mfa
        .check(&key)
        .map_err(ApiError::rate_limited)?;
    let user = s.user.id;
    let keys = state.keys().clone();
    let now = now_ms();
    let outcome = state
        .db(move |c| {
            let Some(secret) = c.reader()?.totp_secret(user)? else {
                return Ok(Err("totp_not_enabled"));
            };
            let Ok(plain) = keys.open(
                &crate::secrets::totp_context(user),
                &secret.secret,
                &secret.key_id,
            ) else {
                return Ok(Err("totp_not_enabled"));
            };
            match totp::verify(&plain, &req.code, now) {
                Some(step) if c.writer()?.use_totp_step(user, step, now)? => Ok(Ok(())),
                _ => Ok(Err("invalid_code")),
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
        Err("totp_not_enabled") => Err(ApiError::conflict(
            "totp_not_enabled",
            "start setting up the second factor first",
        )),
        Err(_) => {
            let _ = state.limits().mfa.hit(&key);
            Err(ApiError::new(StatusCode::UNAUTHORIZED, "invalid_code"))
        }
    }
}

/// Removes the own second factor (needs the password).
#[utoipa::path(post, path = "/api/v1/me/totp/disable", tag = "me", request_body = PasswordConfirmation,
    responses(
        (status = 204),
        (status = 403, body = Problem, description = "`wrong_password`"),
        (status = 409, body = Problem, description = "`totp_not_enabled`"),
    ), security(("session" = []), ("csrf" = [])))]
pub async fn disable_totp(
    State(state): State<AppState>,
    SignedIn(s): SignedIn,
    ApiJson(req): ApiJson<PasswordConfirmation>,
) -> ApiResult<StatusCode> {
    if !s.user.totp_enabled {
        return Err(ApiError::conflict(
            "totp_not_enabled",
            "the second factor is not set up",
        ));
    }
    confirm_password(&state, &s, req.password).await?;
    let actor = s.actor();
    let user = s.user.id;
    let now = now_ms();
    state
        .db(move |c| c.writer()?.remove_totp(&actor, user, now))
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Replaces the recovery codes (needs the password).
#[utoipa::path(post, path = "/api/v1/me/totp/recovery-codes", tag = "me", request_body = PasswordConfirmation,
    responses(
        (status = 200, body = RecoveryCodes),
        (status = 403, body = Problem, description = "`wrong_password`"),
        (status = 409, body = Problem, description = "`totp_not_enabled`"),
    ), security(("session" = []), ("csrf" = [])))]
pub async fn regenerate_recovery_codes(
    State(state): State<AppState>,
    SignedIn(s): SignedIn,
    ApiJson(req): ApiJson<PasswordConfirmation>,
) -> ApiResult<Json<RecoveryCodes>> {
    if !s.user.totp_enabled {
        return Err(ApiError::conflict(
            "totp_not_enabled",
            "the second factor is not set up",
        ));
    }
    confirm_password(&state, &s, req.password).await?;
    audit(
        &state,
        s.actor(),
        AuditEntry::new("user.recovery_codes_replace").target("user", s.user.id.get()),
    )
    .await;
    Ok(Json(new_recovery_codes(&state, s.user.id).await?))
}
