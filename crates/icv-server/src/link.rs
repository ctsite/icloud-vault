//! Apple sign-in sessions: linking a new Apple ID from the browser, and
//! signing an existing account in to Apple again.
//!
//! A session is a small server-side state machine:
//!
//! ```text
//! start ── sign-in (SRP) ──▶ code_sent ── code ──▶ trust, account login ──▶ verified
//!            │                  ▲    │                                       │
//!            │                  └ another code                               ├─ linking: the account is made
//!            └── accepted with the trust token ─────────────────────────────▶└─ signing in again: renewed, ended
//! ```
//!
//! * It lives in memory only, bound to the web session that started it,
//!   for a short time (10 minutes after the last code was asked for, 30
//!   minutes once verified), and is dropped on abandon, expiry or a final
//!   failure. The Apple ID password stays in it, in memory, until the
//!   account is made or renewed (escrow may need it after the code); it is
//!   never logged or sent back.
//! * One session per Apple ID at a time, a few per user and in all.
//! * Every sign-in counts against [`crate::apple_limits`]; failures are
//!   reported, never retried.
//! * Each step runs in a task of its own, so a request that times out or
//!   a browser that goes away does not cut a sign-in in half; the
//!   session's state tells the outcome afterwards.
//!
//! The code itself passes through memory only.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use http::StatusCode;
use icv_catalog::{AccountId, Actor, SessionId, UserId};
use icv_engine::SessionStore;
use icv_icloud::{AccountLogin, AuthClient, AuthError, CodeOutcome, SessionState, SignInOutcome};
use serde::Serialize;
use utoipa::ToSchema;
use zeroize::Zeroizing;

use crate::apple_limits::{self, Outcome};
use crate::error::ApiError;
use crate::messages::{self as m, Message};
use crate::secrets::account_context;
use crate::state::AppState;
use crate::util::{random_token, rfc3339};

/// The `account_secrets` kind of a stored Apple ID password.
pub const PASSWORD_SECRET: &str = "password";

/// How long Apple's trust is expected to last (the trust cookie's
/// `Max-Age` on a real account; Apple does not say).
pub const TRUST_LIFETIME_MS: i64 = 30 * 86_400_000;

/// What a session is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Purpose {
    /// A new account (made with `POST /accounts`).
    Link,
    /// An existing account signs in again.
    SignInAgain { account: AccountId },
}

/// Where a session is (inside; the website sees `code_sent` and
/// `verified`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Stage {
    SigningIn,
    CodeSent,
    Verifying,
    Verified,
    /// Signing in again: renewed; the session is over.
    Done,
    Failed,
}

/// What to do with the Apple ID password once signed in.
#[derive(Clone)]
pub enum PasswordChoice {
    /// Seal it with the account (replacing one stored before).
    Store(Zeroizing<String>),
    /// Keep none (and forget one stored before).
    Forget,
    /// Leave what is stored as it is (signing in with the stored one).
    Keep,
}

pub(crate) struct SessionInner {
    apple_id: String,
    realm: icv_catalog::Realm,
    password: Zeroizing<String>,
    /// The password was typed (not the stored one).
    typed: bool,
    keep_password: bool,
    auth: Option<AuthClient>,
    stage: Stage,
    code_sent_at: Option<Instant>,
    code_sent_ms: Option<i64>,
    code_length: u64,
    resends: u32,
    wrong_codes: u32,
    /// Whether a new trust token came back (the trust then runs from now).
    trusted: bool,
    /// Whether Apple accepted a code from a trusted device in this flow
    /// (the account's last verification then).
    code_verified: bool,
    first_name: Option<String>,
}

/// One session.
pub struct AppleSession {
    pub id: String,
    pub user: UserId,
    pub web_session: SessionId,
    /// The super administrator signed in as `user`, and since when; the
    /// session is theirs only while that goes on.
    pub acting: Option<(UserId, i64)>,
    pub apple_key: String,
    pub purpose: Purpose,
    deadline: Mutex<(Instant, i64)>,
    /// The server's clock.
    clock: icv_catalog::time::Clock,
    /// Cleared once verified-and-used or failed: it no longer holds its
    /// Apple ID.
    active: std::sync::atomic::AtomicBool,
    inner: tokio::sync::Mutex<SessionInner>,
}

/// The sessions under way.
#[derive(Default)]
pub struct Flows {
    map: Mutex<HashMap<String, Arc<AppleSession>>>,
    /// Serialises the limit check and the record of a sign-in.
    pub(crate) sign_in_lock: tokio::sync::Mutex<()>,
}

