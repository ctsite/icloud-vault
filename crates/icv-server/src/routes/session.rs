//! Signing in and out: the password, the second factor, confirming the
//! password again for the hidden area.

use std::time::Duration;

use axum::Json;
use axum::extract::State;
use axum::response::{IntoResponse, Response};
use http::{HeaderMap, HeaderValue, StatusCode, header};
use icv_catalog::{Actor, AuditEntry, SessionId, UserId};
use serde::{Deserialize, Serialize};
use serde_json::json;
use utoipa::ToSchema;
use zeroize::Zeroizing;

use crate::auth::{self, AnyUser, Auth, MaybeAuth, SessionAuth};
use crate::error::{ApiError, ApiResult, Problem};
use crate::extract::ApiJson;
use crate::limit::ip_key;
use crate::messages;
use crate::net::client::ClientMeta;
use crate::passkeys::Confirmation;
use crate::routes::views::{CurrentUser, current_user};
use crate::state::AppState;
use crate::util::{random_token, rfc3339, rfc3339_opt};

/// Where a browser stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum SessionState {
    /// No administrator exists yet; only first-run setup works.
    SetupRequired,
    Anonymous,
    /// The password was right; the second factor is due.
    TotpRequired,
    Authenticated,
}

/// Who the super administrator is.
#[derive(Debug, Clone, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SuperAdministratorRef {
    pub id: String,
    pub display_name: String,
}

/// The browser's session. `csrfToken` goes into the `X-CSRF-Token` header
/// of every request that changes something; it changes whenever the
/// session does (signing in, the second factor, confirming or changing the
/// password, signing out).
#[derive(Debug, Clone, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SessionView {
    pub state: SessionState,
    pub csrf_token: String,
    /// When `authenticated`.
    pub user: Option<CurrentUser>,
    /// When `authenticated`.
    pub super_administrator: Option<SuperAdministratorRef>,
    /// When `totp_required`: the name the authenticator app shows.
    pub pending_username: Option<String>,
    /// What the user has to do before anything else:
    /// `auth.password_change_required` or `auth.totp_enrollment_required`.
    pub restriction: Option<String>,
    /// Until when the hidden area is open (password confirmed again).
    pub elevated_until: Option<String>,
    pub expires_at: Option<String>,
    /// While the super administrator is signed in as `user`: the super
    /// administrator. Null otherwise.
    pub impersonator: Option<SuperAdministratorRef>,
    /// While signed in as `user`: since when.
    pub acting_since: Option<String>,
    /// When the session's own user (the super administrator, while signed
    /// in as someone) last proved it was them, while that still counts (15
    /// minutes): signing in, `POST /session/elevate`, or a confirmation
    /// when beginning to sign in as someone. Null otherwise.
    pub confirmed_at: Option<String>,
    /// How: `password` or `passkey`. Null with `confirmedAt`.
    pub confirmed_with: Option<String>,
}

fn empty(state: SessionState, csrf: String) -> SessionView {
    SessionView {
        state,
        csrf_token: csrf,
        user: None,
        super_administrator: None,
        pending_username: None,
        restriction: None,
        elevated_until: None,
        expires_at: None,
        impersonator: None,
        acting_since: None,
        confirmed_at: None,
        confirmed_with: None,
    }
}

/// The session's view, and a pre-session cookie to set when one was made.
pub(crate) async fn view(
    state: &AppState,
    auth: &Auth,
) -> ApiResult<(SessionView, Option<HeaderValue>)> {
    match auth {
        Auth::Anonymous(a) => {
            let (token, cookie) = match &a.token {
                Some(t) => (t.to_string(), None),
                None => {
                    let t = random_token();
                    let c = auth::anon_cookie(&t, a.meta.https);
                    (t, Some(c))
                }
            };
            let st = if state.inner.setup.current().is_some() {
                SessionState::SetupRequired
            } else {
                SessionState::Anonymous
            };
            Ok((empty(st, auth::csrf_token(&token)), cookie))
        }
        Auth::Token(_) => Ok((empty(SessionState::Anonymous, String::new()), None)),
        Auth::Pending(s) => {
            let mut v = empty(SessionState::TotpRequired, s.csrf());
            v.pending_username = Some(s.user.username.clone());
            v.expires_at = Some(rfc3339(s.session.expires_at));
            Ok((v, None))
        }
        Auth::User(s) => {
            let user = current_user(state, s.user.id).await?;
            let sa = state.db(|c| c.reader()?.super_admin()).await?;
            let now = state.now_ms();
            let mut v = empty(SessionState::Authenticated, s.csrf());
            v.user = Some(user);
            v.super_administrator = sa.map(|x| SuperAdministratorRef {
                id: x.id.to_string(),
                display_name: x.display_name,
            });
            v.restriction = s.restriction.map(|r| r.code().to_owned());
            v.elevated_until = rfc3339_opt(s.session.elevated_until.filter(|t| *t > now));
            v.expires_at = Some(rfc3339(s.session.expires_at));
            if let Some(a) = &s.acting {
                v.impersonator = Some(SuperAdministratorRef {
                    id: a.by.id.to_string(),
                    display_name: a.by.display_name.clone(),
                });
                v.acting_since = Some(rfc3339(a.since));
            }
            if let Some((at, with)) = last_confirmation(state, s) {
                v.confirmed_at = Some(rfc3339(at));
                v.confirmed_with = Some(with.to_owned());
            }
            Ok((v, None))
        }
    }
}

