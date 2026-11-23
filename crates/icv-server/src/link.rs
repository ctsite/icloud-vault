//! Signing in to Apple from the browser: linking a new Apple ID, and
//! signing in again for an account whose session or trust ran out.
//!
//! A flow is a small server-side state machine:
//!
//! ```text
//! start ── sign-in (SRP) ──▶ code_required ── code ──▶ trust, account login
//!            │                    ▲   │                       │
//!            │                    └ resend                    ▼
//!            └── signed in with the trust token ──────▶ authenticated ── options ──▶ done
//!                                                      (linking)          (account made)
//!                                                       done (signing in again)
//! ```
//!
//! * It lives in memory only, bound to the web session that started it,
//!   for a short time ([`crate::AppleLimits::flow_lifetime`], longer once
//!   signed in), and is dropped on abandon, expiry or a final failure. The
//!   Apple ID password stays in it, in memory, until the account is made
//!   (escrow may need it after the code); it is never logged or sent back.
//! * One flow per Apple ID at a time, a few per user and in all.
//! * Every sign-in counts against [`crate::apple_limits`]; failures are
//!   reported, never retried.
//! * Each step runs in a task of its own, so a request that times out or
//!   a browser that goes away does not cut a sign-in in half; the flow's
//!   state tells the outcome afterwards.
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
use crate::messages::Message;
use crate::routes::views::UserSummary;
use crate::secrets::account_context;
use crate::state::AppState;
use crate::util::{now_ms, random_token, rfc3339};

/// The `account_secrets` kind of a stored Apple ID password.
pub const PASSWORD_SECRET: &str = "password";

/// How long Apple's trust is expected to last (the trust cookie's
/// `Max-Age` on a real account; Apple does not say).
pub const TRUST_LIFETIME_MS: i64 = 30 * 86_400_000;

/// What a flow is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FlowKind {
    /// A new account for `owner`.
    Link { owner: UserId },
    /// An existing account signs in again.
    Reauth { account: AccountId },
}

/// Where a flow is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum FlowState {
    /// Signing in to Apple.
    SigningIn,
    /// Waiting for the code shown on the trusted devices.
    CodeRequired,
    /// Checking the code with Apple.
    Verifying,
    /// Signed in; waiting for the account's options (linking only).
    Authenticated,
    /// Finished: the account was made, or signed in again.
    Done,
    /// Stopped; `error` says why. Start again.
    Failed,
}

pub(crate) struct FlowInner {
    apple_id: String,
    realm: icv_catalog::Realm,
    password: Zeroizing<String>,
    store_password: bool,
    auth: Option<AuthClient>,
    state: FlowState,
    code_sent_at: Option<Instant>,
    code_sent_ms: Option<i64>,
    code_length: u64,
    resends: u32,
    wrong_codes: u32,
    failure: Option<ApiError>,
    account: Option<AccountId>,
    /// Whether a trust token came back (for the expected trust expiry).
    trusted: bool,
}

/// One flow.
pub struct Flow {
    pub id: String,
    pub user: UserId,
    pub session: SessionId,
    pub apple_key: String,
    pub kind: FlowKind,
    owner: UserSummary,
    created_ms: i64,
    deadline: Mutex<(Instant, i64)>,
    /// Cleared once the flow is done (it stays a little for its status)
    /// or failed: it no longer holds its Apple ID.
    active: std::sync::atomic::AtomicBool,
    inner: tokio::sync::Mutex<FlowInner>,
}

/// The flows under way.
#[derive(Default)]
pub struct Flows {
    map: Mutex<HashMap<String, Arc<Flow>>>,
    /// Serialises the limit check and the record of a sign-in.
    pub(crate) sign_in_lock: tokio::sync::Mutex<()>,
}