impl Flows {
    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<String, Arc<AppleSession>>> {
        self.map
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// How many sessions are kept.
    pub fn len(&self) -> usize {
        self.lock().len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    fn remove(&self, id: &str) {
        self.lock().remove(id);
    }
}

/// How big the iCloud library is, as far as iCloud tells (not known yet:
/// always null).
#[derive(Debug, Clone, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct LibraryEstimate {
    pub item_count: Option<u64>,
    pub approx_bytes: Option<u64>,
}

/// An Apple sign-in in progress, as the website sees it.
#[derive(Debug, Clone, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AppleSessionView {
    pub id: String,
    /// `link` or `sign_in_again`.
    pub purpose: String,
    /// The account signing in again; null while linking.
    pub account_id: Option<String>,
    pub apple_id: String,
    /// `global` or `china`.
    pub realm: String,
    /// Whether the password will be kept (sealed) with the account.
    pub keep_password: bool,
    /// `code_sent` (the trusted devices show a code) or `verified`
    /// (Apple accepted the sign-in); `signing_in` while the first step
    /// still runs.
    pub state: String,
    /// Digits in Apple's code (6).
    pub code_length: u64,
    /// When the last code was asked for.
    pub code_sent_at: Option<String>,
    /// When another code may be asked for.
    pub resend_at: Option<String>,
    /// When the session is dropped.
    pub expires_at: String,
    /// Not known yet: always null.
    pub library: Option<LibraryEstimate>,
    /// The Apple ID's first name, after verification, when Apple says it.
    pub first_name: Option<String>,
    /// Wrong codes left before the sign-in ends (addition).
    pub attempts_left: u32,
    /// Codes that may still be asked for (addition).
    pub resends_left: u32,
}

fn ms(d: Duration) -> i64 {
    i64::try_from(d.as_millis()).unwrap_or(i64::MAX)
}

impl AppleSession {
    fn extend(&self, by: Duration) {
        let mut d = self
            .deadline
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        *d = (self.clock.instant() + by, self.clock.now_ms() + ms(by));
    }

    fn is_active(&self) -> bool {
        self.active.load(std::sync::atomic::Ordering::SeqCst)
    }

    fn settle(&self) {
        self.active
            .store(false, std::sync::atomic::Ordering::SeqCst);
    }

    fn expired(&self) -> bool {
        self.deadline
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .0
            <= self.clock.instant()
    }

    fn expires_ms(&self) -> i64 {
        self.deadline
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .1
    }

    fn view(&self, inner: &SessionInner, state: &AppState) -> AppleSessionView {
        let limits = state.options().apple_limits;
        let now = self.clock.now_ms();
        let since = |at: Instant| self.clock.instant().saturating_duration_since(at);
        let resend_at = match (inner.stage, inner.code_sent_at) {
            (Stage::CodeSent | Stage::Verifying, Some(at)) => Some(rfc3339(
                now + (ms(limits.resend_after) - ms(since(at))).max(0),
            )),
            _ => None,
        };
        AppleSessionView {
            id: self.id.clone(),
            purpose: match self.purpose {
                Purpose::Link => "link",
                Purpose::SignInAgain { .. } => "sign_in_again",
            }
            .into(),
            account_id: match self.purpose {
                Purpose::SignInAgain { account } => Some(account.to_string()),
                Purpose::Link => None,
            },
            apple_id: inner.apple_id.clone(),
            realm: inner.realm.as_str().into(),
            keep_password: inner.keep_password,
            state: match inner.stage {
                Stage::SigningIn => "signing_in",
                Stage::CodeSent | Stage::Verifying => "code_sent",
                Stage::Verified | Stage::Done => "verified",
                Stage::Failed => "failed",
            }
            .into(),
            code_length: inner.code_length,
            code_sent_at: inner.code_sent_ms.map(rfc3339),
            resend_at,
            expires_at: rfc3339(self.expires_ms()),
            library: None,
            first_name: inner.first_name.clone(),
            attempts_left: limits.wrong_codes.saturating_sub(inner.wrong_codes),
            resends_left: limits.resends.saturating_sub(inner.resends),
        }
    }
}

/// What starts a session.
pub struct Start {
    pub user: UserId,
    pub web_session: SessionId,
    /// The super administrator signed in as `user`, and since when.
    pub acting: Option<(UserId, i64)>,
    pub purpose: Purpose,
    pub apple_id: String,
    pub realm: icv_catalog::Realm,
    pub password: Zeroizing<String>,
    /// The password was typed (not the stored one).
    pub typed: bool,
    pub keep_password: bool,
    /// The saved session to start from (signing in again).
    pub session_state: Option<SessionState>,
}

/// `410 link.session_expired`.
pub fn expired() -> ApiError {
    ApiError::new(StatusCode::GONE, "link.session_expired")
}