/// The latest proof by the session's own user that it was them, while it
/// still counts (`SessionLifetimes::elevation`, 15 minutes): signing in, or
/// a confirmation since (`POST /session/elevate`, or when beginning to sign
/// in as someone). When, and how (`password` or `passkey`). The hidden
/// area's opening is apart from this.
pub(crate) fn last_confirmation(state: &AppState, s: &SessionAuth) -> Option<(i64, &'static str)> {
    let since = state
        .now_ms()
        .saturating_sub(ms(state.options().sessions.elevation));
    let how = |m: Option<&str>| {
        if m == Some("passkey") {
            "passkey"
        } else {
            "password"
        }
    };
    let signed_in = (
        s.session.created_at,
        how(s.session.sign_in_method.as_deref()),
    );
    let confirmed = s
        .session
        .confirmed_at
        .map(|t| (t, how(s.session.confirmed_with.as_deref())));
    [Some(signed_in), confirmed]
        .into_iter()
        .flatten()
        .filter(|(t, _)| *t > since)
        .max_by_key(|(t, _)| *t)
}

/// Notes a confirmation by the session's own user (`how` they gave it).
pub(crate) async fn note_confirmed(
    state: &AppState,
    s: &SessionAuth,
    how: crate::passkeys::Confirmed,
) -> ApiResult<()> {
    let with = match how {
        crate::passkeys::Confirmed::Password => "password",
        crate::passkeys::Confirmed::Passkey => "passkey",
    };
    let (session, now) = (s.session.id, state.now_ms());
    state
        .db(move |c| c.writer()?.note_session_confirmed(session, with, now))
        .await?;
    Ok(())
}

fn ms(d: Duration) -> i64 {
    i64::try_from(d.as_millis()).unwrap_or(i64::MAX)
}

/// A new session for `user`, signed in by `method` (`password`,
/// `passkey`, `setup`). `left` is the user the browser's previous session
/// acted as, when signing in again ended that. Returns its token.
pub(crate) async fn start_session(
    state: &AppState,
    user: UserId,
    mfa_pending: bool,
    meta: &ClientMeta,
    headers: &HeaderMap,
    method: &'static str,
    left: Option<UserId>,
) -> ApiResult<Zeroizing<String>> {
    let token = Zeroizing::new(random_token());
    let hash = auth::session_hash(&token);
    let lt = state.options().sessions;
    let now = state.now_ms();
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
            let id = w.create_session(
                user,
                &hash,
                mfa_pending,
                expires,
                Some(&ip),
                ua.as_deref(),
                now,
            )?;
            w.set_session_sign_in_method(id, method)?;
            if let Some(left) = left {
                w.note_left_acting(id, left)?;
            }
            w.trim_user_sessions(user, keep)?;
            Ok(())
        })
        .await?;
    Ok(token)
}

/// The user a browser's session acts as, which signing in again ends.
pub(crate) fn left_acting(auth: &Auth) -> Option<UserId> {
    match auth {
        Auth::User(s) if s.acting.is_some() => Some(s.user.id),
        _ => None,
    }
}

/// The `Set-Cookie` of a session's token.
pub(crate) fn cookie(
    state: &AppState,
    meta: &ClientMeta,
    token: &str,
    pending: bool,
) -> HeaderValue {
    let lt = state.options().sessions;
    let age = if pending { lt.mfa_pending } else { lt.absolute };
    auth::session_cookie(token, meta.https, age)
}

