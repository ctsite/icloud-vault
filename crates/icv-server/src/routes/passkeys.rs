//! Passkeys: signing in without a user name, the challenge for confirming
//! it's you, managing one's own passkeys, and the administrators' view.
//! See [`crate::passkeys`] and [`crate::webauthn`].

use axum::Json;
use axum::extract::State;
use axum::response::{IntoResponse, Response};
use http::{HeaderMap, StatusCode};
use icv_catalog::{AddRefused, AuditEntry, NewPasskey, UserId};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use utoipa::ToSchema;

use crate::auth::{self, Admin, AnyUser, Auth, MaybeAuth, SessionAuth, SignedIn};
use crate::error::{ApiError, ApiResult, Problem};
use crate::extract::{ApiJson, ApiPath, OptionalJson, parse_id};
use crate::limit::ip_key;
use crate::passkeys::{
    self, Confirmation, MAX_PER_USER, PasskeyView, Purpose, challenge_expired, failure_name,
    not_registered,
};
use crate::routes::session::{SessionView, answer_with_session, audit, start_session};
use crate::routes::views::Count;
use crate::state::AppState;
use crate::webauthn::{self, AssertionResponse, Failure, RegistrationResponse};

const TIMEOUT_MS: u64 = passkeys::CHALLENGE_LIFETIME.as_millis() as u64;

/// Options for `navigator.credentials.get()` (WebAuthn Level 3
/// `PublicKeyCredentialRequestOptionsJSON`).
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PasskeyRequestOptions {
    /// 32 random bytes, base64url.
    pub challenge: String,
    pub rp_id: String,
    /// Milliseconds.
    pub timeout: u64,
    /// Always `required`.
    pub user_verification: String,
    /// The user's passkeys for this host (confirmation only; signing in
    /// leaves it out, so the browser offers every passkey it has here).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub allow_credentials: Option<Vec<CredentialDescriptor>>,
}

/// A passkey named in options.
#[derive(Debug, Serialize, ToSchema)]
pub struct CredentialDescriptor {
    /// `public-key`.
    #[serde(rename = "type")]
    pub kind: String,
    /// The credential id, base64url.
    pub id: String,
    pub transports: Vec<String>,
}

/// Options for `navigator.credentials.create()` (WebAuthn Level 3
/// `PublicKeyCredentialCreationOptionsJSON`).
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PasskeyCreationOptions {
    pub rp: RpEntity,
    pub user: UserEntity,
    /// 32 random bytes, base64url.
    pub challenge: String,
    /// ES256 (-7), EdDSA (-8) and RS256 (-257), in that order.
    pub pub_key_cred_params: Vec<CredentialParameter>,
    /// Milliseconds.
    pub timeout: u64,
    /// The user's passkeys for this host, so a device that has one says so.
    pub exclude_credentials: Vec<CredentialDescriptor>,
    pub authenticator_selection: AuthenticatorSelection,
    /// Always `none`.
    pub attestation: String,
    #[schema(value_type = Object)]
    pub extensions: Value,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct RpEntity {
    /// The host name.
    pub id: String,
    /// The instance's name.
    pub name: String,
}

#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct UserEntity {
    /// The user handle: 32 random bytes, base64url.
    pub id: String,
    pub name: String,
    pub display_name: String,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct CredentialParameter {
    #[serde(rename = "type")]
    pub kind: String,
    pub alg: i64,
}

#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AuthenticatorSelection {
    /// `required`.
    pub resident_key: String,
    pub require_resident_key: bool,
    /// `required`.
    pub user_verification: String,
}

/// Signing in with a passkey.
#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct PasskeySignIn {
    pub credential: AssertionResponse,
}

/// A new passkey.
#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct NewPasskeyRequest {
    /// 1 to 64 characters, such as "Mac (Chrome)".
    pub name: String,
    pub credential: RegistrationResponse,
}

/// A passkey's new name.
#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct PasskeyRename {
    pub name: String,
}

