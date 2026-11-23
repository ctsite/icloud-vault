//! Signing in and out: the password, the second factor, confirming the
//! password again for the hidden area.

use std::time::Duration;

use axum::Json;
use axum::extract::State;
use axum::response::{IntoResponse, Response};
use http::{HeaderMap, StatusCode, header};
use icv_catalog::{Actor, AuditEntry, SessionId, User, UserId};
use serde::{Deserialize, Serialize};
use serde_json::json;
use utoipa::ToSchema;
use zeroize::Zeroizing;

use crate::auth::{self, Auth, MaybeAuth, SessionAuth, SignedIn};
use crate::error::{ApiError, ApiResult, Problem};
use crate::extract::ApiJson;
use crate::limit::ip_key;
use crate::net::client::ClientMeta;
use crate::routes::views::{PasswordConfirmation, UserView};
use crate::state::AppState;
use crate::util::{now_ms, random_token, rfc3339, rfc3339_opt};

/// Where a browser stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum SessionStateKind {
    Anonymous,
    /// The password was right; the second factor is due.
    MfaRequired,
    SignedIn,
}

/// The browser's session. `csrf_token` goes into the `X-CSRF-Token`
/// header of every request that changes something; it changes whenever
/// the session is renewed (second factor, password confirmed, password
/// changed), and each such answer carries the new one.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct SessionStateView {
    pub state: SessionStateKind,
    pub user: Option<UserView>,
    pub csrf_token: Option<String>,
    /// What the user has to do before anything else:
    /// `password_change_required` or `totp_enrollment_required`.
    pub restriction: Option<String>,
    /// Until when the hidden area is open.
    pub elevated_until: Option<String>,
    pub expires_at: Option<String>,
    /// No administrator exists yet; the website shows the setup.
    pub setup_required: bool,
}

pub(crate) fn state_view(state: &AppState, auth: &Auth) -> SessionStateView {
    let setup_required = state.inner.setup.current().is_some();
    match auth {
        Auth::Anonymous(_) | Auth::Token(_) => SessionStateView {
            state: SessionStateKind::Anonymous,
            user: None,
            csrf_token: None,
            restriction: None,
            elevated_until: None,
            expires_at: None,
            setup_required,
        },
        Auth::Pending(s) => SessionStateView {
            state: SessionStateKind::MfaRequired,
            user: None,
            csrf_token: Some(s.csrf()),
            restriction: None,
            elevated_until: None,
            expires_at: Some(rfc3339(s.session.expires_at)),
            setup_required,
        },
        Auth::User(s) => signed_in_view(state, &s.user, &s.token, s, None),
    }
}

fn signed_in_view(
    state: &AppState,
    user: &User,
    token: &str,
    s: &SessionAuth,
    elevated_until: Option<i64>,
) -> SessionStateView {
    let now = now_ms();
    SessionStateView {
        state: SessionStateKind::SignedIn,
        user: Some(user.into()),
        csrf_token: Some(auth::csrf_token(token)),
        restriction: s.restriction.map(|r| r.code().to_owned()),
        elevated_until: rfc3339_opt(
            elevated_until
                .or(s.session.elevated_until)
                .filter(|t| *t > now),
        ),
        expires_at: Some(rfc3339(s.session.expires_at)),
        setup_required: state.inner.setup.current().is_some(),
    }
}

fn ms(d: Duration) -> i64 {
    i64::try_from(d.as_millis()).unwrap_or(i64::MAX)
}

/// A new session for `user`. Returns its token.
pub(crate) async fn start_session(
    state: &AppState,
    user: UserId,
    mfa_pending: bool,
    meta: &ClientMeta,
    headers: &HeaderMap,
) -> ApiResult<(Zeroizing<String>, i64)> {
    let token = Zeroizing::new(random_token());
    let hash = auth::session_hash(&token);
    let lt = state.options().sessions;
    let now = now_ms();
    let expires = if mfa_pending {
        now + ms(lt.mfa_pending)
    } else {
        now + ms(lt.idle).min(ms(lt.absolute))
    };
    let ip = meta.ip.to_string();
    let ua: Option<String> = headers
        .get(header::USER_AGENT)
        .and_then(|v| v.to_str().ok())
        .map(|s| s.chars().take(256).collect());
    let keep = state.options().max_sessions_per_user;
    state
        .db(move |c| {
            let mut w = c.writer()?;
            w.create_session(
                user,
                &hash,
                mfa_pending,
                expires,
                Some(&ip),
                ua.as_deref(),
                now,
            )?;
            w.trim_user_sessions(user, keep)?;
            Ok(())
        })
        .await?;
    Ok((token, expires))
}