/// The [`Auth`] of a session just made or renewed (to describe it).
pub(crate) async fn resolve_new(
    state: &AppState,
    meta: &ClientMeta,
    token: &str,
) -> ApiResult<Auth> {
    let mut req = http::Request::builder()
        .method(http::Method::GET)
        .uri("/api/v1/session")
        .header(
            header::COOKIE,
            format!("{}={token}", auth::cookie_name(meta.https)),
        )
        .body(())
        .map_err(ApiError::internal)?;
    req.extensions_mut().insert(meta.clone());
    let (mut parts, ()) = req.into_parts();
    auth::resolve(&mut parts, state).await
}

/// Answers with a session just made or renewed: its cookie, the
/// pre-session cookie removed, and the new state.
pub(crate) async fn answer_with_session(
    state: &AppState,
    meta: &ClientMeta,
    token: &str,
    pending: bool,
    status: StatusCode,
) -> ApiResult<Response> {
    let resolved = resolve_new(state, meta, token).await?;
    let (v, _) = view(state, &resolved).await?;
    let mut res = (status, Json(v)).into_response();
    let h = res.headers_mut();
    h.append(header::SET_COOKIE, cookie(state, meta, token, pending));
    h.append(header::SET_COOKIE, auth::clear_anon_cookie(meta.https));
    Ok(res)
}

/// Gives the session a new token (and maybe completes its second factor
/// or opens the hidden area). Returns the new token.
pub(crate) async fn rotate(
    state: &AppState,
    s: &SessionAuth,
    complete_mfa: bool,
    elevate_until: Option<i64>,
) -> ApiResult<Zeroizing<String>> {
    let token = Zeroizing::new(random_token());
    let hash = auth::session_hash(&token);
    let id = s.session.id;
    let now = state.now_ms();
    state
        .db(move |c| {
            c.writer()?
                .rotate_session(id, &hash, complete_mfa, elevate_until, now)
        })
        .await?;
    Ok(token)
}

pub(crate) async fn audit(state: &AppState, actor: Actor, entry: AuditEntry<'static>) {
    let now = state.now_ms();
    if let Err(e) = state
        .db(move |c| c.writer()?.record_audit(&actor, &entry, now))
        .await
    {
        tracing::warn!(code = e.code, "cannot write the audit log");
    }
}

fn locked(seconds: u64) -> ApiError {
    ApiError::new(StatusCode::TOO_MANY_REQUESTS, "auth.locked").retry_after(seconds)
}

/// Counts a failed proof of who a user is (password or second factor)
/// towards the user's lock, with an audit entry. Returns the failures in a
/// row and the lock's end, if now locked.
async fn count_failure(
    state: &AppState,
    user: UserId,
    meta: &ClientMeta,
    action: &'static str,
) -> ApiResult<(i64, Option<i64>)> {
    let limits = state.options().sign_in;
    let now = state.now_ms();
    let lock_ms = i64::try_from(limits.lock_for.as_millis()).unwrap_or(i64::MAX);
    let ip = meta.ip.to_string();
    state
        .db(move |c| {
            let mut w = c.writer()?;
            let (count, until) =
                w.count_login_failure(user, i64::from(limits.lock_after), lock_ms, now)?;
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
            Ok((count, until))
        })
        .await
}

/// Records a failed proof (see [`count_failure`]). Returns the error to
/// answer: `auth.locked` when this failure locked the user.
pub(crate) async fn failed_proof(
    state: &AppState,
    user: UserId,
    meta: &ClientMeta,
    action: &'static str,
    error: ApiError,
) -> ApiError {
    match count_failure(state, user, meta, action).await {
        Ok((_, Some(until))) => locked(seconds_until(until, state.now_ms())),
        Ok((_, None)) => error,
        Err(e) => e,
    }
}

fn seconds_until(t: i64, now: i64) -> u64 {
    u64::try_from((t - now) / 1000).unwrap_or(1)
}

/// The answer to a wrong user name or password, with the tries left
/// before the lock (the same wording for names that exist and those that
/// do not).
fn invalid_credentials(remaining: u32, lock_minutes: u64) -> ApiError {
    let key = match remaining {
        0 => messages::INVALID_CREDENTIALS,
        1 => messages::INVALID_CREDENTIALS_ONE_LEFT,
        _ => messages::INVALID_CREDENTIALS_SOME_LEFT,
    };
    ApiError::new(StatusCode::UNAUTHORIZED, "auth.invalid_credentials").with_message(
        messages::Message::new(key)
            .arg("remainingAttempts", remaining)
            .arg("lockMinutes", lock_minutes),
    )
}