/// Passkeys, newest first.
#[derive(Debug, Serialize, ToSchema)]
pub struct PasskeyList {
    pub items: Vec<PasskeyView>,
}

/// The passkeys on this site.
#[derive(Debug, Serialize, ToSchema)]
pub struct PasskeySummary {
    /// Every user's passkeys.
    pub count: i64,
    /// Users with at least one.
    pub users: i64,
    /// By the host name they were made for, most first.
    pub hosts: Vec<PasskeyHost>,
}

#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PasskeyHost {
    pub rp_id: String,
    pub count: i64,
}

fn descriptor(p: &icv_catalog::Passkey) -> CredentialDescriptor {
    CredentialDescriptor {
        kind: "public-key".into(),
        id: webauthn::b64url(&p.credential_id),
        transports: p.transports.clone(),
    }
}

/// Counts an options request of a signed-in session.
fn options_limit(state: &AppState, s: &SessionAuth) -> ApiResult<()> {
    state
        .limits()
        .passkey_options
        .hit(&format!("session:{}", s.session.id))
        .map(|_| ())
        .map_err(ApiError::rate_limited)
}

async fn passkeys_of(state: &AppState, user: UserId) -> ApiResult<Vec<icv_catalog::Passkey>> {
    state.db(move |c| c.reader()?.passkeys(user)).await
}

/// A challenge for signing in with a passkey, bound to this browser. The
/// options name no passkeys: the browser offers every one it has for this
/// host, so no user name is needed. Counts towards the per-address
/// sign-in limit.
#[utoipa::path(post, path = "/api/v1/session/passkey/options", tag = "session",
    responses(
        (status = 200, body = PasskeyRequestOptions),
        (status = 403, body = Problem, description = "`setup.code_required`, `csrf.invalid`"),
        (status = 409, body = Problem, description = "`passkey.unavailable`: opened by an IP address, or over plain HTTP elsewhere than at localhost"),
        (status = 429, body = Problem, description = "`rate_limited`"),
    ), security(("csrf" = [])))]
pub async fn passkey_sign_in_options(
    State(state): State<AppState>,
    MaybeAuth(auth): MaybeAuth,
) -> ApiResult<Json<PasskeyRequestOptions>> {
    if state.inner.setup.current().is_some() {
        return Err(ApiError::new(StatusCode::FORBIDDEN, "setup.code_required"));
    }
    let meta = auth.meta().clone();
    state
        .limits()
        .sign_in_ip
        .hit(&ip_key(meta.ip))
        .map_err(ApiError::rate_limited)?;
    let rp = passkeys::relying_party(&meta)?;
    let binding = sign_in_binding(&auth)?;
    let c =
        state
            .inner
            .challenges
            .issue(Purpose::SignIn(binding), rp, None, state.clock().instant());
    Ok(Json(PasskeyRequestOptions {
        challenge: webauthn::b64url(&c.bytes),
        rp_id: c.rp.id,
        timeout: TIMEOUT_MS,
        user_verification: "required".into(),
        allow_credentials: None,
    }))
}

/// What a sign-in challenge is bound to: the pre-session, or the session
/// of a browser that is signed in (as someone else, or half-way).
fn sign_in_binding(auth: &Auth) -> ApiResult<Vec<u8>> {
    match auth {
        Auth::Anonymous(a) => a
            .token
            .as_deref()
            .map(|t| auth::session_hash(t))
            .ok_or_else(|| ApiError::new(StatusCode::FORBIDDEN, "csrf.invalid")),
        Auth::Pending(s) | Auth::User(s) => Ok(auth::session_hash(&s.token)),
        // Like a password sign-in, one with an API token's header is
        // answered for itself.
        Auth::Token(t) => Ok(crate::util::sha256_labelled(
            "icloud-vault passkey token",
            &t.token.get().to_be_bytes(),
        )
        .to_vec()),
    }
}