impl Flows {
    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<String, Arc<Flow>>> {
        self.map
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// How many flows are under way.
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

/// The code step, as the website shows it.
#[derive(Debug, Clone, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct CodeView {
    pub sent_at: String,
    /// After this the code is refused; send a new one.
    pub expires_at: String,
    pub length: u64,
    /// When another code may be sent.
    pub resend_available_at: String,
    pub resends_left: u32,
    /// Wrong codes left before a new code must be sent.
    pub attempts_left: u32,
}

/// A flow, as the website sees it.
#[derive(Debug, Clone, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct FlowView {
    pub id: String,
    /// `link` or `reauth`.
    pub kind: String,
    pub state: FlowState,
    pub apple_id: String,
    /// `global` or `china`.
    pub realm: String,
    /// Whose trusted devices get the code: the account's owner.
    pub owner: UserSummary,
    /// The account signing in again, or the one made.
    pub account_id: Option<String>,
    pub store_password: bool,
    pub code: Option<CodeView>,
    pub created_at: String,
    pub expires_at: String,
    /// Why the last step failed (with a `code` for programs).
    #[schema(value_type = Option<Object>)]
    pub error: Option<serde_json::Value>,
}

fn ms(d: Duration) -> i64 {
    i64::try_from(d.as_millis()).unwrap_or(i64::MAX)
}

impl Flow {
    fn extend(&self, by: Duration) {
        let mut d = self
            .deadline
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        *d = (Instant::now() + by, now_ms() + ms(by));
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
            <= Instant::now()
    }

    fn expires_ms(&self) -> i64 {
        self.deadline
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .1
    }

    fn view(&self, inner: &FlowInner, state: &AppState) -> FlowView {
        let limits = state.options().apple_limits;
        let code = match (inner.state, inner.code_sent_at, inner.code_sent_ms) {
            (FlowState::CodeRequired | FlowState::Verifying, Some(at), Some(at_ms)) => {
                let since = ms(at.elapsed());
                let now = now_ms();
                Some(CodeView {
                    sent_at: rfc3339(at_ms),
                    expires_at: rfc3339(at_ms + ms(limits.code_lifetime)),
                    length: inner.code_length,
                    resend_available_at: rfc3339(now + (ms(limits.resend_after) - since).max(0)),
                    resends_left: limits.resends.saturating_sub(inner.resends),
                    attempts_left: limits.wrong_codes.saturating_sub(inner.wrong_codes),
                })
            }
            _ => None,
        };
        FlowView {
            id: self.id.clone(),
            kind: match self.kind {
                FlowKind::Link { .. } => "link",
                FlowKind::Reauth { .. } => "reauth",
            }
            .into(),
            state: inner.state,
            apple_id: inner.apple_id.clone(),
            realm: inner.realm.as_str().into(),
            owner: self.owner.clone(),
            account_id: inner.account.map(|a| a.to_string()),
            store_password: inner.store_password,
            code,
            created_at: rfc3339(self.created_ms),
            expires_at: rfc3339(self.expires_ms()),
            error: inner.failure.as_ref().map(error_value),
        }
    }
}

fn error_value(e: &ApiError) -> serde_json::Value {
    serde_json::json!({
        "code": e.code,
        "message": e.message.message,
        "args": e.message.args,
    })
}

/// What starts a flow.
pub struct Start {
    pub user: UserId,
    pub session: SessionId,
    pub kind: FlowKind,
    pub owner: UserSummary,
    pub apple_id: String,
    pub realm: icv_catalog::Realm,
    pub password: Option<Zeroizing<String>>,
    pub store_password: bool,
    /// The saved session to start from (signing in again).
    pub session_state: Option<SessionState>,
}

