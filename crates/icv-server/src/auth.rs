//! Who is asking: the one place that turns a request into a principal.
//!
//! [`resolve`] reads the request once (the result is kept in the request's
//! extensions) and yields an [`Auth`]: nobody, a web session waiting for
//! its second factor, a signed-in user (with the catalog's [`Viewer`] for
//! reads of photos), or an API token (with its `Viewer`). The guards
//! ([`SignedIn`], [`AnyUser`], [`Admin`], [`SuperAdmin`], [`Caller`]) are
//! extractors built on it; handlers never look at cookies or headers.
//!
//! # Web sessions
//!
//! The cookie holds a random token; the catalog keeps only its hash. It is
//! `HttpOnly`, `SameSite=Lax` and `Path=/`. Over HTTPS it is
//! `__Host-icv_session` and `Secure`; over plain HTTP `icv_session` (a
//! different name, so a secure cookie left from HTTPS never shadows it
//! after switching back to HTTP).
//!
//! # CSRF
//!
//! Requests that change something (`POST`, `PUT`, `PATCH`, `DELETE`) must
//! carry `X-CSRF-Token`, a value derived from a cookie the page cannot
//! read: the session's token once signed in, before that a pre-session
//! cookie (`icv_anon`, `__Host-icv_anon` over HTTPS) that `GET
//! /api/v1/session` sets. `GET /api/v1/session` returns the value
//! (`csrfToken`); it changes whenever the session's token does. All unsafe
//! requests from browsers must also not come from another site (`Origin`,
//! `Sec-Fetch-Site`), and bodies must be JSON, which other sites cannot
//! send without CORS (never allowed here). Requests with an API token
//! (`Authorization: Bearer`) carry no ambient credentials and skip the
//! token check.

use std::sync::Arc;
use std::time::Duration;

use axum::extract::FromRequestParts;
use http::request::Parts;
use http::{HeaderMap, HeaderValue, Method, StatusCode, header};
use icv_catalog::{Role, Session, TokenId, User, UserId, Viewer};
use zeroize::Zeroizing;

use crate::error::ApiError;
use crate::net::client::ClientMeta;
use crate::state::{AppState, Touch};
use crate::util::{b64url, constant_eq, sha256_labelled};

pub const SESSION_COOKIE: &str = "icv_session";
pub const SESSION_COOKIE_SECURE: &str = "__Host-icv_session";
/// The pre-session cookie: CSRF protection and setup progress before
/// signing in.
pub const ANON_COOKIE: &str = "icv_anon";
pub const ANON_COOKIE_SECURE: &str = "__Host-icv_anon";
pub const CSRF_HEADER: &str = "x-csrf-token";
/// API tokens start with this.
pub const TOKEN_PREFIX: &str = "icv_";

/// The session cookie's name for a request over HTTPS or not.
pub fn cookie_name(https: bool) -> &'static str {
    if https {
        SESSION_COOKIE_SECURE
    } else {
        SESSION_COOKIE
    }
}

/// The pre-session cookie's name for a request over HTTPS or not.
pub fn anon_cookie_name(https: bool) -> &'static str {
    if https {
        ANON_COOKIE_SECURE
    } else {
        ANON_COOKIE
    }
}

/// The `Set-Cookie` value of a pre-session cookie (a day).
pub fn anon_cookie(token: &str, https: bool) -> HeaderValue {
    let secure = if https { "; Secure" } else { "" };
    let v = format!(
        "{}={token}; Path=/; HttpOnly; SameSite=Strict; Max-Age=86400{secure}",
        anon_cookie_name(https)
    );
    HeaderValue::from_str(&v).expect("cookie values are ASCII")
}

/// The `Set-Cookie` value that removes the pre-session cookie.
pub fn clear_anon_cookie(https: bool) -> HeaderValue {
    let secure = if https { "; Secure" } else { "" };
    let v = format!(
        "{}=; Path=/; HttpOnly; SameSite=Strict; Max-Age=0{secure}",
        anon_cookie_name(https)
    );
    HeaderValue::from_str(&v).expect("cookie values are ASCII")
}

/// The value of cookie `name` (the first one), if it looks like a token.
pub fn cookie_value(headers: &HeaderMap, name: &str) -> Option<String> {
    for h in headers.get_all(header::COOKIE) {
        let Ok(text) = h.to_str() else { continue };
        for pair in text.split(';') {
            let Some((k, v)) = pair.trim().split_once('=') else {
                continue;
            };
            if k.trim() == name {
                let v = v.trim().trim_matches('"');
                return looks_like_token(v).then(|| v.to_owned());
            }
        }
    }
    None
}