/// Signs in with a passkey (no user name, no second step: user
/// verification is one). The session is replaced as with a password and
/// counts as a recent proof for 15 minutes. A passkey works while the
/// password is locked, and neither a failed nor a successful one changes
/// the password's failure count or lock.
#[utoipa::path(post, path = "/api/v1/session/passkey", tag = "session", request_body = PasskeySignIn,
    responses(
        (status = 200, body = SessionView, description = "Signed in; sets the session cookie"),
        (status = 401, body = Problem, description = "`passkey.not_registered`, `passkey.invalid`"),
        (status = 403, body = Problem, description = "`auth.account_disabled`, `setup.code_required`, `csrf.invalid`"),
        (status = 409, body = Problem, description = "`passkey.challenge_expired`"),
        (status = 429, body = Problem, description = "`rate_limited`"),
    ), security(("csrf" = [])))]
pub async fn passkey_sign_in(
    State(state): State<AppState>,
    MaybeAuth(auth): MaybeAuth,
    headers: HeaderMap,
    ApiJson(req): ApiJson<PasskeySignIn>,
) -> ApiResult<Response> {
    if state.inner.setup.current().is_some() {
        return Err(ApiError::new(StatusCode::FORBIDDEN, "setup.code_required"));
    }
    let meta = auth.meta().clone();
    state
        .limits()
        .sign_in_ip
        .hit(&ip_key(meta.ip))
        .map_err(ApiError::rate_limited)?;
    let binding = sign_in_binding(&auth)?;
    let challenge = state
        .inner
        .challenges
        .take(&Purpose::SignIn(binding), state.clock().instant())
        .ok_or_else(challenge_expired)?;
    let assertion = req.credential;
    let id = webauthn::b64url_decode(&assertion.id).map_err(|_| not_registered())?;
    let rp_id = challenge.rp.id.clone();
    let found = state
        .db(move |c| {
            let r = c.reader()?;
            let Some(p) = r.passkey(&id)?.filter(|p| p.rp_id == rp_id) else {
                return Ok(None);
            };
            Ok(r.user(p.user_id)?.map(|u| (p, u)))
        })
        .await?;
    let Some((stored, user)) = found.filter(|(p, _)| passkeys::handle_matches(&assertion, p))
    else {
        return Err(not_registered());
    };
    let ip = meta.ip.to_string();
    if let Err(f) = passkeys::check_and_record(&state, &stored, &assertion, &challenge).await {
        tracing::info!(
            user = user.id.get(),
            reason = failure_name(f),
            "a passkey sign-in failed"
        );
        audit(
            &state,
            icv_catalog::Actor::system().with_ip(ip),
            AuditEntry::new("auth.passkey_failed")
                .target("user", user.id.get())
                .detail(json!({ "passkey": stored.name, "reason": failure_name(f) })),
        )
        .await;
        return Err(passkeys::invalid(StatusCode::UNAUTHORIZED));
    }
    if user.disabled {
        audit(
            &state,
            icv_catalog::Actor::system().with_ip(ip),
            AuditEntry::new("auth.sign_in_refused")
                .target("user", user.id.get())
                .detail(json!({ "method": "passkey" })),
        )
        .await;
        return Err(ApiError::new(
            StatusCode::FORBIDDEN,
            "auth.account_disabled",
        ));
    }
    // A browser that signs in again leaves its old session.
    let left = crate::routes::session::left_acting(&auth);
    if let Auth::User(s) | Auth::Pending(s) = &auth {
        let old = s.session.id;
        state.inner.challenges.forget_session(old);
        state.db(move |c| c.writer()?.delete_session(old)).await?;
    }
    let token = start_session(&state, user.id, false, &meta, &headers, "passkey", left).await?;
    let (uid, now) = (user.id, state.now_ms());
    state
        .db(move |c| c.writer()?.record_sign_in_time(uid, now))
        .await?;
    audit(
        &state,
        icv_catalog::Actor::user(user.id).with_ip(meta.ip.to_string()),
        AuditEntry::new("auth.sign_in")
            .target("user", user.id.get())
            .detail(json!({ "method": "passkey", "passkey": stored.name })),
    )
    .await;
    answer_with_session(&state, &meta, &token, false, StatusCode::OK).await
}