/// Errors when the user is locked after failed sign-ins.
pub(crate) async fn check_lock(state: &AppState, user: UserId) -> ApiResult<()> {
    let now = state.now_ms();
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

/// Checks the signed-in user's password (the super administrator's own,
/// while signed in as someone else). A wrong one counts towards the lock
/// and is answered as `validation.failed` with `fields[field].code =
/// auth.password_incorrect`.
pub(crate) async fn confirm_password(
    state: &AppState,
    s: &SessionAuth,
    field: &str,
    password: String,
) -> ApiResult<()> {
    let password = Zeroizing::new(password);
    let user = s.real().id;
    check_lock(state, user).await?;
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
            ApiError::validation(field, "auth.password_incorrect"),
        )
        .await)
    }
}

/// The browser's session, and its CSRF token. Before signing in this sets a
/// pre-session cookie, so even the sign-in carries a token.
#[utoipa::path(get, path = "/api/v1/session", tag = "session",
    responses((status = 200, body = SessionView)), security(()))]
pub async fn get_session(
    State(state): State<AppState>,
    MaybeAuth(auth): MaybeAuth,
) -> ApiResult<Response> {
    let (v, cookie) = view(&state, &auth).await?;
    let mut res = Json(v).into_response();
    if let Some(c) = cookie {
        res.headers_mut().append(header::SET_COOKIE, c);
    }
    Ok(res)
}

/// Sign-in.
#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct SignInRequest {
    pub username: String,
    pub password: String,
}

/// Signs in with a username and password. With a second factor set up the
/// session waits for it (`totp_required`). Failed attempts are limited per
/// client address and per username; after five failures in a row the user
/// is locked for 15 minutes (`auth.locked`). Wrong passwords and unknown
/// usernames are answered alike.
#[utoipa::path(post, path = "/api/v1/session", tag = "session", request_body = SignInRequest,
    responses(
        (status = 200, body = SessionView, description = "Signed in, or waiting for the second factor; sets the session cookie"),
        (status = 401, body = Problem, description = "`auth.invalid_credentials` (args `remainingAttempts`, `lockMinutes`)"),
        (status = 403, body = Problem, description = "`auth.account_disabled`, `csrf.invalid`, `setup.code_required`"),
        (status = 429, body = Problem, description = "`rate_limited`, `auth.locked` (args `retryAfterSeconds`)"),
    ), security(("csrf" = [])))]
pub async fn sign_in(
    State(state): State<AppState>,
    MaybeAuth(auth): MaybeAuth,
    headers: HeaderMap,
    ApiJson(req): ApiJson<SignInRequest>,
) -> ApiResult<Response> {
    if state.inner.setup.current().is_some() {
        return Err(ApiError::new(StatusCode::FORBIDDEN, "setup.code_required"));
    }
    let meta = auth.meta().clone();
    let limits = state.limits();
    limits
        .sign_in_ip
        .hit(&ip_key(meta.ip))
        .map_err(ApiError::rate_limited)?;
    let name_key = req.username.trim().to_lowercase();
    let sign_in = state.options().sign_in;
    let lock_minutes = sign_in.lock_for.as_secs().div_ceil(60);
    let password = Zeroizing::new(req.password);
    let lookup = name_key.clone();
    let creds = state
        .db(move |c| c.reader()?.user_credentials(&lookup))
        .await?;
    let ip = meta.ip.to_string();
    // Names that do not exist are counted here, like users are in the
    // catalog, so both are answered alike.
    let Some(creds) = creds.filter(|_| password.len() <= crate::password::MAX_BYTES) else {
        limits.sign_in_name.check(&name_key).map_err(locked)?;
        state.passwords().verify_nobody(password).await?;
        let shown: String = name_key.chars().take(64).collect();
        audit(
            &state,
            Actor::system().with_ip(ip),
            AuditEntry::new("auth.sign_in_failed").detail(json!({ "username": shown })),
        )
        .await;
        return Err(match limits.sign_in_name.hit(&name_key) {
            Err(s) => locked(s),
            Ok(remaining) => invalid_credentials(remaining, lock_minutes),
        });
    };
    let now = state.now_ms();
    if let Some(until) = creds.locked_until.filter(|t| *t > now) {
        return Err(locked(seconds_until(until, state.now_ms())));
    }
    let ok = match creds.password_hash.clone() {
        Some(h) => state.passwords().verify(password, h).await?,
        None => {
            state.passwords().verify_nobody(password).await?;
            false
        }
    };
    if !ok {
        let (count, until) = count_failure(&state, creds.id, &meta, "auth.sign_in_failed").await?;
        return Err(match until {
            Some(t) => locked(seconds_until(t, state.now_ms())),
            None => {
                let left = i64::from(sign_in.lock_after).saturating_sub(count).max(0);
                invalid_credentials(u32::try_from(left).unwrap_or(0), lock_minutes)
            }
        });
    }
    if creds.disabled {
        audit(
            &state,
            Actor::system().with_ip(ip),
            AuditEntry::new("auth.sign_in_refused").target("user", creds.id.get()),
        )
        .await;
        return Err(ApiError::new(
            StatusCode::FORBIDDEN,
            "auth.account_disabled",
        ));
    }
    // A browser that signs in again leaves its old session.
    let left = left_acting(&auth);
    if let Auth::User(s) | Auth::Pending(s) = &auth {
        let old: SessionId = s.session.id;
        state.inner.challenges.forget_session(old);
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
    let token = start_session(&state, user_id, pending, &meta, &headers, "password", left).await?;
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
    answer_with_session(&state, &meta, &token, pending, StatusCode::OK).await
}

/// The second factor: a code from the authenticator app, or a recovery
/// code (each works once).
#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct TotpRequest {
    pub code: Option<String>,
    pub recovery_code: Option<String>,
}