/// The `Set-Cookie` of a session's token.
pub(crate) fn cookie(
    state: &AppState,
    meta: &ClientMeta,
    token: &str,
    pending: bool,
) -> (header::HeaderName, http::HeaderValue) {
    let lt = state.options().sessions;
    let age = if pending { lt.mfa_pending } else { lt.absolute };
    (
        header::SET_COOKIE,
        auth::session_cookie(token, meta.https, age),
    )
}

/// Gives the session a new token (and maybe completes its second factor
/// or opens the hidden area); answers with the new state and cookie.
pub(crate) async fn renew(
    state: &AppState,
    s: &SessionAuth,
    complete_mfa: bool,
    elevate_until: Option<i64>,
) -> ApiResult<Response> {
    let token = Zeroizing::new(random_token());
    let hash = auth::session_hash(&token);
    let id = s.session.id;
    let user = s.user.id;
    let now = now_ms();
    let fresh = state
        .db(move |c| {
            c.writer()?
                .rotate_session(id, &hash, complete_mfa, elevate_until, now)?;
            c.reader()?.user(user)
        })
        .await?
        .ok_or_else(ApiError::unauthenticated)?;
    let mut view = signed_in_view(state, &fresh, &token, s, elevate_until);
    // The restriction is worked out again on the next request (the
    // password or the second factor may just have changed); say what it
    // will be.
    let require = state
        .db(|c| crate::routes::settings::require_totp(&c.reader()?))
        .await?;
    view.restriction = if fresh.must_change_password {
        Some("password_change_required".into())
    } else if require && !fresh.totp_enabled {
        Some("totp_enrollment_required".into())
    } else {
        None
    };
    Ok(([cookie(state, &s.meta, &token, false)], Json(view)).into_response())
}

pub(crate) async fn audit(state: &AppState, actor: Actor, entry: AuditEntry<'static>) {
    let now = now_ms();
    if let Err(e) = state
        .db(move |c| c.writer()?.record_audit(&actor, &entry, now))
        .await
    {
        tracing::warn!(code = e.code, "cannot write the audit log");
    }
}

fn locked(seconds: u64) -> ApiError {
    ApiError::new(StatusCode::TOO_MANY_REQUESTS, "account_locked").retry_after(seconds)
}

fn invalid_credentials() -> ApiError {
    ApiError::new(StatusCode::UNAUTHORIZED, "invalid_credentials")
}

/// Records a failed proof of who a user is (password or second factor):
/// counts towards the user's lock. Returns the error to answer.
pub(crate) async fn failed_proof(
    state: &AppState,
    user: UserId,
    meta: &ClientMeta,
    action: &'static str,
    error: ApiError,
) -> ApiError {
    let limits = state.options().sign_in;
    let now = now_ms();
    let lock_ms = i64::try_from(limits.lock_for.as_millis()).unwrap_or(i64::MAX);
    let ip = meta.ip.to_string();
    let locked_until = state
        .db(move |c| {
            let mut w = c.writer()?;
            let until = w.record_login_failure(user, i64::from(limits.lock_after), lock_ms, now)?;
            w.record_audit(
                &Actor::system().with_ip(ip.clone()),
                &AuditEntry::new(action).target("user", user.get()),
                now,
            )?;
            if until.is_some() {
                w.record_audit(
                    &Actor::system().with_ip(ip),
                    &AuditEntry::new("auth.locked").target("user", user.get()),
                    now,
                )?;
            }
            Ok(until)
        })
        .await;
    match locked_until {
        Ok(Some(until)) => locked(u64::try_from((until - now) / 1000).unwrap_or(1)),
        Ok(None) => error,
        Err(e) => e,
    }
}