/// A challenge for confirming it's the signed-in user with a passkey, in
/// place of the password (`{ passkey }` wherever a request takes `{
/// password }` to confirm), naming the user's passkeys for this host.
/// While the super administrator is signed in as someone else, it's their
/// own passkeys.
#[utoipa::path(post, path = "/api/v1/session/elevate/options", tag = "session",
    responses(
        (status = 200, body = PasskeyRequestOptions),
        (status = 409, body = Problem, description = "`passkey.none` (no passkey for this host name), `passkey.unavailable`"),
        (status = 429, body = Problem, description = "`rate_limited` (10 options per session in 5 minutes)"),
    ), security(("session" = []), ("csrf" = [])))]
pub async fn passkey_confirm_options(
    State(state): State<AppState>,
    AnyUser(s): AnyUser,
) -> ApiResult<Json<PasskeyRequestOptions>> {
    let rp = passkeys::relying_party(&s.meta)?;
    let mine: Vec<_> = passkeys_of(&state, s.real().id)
        .await?
        .into_iter()
        .filter(|p| p.rp_id == rp.id)
        .collect();
    if mine.is_empty() {
        return Err(ApiError::new(StatusCode::CONFLICT, "passkey.none"));
    }
    options_limit(&state, &s)?;
    let c = state.inner.challenges.issue(
        Purpose::Confirm(s.session.id, s.session.created_at),
        rp,
        Some(s.real().id),
        state.clock().instant(),
    );
    Ok(Json(PasskeyRequestOptions {
        challenge: webauthn::b64url(&c.bytes),
        rp_id: c.rp.id,
        timeout: TIMEOUT_MS,
        user_verification: "required".into(),
        allow_credentials: Some(mine.iter().map(descriptor).collect()),
    }))
}

/// The own passkeys, newest first.
#[utoipa::path(get, path = "/api/v1/me/passkeys", tag = "me",
    responses((status = 200, body = PasskeyList)),
    extensions(("x-while-impersonating" = json!("unavailable"))),
    security(("session" = [])))]
pub async fn list_my_passkeys(
    State(state): State<AppState>,
    SignedIn(s): SignedIn,
) -> ApiResult<Json<PasskeyList>> {
    let list = passkeys_of(&state, s.user.id).await?;
    Ok(Json(PasskeyList {
        items: list.iter().map(PasskeyView::from).collect(),
    }))
}

/// Options for adding a passkey. Needs a recent proof (a sign-in or a
/// confirmation within 15 minutes), or a `Confirmation` in the body.
#[utoipa::path(post, path = "/api/v1/me/passkeys/options", tag = "me",
    request_body(content = Option<Confirmation>, description = "The password or a passkey, when the sign-in is not recent"),
    responses(
        (status = 200, body = PasskeyCreationOptions),
        (status = 401, body = Problem, description = "`passkey.not_registered`, `passkey.invalid` (a passkey given as proof)"),
        (status = 403, body = Problem, description = "`auth.reauth_required`"),
        (status = 409, body = Problem, description = "`passkey.limit` (args `max`), `passkey.challenge_expired`, `passkey.unavailable`"),
        (status = 422, body = Problem, description = "`fields.password.code = auth.password_incorrect`"),
        (status = 429, body = Problem, description = "`auth.locked`, `rate_limited`"),
    ),
    extensions(("x-while-impersonating" = json!("unavailable"))),
    security(("session" = []), ("csrf" = [])))]