/// Gives the second factor after the password. Five wrong codes end the
/// waiting session; wrong codes also count towards the user's lock.
#[utoipa::path(post, path = "/api/v1/session/totp", tag = "session", request_body = TotpRequest,
    responses(
        (status = 200, body = SessionView, description = "Signed in; the session cookie is renewed"),
        (status = 401, body = Problem, description = "`auth.totp_invalid`, `auth.recovery_code_invalid`, `auth.unauthenticated` (no second step pending)"),
        (status = 429, body = Problem, description = "`auth.locked`, `rate_limited`"),
    ), security(("session" = []), ("csrf" = [])))]
pub async fn complete_totp(
    State(state): State<AppState>,
    MaybeAuth(auth): MaybeAuth,
    ApiJson(req): ApiJson<TotpRequest>,
) -> ApiResult<Response> {
    let Auth::Pending(s) = &auth else {
        return Err(ApiError::unauthenticated());
    };
    let s = s.clone();
    let key = format!("session:{}", s.session.id);
    state
        .limits()
        .mfa
        .check(&key)
        .map_err(ApiError::rate_limited)?;
    check_lock(&state, s.user.id).await?;
    let user = s.user.id;
    let now = state.now_ms();
    let (ok, wrong) = match (req.code, req.recovery_code) {
        (Some(code), None) => {
            let keys = state.keys().clone();
            let ok = state
                .db(move |c| {
                    let Some(secret) = c.reader()?.totp_secret(user)? else {
                        return Ok(false);
                    };
                    if !secret.confirmed {
                        return Ok(false);
                    }
                    let Ok(plain) = keys.open(
                        &crate::secrets::totp_context(user),
                        &secret.secret,
                        &secret.key_id,
                    ) else {
                        return Ok(false);
                    };
                    match crate::totp::verify(&plain, &code, now) {
                        Some(step) => c.writer()?.use_totp_step(user, step, now),
                        None => Ok(false),
                    }
                })
                .await?;
            (ok.then_some("totp"), "auth.totp_invalid")
        }
        (None, Some(rc)) => {
            let hash = crate::totp::recovery_code_hash(&rc);
            let ok = state
                .db(move |c| c.writer()?.use_recovery_code(user, &hash, now))
                .await?;
            (ok.then_some("recovery_code"), "auth.recovery_code_invalid")
        }
        _ => return Err(ApiError::validation("code", "value.invalid")),
    };
    let Some(method) = ok else {
        if state.limits().mfa.hit(&key).is_err() {
            let id = s.session.id;
            state.db(move |c| c.writer()?.delete_session(id)).await?;
        }
        return Err(failed_proof(
            &state,
            user,
            &s.meta,
            "auth.mfa_failed",
            ApiError::new(StatusCode::UNAUTHORIZED, wrong),
        )
        .await);
    };
    state.limits().mfa.clear(&key);
    let session = s.session.id;
    let how = if method == "totp" {
        "password_totp"
    } else {
        "password_recovery_code"
    };
    state
        .db(move |c| {
            let mut w = c.writer()?;
            w.record_login_success(user, now)?;
            w.set_session_sign_in_method(session, how)
        })
        .await?;
    audit(
        &state,
        s.actor(),
        AuditEntry::new("auth.sign_in")
            .target("user", user.get())
            .detail(json!({ "second_factor": method })),
    )
    .await;
    let token = rotate(&state, &s, true, None).await?;
    answer_with_session(&state, &s.meta, &token, false, StatusCode::OK).await
}