/// Errors when the user is locked after failed sign-ins.
pub(crate) async fn check_lock(state: &AppState, user: UserId) -> ApiResult<()> {
    let now = now_ms();
    let until = state
        .db(move |c| {
            let r = c.reader()?;
            let Some(u) = r.user(user)? else {
                return Ok(None);
            };
            Ok(r.user_credentials(&u.username)?
                .and_then(|c| c.locked_until))
        })
        .await?;
    match until {
        Some(t) if t > now => Err(locked(u64::try_from((t - now) / 1000).unwrap_or(1))),
        _ => Ok(()),
    }
}

/// Checks a user's password (counting a wrong one towards the lock).
pub(crate) async fn confirm_password(
    state: &AppState,
    s: &SessionAuth,
    password: String,
) -> ApiResult<()> {
    let password = Zeroizing::new(password);
    check_lock(state, s.user.id).await?;
    let user = s.user.id;
    let hash = state.db(move |c| c.reader()?.password_hash(user)).await?;
    let ok = match hash {
        Some(h) if password.len() <= crate::password::MAX_BYTES => {
            state.passwords().verify(password, h).await?
        }
        _ => false,
    };
    if ok {
        Ok(())
    } else {
        Err(failed_proof(
            state,
            user,
            &s.meta,
            "auth.password_confirm_failed",
            ApiError::new(StatusCode::FORBIDDEN, "wrong_password"),
        )
        .await)
    }
}

/// The browser's session.
#[utoipa::path(get, path = "/api/v1/session", tag = "session",
    responses((status = 200, body = SessionStateView)), security(()))]
pub async fn get_session(
    State(state): State<AppState>,
    MaybeAuth(auth): MaybeAuth,
) -> Json<SessionStateView> {
    Json(state_view(&state, &auth))
}

/// Sign-in.
#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct SignInRequest {
    pub username: String,
    pub password: String,
}

/// Signs in with a username and password. With a second factor set up the
/// session waits for it (`mfa_required`). Failed attempts are limited per
/// client address and per username; after five failures in a row the user
/// is locked for 15 minutes (`account_locked`).
#[utoipa::path(post, path = "/api/v1/session", tag = "session", request_body = SignInRequest,
    responses(
        (status = 200, body = SessionStateView, description = "Signed in, or waiting for the second factor; sets the session cookie"),
        (status = 401, body = Problem, description = "`invalid_credentials`"),
        (status = 403, body = Problem, description = "`account_disabled`, `csrf_failed`"),
        (status = 409, body = Problem, description = "`setup_required`"),
        (status = 429, body = Problem, description = "`rate_limited`, `account_locked`"),
    ), security(()))]