pub async fn passkey_registration_options(
    State(state): State<AppState>,
    SignedIn(s): SignedIn,
    OptionalJson(req): OptionalJson<Confirmation>,
) -> ApiResult<Json<PasskeyCreationOptions>> {
    let rp = passkeys::relying_party(&s.meta)?;
    match req {
        Some(c) => {
            passkeys::confirm(&state, &s, "password", c).await?;
        }
        None if crate::routes::me::recently_proven(&state, &s) => {}
        None => return Err(ApiError::new(StatusCode::FORBIDDEN, "auth.reauth_required")),
    }
    let mine = passkeys_of(&state, s.user.id).await?;
    if mine.len() >= MAX_PER_USER {
        return Err(limit_reached());
    }
    options_limit(&state, &s)?;
    let user = s.user.id;
    let fresh = crate::util::random_bytes::<32>();
    let handle = state
        .db(move |c| c.writer()?.ensure_webauthn_user_handle(user, &fresh))
        .await?;
    let name = crate::routes::settings::instance_name(&state).await?;
    let c = state.inner.challenges.issue(
        Purpose::Register(s.session.id, s.session.created_at),
        rp,
        Some(s.user.id),
        state.clock().instant(),
    );
    Ok(Json(PasskeyCreationOptions {
        exclude_credentials: mine
            .iter()
            .filter(|p| p.rp_id == c.rp.id)
            .map(descriptor)
            .collect(),
        rp: RpEntity {
            id: c.rp.id.clone(),
            name,
        },
        user: UserEntity {
            id: webauthn::b64url(&handle),
            name: s.user.username.clone(),
            display_name: s.user.display_name.clone(),
        },
        challenge: webauthn::b64url(&c.bytes),
        pub_key_cred_params: webauthn::ALGORITHMS
            .iter()
            .map(|&alg| CredentialParameter {
                kind: "public-key".into(),
                alg,
            })
            .collect(),
        timeout: TIMEOUT_MS,
        authenticator_selection: AuthenticatorSelection {
            resident_key: "required".into(),
            require_resident_key: true,
            user_verification: "required".into(),
        },
        attestation: "none".into(),
        extensions: json!({ "credProps": true }),
    }))
}

fn limit_reached() -> ApiError {
    ApiError::new(StatusCode::CONFLICT, "passkey.limit").arg("max", MAX_PER_USER)
}

/// Adds a passkey: the answer to the registration options, checked and
/// stored for this host name.
#[utoipa::path(post, path = "/api/v1/me/passkeys", tag = "me", request_body = NewPasskeyRequest,
    responses(
        (status = 201, body = PasskeyView),
        (status = 409, body = Problem, description = "`passkey.challenge_expired`, `passkey.already_registered`, `passkey.limit` (args `max`)"),
        (status = 422, body = Problem, description = "`passkey.invalid`, `passkey.algorithm`, or `validation.failed` with `fields.name.code = passkey.name_invalid`"),
    ),
    extensions(("x-while-impersonating" = json!("unavailable"))),
    security(("session" = []), ("csrf" = [])))]