/// Confirms it's the user again, with the password or a passkey: opens the
/// hidden area for 15 minutes (and counts as a fresh sign-in for setting up
/// the second factor and adding a passkey).
#[utoipa::path(post, path = "/api/v1/session/elevate", tag = "session", request_body = Confirmation,
    responses(
        (status = 200, body = SessionView, description = "`elevatedUntil` is set; the session cookie is renewed"),
        (status = 401, body = Problem, description = "`passkey.not_registered`, `passkey.invalid`"),
        (status = 409, body = Problem, description = "`passkey.challenge_expired`"),
        (status = 422, body = Problem, description = "`validation.failed`, `fields.password.code = auth.password_incorrect` or `password.required`"),
        (status = 429, body = Problem, description = "`auth.locked`"),
    ), security(("session" = []), ("csrf" = [])))]
pub async fn elevate_session(
    State(state): State<AppState>,
    AnyUser(s): AnyUser,
    ApiJson(req): ApiJson<Confirmation>,
) -> ApiResult<Response> {
    let how = crate::passkeys::confirm(&state, &s, "password", req).await?;
    note_confirmed(&state, &s, how).await?;
    let until = state.now_ms() + ms(state.options().sessions.elevation);
    if how == crate::passkeys::Confirmed::Password {
        audit(
            &state,
            s.actor(),
            AuditEntry::new("auth.elevate").target("user", s.real().id.get()),
        )
        .await;
    }
    let token = rotate(&state, &s, false, Some(until)).await?;
    answer_with_session(&state, &s.meta, &token, false, StatusCode::OK).await
}

/// Signs out this browser (also a sign-in waiting for its second factor).
#[utoipa::path(delete, path = "/api/v1/session", tag = "session",
    responses((status = 204, description = "Signed out; the cookie is replaced by a new pre-session cookie")),
    security(("session" = []), ("csrf" = [])))]
pub async fn sign_out(
    State(state): State<AppState>,
    MaybeAuth(auth): MaybeAuth,
) -> ApiResult<Response> {
    let meta = auth.meta().clone();
    if let Auth::User(s) | Auth::Pending(s) = &auth {
        let id = s.session.id;
        state.inner.challenges.forget_session(id);
        // Signed in as someone, that ends first (and says so).
        state.db(move |c| c.writer()?.delete_session(id)).await?;
        audit(
            &state,
            s.real_actor(),
            AuditEntry::new("auth.sign_out").target("user", s.real().id.get()),
        )
        .await;
    }
    let mut res = StatusCode::NO_CONTENT.into_response();
    let h = res.headers_mut();
    h.append(header::SET_COOKIE, auth::clear_session_cookie(meta.https));
    h.append(
        header::SET_COOKIE,
        auth::anon_cookie(&random_token(), meta.https),
    );
    Ok(res)
}

/// Goes back to one's own account after signing in as someone else
/// (the super administrator). The session cookie stays; the hidden area
/// closes. Nothing to do when not signed in as anyone.
#[utoipa::path(delete, path = "/api/v1/session/impersonation", tag = "session",
    responses(
        (status = 200, body = SessionView, description = "The session is the super administrator's own again"),
        (status = 401, body = Problem),
        (status = 403, body = Problem, description = "`auth.token_not_accepted`"),
    ), security(("session" = []), ("csrf" = [])))]
pub async fn stop_impersonating(
    State(state): State<AppState>,
    AnyUser(s): AnyUser,
) -> ApiResult<Json<SessionView>> {
    if let Some(a) = &s.acting {
        auth::end_acting(
            &state,
            s.session.id,
            a.since,
            icv_catalog::ActingEnd::Stopped,
            Some(s.meta.ip.to_string()),
        )
        .await?;
    }
    let again = resolve_new(&state, &s.meta, &s.token).await?;
    let (v, _) = view(&state, &again).await?;
    Ok(Json(v))
}