/// Starts a session and runs its first step (the sign-in).
pub async fn start(state: &AppState, s: Start) -> Result<AppleSessionView, ApiError> {
    let limits = state.options().apple_limits;
    let key = apple_limits::apple_key(&s.apple_id);
    let session = {
        let mut map = state.inner.flows.lock();
        map.retain(|_, f| !f.expired());
        if map.values().any(|f| f.apple_key == key && f.is_active()) {
            return Err(ApiError::new(StatusCode::CONFLICT, "link.in_progress"));
        }
        if map.len() >= limits.flows
            || map
                .values()
                .filter(|f| f.user == s.user && f.is_active())
                .count()
                >= limits.flows_per_user
        {
            return Err(
                ApiError::new(StatusCode::TOO_MANY_REQUESTS, "link.too_many").retry_after(60),
            );
        }
        let realm = state.realm(s.realm);
        let initial = match s.session_state.clone() {
            Some(st) => st,
            None => SessionState::new(),
        };
        let auth = AuthClient::new(realm, initial).map_err(ApiError::internal)?;
        let clock = state.clock().clone();
        let now = clock.now_ms();
        let session = Arc::new(AppleSession {
            id: random_token(),
            user: s.user,
            web_session: s.web_session,
            acting: s.acting,
            apple_key: key,
            purpose: s.purpose,
            deadline: Mutex::new((
                clock.instant() + limits.flow_lifetime,
                now + ms(limits.flow_lifetime),
            )),
            clock,
            active: std::sync::atomic::AtomicBool::new(true),
            inner: tokio::sync::Mutex::new(SessionInner {
                apple_id: s.apple_id.trim().to_owned(),
                realm: s.realm,
                password: s.password,
                typed: s.typed,
                keep_password: s.keep_password,
                auth: Some(auth),
                stage: Stage::SigningIn,
                code_sent_at: None,
                code_sent_ms: None,
                code_length: 6,
                resends: 0,
                wrong_codes: 0,
                trusted: false,
                code_verified: false,
                first_name: None,
            }),
        });
        map.insert(session.id.clone(), session.clone());
        session
    };
    let st = state.clone();
    let f = session.clone();
    run_step(state, &session, async move { step_sign_in(&st, &f).await }).await
}

/// Finds a session of this web session, as who it is now; anything else
/// (unknown, another user's or browser's, started before or while signed in
/// as someone else, dropped) is `410 link.session_expired`.
pub fn find(
    state: &AppState,
    id: &str,
    web: &crate::auth::SessionAuth,
) -> Result<Arc<AppleSession>, ApiError> {
    let acting = web.acting.as_ref().map(|a| (a.by.id, a.since));
    let session = state
        .inner
        .flows
        .lock()
        .get(id)
        .cloned()
        .filter(|f| f.web_session == web.session.id && f.user == web.user.id && f.acting == acting)
        .ok_or_else(expired)?;
    if session.expired() {
        state.inner.flows.remove(id);
        return Err(expired());
    }
    Ok(session)
}

/// The session's view now.
pub async fn view(state: &AppState, session: &AppleSession) -> AppleSessionView {
    let inner = session.inner.lock().await;
    session.view(&inner, state)
}

/// Drops a session (and the password it holds).
pub fn abandon(state: &AppState, id: &str) {
    state.inner.flows.remove(id);
}

/// Runs a step in a task of its own and waits for it. The step's error is
/// the answer; a final failure (or the end of signing in again) drops
/// the session.
async fn run_step(
    state: &AppState,
    session: &Arc<AppleSession>,
    step: impl std::future::Future<Output = Result<(), ApiError>> + Send + 'static,
) -> Result<AppleSessionView, ApiError> {
    let handle = tokio::spawn(step);
    let r = match handle.await {
        Ok(r) => r,
        Err(e) => Err(ApiError::internal(e)),
    };
    let inner = session.inner.lock().await;
    let view = session.view(&inner, state);
    if matches!(inner.stage, Stage::Failed | Stage::Done) {
        session.settle();
        drop(inner);
        state.inner.flows.remove(&session.id);
    }
    r.map(|()| view)
}

/// Ends the session with `e`: the password and the client go.
fn fail(inner: &mut SessionInner, e: ApiError) -> ApiError {
    inner.stage = Stage::Failed;
    inner.password = Zeroizing::default();
    inner.auth = None;
    e
}