/// 43 characters of URL-safe base64 (32 random bytes).
pub fn looks_like_token(v: &str) -> bool {
    v.len() == 43
        && v.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// The stored hash of a session token.
pub fn session_hash(token: &str) -> Vec<u8> {
    sha256_labelled("icloud-vault session", token.as_bytes()).to_vec()
}

/// The CSRF token of a session token.
pub fn csrf_token(session_token: &str) -> String {
    b64url(&sha256_labelled(
        "icloud-vault csrf",
        session_token.as_bytes(),
    ))
}

/// The stored hash of an API token.
pub fn api_token_hash(token: &str) -> Vec<u8> {
    sha256_labelled("icloud-vault api token", token.as_bytes()).to_vec()
}

/// A new API token: the token (`icv_` and 32 letters and digits, about
/// 190 random bits; shown once), its hash, and a hint to recognise it in a
/// list.
pub fn new_api_token() -> (Zeroizing<String>, Vec<u8>, String) {
    let token = Zeroizing::new(format!(
        "{TOKEN_PREFIX}{}",
        crate::util::random_alphanumeric(32)
    ));
    let hash = api_token_hash(&token);
    let hint = token[..TOKEN_PREFIX.len() + 4].to_owned();
    (token, hash, hint)
}

/// The `Set-Cookie` value of a session cookie.
pub fn session_cookie(token: &str, https: bool, max_age: Duration) -> HeaderValue {
    let secure = if https { "; Secure" } else { "" };
    let v = format!(
        "{}={token}; Path=/; HttpOnly; SameSite=Lax; Max-Age={}{secure}",
        cookie_name(https),
        max_age.as_secs()
    );
    HeaderValue::from_str(&v).expect("cookie values are ASCII")
}

/// The `Set-Cookie` value that removes the session cookie.
pub fn clear_session_cookie(https: bool) -> HeaderValue {
    let secure = if https { "; Secure" } else { "" };
    let v = format!(
        "{}=; Path=/; HttpOnly; SameSite=Lax; Max-Age=0{secure}",
        cookie_name(https)
    );
    HeaderValue::from_str(&v).expect("cookie values are ASCII")
}

/// Why a signed-in user may do almost nothing yet.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Restriction {
    /// An administrator set the password and asked for a new one.
    PasswordChange,
    /// The instance requires a second factor and the user has none.
    TotpEnrollment,
}

impl Restriction {
    pub fn code(self) -> &'static str {
        match self {
            Self::PasswordChange => "auth.password_change_required",
            Self::TotpEnrollment => "auth.totp_enrollment_required",
        }
    }
}

/// A web session and its user.
#[derive(Debug)]
pub struct SessionAuth {
    pub user: User,
    pub session: Session,
    /// For reads of photos; `None` while the second factor is due.
    pub viewer: Option<Viewer>,
    /// The cookie's token (to derive the CSRF token; never logged).
    pub token: Zeroizing<String>,
    pub restriction: Option<Restriction>,
    pub meta: ClientMeta,
}

impl SessionAuth {
    pub fn csrf(&self) -> String {
        csrf_token(&self.token)
    }

    pub fn id(&self) -> UserId {
        self.user.id
    }

    /// The actor for the catalog: this user, from this address.
    pub fn actor(&self) -> icv_catalog::Actor {
        icv_catalog::Actor::user(self.user.id).with_ip(self.meta.ip.to_string())
    }
}

/// An API token.
#[derive(Debug)]
pub struct TokenAuth {
    pub token: TokenId,
    pub viewer: Viewer,
    pub meta: ClientMeta,
}

/// Nobody signed in.
#[derive(Debug)]
pub struct AnonAuth {
    pub meta: ClientMeta,
    /// The pre-session cookie's token, if the browser has one.
    pub token: Option<Zeroizing<String>>,
}

/// Who is asking.
#[derive(Debug, Clone)]
pub enum Auth {
    Anonymous(Arc<AnonAuth>),
    /// Password given, second factor still due.
    Pending(Arc<SessionAuth>),
    User(Arc<SessionAuth>),
    Token(Arc<TokenAuth>),
}

impl Auth {
    pub fn meta(&self) -> &ClientMeta {
        match self {
            Self::Anonymous(a) => &a.meta,
            Self::Pending(s) | Self::User(s) => &s.meta,
            Self::Token(t) => &t.meta,
        }
    }
}

fn unsafe_method(m: &Method) -> bool {
    !matches!(*m, Method::GET | Method::HEAD | Method::OPTIONS)
}