pub async fn add_passkey(
    State(state): State<AppState>,
    SignedIn(s): SignedIn,
    ApiJson(req): ApiJson<NewPasskeyRequest>,
) -> ApiResult<Response> {
    let name = passkeys::check_name(&req.name)?;
    let challenge = state
        .inner
        .challenges
        .take(
            &Purpose::Register(s.session.id, s.session.created_at),
            state.clock().instant(),
        )
        .filter(|c| c.user == Some(s.user.id))
        .ok_or_else(challenge_expired)?;
    let made = webauthn::verify_registration(&req.credential, &challenge.rp, &challenge.bytes)
        .map_err(|f| {
            tracing::info!(
                user = s.user.id.get(),
                reason = failure_name(f),
                "a new passkey was refused"
            );
            match f {
                Failure::Algorithm => {
                    ApiError::new(StatusCode::UNPROCESSABLE_ENTITY, "passkey.algorithm")
                }
                _ => passkeys::invalid(StatusCode::UNPROCESSABLE_ENTITY),
            }
        })?;
    let transports: Vec<String> = req
        .credential
        .response
        .transports
        .unwrap_or_default()
        .into_iter()
        .filter(|t| t.len() <= 32 && t.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-'))
        .take(8)
        .collect();
    let (actor, user, now, rp_id) = (s.actor(), s.user.id, state.now_ms(), challenge.rp.id);
    // The person hears of every passkey added to their sign-in, here and
    // on their outside channels: someone with a stolen session could add
    // one to come back later.
    let notice = crate::notify::passkey_added(&s.user.display_name, &name, &rp_id).to_value();
    let stored = state
        .db(move |c| {
            let mut w = c.writer()?;
            let r = w.add_passkey(
                &actor,
                user,
                &NewPasskey {
                    credential_id: &made.credential_id,
                    public_key: &made.public_key,
                    alg: made.alg,
                    sign_count: made.sign_count,
                    transports: &transports,
                    backup_eligible: made.backup_eligible,
                    backed_up: made.backed_up,
                    aaguid: Some(&made.aaguid),
                    rp_id: &rp_id,
                    name: &name,
                },
                MAX_PER_USER,
                now,
            )?;
            if r.is_ok() {
                w.notify_user(user, crate::notify::PASSKEY_ADDED, "warning", &notice, now)?;
            }
            drop(w);
            Ok(match r {
                Ok(()) => Ok(c.reader()?.passkey(&made.credential_id)?),
                Err(e) => Err(e),
            })
        })
        .await?;
    match stored {
        Ok(Some(p)) => Ok((StatusCode::CREATED, Json(PasskeyView::from(&p))).into_response()),
        Ok(None) => Err(ApiError::internal("a stored passkey is gone")),
        Err(AddRefused::AlreadyRegistered) => Err(ApiError::new(
            StatusCode::CONFLICT,
            "passkey.already_registered",
        )),
        Err(AddRefused::Limit) => Err(limit_reached()),
    }
}

fn credential_id(id: &str) -> ApiResult<Vec<u8>> {
    webauthn::b64url_decode(id)
        .ok()
        .filter(|b| !b.is_empty())
        .ok_or_else(ApiError::not_found)
}

/// Renames one of the own passkeys (not audited).
#[utoipa::path(patch, path = "/api/v1/me/passkeys/{id}", tag = "me",
    params(("id" = String, Path, description = "The credential id, base64url")), request_body = PasskeyRename,
    responses(
        (status = 200, body = PasskeyView),
        (status = 404, body = Problem),
        (status = 422, body = Problem, description = "`fields.name.code = passkey.name_invalid`"),
    ),
    extensions(("x-while-impersonating" = json!("unavailable"))),
    security(("session" = []), ("csrf" = [])))]
pub async fn rename_passkey(
    State(state): State<AppState>,
    SignedIn(s): SignedIn,
    ApiPath(id): ApiPath<String>,
    ApiJson(req): ApiJson<PasskeyRename>,
) -> ApiResult<Json<PasskeyView>> {
    let id = credential_id(&id)?;
    let user = s.user.id;
    let lookup = id.clone();
    let mine = state
        .db(move |c| c.reader()?.passkey(&lookup))
        .await?
        .is_some_and(|p| p.user_id == user);
    if !mine {
        return Err(ApiError::not_found());
    }
    let name = passkeys::check_name(&req.name)?;
    let p = state
        .db(move |c| {
            if !c.writer()?.rename_passkey(user, &id, &name)? {
                return Ok(None);
            }
            c.reader()?.passkey(&id)
        })
        .await?
        .ok_or_else(ApiError::not_found)?;
    Ok(Json(PasskeyView::from(&p)))
}

/// Removes one of the own passkeys. The password always remains, so
/// nothing more is asked.
#[utoipa::path(delete, path = "/api/v1/me/passkeys/{id}", tag = "me",
    params(("id" = String, Path, description = "The credential id, base64url")),
    responses((status = 204), (status = 404, body = Problem)),
    extensions(("x-while-impersonating" = json!("unavailable"))),
    security(("session" = []), ("csrf" = [])))]