pub async fn sign_in(
    State(state): State<AppState>,
    MaybeAuth(auth): MaybeAuth,
    headers: HeaderMap,
    ApiJson(req): ApiJson<SignInRequest>,
) -> ApiResult<Response> {
    if state.inner.setup.current().is_some() {
        return Err(ApiError::conflict(
            "setup_required",
            "first-run setup has not been done",
        ));
    }
    let meta = auth.meta().clone();
    let limits = state.limits();
    limits
        .sign_in_ip
        .hit(&ip_key(meta.ip))
        .map_err(ApiError::rate_limited)?;
    let name_key = req.username.trim().to_lowercase();
    limits.sign_in_name.check(&name_key).map_err(locked)?;
    let password = Zeroizing::new(req.password);
    let username = req.username.trim().to_owned();
    let lookup = username.clone();
    let creds = state
        .db(move |c| c.reader()?.user_credentials(&lookup))
        .await?;
    let ip = meta.ip.to_string();
    let Some(creds) = creds.filter(|_| password.len() <= crate::password::MAX_BYTES) else {
        state.passwords().verify_nobody(password).await?;
        audit(
            &state,
            Actor::system().with_ip(ip),
            AuditEntry::new("auth.sign_in_failed").detail(json!({ "username": username })),
        )
        .await;
        return Err(match limits.sign_in_name.hit(&name_key) {
            Err(s) => locked(s),
            Ok(()) => invalid_credentials(),
        });
    };
    let now = now_ms();
    if let Some(until) = creds.locked_until.filter(|t| *t > now) {
        return Err(locked(u64::try_from((until - now) / 1000).unwrap_or(1)));
    }
    let ok = match creds.password_hash.clone() {
        Some(h) => state.passwords().verify(password, h).await?,
        None => {
            state.passwords().verify_nobody(password).await?;
            false
        }
    };
    if !ok {
        let _ = limits.sign_in_name.hit(&name_key);
        return Err(failed_proof(
            &state,
            creds.id,
            &meta,
            "auth.sign_in_failed",
            invalid_credentials(),
        )
        .await);
    }
    if creds.disabled {
        audit(
            &state,
            Actor::system().with_ip(ip),
            AuditEntry::new("auth.sign_in_refused").target("user", creds.id.get()),
        )
        .await;
        return Err(ApiError::new(StatusCode::FORBIDDEN, "account_disabled"));
    }
    limits.sign_in_name.clear(&name_key);
    // A browser that signs in again leaves its old session.
    if let Auth::User(s) | Auth::Pending(s) = &auth {
        let old: SessionId = s.session.id;
        state.db(move |c| c.writer()?.delete_session(old)).await?;
    }
    let pending = creds.totp_enabled;
    let user_id = creds.id;
    if !pending {
        // With a second factor the failure count is cleared only once that
        // is given too.
        state
            .db(move |c| c.writer()?.record_login_success(user_id, now))
            .await?;
    }
    let (token, _) = start_session(&state, user_id, pending, &meta, &headers).await?;
    audit(
        &state,
        Actor::user(user_id).with_ip(meta.ip.to_string()),
        AuditEntry::new(if pending {
            "auth.password_ok"
        } else {
            "auth.sign_in"
        })
        .target("user", user_id.get()),
    )
    .await;
    let resolved = resolve_new(&state, &meta, &token).await?;
    Ok((
        [cookie(&state, &meta, &token, pending)],
        Json(state_view(&state, &resolved)),
    )
        .into_response())
}

/// The [`Auth`] of a session just made (to describe it in the answer).
async fn resolve_new(
    state: &AppState,
    meta: &ClientMeta,
    token: &Zeroizing<String>,
) -> ApiResult<Auth> {
    let mut req = http::Request::builder()
        .method(http::Method::GET)
        .uri("/api/v1/session")
        .header(
            header::COOKIE,
            format!("{}={}", auth::cookie_name(meta.https), token.as_str()),
        )
        .body(())
        .map_err(ApiError::internal)?;
    req.extensions_mut().insert(meta.clone());
    let (mut parts, ()) = req.into_parts();
    auth::resolve(&mut parts, state).await
}

/// The second factor.
#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct MfaRequest {
    /// The six digits from the authenticator app.
    pub code: Option<String>,
    /// Or one of the recovery codes (each works once).
    pub recovery_code: Option<String>,
}

/// Gives the second factor after the password. Five wrong codes end the
/// waiting session; wrong codes also count towards the user's lock.
#[utoipa::path(post, path = "/api/v1/session/mfa", tag = "session", request_body = MfaRequest,
    responses(
        (status = 200, body = SessionStateView, description = "Signed in; the session cookie is renewed"),
        (status = 401, body = Problem, description = "`invalid_code`, `unauthenticated`"),
        (status = 409, body = Problem, description = "Already signed in"),
        (status = 429, body = Problem, description = "`account_locked`, `rate_limited`"),
    ), security(("session" = []), ("csrf" = [])))]