/// The host and port of an origin or host value, with default ports
/// dropped.
fn host_port(value: &str, https: bool) -> String {
    let v = value
        .strip_prefix("https://")
        .or_else(|| value.strip_prefix("http://"))
        .unwrap_or(value);
    let v = v.split('/').next().unwrap_or("").to_ascii_lowercase();
    let default = if https { ":443" } else { ":80" };
    v.strip_suffix(default).map(str::to_owned).unwrap_or(v)
}

/// Whether an unsafe request may come from where it says it comes from.
fn same_site(headers: &HeaderMap, meta: &ClientMeta) -> bool {
    if let Some(site) = headers.get("sec-fetch-site").and_then(|v| v.to_str().ok())
        && matches!(site, "cross-site" | "same-site")
    {
        return false;
    }
    if let Some(origin) = headers.get(header::ORIGIN) {
        let Ok(origin) = origin.to_str() else {
            return false;
        };
        if origin == "null" {
            return false;
        }
        let https = origin.starts_with("https://");
        return meta
            .host
            .as_deref()
            .is_some_and(|h| host_port(h, https) == host_port(origin, https));
    }
    true
}

fn csrf_failed() -> ApiError {
    ApiError::new(StatusCode::FORBIDDEN, "csrf.invalid")
}

/// Whether the request's `X-CSRF-Token` is the one derived from `token`.
fn csrf_matches(headers: &HeaderMap, token: Option<&str>) -> bool {
    let Some(token) = token else {
        return false;
    };
    let sent = headers
        .get(CSRF_HEADER)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    constant_eq(sent.as_bytes(), csrf_token(token).as_bytes())
}

/// Resolves the request's principal (once per request).
pub async fn resolve(parts: &mut Parts, state: &AppState) -> Result<Auth, ApiError> {
    if let Some(a) = parts.extensions.get::<Auth>() {
        return Ok(a.clone());
    }
    let auth = resolve_uncached(parts, state).await?;
    parts.extensions.insert(auth.clone());
    Ok(auth)
}

async fn resolve_uncached(parts: &Parts, state: &AppState) -> Result<Auth, ApiError> {
    let meta = parts
        .extensions
        .get::<ClientMeta>()
        .cloned()
        .ok_or_else(|| ApiError::internal("request without client information"))?;
    let unsafe_req = unsafe_method(&parts.method);

    if let Some(value) = parts.headers.get(header::AUTHORIZATION) {
        let token = value
            .to_str()
            .ok()
            .and_then(|v| v.strip_prefix("Bearer "))
            .map(str::trim)
            .filter(|t| t.starts_with(TOKEN_PREFIX) && t.len() < 128)
            .ok_or_else(|| ApiError::new(StatusCode::UNAUTHORIZED, "auth.token_invalid"))?;
        let hash = api_token_hash(token);
        let viewer = state
            .db(move |c| c.reader()?.viewer_for_api_token(&hash))
            .await?
            .ok_or_else(|| ApiError::new(StatusCode::UNAUTHORIZED, "auth.token_invalid"))?;
        let id = viewer
            .token()
            .ok_or_else(|| ApiError::internal("token viewer"))?;
        let now = state.now_ms();
        state.touch(Touch::Token(id), move |c| {
            c.writer()?.touch_api_token(id, now)
        });
        return Ok(Auth::Token(Arc::new(TokenAuth {
            token: id,
            viewer,
            meta,
        })));
    }

    if unsafe_req && !same_site(&parts.headers, &meta) {
        return Err(csrf_failed());
    }

    let anon = cookie_value(&parts.headers, anon_cookie_name(meta.https)).map(Zeroizing::new);
    let anonymous = |meta: ClientMeta, anon: Option<Zeroizing<String>>| {
        if unsafe_req && !csrf_matches(&parts.headers, anon.as_deref().map(String::as_str)) {
            return Err(csrf_failed());
        }
        Ok(Auth::Anonymous(Arc::new(AnonAuth { meta, token: anon })))
    };
    let Some(token) = cookie_value(&parts.headers, cookie_name(meta.https)) else {
        return anonymous(meta, anon);
    };
    let token = Zeroizing::new(token);
    let hash = session_hash(&token);
    let lifetimes = state.options().sessions;
    let now = state.now_ms();
    let found = state
        .db(move |c| {
            let r = c.reader()?;
            let Some(session) = r.session_by_token(&hash)? else {
                return Ok(None);
            };
            let Some(user) = r.user(session.user_id)? else {
                return Ok(None);
            };
            let viewer = if session.mfa_pending {
                None
            } else {
                match r.viewer_for_session(&hash)? {
                    Some((v, _)) => Some(v),
                    None => return Ok(None),
                }
            };
            let require_totp = crate::routes::settings::require_totp(&r)?;
            Ok(Some((session, user, viewer, require_totp)))
        })
        .await?;
    let Some((session, user, viewer, require_totp)) = found else {
        return anonymous(meta, anon);
    };
    let ms = |d: Duration| i64::try_from(d.as_millis()).unwrap_or(i64::MAX);
    let expired = user.disabled
        || session.expires_at <= now
        || session.created_at.saturating_add(ms(lifetimes.absolute)) <= now
        || (session.mfa_pending
            && session.created_at.saturating_add(ms(lifetimes.mfa_pending)) <= now);
    if expired {
        return anonymous(meta, anon);
    }
    if unsafe_req && !csrf_matches(&parts.headers, Some(&token)) {
        return Err(csrf_failed());
    }
    if !session.mfa_pending && now - session.last_seen_at > 60_000 {
        let id = session.id;
        let expires = (now.saturating_add(ms(lifetimes.idle)))
            .min(session.created_at.saturating_add(ms(lifetimes.absolute)));
        state.touch(Touch::Session(id), move |c| {
            c.writer()?.touch_session(id, expires, now)
        });
    }
    let restriction = if user.must_change_password {
        Some(Restriction::PasswordChange)
    } else if require_totp && !user.totp_enabled {
        Some(Restriction::TotpEnrollment)
    } else {
        None
    };
    let pending = session.mfa_pending;
    let s = Arc::new(SessionAuth {
        user,
        session,
        viewer,
        token,
        restriction,
        meta,
    });
    Ok(if pending {
        Auth::Pending(s)
    } else {
        Auth::User(s)
    })
}