pub async fn remove_passkey(
    State(state): State<AppState>,
    SignedIn(s): SignedIn,
    ApiPath(id): ApiPath<String>,
) -> ApiResult<StatusCode> {
    let id = credential_id(&id)?;
    let (actor, user, now) = (s.actor(), s.user.id, state.now_ms());
    let gone = state
        .db(move |c| c.writer()?.remove_own_passkey(&actor, user, &id, now))
        .await?;
    if gone {
        Ok(StatusCode::NO_CONTENT)
    } else {
        Err(ApiError::not_found())
    }
}

async fn known_user(state: &AppState, id: &str) -> ApiResult<icv_catalog::User> {
    let uid = UserId::new(parse_id("id", id).map_err(|_| ApiError::not_found())?);
    state
        .db(move |c| c.reader()?.user(uid))
        .await?
        .ok_or_else(ApiError::not_found)
}

/// A user's passkeys (administrators).
#[utoipa::path(get, path = "/api/v1/users/{id}/passkeys", tag = "users", params(("id" = String, Path)),
    responses((status = 200, body = PasskeyList), (status = 403, body = Problem), (status = 404, body = Problem)),
    extensions(("x-while-impersonating" = json!("unavailable"))),
    security(("session" = [])))]
pub async fn list_user_passkeys(
    State(state): State<AppState>,
    _admin: Admin,
    ApiPath(id): ApiPath<String>,
) -> ApiResult<Json<PasskeyList>> {
    let user = known_user(&state, &id).await?;
    let list = passkeys_of(&state, user.id).await?;
    Ok(Json(PasskeyList {
        items: list.iter().map(PasskeyView::from).collect(),
    }))
}

/// Removes every passkey of a user (one who lost theirs). Nobody but the
/// super administrator removes the super administrator's (on the host:
/// `icloud-vault user remove-passkeys`).
#[utoipa::path(delete, path = "/api/v1/users/{id}/passkeys", tag = "users", params(("id" = String, Path)),
    responses(
        (status = 200, body = Count, description = "How many were removed"),
        (status = 403, body = Problem, description = "`auth.forbidden`, `user.super_admin_protected`"),
        (status = 404, body = Problem),
    ),
    extensions(("x-while-impersonating" = json!("unavailable"))),
    security(("session" = []), ("csrf" = [])))]
pub async fn remove_user_passkeys(
    State(state): State<AppState>,
    Admin(admin): Admin,
    ApiPath(id): ApiPath<String>,
) -> ApiResult<Json<Count>> {
    let user = known_user(&state, &id).await?;
    let sa = state.db(|c| c.reader()?.super_admin()).await?.map(|s| s.id);
    if sa == Some(user.id) && admin.user.id != user.id {
        return Err(ApiError::new(
            StatusCode::FORBIDDEN,
            "user.super_admin_protected",
        ));
    }
    let (actor, now) = (admin.actor(), state.now_ms());
    let count = state
        .db(move |c| c.writer()?.remove_user_passkeys(&actor, user.id, now))
        .await?;
    Ok(Json(Count { count }))
}

/// How many passkeys there are, and for which host names (the network
/// settings warn before the host name changes).
#[utoipa::path(get, path = "/api/v1/settings/passkeys", tag = "settings",
    responses((status = 200, body = PasskeySummary), (status = 403, body = Problem)),
    security(("session" = [])))]
pub async fn passkey_summary(
    State(state): State<AppState>,
    _admin: Admin,
) -> ApiResult<Json<PasskeySummary>> {
    let s = state.db(|c| c.reader()?.passkey_summary()).await?;
    Ok(Json(PasskeySummary {
        count: s.count,
        users: s.users,
        hosts: s
            .hosts
            .into_iter()
            .map(|(rp_id, count)| PasskeyHost { rp_id, count })
            .collect(),
    }))
}