/// Apple's answer as an error of ours, and how to record it.
fn auth_error(e: &AuthError, typed: bool) -> (ApiError, Outcome) {
    match e {
        AuthError::WrongPassword { .. } => (
            ApiError::validation(
                "password",
                if typed {
                    "apple.wrong_password"
                } else {
                    "apple.stored_password_wrong"
                },
            ),
            Outcome::WrongPassword,
        ),
        AuthError::AccountLocked { .. } => (
            ApiError::new(StatusCode::CONFLICT, "apple.account_locked"),
            Outcome::Locked,
        ),
        AuthError::Throttled { retry_after } => (
            ApiError::new(StatusCode::TOO_MANY_REQUESTS, "apple.throttled")
                .retry_after(retry_after.unwrap_or(900)),
            Outcome::Throttled,
        ),
        // Counted with wrong passwords: Apple's code for one may be this.
        AuthError::SignInRefused { codes, .. } => (
            ApiError::new(StatusCode::CONFLICT, "apple.refused")
                .arg("appleCode", codes.join(", "))
                .detail(e.to_string()),
            Outcome::Refused,
        ),
        other => (
            ApiError::new(StatusCode::BAD_GATEWAY, "apple.unavailable").detail(other.to_string()),
            Outcome::Error,
        ),
    }
}

fn lost() -> ApiError {
    ApiError::internal("the sign-in lost its client")
}

async fn step_sign_in(state: &AppState, session: &Arc<AppleSession>) -> Result<(), ApiError> {
    let mut inner = session.inner.lock().await;
    let account = match session.purpose {
        Purpose::Link => None,
        Purpose::SignInAgain { account } => Some(account),
    };
    let attempt =
        match apple_limits::begin(state, &inner.apple_id, account, Some(session.user)).await {
            Ok(a) => a,
            Err(e) => return Err(fail(&mut inner, e)),
        };
    let apple_id = inner.apple_id.clone();
    let password = inner.password.clone();
    let typed = inner.typed;
    let Some(mut auth) = inner.auth.take() else {
        return Err(fail(&mut inner, lost()));
    };
    let outcome = auth.sign_in(&apple_id, &password).await;
    inner.auth = Some(auth);
    match outcome {
        Ok(SignInOutcome::Authenticated) => {
            apple_limits::finish(state, attempt, Outcome::Ok).await;
            finish_sign_in(state, session, &mut inner, false).await
        }
        Ok(SignInOutcome::EscrowRequired) => {
            apple_limits::finish(state, attempt, Outcome::Ok).await;
            escrow(state, session, &mut inner).await?;
            finish_sign_in(state, session, &mut inner, false).await
        }
        Ok(SignInOutcome::SecondFactorRequired {
            security_keys: true,
        }) => {
            apple_limits::finish(state, attempt, Outcome::SecondFactor).await;
            Err(fail(
                &mut inner,
                ApiError::new(StatusCode::CONFLICT, "apple.security_key"),
            ))
        }
        Ok(SignInOutcome::SecondFactorRequired { .. }) => {
            apple_limits::finish(state, attempt, Outcome::SecondFactor).await;
            request_code(state, session, &mut inner).await
        }
        Err(e) => {
            let (err, outcome) = auth_error(&e, typed);
            apple_limits::finish(state, attempt, outcome).await;
            log_refusal("sign-in", account, &e, &err, outcome);
            Err(fail(&mut inner, err))
        }
    }
}

/// Logs how Apple refused a sign-in: what was recorded, the answer, and
/// Apple's error codes, never Apple's messages (they may name the person).
fn log_refusal(
    step: &'static str,
    account: Option<AccountId>,
    e: &AuthError,
    err: &ApiError,
    outcome: Outcome,
) {
    tracing::info!(
        step,
        account = account.map(AccountId::get),
        outcome = outcome.as_str(),
        code = err.code,
        apple_codes = %e.apple_codes().join(","),
        "Apple sign-in"
    );
}

/// Asks Apple to show a code on the trusted devices.
async fn request_code(
    state: &AppState,
    session: &Arc<AppleSession>,
    inner: &mut SessionInner,
) -> Result<(), ApiError> {
    let typed = inner.typed;
    let Some(auth) = inner.auth.as_mut() else {
        return Err(fail(inner, lost()));
    };
    match auth.request_device_code().await {
        Ok(r) => {
            if r.trusted_devices == Some(0) {
                return Err(fail(
                    inner,
                    ApiError::new(StatusCode::CONFLICT, "apple.sms_only"),
                ));
            }
            if r.too_many_sent || r.too_many_tried || r.locked {
                return Err(fail(
                    inner,
                    ApiError::new(StatusCode::TOO_MANY_REQUESTS, "apple.throttled")
                        .retry_after(900)
                        .detail("Apple says too many codes were sent or tried"),
                ));
            }
            inner.stage = Stage::CodeSent;
            inner.code_sent_at = Some(session.clock.instant());
            inner.code_sent_ms = Some(session.clock.now_ms());
            inner.code_length = r.code_length.unwrap_or(6);
            // Ten minutes from the last code asked for.
            session.extend(state.options().apple_limits.flow_lifetime);
            Ok(())
        }
        Err(e) => {
            let (err, _) = auth_error(&e, typed);
            Err(fail(inner, err))
        }
    }
}