/// Any request; the principal may be nobody.
pub struct MaybeAuth(pub Auth);

impl FromRequestParts<AppState> for MaybeAuth {
    type Rejection = ApiError;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &AppState,
    ) -> Result<Self, Self::Rejection> {
        resolve(parts, state).await.map(Self)
    }
}

fn session_only(auth: Auth) -> Result<Arc<SessionAuth>, ApiError> {
    match auth {
        Auth::User(s) => Ok(s),
        // Half signed in counts as not signed in; the session says what is
        // due.
        Auth::Pending(_) | Auth::Anonymous(_) => Err(ApiError::unauthenticated()),
        Auth::Token(_) => Err(ApiError::new(
            StatusCode::FORBIDDEN,
            "auth.token_not_accepted",
        )),
    }
}

fn unrestricted(s: Arc<SessionAuth>) -> Result<Arc<SessionAuth>, ApiError> {
    match s.restriction {
        Some(r) => Err(ApiError::new(StatusCode::FORBIDDEN, r.code())),
        None => Ok(s),
    }
}

/// A signed-in user, also one who must change their password or set up a
/// second factor first (for the few routes that let them do so).
pub struct AnyUser(pub Arc<SessionAuth>);

impl FromRequestParts<AppState> for AnyUser {
    type Rejection = ApiError;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &AppState,
    ) -> Result<Self, Self::Rejection> {
        session_only(resolve(parts, state).await?).map(Self)
    }
}

/// A signed-in user with nothing left to do first.
pub struct SignedIn(pub Arc<SessionAuth>);

impl FromRequestParts<AppState> for SignedIn {
    type Rejection = ApiError;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &AppState,
    ) -> Result<Self, Self::Rejection> {
        unrestricted(session_only(resolve(parts, state).await?)?).map(Self)
    }
}

/// An administrator (also the super administrator), signed in on the web.
pub struct Admin(pub Arc<SessionAuth>);

impl FromRequestParts<AppState> for Admin {
    type Rejection = ApiError;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &AppState,
    ) -> Result<Self, Self::Rejection> {
        let s = unrestricted(session_only(resolve(parts, state).await?)?)?;
        if s.user.role.is_admin() {
            Ok(Self(s))
        } else {
            Err(ApiError::forbidden().detail("administrators only"))
        }
    }
}

/// The super administrator, signed in on the web.
pub struct SuperAdmin(pub Arc<SessionAuth>);

impl FromRequestParts<AppState> for SuperAdmin {
    type Rejection = ApiError;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &AppState,
    ) -> Result<Self, Self::Rejection> {
        let s = unrestricted(session_only(resolve(parts, state).await?)?)?;
        if s.user.role == Role::SuperAdmin {
            Ok(Self(s))
        } else {
            Err(ApiError::forbidden().detail("the super administrator only"))
        }
    }
}