/// Starts a flow and runs its first step.
pub async fn start(state: &AppState, s: Start) -> Result<(Arc<Flow>, FlowView), ApiError> {
    let limits = state.options().apple_limits;
    let key = apple_limits::apple_key(&s.apple_id);
    let flow = {
        let mut map = state.inner.flows.lock();
        map.retain(|_, f| !f.expired());
        if map.values().any(|f| f.apple_key == key && f.is_active()) {
            return Err(ApiError::new(StatusCode::CONFLICT, "link.in_progress"));
        }
        if map.len() >= limits.flows {
            return Err(
                ApiError::new(StatusCode::TOO_MANY_REQUESTS, "link.too_many").retry_after(60),
            );
        }
        if map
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
        let now = now_ms();
        let flow = Arc::new(Flow {
            id: random_token(),
            user: s.user,
            session: s.session,
            apple_key: key,
            kind: s.kind,
            owner: s.owner,
            created_ms: now,
            deadline: Mutex::new((
                Instant::now() + limits.flow_lifetime,
                now + ms(limits.flow_lifetime),
            )),
            active: std::sync::atomic::AtomicBool::new(true),
            inner: tokio::sync::Mutex::new(FlowInner {
                apple_id: s.apple_id.trim().to_owned(),
                realm: s.realm,
                password: s.password.unwrap_or_default(),
                store_password: s.store_password,
                auth: Some(auth),
                state: FlowState::SigningIn,
                code_sent_at: None,
                code_sent_ms: None,
                code_length: 6,
                resends: 0,
                wrong_codes: 0,
                failure: None,
                account: match s.kind {
                    FlowKind::Reauth { account } => Some(account),
                    FlowKind::Link { .. } => None,
                },
                trusted: false,
            }),
        });
        map.insert(flow.id.clone(), flow.clone());
        flow
    };
    let st = state.clone();
    let f = flow.clone();
    let view = run_step(state, &flow, async move { step_sign_in(&st, &f).await }).await?;
    Ok((flow, view))
}

/// Finds a flow of this browser session. Gone or another's: 404; past its
/// time: `410 link.expired` (and it is dropped).
pub fn find(state: &AppState, id: &str, session: SessionId) -> Result<Arc<Flow>, ApiError> {
    let flow = state
        .inner
        .flows
        .lock()
        .get(id)
        .cloned()
        .filter(|f| f.session == session)
        .ok_or_else(ApiError::not_found)?;
    if flow.expired() {
        state.inner.flows.remove(id);
        return Err(ApiError::new(StatusCode::GONE, "link.expired"));
    }
    Ok(flow)
}

/// The flow's view now.
pub async fn view(state: &AppState, flow: &Flow) -> FlowView {
    let inner = flow.inner.lock().await;
    flow.view(&inner, state)
}

/// Drops a flow (and the password it holds).
pub fn abandon(state: &AppState, flow: &Flow) {
    state.inner.flows.remove(&flow.id);
}

/// Runs a step in a task of its own and waits for it. The step's error is
/// the answer; a final failure drops the flow.
async fn run_step(
    state: &AppState,
    flow: &Arc<Flow>,
    step: impl std::future::Future<Output = Result<(), ApiError>> + Send + 'static,
) -> Result<FlowView, ApiError> {
    let handle = tokio::spawn(step);
    let r = match handle.await {
        Ok(r) => r,
        Err(e) => Err(ApiError::internal(e)),
    };
    let inner = flow.inner.lock().await;
    let view = flow.view(&inner, state);
    if inner.state == FlowState::Failed {
        flow.settle();
        drop(inner);
        state.inner.flows.remove(&flow.id);
    }
    r.map(|()| view)
}

/// Marks the flow failed with `e` (final: the flow goes), or only records
/// `e` (the flow stays where it is).
fn fail(inner: &mut FlowInner, e: ApiError, last: bool) -> ApiError {
    if last {
        inner.state = FlowState::Failed;
        inner.password = Zeroizing::default();
        inner.auth = None;
    }
    inner.failure = Some(e.clone());
    e
}

/// Apple's answer as an error of ours, and how to record it.
fn auth_error(e: &AuthError) -> (ApiError, Outcome) {
    match e {
        AuthError::WrongPassword => (
            ApiError::validation("password", "apple.password_incorrect"),
            Outcome::WrongPassword,
        ),
        AuthError::AccountLocked => (
            ApiError::new(StatusCode::CONFLICT, "apple.account_locked"),
            Outcome::Locked,
        ),
        AuthError::Throttled { retry_after } => (
            ApiError::new(StatusCode::TOO_MANY_REQUESTS, "apple.throttled")
                .retry_after(retry_after.unwrap_or(900)),
            Outcome::Throttled,
        ),
        other => (
            ApiError::new(StatusCode::BAD_GATEWAY, "apple.unavailable").detail(other.to_string()),
            Outcome::Error,
        ),
    }
}