/// The second proof of the password some accounts need.
async fn escrow(
    state: &AppState,
    session: &Arc<AppleSession>,
    inner: &mut SessionInner,
) -> Result<(), ApiError> {
    let account = match session.purpose {
        Purpose::Link => None,
        Purpose::SignInAgain { account } => Some(account),
    };
    let attempt =
        match apple_limits::begin(state, &inner.apple_id, account, Some(session.user)).await {
            Ok(a) => a,
            Err(e) => return Err(fail(inner, e)),
        };
    let password = inner.password.clone();
    let typed = inner.typed;
    let Some(auth) = inner.auth.as_mut() else {
        return Err(fail(inner, lost()));
    };
    match auth.complete_escrow(&password).await {
        Ok(()) => {
            apple_limits::finish(state, attempt, Outcome::Ok).await;
            Ok(())
        }
        Err(e) => {
            let (err, outcome) = auth_error(&e, typed);
            apple_limits::finish(state, attempt, outcome).await;
            log_refusal("escrow", account, &e, &err, outcome);
            Err(fail(inner, err))
        }
    }
}

/// Checks what accountLogin said about the account.
fn check_login(login: &AccountLogin, realm: icv_catalog::Realm) -> Result<(), ApiError> {
    if login.domain_to_use.is_some() {
        // It belongs to the other realm.
        let key = match realm {
            icv_catalog::Realm::Global => m::APPLE_WRONG_REGION_CHINA,
            icv_catalog::Realm::China => m::APPLE_WRONG_REGION_GLOBAL,
        };
        return Err(ApiError::new(StatusCode::CONFLICT, "apple.wrong_region")
            .with_message(Message::new(key)));
    }
    if login.adp_enabled {
        return Err(ApiError::new(StatusCode::CONFLICT, "apple.adp"));
    }
    if login.web_access_allowed == Some(false) {
        return Err(ApiError::new(StatusCode::CONFLICT, "apple.web_access_off"));
    }
    if login.repair_needed {
        return Err(ApiError::new(StatusCode::CONFLICT, "apple.repair_needed"));
    }
    if !login.is_trusted() || login.ckdatabasews.is_none() {
        return Err(ApiError::new(StatusCode::BAD_GATEWAY, "apple.unavailable")
            .detail("the session is not trusted after signing in"));
    }
    Ok(())
}

/// After the password (and code): account login, then the session is
/// verified (linking) or the account renewed (signing in again).
async fn finish_sign_in(
    state: &AppState,
    session: &Arc<AppleSession>,
    inner: &mut SessionInner,
    trusted_now: bool,
) -> Result<(), ApiError> {
    let typed = inner.typed;
    let Some(auth) = inner.auth.as_mut() else {
        return Err(fail(inner, lost()));
    };
    let login = match auth.account_login().await {
        Ok(l) => l,
        Err(e) => {
            let (err, _) = auth_error(&e, typed);
            return Err(fail(inner, err));
        }
    };
    if let Err(e) = check_login(&login, inner.realm) {
        return Err(fail(inner, e));
    }
    inner.first_name = login
        .raw
        .pointer("/dsInfo/firstName")
        .and_then(serde_json::Value::as_str)
        .map(str::to_owned);
    inner.trusted = trusted_now || inner.trusted;
    match session.purpose {
        Purpose::Link => {
            inner.stage = Stage::Verified;
            session.extend(state.options().apple_limits.options_lifetime);
            Ok(())
        }
        Purpose::SignInAgain { account } => {
            let st = inner.auth.as_ref().map(AuthClient::state);
            let choice = if !inner.typed {
                PasswordChoice::Keep
            } else if inner.keep_password {
                PasswordChoice::Store(inner.password.clone())
            } else {
                PasswordChoice::Forget
            };
            let how = SignedIn {
                trusted: inner.trusted,
                with_code: inner.code_verified,
            };
            let mut actor = Actor::user(session.user);
            if let Some((by, _)) = session.acting {
                actor = actor.signed_in_by(by);
            }
            match save_signed_in(state, account, actor, st, choice, how, true).await {
                Ok(()) => {
                    inner.stage = Stage::Done;
                    inner.password = Zeroizing::default();
                    inner.auth = None;
                    Ok(())
                }
                Err(e) => Err(fail(inner, e)),
            }
        }
    }
}

/// How a sign-in to Apple went.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct SignedIn {
    /// A new trust token came back.
    pub trusted: bool,
    /// It went through the code from a trusted device.
    pub with_code: bool,
}