/// A signed-in user or an API token: anyone with a [`Viewer`].
#[derive(Clone)]
pub enum Caller {
    User(Arc<SessionAuth>),
    Token(Arc<TokenAuth>),
}

impl Caller {
    pub fn viewer(&self) -> Option<&Viewer> {
        match self {
            Self::User(s) => s.viewer.as_ref(),
            Self::Token(t) => Some(&t.viewer),
        }
    }
}

impl FromRequestParts<AppState> for Caller {
    type Rejection = ApiError;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &AppState,
    ) -> Result<Self, Self::Rejection> {
        match resolve(parts, state).await? {
            Auth::Token(t) => Ok(Self::Token(t)),
            other => unrestricted(session_only(other)?).map(Self::User),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn h(pairs: &[(&str, &str)]) -> HeaderMap {
        let mut m = HeaderMap::new();
        for (k, v) in pairs {
            m.append(
                http::HeaderName::from_bytes(k.as_bytes()).unwrap(),
                HeaderValue::from_str(v).unwrap(),
            );
        }
        m
    }

    #[test]
    fn cookies_are_found_only_when_well_formed() {
        let t = crate::util::random_token();
        let headers = h(&[("cookie", &format!("a=1; icv_session={t}; b=2"))]);
        assert_eq!(cookie_value(&headers, SESSION_COOKIE), Some(t.clone()));
        assert_eq!(cookie_value(&headers, SESSION_COOKIE_SECURE), None);
        let bad = h(&[("cookie", "icv_session=../../etc/passwd")]);
        assert_eq!(cookie_value(&bad, SESSION_COOKIE), None);
        let two = h(&[("cookie", "x=y"), ("cookie", &format!("icv_session={t}"))]);
        assert_eq!(cookie_value(&two, SESSION_COOKIE), Some(t));
    }

    /// Random cookie headers never panic and never yield anything but a
    /// well-formed token.
    #[test]
    fn cookie_parsing_survives_noise() {
        let mut seed = 0x9e37_79b9_7f4a_7c15u64;
        let mut next = || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };
        let alphabet = b"icv_sesion=;, \t\"abcXYZ019-_/.%\\";
        for _ in 0..20_000 {
            let len = usize::try_from(next() % 80).unwrap();
            let s: String = (0..len)
                .map(|_| {
                    char::from(alphabet[usize::try_from(next() % alphabet.len() as u64).unwrap()])
                })
                .collect();
            if let Ok(v) = HeaderValue::from_str(&s) {
                let mut m = HeaderMap::new();
                m.insert(header::COOKIE, v);
                if let Some(t) = cookie_value(&m, SESSION_COOKIE) {
                    assert!(looks_like_token(&t), "{s:?}");
                }
            }
        }
    }

    #[test]
    fn cross_site_requests_are_recognised() {
        let meta = ClientMeta {
            ip: "192.0.2.1".parse().unwrap(),
            https: false,
            host: Some("nas.local:8484".into()),
        };
        assert!(same_site(&h(&[]), &meta));
        assert!(same_site(&h(&[("origin", "http://nas.local:8484")]), &meta));
        assert!(same_site(
            &h(&[
                ("origin", "http://NAS.local:8484"),
                ("sec-fetch-site", "same-origin")
            ]),
            &meta
        ));
        assert!(!same_site(&h(&[("origin", "http://evil.example")]), &meta));
        assert!(!same_site(&h(&[("origin", "null")]), &meta));
        assert!(!same_site(&h(&[("sec-fetch-site", "cross-site")]), &meta));
        let tls = ClientMeta {
            https: true,
            host: Some("nas.local".into()),
            ..meta
        };
        assert!(same_site(&h(&[("origin", "https://nas.local:443")]), &tls));
    }

    #[test]
    fn tokens_and_csrf_values() {
        let (t, hash, hint) = new_api_token();
        assert!(t.starts_with(TOKEN_PREFIX));
        assert_eq!(hash, api_token_hash(&t));
        assert!(t.starts_with(&hint));
        let s = crate::util::random_token();
        assert_ne!(csrf_token(&s), s);
        assert_ne!(session_hash(&s), api_token_hash(&s));
        let c = session_cookie(&s, true, Duration::from_secs(60));
        let c = c.to_str().unwrap();
        assert!(c.starts_with("__Host-icv_session="));
        assert!(c.contains("Secure") && c.contains("HttpOnly") && c.contains("SameSite=Lax"));
        assert!(
            !session_cookie(&s, false, Duration::from_secs(60))
                .to_str()
                .unwrap()
                .contains("Secure")
        );
    }
}