async fn step_sign_in(state: &AppState, flow: &Arc<Flow>) -> Result<(), ApiError> {
    let mut inner = flow.inner.lock().await;
    let (account, user) = match flow.kind {
        FlowKind::Link { .. } => (None, Some(flow.user)),
        FlowKind::Reauth { account } => (Some(account), Some(flow.user)),
    };
    let attempt = match apple_limits::begin(state, &inner.apple_id, account, user).await {
        Ok(a) => a,
        Err(e) => return Err(fail(&mut inner, e, true)),
    };
    let apple_id = inner.apple_id.clone();
    let password = inner.password.clone();
    let Some(mut auth) = inner.auth.take() else {
        return Err(fail(
            &mut inner,
            ApiError::internal("the flow lost its client"),
            true,
        ));
    };
    let outcome = auth.sign_in(&apple_id, &password).await;
    inner.auth = Some(auth);
    match outcome {
        Ok(SignInOutcome::Authenticated) => {
            apple_limits::finish(state, attempt, Outcome::Ok).await;
            finish_sign_in(state, flow, &mut inner, false).await
        }
        Ok(SignInOutcome::EscrowRequired) => {
            apple_limits::finish(state, attempt, Outcome::Ok).await;
            escrow(state, flow, &mut inner).await?;
            finish_sign_in(state, flow, &mut inner, false).await
        }
        Ok(SignInOutcome::SecondFactorRequired {
            security_keys: true,
        }) => {
            apple_limits::finish(state, attempt, Outcome::SecondFactor).await;
            Err(fail(
                &mut inner,
                ApiError::new(StatusCode::CONFLICT, "apple.security_key"),
                true,
            ))
        }
        Ok(SignInOutcome::SecondFactorRequired { .. }) => {
            apple_limits::finish(state, attempt, Outcome::SecondFactor).await;
            request_code(state, flow, &mut inner).await
        }
        Err(e) => {
            let (err, outcome) = auth_error(&e);
            apple_limits::finish(state, attempt, outcome).await;
            tracing::info!(
                step = "sign-in",
                outcome = outcome.as_str(),
                "Apple sign-in"
            );
            Err(fail(&mut inner, err, true))
        }
    }
}

/// Asks Apple to show a code on the trusted devices.
async fn request_code(
    state: &AppState,
    flow: &Arc<Flow>,
    inner: &mut FlowInner,
) -> Result<(), ApiError> {
    let Some(auth) = inner.auth.as_mut() else {
        return Err(fail(
            inner,
            ApiError::internal("the flow lost its client"),
            true,
        ));
    };
    match auth.request_device_code().await {
        Ok(r) => {
            if r.trusted_devices == Some(0) {
                return Err(fail(
                    inner,
                    ApiError::new(StatusCode::CONFLICT, "apple.sms_only"),
                    true,
                ));
            }
            if r.too_many_sent || r.too_many_tried || r.locked {
                return Err(fail(
                    inner,
                    ApiError::new(StatusCode::TOO_MANY_REQUESTS, "apple.code_limit")
                        .retry_after(900),
                    true,
                ));
            }
            inner.state = FlowState::CodeRequired;
            inner.code_sent_at = Some(Instant::now());
            inner.code_sent_ms = Some(now_ms());
            inner.code_length = r.code_length.unwrap_or(6);
            inner.wrong_codes = 0;
            inner.failure = None;
            // The code lives a few minutes; the flow lives at least as long.
            let limits = state.options().apple_limits;
            flow.extend(limits.flow_lifetime.max(limits.code_lifetime));
            Ok(())
        }
        Err(e) => {
            let (err, _) = auth_error(&e);
            Err(fail(inner, err, true))
        }
    }
}