/// Keeps a new session for an account (and its password, as chosen),
/// marks it signed in, and lets it sync.
pub(crate) async fn save_signed_in(
    state: &AppState,
    account: AccountId,
    actor: Actor,
    session: Option<SessionState>,
    password: PasswordChoice,
    how: SignedIn,
    sync_now: bool,
) -> Result<(), ApiError> {
    if let Some(s) = session {
        let store = state.inner.sessions.clone();
        tokio::task::spawn_blocking(move || store.save(account, &s))
            .await?
            .map_err(ApiError::internal)?;
    }
    let save_password = match &password {
        PasswordChoice::Store(p) => {
            store_password(state, account, p).await?;
            Some(true)
        }
        PasswordChoice::Forget => Some(false),
        PasswordChoice::Keep => None,
    };
    let now = state.now_ms();
    let trust = how.trusted.then_some(now + TRUST_LIFETIME_MS);
    let resolved = state
        .db(move |c| {
            let mut w = c.writer()?;
            if let Some(save) = save_password {
                let current = c.reader()?.account(account)?;
                if current.is_some_and(|a| a.save_password != save) || !save {
                    // Turning it off also deletes the sealed password.
                    w.update_account(
                        &Actor::system(),
                        account,
                        &icv_catalog::AccountUpdate {
                            save_password: Some(save),
                            ..Default::default()
                        },
                        now,
                    )?;
                }
            }
            w.record_account_sign_in(&actor, account, trust, how.with_code, now)
        })
        .await?;
    crate::notify::republish(state, resolved).await;
    state.account_updated(account);
    if sync_now {
        state.scheduler().sync_now(account);
    }
    Ok(())
}

/// Seals an Apple ID password for an account.
pub async fn store_password(
    state: &AppState,
    account: AccountId,
    password: &str,
) -> Result<(), ApiError> {
    let sealed = state.keys().seal(
        &account_context(account, PASSWORD_SECRET),
        password.as_bytes(),
    );
    let now = state.now_ms();
    state
        .db(move |c| {
            c.writer()?.put_account_secret(
                account,
                PASSWORD_SECRET,
                &sealed.blob,
                &sealed.key_id,
                now,
            )
        })
        .await
}

/// The stored password of an account, if any.
pub async fn stored_password(
    state: &AppState,
    account: AccountId,
) -> Result<Option<Zeroizing<String>>, ApiError> {
    let Some(sealed) = state
        .db(move |c| c.reader()?.account_secret(account, PASSWORD_SECRET))
        .await?
    else {
        return Ok(None);
    };
    let plain = state
        .keys()
        .open(
            &account_context(account, PASSWORD_SECRET),
            &sealed.ciphertext,
            &sealed.key_id,
        )
        .map_err(ApiError::internal)?;
    let text = String::from_utf8(plain.to_vec()).map_err(|_| ApiError::internal("not text"))?;
    Ok(Some(Zeroizing::new(text)))
}

/// The view of a sign-in again that needed no session: the saved web
/// session still worked.
pub fn verified_view(
    apple_id: &str,
    realm: icv_catalog::Realm,
    account: AccountId,
    keep: bool,
    now: i64,
) -> AppleSessionView {
    AppleSessionView {
        id: String::new(),
        purpose: "sign_in_again".into(),
        account_id: Some(account.to_string()),
        apple_id: apple_id.to_owned(),
        realm: realm.as_str().into(),
        keep_password: keep,
        state: "verified".into(),
        code_length: 6,
        code_sent_at: None,
        resend_at: None,
        expires_at: rfc3339(now),
        library: None,
        first_name: None,
        attempts_left: 0,
        resends_left: 0,
    }
}

/// Normalises a typed code: digits only.
fn clean_code(code: &str) -> Option<String> {
    let digits: String = code
        .chars()
        .filter(|c| !c.is_whitespace() && *c != '-')
        .collect();
    (digits.len() >= 4 && digits.len() <= 8 && digits.chars().all(|c| c.is_ascii_digit()))
        .then_some(digits)
}

fn code_wrong() -> ApiError {
    ApiError::validation("code", "apple.code_wrong")
}

/// Sends the code shown on the devices. Repeating it on a verified
/// session answers the session again.
pub async fn submit_code(
    state: &AppState,
    session: &Arc<AppleSession>,
    code: &str,
) -> Result<AppleSessionView, ApiError> {
    {
        let inner = session.inner.lock().await;
        if inner.stage == Stage::Verified {
            return Ok(session.view(&inner, state));
        }
    }
    let code = clean_code(code).ok_or_else(code_wrong)?;
    let st = state.clone();
    let f = session.clone();
    run_step(
        state,
        session,
        async move { step_code(&st, &f, code).await },
    )
    .await
}