pub async fn complete_mfa(
    State(state): State<AppState>,
    MaybeAuth(auth): MaybeAuth,
    ApiJson(req): ApiJson<MfaRequest>,
) -> ApiResult<Response> {
    let s = match &auth {
        Auth::Pending(s) => s.clone(),
        Auth::User(_) => return Err(ApiError::conflict("conflict", "already signed in")),
        _ => return Err(ApiError::unauthenticated()),
    };
    let key = format!("session:{}", s.session.id);
    state
        .limits()
        .mfa
        .check(&key)
        .map_err(ApiError::rate_limited)?;
    check_lock(&state, s.user.id).await?;
    let user = s.user.id;
    let now = now_ms();
    let ok = match (req.code, req.recovery_code) {
        (Some(code), None) => {
            let keys = state.keys().clone();
            state
                .db(move |c| {
                    let Some(secret) = c.reader()?.totp_secret(user)? else {
                        return Ok(None);
                    };
                    if !secret.confirmed {
                        return Ok(None);
                    }
                    let Ok(plain) = keys.open(
                        &crate::secrets::totp_context(user),
                        &secret.secret,
                        &secret.key_id,
                    ) else {
                        return Ok(None);
                    };
                    let Some(step) = crate::totp::verify(&plain, &code, now) else {
                        return Ok(Some("totp_wrong"));
                    };
                    Ok(c.writer()?
                        .use_totp_step(user, step, now)?
                        .then_some("totp"))
                })
                .await?
        }
        (None, Some(rc)) => {
            let hash = crate::totp::recovery_code_hash(&rc);
            state
                .db(move |c| {
                    Ok(c.writer()?
                        .use_recovery_code(user, &hash, now)?
                        .then_some("recovery_code"))
                })
                .await?
        }
        _ => {
            return Err(ApiError::invalid(
                "code",
                "missing",
                "give either code or recovery_code",
            ));
        }
    };
    match ok {
        Some(method) if method != "totp_wrong" => {
            state.limits().mfa.clear(&key);
            state
                .db(move |c| c.writer()?.record_login_success(user, now))
                .await?;
            audit(
                &state,
                s.actor(),
                AuditEntry::new("auth.sign_in")
                    .target("user", user.get())
                    .detail(json!({ "second_factor": method })),
            )
            .await;
            renew(&state, &s, true, None).await
        }
        _ => {
            if state.limits().mfa.hit(&key).is_err() {
                let id = s.session.id;
                state.db(move |c| c.writer()?.delete_session(id)).await?;
            }
            Err(failed_proof(
                &state,
                user,
                &s.meta,
                "auth.mfa_failed",
                ApiError::new(StatusCode::UNAUTHORIZED, "invalid_code"),
            )
            .await)
        }
    }
}

/// Confirms the password again: opens the hidden area for 15 minutes.
#[utoipa::path(post, path = "/api/v1/session/elevate", tag = "session", request_body = PasswordConfirmation,
    responses(
        (status = 200, body = SessionStateView, description = "`elevated_until` is set; the session cookie is renewed"),
        (status = 403, body = Problem, description = "`wrong_password`"),
        (status = 429, body = Problem, description = "`account_locked`"),
    ), security(("session" = []), ("csrf" = [])))]
pub async fn elevate_session(
    State(state): State<AppState>,
    SignedIn(s): SignedIn,
    ApiJson(req): ApiJson<PasswordConfirmation>,
) -> ApiResult<Response> {
    confirm_password(&state, &s, req.password).await?;
    let until = now_ms() + ms(state.options().sessions.elevation);
    audit(
        &state,
        s.actor(),
        AuditEntry::new("auth.elevate").target("user", s.user.id.get()),
    )
    .await;
    renew(&state, &s, false, Some(until)).await
}

/// Signs out this browser.
#[utoipa::path(delete, path = "/api/v1/session", tag = "session",
    responses((status = 204, description = "Signed out; the cookie is removed")),
    security(("session" = []), ("csrf" = [])))]
pub async fn sign_out(
    State(state): State<AppState>,
    MaybeAuth(auth): MaybeAuth,
) -> ApiResult<Response> {
    let meta = auth.meta().clone();
    if let Auth::User(s) | Auth::Pending(s) = &auth {
        let id = s.session.id;
        state.db(move |c| c.writer()?.delete_session(id)).await?;
        audit(
            &state,
            s.actor(),
            AuditEntry::new("auth.sign_out").target("user", s.user.id.get()),
        )
        .await;
    }
    Ok((
        StatusCode::NO_CONTENT,
        [(header::SET_COOKIE, auth::clear_session_cookie(meta.https))],
    )
        .into_response())
}