/// The second proof of the password some accounts need.
async fn escrow(state: &AppState, flow: &Arc<Flow>, inner: &mut FlowInner) -> Result<(), ApiError> {
    let attempt = match apple_limits::begin(state, &inner.apple_id, None, Some(flow.user)).await {
        Ok(a) => a,
        Err(e) => return Err(fail(inner, e, true)),
    };
    let password = inner.password.clone();
    let Some(auth) = inner.auth.as_mut() else {
        return Err(fail(
            inner,
            ApiError::internal("the flow lost its client"),
            true,
        ));
    };
    match auth.complete_escrow(&password).await {
        Ok(()) => {
            apple_limits::finish(state, attempt, Outcome::Ok).await;
            Ok(())
        }
        Err(e) => {
            let (err, outcome) = auth_error(&e);
            apple_limits::finish(state, attempt, outcome).await;
            Err(fail(inner, err, true))
        }
    }
}

/// Checks what accountLogin said about the account.
fn check_login(login: &AccountLogin) -> Result<(), ApiError> {
    if login.domain_to_use.is_some() {
        return Err(ApiError::new(StatusCode::CONFLICT, "apple.other_realm"));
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

/// After the password (and code): account login, then the flow is signed
/// in (linking) or done (signing in again).
async fn finish_sign_in(
    state: &AppState,
    flow: &Arc<Flow>,
    inner: &mut FlowInner,
    trusted_now: bool,
) -> Result<(), ApiError> {
    let Some(auth) = inner.auth.as_mut() else {
        return Err(fail(
            inner,
            ApiError::internal("the flow lost its client"),
            true,
        ));
    };
    let login = match auth.account_login().await {
        Ok(l) => l,
        Err(e) => {
            let (err, _) = auth_error(&e);
            return Err(fail(inner, err, true));
        }
    };
    if let Err(e) = check_login(&login) {
        return Err(fail(inner, e, true));
    }
    inner.trusted = trusted_now || inner.trusted;
    inner.failure = None;
    match flow.kind {
        FlowKind::Link { .. } => {
            inner.state = FlowState::Authenticated;
            flow.extend(state.options().apple_limits.options_lifetime);
            Ok(())
        }
        FlowKind::Reauth { account } => {
            let session = inner.auth.as_ref().map(AuthClient::state);
            let password = inner.store_password.then(|| inner.password.clone());
            let trusted = inner.trusted;
            match save_signed_in(state, account, flow.user, session, password, trusted, true).await
            {
                Ok(()) => {
                    inner.state = FlowState::Done;
                    inner.password = Zeroizing::default();
                    inner.auth = None;
                    flow.settle();
                    flow.extend(Duration::from_secs(120));
                    Ok(())
                }
                Err(e) => Err(fail(inner, e, true)),
            }
        }
    }
}

/// Keeps a new session (and a password, when stored) for an account,
/// marks it signed in, and lets it sync.
async fn save_signed_in(
    state: &AppState,
    account: AccountId,
    actor_user: UserId,
    session: Option<SessionState>,
    password: Option<Zeroizing<String>>,
    trusted: bool,
    sync_now: bool,
) -> Result<(), ApiError> {
    if let Some(s) = session {
        let store = state.inner.sessions.clone();
        tokio::task::spawn_blocking(move || store.save(account, &s))
            .await?
            .map_err(ApiError::internal)?;
    }
    let stored = password.is_some();
    if let Some(p) = password {
        store_password(state, account, &p).await?;
    }
    let now = now_ms();
    let trust = trusted.then_some(now + TRUST_LIFETIME_MS);
    let actor = Actor::user(actor_user);
    state
        .db(move |c| {
            let mut w = c.writer()?;
            if stored {
                let current = c.reader()?.account(account)?;
                if current.is_some_and(|a| !a.save_password) {
                    w.update_account(
                        &Actor::system(),
                        account,
                        &icv_catalog::AccountUpdate {
                            save_password: Some(true),
                            ..Default::default()
                        },
                        now,
                    )?;
                }
            }
            w.record_account_sign_in(&actor, account, trust, now)
        })
        .await?;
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
    let now = now_ms();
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

/// The view of a sign-in that needed no flow: the saved session still
/// worked.
pub fn done_view(
    apple_id: &str,
    realm: icv_catalog::Realm,
    owner: UserSummary,
    account: AccountId,
) -> FlowView {
    let now = now_ms();
    FlowView {
        id: String::new(),
        kind: "reauth".into(),
        state: FlowState::Done,
        apple_id: apple_id.to_owned(),
        realm: realm.as_str().into(),
        owner,
        account_id: Some(account.to_string()),
        store_password: false,
        code: None,
        created_at: rfc3339(now),
        expires_at: rfc3339(now),
        error: None,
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

/// Sends the code shown on the devices.
pub async fn submit_code(
    state: &AppState,
    flow: &Arc<Flow>,
    code: &str,
) -> Result<FlowView, ApiError> {
    let code = clean_code(code).ok_or_else(|| ApiError::validation("code", "apple.code_format"))?;
    let st = state.clone();
    let f = flow.clone();
    run_step(state, flow, async move { step_code(&st, &f, code).await }).await
}

async fn step_code(state: &AppState, flow: &Arc<Flow>, code: String) -> Result<(), ApiError> {
    let limits = state.options().apple_limits;
    let mut inner = flow.inner.lock().await;
    if inner.state != FlowState::CodeRequired {
        return Err(ApiError::new(StatusCode::CONFLICT, "link.wrong_step"));
    }
    if inner
        .code_sent_at
        .is_none_or(|at| at.elapsed() > limits.code_lifetime)
    {
        // Not sent to Apple: an old code would only count as a wrong one.
        return Err(fail(
            &mut inner,
            ApiError::new(StatusCode::CONFLICT, "apple.code_expired"),
            false,
        ));
    }
    if inner.wrong_codes >= limits.wrong_codes {
        return Err(fail(
            &mut inner,
            ApiError::new(StatusCode::CONFLICT, "apple.code_attempts"),
            false,
        ));
    }
    inner.state = FlowState::Verifying;
    let Some(auth) = inner.auth.as_mut() else {
        return Err(fail(
            &mut inner,
            ApiError::internal("the flow lost its client"),
            true,
        ));
    };
    let outcome = auth.submit_device_code(&code).await;
    match outcome {
        Ok(CodeOutcome::Rejected) => {
            inner.state = FlowState::CodeRequired;
            inner.wrong_codes += 1;
            let left = limits.wrong_codes.saturating_sub(inner.wrong_codes);
            Err(fail(
                &mut inner,
                ApiError::new(StatusCode::UNPROCESSABLE_ENTITY, "validation.failed").field_message(
                    "code",
                    "apple.code_incorrect",
                    Message::new(if left == 0 {
                        crate::messages::APPLE_CODE_INCORRECT_LAST
                    } else {
                        crate::messages::APPLE_CODE_INCORRECT
                    })
                    .arg("attemptsLeft", left),
                ),
                false,
            ))
        }
        Ok(CodeOutcome::Accepted { escrow_required }) => {
            if escrow_required {
                escrow(state, flow, &mut inner).await?;
            }
            let Some(auth) = inner.auth.as_mut() else {
                return Err(fail(
                    &mut inner,
                    ApiError::internal("the flow lost its client"),
                    true,
                ));
            };
            let trusted = match auth.trust().await {
                Ok(t) => t,
                Err(e) => {
                    let (err, _) = auth_error(&e);
                    return Err(fail(&mut inner, err, true));
                }
            };
            finish_sign_in(state, flow, &mut inner, trusted).await
        }
        Err(e) => {
            inner.state = FlowState::CodeRequired;
            let (err, _) = auth_error(&e);
            let last = !matches!(e, AuthError::Throttled { .. });
            Err(fail(&mut inner, err, last))
        }
    }
}

/// Asks for another code (the previous one stops working).
pub async fn resend(state: &AppState, flow: &Arc<Flow>) -> Result<FlowView, ApiError> {
    let st = state.clone();
    let f = flow.clone();
    run_step(state, flow, async move {
        let limits = st.options().apple_limits;
        let mut inner = f.inner.lock().await;
        if inner.state != FlowState::CodeRequired {
            return Err(ApiError::new(StatusCode::CONFLICT, "link.wrong_step"));
        }
        if inner.resends >= limits.resends {
            return Err(fail(
                &mut inner,
                ApiError::new(StatusCode::TOO_MANY_REQUESTS, "link.resend_limit")
                    .retry_after(u64::try_from(f.expires_ms() - now_ms()).unwrap_or(1000) / 1000),
                false,
            ));
        }
        if let Some(at) = inner.code_sent_at
            && at.elapsed() < limits.resend_after
        {
            let wait = (limits.resend_after - at.elapsed()).as_secs().max(1);
            return Err(fail(
                &mut inner,
                ApiError::new(StatusCode::TOO_MANY_REQUESTS, "link.resend_too_soon")
                    .retry_after(wait),
                false,
            ));
        }
        inner.resends += 1;
        request_code(&st, &f, &mut inner).await
    })
    .await
}

/// What [`signed_in`] hands over to make the account.
pub struct SignedIn {
    pub apple_id: String,
    pub realm: icv_catalog::Realm,
    pub owner: UserId,
    pub session: SessionState,
    pub password: Option<Zeroizing<String>>,
    pub trusted: bool,
}

/// The signed-in state of a linking flow, for making its account. The
/// flow stays until [`finish_link`] or expiry.
pub async fn signed_in(flow: &Arc<Flow>) -> Result<SignedIn, ApiError> {
    let inner = flow.inner.lock().await;
    let FlowKind::Link { owner } = flow.kind else {
        return Err(ApiError::new(StatusCode::CONFLICT, "link.wrong_step"));
    };
    if inner.state != FlowState::Authenticated {
        return Err(ApiError::new(StatusCode::CONFLICT, "link.wrong_step"));
    }
    let session = inner
        .auth
        .as_ref()
        .map(AuthClient::state)
        .ok_or_else(|| ApiError::internal("the flow lost its client"))?;
    Ok(SignedIn {
        apple_id: inner.apple_id.clone(),
        realm: inner.realm,
        owner,
        session,
        password: inner.store_password.then(|| inner.password.clone()),
        trusted: inner.trusted,
    })
}

/// The account was made: the flow is done and forgets its secrets.
pub async fn finish_link(flow: &Arc<Flow>, account: AccountId) {
    let mut inner = flow.inner.lock().await;
    inner.state = FlowState::Done;
    inner.account = Some(account);
    inner.password = Zeroizing::default();
    inner.auth = None;
    drop(inner);
    flow.settle();
    flow.extend(Duration::from_secs(120));
}

/// Saves the new account's session and password, and marks it signed in.
pub async fn keep_new_account_secrets(
    state: &AppState,
    account: AccountId,
    actor: UserId,
    s: &SignedIn,
) -> Result<(), ApiError> {
    save_signed_in(
        state,
        account,
        actor,
        Some(s.session.clone()),
        s.password.clone(),
        s.trusted,
        false,
    )
    .await
}

/// Signing in again without a person: the account's session ended and its
/// password is stored. One sign-in with the stored password and the trust
/// token; it never asks for a code (nobody would be there to type it),
/// never runs again after a refused password, and runs at most once per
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
        || acct.trust_expires_at.is_some_and(|t| t <= now_ms())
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
            let (_, o) = auth_error(&e);
            apple_limits::finish(state, attempt, o).await;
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
    if check_login(&login).is_err() {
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
    let now = now_ms();
    let _ = state
        .db(move |c| {
            c.writer()?
                .record_account_sign_in(&Actor::system(), account, None, now)
        })
        .await;
    state.account_updated(account);
    state.scheduler().sync_now(account);
}

/// Drops expired flows (with their passwords) every few seconds.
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