async fn step_code(
    state: &AppState,
    session: &Arc<AppleSession>,
    code: String,
) -> Result<(), ApiError> {
    let limits = state.options().apple_limits;
    let mut inner = session.inner.lock().await;
    if inner.stage != Stage::CodeSent {
        return Err(ApiError::new(StatusCode::CONFLICT, "link.wrong_step"));
    }
    if inner.code_sent_at.is_none_or(|at| {
        session.clock.instant().saturating_duration_since(at) > limits.code_lifetime
    }) {
        // Too old to be accepted: not sent to Apple (Apple answers a
        // wrong and an expired code alike).
        return Err(code_wrong());
    }
    inner.stage = Stage::Verifying;
    let typed = inner.typed;
    let Some(auth) = inner.auth.as_mut() else {
        return Err(fail(&mut inner, lost()));
    };
    let outcome = auth.submit_device_code(&code).await;
    match outcome {
        Ok(CodeOutcome::Rejected) => {
            inner.stage = Stage::CodeSent;
            inner.wrong_codes += 1;
            if inner.wrong_codes >= limits.wrong_codes {
                return Err(fail(
                    &mut inner,
                    ApiError::new(StatusCode::CONFLICT, "apple.too_many_codes"),
                ));
            }
            Err(code_wrong())
        }
        Ok(CodeOutcome::Accepted { escrow_required }) => {
            inner.code_verified = true;
            if escrow_required {
                escrow(state, session, &mut inner).await?;
            }
            let Some(auth) = inner.auth.as_mut() else {
                return Err(fail(&mut inner, lost()));
            };
            let trusted = match auth.trust().await {
                Ok(t) => t,
                Err(e) => {
                    let (err, _) = auth_error(&e, typed);
                    return Err(fail(&mut inner, err));
                }
            };
            finish_sign_in(state, session, &mut inner, trusted).await
        }
        Err(e) => {
            inner.stage = Stage::CodeSent;
            let (err, _) = auth_error(&e, typed);
            if matches!(e, AuthError::Throttled { .. }) {
                return Err(err);
            }
            Err(fail(&mut inner, err))
        }
    }
}

/// Asks for another code (the previous one stops working).
pub async fn resend(
    state: &AppState,
    session: &Arc<AppleSession>,
) -> Result<AppleSessionView, ApiError> {
    let st = state.clone();
    let f = session.clone();
    run_step(state, session, async move {
        let limits = st.options().apple_limits;
        let mut inner = f.inner.lock().await;
        if inner.stage != Stage::CodeSent {
            return Err(ApiError::new(StatusCode::CONFLICT, "link.wrong_step"));
        }
        let since = |at: Instant| f.clock.instant().saturating_duration_since(at);
        if let Some(at) = inner.code_sent_at
            && since(at) < limits.resend_after
        {
            let wait = (limits.resend_after - since(at)).as_secs().max(1);
            return Err(
                ApiError::new(StatusCode::TOO_MANY_REQUESTS, "apple.code_too_soon")
                    .retry_after(wait)
                    .arg("seconds", wait),
            );
        }
        if inner.resends >= limits.resends {
            return Err(
                ApiError::new(StatusCode::TOO_MANY_REQUESTS, "link.resend_limit").retry_after(
                    u64::try_from(f.expires_ms() - f.clock.now_ms()).unwrap_or(1000) / 1000,
                ),
            );
        }
        inner.resends += 1;
        request_code(&st, &f, &mut inner).await
    })
    .await
}

/// What a verified linking session hands over to make the account.
pub struct Verified {
    pub apple_id: String,
    pub realm: icv_catalog::Realm,
    pub session: SessionState,
    pub password: PasswordChoice,
    pub trusted: bool,
    /// Apple accepted a code from a trusted device.
    pub code_verified: bool,
}

/// The verified state of a linking session, for making its account. The
/// session stays until [`finish_link`] or expiry.
pub async fn verified(session: &Arc<AppleSession>) -> Result<Verified, ApiError> {
    let inner = session.inner.lock().await;
    if session.purpose != Purpose::Link {
        return Err(expired());
    }
    if inner.stage != Stage::Verified {
        return Err(ApiError::new(
            StatusCode::CONFLICT,
            "link.session_not_verified",
        ));
    }
    let st = inner
        .auth
        .as_ref()
        .map(AuthClient::state)
        .ok_or_else(lost)?;
    Ok(Verified {
        apple_id: inner.apple_id.clone(),
        realm: inner.realm,
        session: st,
        password: if inner.keep_password {
            PasswordChoice::Store(inner.password.clone())
        } else {
            PasswordChoice::Forget
        },
        trusted: inner.trusted,
        code_verified: inner.code_verified,
    })
}

/// The account was made: the session is over and forgets its secrets.
pub async fn finish_link(state: &AppState, session: &Arc<AppleSession>) {
    let mut inner = session.inner.lock().await;
    inner.stage = Stage::Done;
    inner.password = Zeroizing::default();
    inner.auth = None;
    drop(inner);
    session.settle();
    state.inner.flows.remove(&session.id);
}

/// Signing in again without a person: the account's session ended and its
/// password is stored. One sign-in with the stored password and the trust
/// token; it never asks for a code (nobody would be there to type it),
/// never runs again after a refused sign-in, and runs at most once per
/// [`crate::AppleLimits::unattended_every`]. Otherwise the account stays
/// "needs signing in", and its owner was told.
pub async fn after_session_ended(state: &AppState, account: AccountId) {
    let Ok(Some(acct)) = state.db(move |c| c.reader()?.account(account)).await else {
        return;
    };
    if !acct.save_password || !acct.enabled {
        return;
    }
    let Ok(Some(password)) = stored_password(state, account).await else {
        return;
    };
    let store = state.inner.sessions.clone();
    let Ok(Ok(Some(mut session))) = tokio::task::spawn_blocking(move || store.load(account)).await
    else {
        return;
    };
    if session.trust_token.is_none()
        || acct.trust_expires_at.is_some_and(|t| t <= state.now_ms())
        || !apple_limits::unattended_allowed(state, &acct.apple_id, account).await
    {
        return;
    }
    let Ok(attempt) = apple_limits::begin(state, &acct.apple_id, Some(account), None).await else {
        return;
    };
    session.reset_keeping_trust();
    let Ok(mut auth) = AuthClient::new(state.realm(acct.realm), session) else {
        apple_limits::finish(state, attempt, Outcome::Error).await;
        return;
    };
    let outcome = auth.sign_in(&acct.apple_id, &password).await;
    let signed_in = match outcome {
        Ok(SignInOutcome::Authenticated) => {
            apple_limits::finish(state, attempt, Outcome::Ok).await;
            true
        }
        Ok(SignInOutcome::EscrowRequired) => {
            apple_limits::finish(state, attempt, Outcome::Ok).await;
            match apple_limits::begin(state, &acct.apple_id, Some(account), None).await {
                Ok(a) => {
                    let ok = auth.complete_escrow(&password).await.is_ok();
                    apple_limits::finish(state, a, if ok { Outcome::Ok } else { Outcome::Error })
                        .await;
                    ok
                }
                Err(_) => false,
            }
        }
        Ok(SignInOutcome::SecondFactorRequired { .. }) => {
            apple_limits::finish(state, attempt, Outcome::SecondFactor).await;
            false
        }
        Err(e) => {
            let (err, o) = auth_error(&e, false);
            apple_limits::finish(state, attempt, o).await;
            log_refusal("sign-in", Some(account), &e, &err, o);
            false
        }
    };
    tracing::info!(
        account = account.get(),
        signed_in,
        "signing in again with the stored password"
    );
    if !signed_in {
        return;
    }
    let Ok(login) = auth.account_login().await else {
        return;
    };
    if check_login(&login, acct.realm).is_err() {
        return;
    }
    let s = auth.state();
    let store = state.inner.sessions.clone();
    if tokio::task::spawn_blocking(move || store.save(account, &s))
        .await
        .ok()
        .and_then(Result::ok)
        .is_none()
    {
        return;
    }
    let now = state.now_ms();
    if let Ok(resolved) = state
        .db(move |c| {
            c.writer()?
                .record_account_sign_in(&Actor::system(), account, None, false, now)
        })
        .await
    {
        crate::notify::republish(state, resolved).await;
    }
    state.account_updated(account);
    state.scheduler().sync_now(account);
}

/// Drops expired sessions (with their passwords) every few seconds.
pub(crate) async fn sweep_loop(state: AppState) {
    let mut tick = tokio::time::interval(Duration::from_secs(5));
    let stop = state.inner.stop.clone();
    loop {
        tokio::select! {
            _ = tick.tick() => {}
            () = stop.cancelled() => return,
        }
        let mut map = state.inner.flows.lock();
        map.retain(|_, f| !f.expired());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes_are_digits() {
        assert_eq!(clean_code(" 123 456 ").as_deref(), Some("123456"));
        assert_eq!(clean_code("123-456").as_deref(), Some("123456"));
        assert_eq!(clean_code("12a456"), None);
        assert_eq!(clean_code(""), None);
        assert_eq!(clean_code("1234567890"), None);
    }
}
