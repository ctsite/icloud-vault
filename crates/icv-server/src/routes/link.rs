//! Linking an Apple ID from the website, and signing in to Apple again
//! for an account that needs it. The flow itself is [`crate::link`].
//!
//! * `POST /accounts/link` starts: Apple ID, password, whether to store
//!   it, the realm, and the owner (administrators may link an Apple ID
//!   for anyone; a user links their own, while the instance allows it).
//!   The server signs in and asks Apple for a code on the trusted devices.
//! * `POST /accounts/link/{flow}/code` sends the code; `…/resend` asks for
//!   another; `GET` shows where the flow is; `DELETE` abandons it.
//! * `POST /accounts/link/{flow}/complete` makes the account with its
//!   options, once signed in.
//! * `POST /accounts/{id}/reauth` signs an existing account in again (the
//!   owner, or an administrator for them; the code goes to the owner's
//!   devices); it continues with the same `code` and `resend` steps.

use axum::Json;
use axum::extract::State;
use axum::response::{IntoResponse, Response};
use http::StatusCode;
use icv_catalog::{AccessRole, AccountStatus, NewAccount, Realm, RunCause, UserId};
use icv_engine::{SessionStore, SyncMode};
use serde::Deserialize;
use utoipa::ToSchema;
use zeroize::Zeroizing;

use crate::auth::SignedIn;
use crate::error::{ApiError, ApiResult, Problem};
use crate::extract::{ApiJson, ApiPath, OptionalJson, parse_id};
use crate::link::{self, FlowKind, FlowView};
use crate::routes::accounts::{AccountDetail, SettingsInput, check_settings, detail, load};
use crate::routes::views::{UserSummary, display_name};
use crate::state::AppState;
use crate::util::now_ms;

/// What starts linking an Apple ID.
#[derive(Deserialize, ToSchema)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct LinkStart {
    pub apple_id: String,
    pub password: String,
    /// Keep the password (sealed) so the service can sign in again by
    /// itself while Apple's trust lasts. Default true.
    pub store_password: Option<bool>,
    /// `global` (default) or `china`.
    pub realm: Option<String>,
    /// Whose account it is (administrators only; default: the caller).
    /// The code goes to this person's devices.
    pub owner_id: Option<String>,
}

impl std::fmt::Debug for LinkStart {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LinkStart")
            .field("apple_id", &self.apple_id)
            .field("password", &"<redacted>")
            .finish_non_exhaustive()
    }
}

fn check_apple_id(id: &str) -> ApiResult<String> {
    let t = id.trim();
    if t.is_empty() || t.len() > 320 || t.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err(ApiError::validation("appleId", "value.invalid"));
    }
    Ok(t.to_owned())
}

fn check_password(p: &str) -> ApiResult<()> {
    if p.is_empty() || p.len() > 1024 {
        return Err(ApiError::validation("password", "value.invalid"));
    }
    Ok(())
}

/// Starts linking an Apple ID: signs in to Apple and asks for the code on
/// the owner's trusted devices. Answers the flow (`code_required`, or
/// `authenticated` when no code was needed).
#[utoipa::path(post, path = "/api/v1/accounts/link", tag = "link", request_body = LinkStart,
    responses((status = 201, body = FlowView), (status = 403, body = Problem),
              (status = 409, body = Problem), (status = 422, body = Problem),
              (status = 429, body = Problem), (status = 502, body = Problem)),
    security(("session" = []), ("csrf" = [])))]
pub async fn start_link(
    State(state): State<AppState>,
    SignedIn(s): SignedIn,
    ApiJson(req): ApiJson<LinkStart>,
) -> ApiResult<Response> {
    let apple_id = check_apple_id(&req.apple_id)?;
    check_password(&req.password)?;
    let password = Zeroizing::new(req.password);
    let realm = match req.realm.as_deref() {
        None | Some("global") => Realm::Global,
        Some("china") => Realm::China,
        Some(_) => return Err(ApiError::validation("realm", "value.invalid")),
    };
    let admin = s.user.role.is_admin();
    let owner = match req.owner_id.as_deref() {
        Some(o) => UserId::new(parse_id("ownerId", o)?),
        None => s.user.id,
    };
    if owner != s.user.id && !admin {
        return Err(ApiError::forbidden());
    }
    let key = apple_id.to_lowercase();
    let (allowed, owner_user, taken) = state
        .db(move |c| {
            let r = c.reader()?;
            let allowed: bool = r
                .setting::<bool>(icv_catalog::SETTING_USERS_MAY_LINK)?
                .unwrap_or(true);
            let taken = r
                .accounts()?
                .iter()
                .any(|a| a.apple_id.to_lowercase() == key && a.realm == realm);
            Ok((allowed, r.user(owner)?, taken))
        })
        .await?;
    if !admin && !allowed {
        return Err(ApiError::new(StatusCode::FORBIDDEN, "link.disabled"));
    }
    let owner_user = owner_user
        .filter(|u| !u.disabled)
        .ok_or_else(|| ApiError::validation("ownerId", "value.invalid"))?;
    if taken {
        return Err(ApiError::new(
            StatusCode::CONFLICT,
            "account.apple_id_taken",
        ));
    }
    let (_, view) = link::start(
        &state,
        link::Start {
            user: s.user.id,
            session: s.session.id,
            kind: FlowKind::Link { owner },
            owner: UserSummary::from(&owner_user),
            apple_id,
            realm,
            password: Some(password),
            store_password: req.store_password.unwrap_or(true),
            session_state: None,
        },
    )
    .await?;
    Ok((StatusCode::CREATED, Json(view)).into_response())
}

/// Where a flow is (after a reload, or a step that took long).
#[utoipa::path(get, path = "/api/v1/accounts/link/{flow}", tag = "link",
    params(("flow" = String, Path)),
    responses((status = 200, body = FlowView), (status = 404, body = Problem), (status = 410, body = Problem)),
    security(("session" = [])))]
pub async fn get_flow(
    State(state): State<AppState>,
    SignedIn(s): SignedIn,
    ApiPath(flow): ApiPath<String>,
) -> ApiResult<Json<FlowView>> {
    let f = link::find(&state, &flow, s.session.id)?;
    Ok(Json(link::view(&state, &f).await))
}

/// Abandons a flow; the password it held is forgotten.
#[utoipa::path(delete, path = "/api/v1/accounts/link/{flow}", tag = "link",
    params(("flow" = String, Path)),
    responses((status = 204), (status = 404, body = Problem)),
    security(("session" = []), ("csrf" = [])))]
pub async fn cancel_flow(
    State(state): State<AppState>,
    SignedIn(s): SignedIn,
    ApiPath(flow): ApiPath<String>,
) -> ApiResult<StatusCode> {
    match link::find(&state, &flow, s.session.id) {
        Ok(f) => link::abandon(&state, &f),
        Err(e) if e.code == "link.expired" => {}
        Err(e) => return Err(e),
    }
    Ok(StatusCode::NO_CONTENT)
}

/// The code shown on the trusted devices.
#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct CodeEntry {
    pub code: String,
}

/// Sends the code. Right: the flow is signed in (`authenticated`, or
/// `done` when signing in again). Wrong: `422` on `code` with the tries
/// left; too old or too many wrong: `409`, send a new one.
#[utoipa::path(post, path = "/api/v1/accounts/link/{flow}/code", tag = "link",
    params(("flow" = String, Path)), request_body = CodeEntry,
    responses((status = 200, body = FlowView), (status = 404, body = Problem),
              (status = 409, body = Problem), (status = 410, body = Problem), (status = 422, body = Problem)),
    security(("session" = []), ("csrf" = [])))]
pub async fn submit_code(
    State(state): State<AppState>,
    SignedIn(s): SignedIn,
    ApiPath(flow): ApiPath<String>,
    ApiJson(req): ApiJson<CodeEntry>,
) -> ApiResult<Json<FlowView>> {
    let f = link::find(&state, &flow, s.session.id)?;
    Ok(Json(link::submit_code(&state, &f, &req.code).await?))
}

/// Asks for another code; the previous one stops working. At most a few
/// per flow, not too quickly one after another.
#[utoipa::path(post, path = "/api/v1/accounts/link/{flow}/resend", tag = "link",
    params(("flow" = String, Path)),
    responses((status = 200, body = FlowView), (status = 404, body = Problem),
              (status = 409, body = Problem), (status = 429, body = Problem)),
    security(("session" = []), ("csrf" = [])))]
pub async fn resend_code(
    State(state): State<AppState>,
    SignedIn(s): SignedIn,
    ApiPath(flow): ApiPath<String>,
) -> ApiResult<Json<FlowView>> {
    let f = link::find(&state, &flow, s.session.id)?;
    Ok(Json(link::resend(&state, &f).await?))
}

/// The new account's options.
#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct LinkComplete {
    /// The account's name, e.g. "Meiling's iCloud".
    pub name: String,
    /// Inside one of the allowed backup folders.
    pub backup_folder: String,
    /// Users who may see its photos besides the owner.
    #[serde(default)]
    pub viewers: Vec<String>,
    /// What to do now: `sync` (default), `dry_run`, or `none`.
    pub start: Option<String>,
    #[serde(flatten)]
    pub settings: SettingsInput,
}

/// Makes the account of a signed-in flow: its settings, sealed session
/// (and password, when stored), viewers; then starts the first sync (or a
/// dry run).
#[utoipa::path(post, path = "/api/v1/accounts/link/{flow}/complete", tag = "link",
    params(("flow" = String, Path)), request_body = LinkComplete,
    responses((status = 201, body = AccountDetail), (status = 404, body = Problem),
              (status = 409, body = Problem), (status = 422, body = Problem)),
    security(("session" = []), ("csrf" = [])))]
pub async fn complete_link(
    State(state): State<AppState>,
    SignedIn(s): SignedIn,
    ApiPath(flow): ApiPath<String>,
    ApiJson(req): ApiJson<LinkComplete>,
) -> ApiResult<Response> {
    let f = link::find(&state, &flow, s.session.id)?;
    let signed = link::signed_in(&f).await?;
    let name =
        display_name(&req.name).ok_or_else(|| ApiError::validation("name", "name.invalid"))?;
    let start = match req.start.as_deref() {
        None | Some("sync") => Some(SyncMode::Auto),
        Some("dry_run") => Some(SyncMode::DryRun),
        Some("none") => None,
        Some(_) => return Err(ApiError::validation("start", "value.invalid")),
    };
    let roots = crate::routes::vault::roots(&state).await?;
    let folder = crate::backup::check_folder(&req.backup_folder, &roots)
        .map_err(|r| r.on("backupFolder"))?;
    let mut settings = check_settings(&state, req.settings, &serde_json::json!({}), None)?;
    let viewers = req
        .viewers
        .iter()
        .map(|v| parse_id("viewers", v).map(UserId::new))
        .collect::<Result<Vec<_>, _>>()?;
    let actor = s.actor();
    let now = now_ms();
    let template = settings
        .template
        .take()
        .unwrap_or_else(|| icv_engine::DEFAULT_TEMPLATE.to_owned());
    // A first account syncs once a day unless told otherwise.
    let schedule = settings.schedule.take().unwrap_or_else(
        || serde_json::json!({"enabled": true, "every_minutes": 1440, "cron": null, "windows": []}),
    );
    let folder_text = folder.display().to_string();
    let (apple_id, realm, owner) = (signed.apple_id.clone(), signed.realm, signed.owner);
    let store = signed.password.is_some();
    let a2 = actor.clone();
    let created = state
        .db(move |c| {
            let mut w = c.writer()?;
            let id = w.create_account(
                &a2,
                owner,
                &NewAccount {
                    display_name: &name,
                    apple_id: &apple_id,
                    realm,
                    backup_dir: &folder_text,
                    layout_template: &template,
                    schedule,
                    filters: settings
                        .filters
                        .clone()
                        .unwrap_or_else(|| serde_json::json!({})),
                    options: settings
                        .options
                        .clone()
                        .unwrap_or_else(|| serde_json::json!({})),
                    save_password: store,
                },
                now,
            )?;
            if let Some(p) = &settings.policy {
                w.set_vault_policy(&a2, id, p, now)?;
            }
            for v in &viewers {
                if *v != owner {
                    w.grant_access(&a2, id, *v, AccessRole::Viewer, now)?;
                }
            }
            Ok(id)
        })
        .await
        .map_err(|e| {
            if e.code == "conflict" {
                ApiError::validation("backupFolder", "backup.in_use")
            } else {
                e
            }
        })?;
    link::keep_new_account_secrets(&state, created, s.user.id, &signed).await?;
    link::finish_link(&f, created).await;
    state.access_changed();
    state.account_updated(created);
    let owner_name = state
        .db(move |c| c.reader()?.user(owner))
        .await?
        .map(|u| u.display_name)
        .unwrap_or_default();
    crate::notify::first_sync(&state, created, s.user.id, owner_name).await;
    if let Some(mode) = start {
        let _ = state
            .start_sync(created, mode, RunCause::Manual, Some(s.user.id))
            .await;
    }
    let l = load(&state, &s, &created.to_string()).await?;
    Ok((
        StatusCode::CREATED,
        Json(detail(&state, &l, s.user.id).await?),
    )
        .into_response())
}

/// Signing in to Apple again.
#[derive(Default, Deserialize, ToSchema)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct ReauthStart {
    /// The Apple ID password; needed when it is not stored.
    pub password: Option<String>,
    /// Store the password given (sealed). Default: as the account does.
    pub store_password: Option<bool>,
}

impl std::fmt::Debug for ReauthStart {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ReauthStart").finish_non_exhaustive()
    }
}

/// Signs an account in to Apple again: the owner, or an administrator
/// for them (the code goes to the owner's devices). A session that still
/// works is kept without signing in (`done` at once). Otherwise the stored
/// password (or the one given) and the trust token are used; the flow
/// then continues with the code like linking, and ends `done`, the
/// account syncing again.
#[utoipa::path(post, path = "/api/v1/accounts/{id}/reauth", tag = "link",
    params(("id" = String, Path)), request_body(content = Option<ReauthStart>),
    responses((status = 201, body = FlowView), (status = 403, body = Problem),
              (status = 404, body = Problem), (status = 409, body = Problem),
              (status = 422, body = Problem), (status = 429, body = Problem)),
    security(("session" = []), ("csrf" = [])))]
pub async fn start_reauth(
    State(state): State<AppState>,
    SignedIn(s): SignedIn,
    ApiPath(id): ApiPath<String>,
    OptionalJson(req): OptionalJson<ReauthStart>,
) -> ApiResult<Response> {
    let l = load(&state, &s, &id).await?;
    if !l.standing.may_manage() {
        return Err(ApiError::forbidden());
    }
    let req = req.unwrap_or_default();
    let account = l.account.id;
    if let Some(p) = &req.password {
        check_password(p)?;
    }
    let owner = l
        .account
        .owner
        .and_then(|o| l.users.get(&o))
        .map(UserSummary::from)
        .ok_or_else(|| ApiError::new(StatusCode::CONFLICT, "conflict").detail("no owner"))?;
    // A session that still works needs no sign-in at all.
    let store = state.inner.sessions.clone();
    let saved = tokio::task::spawn_blocking(move || store.load(account))
        .await?
        .map_err(ApiError::internal)?;
    if let Some(sess) = saved.clone()
        && l.account.status == AccountStatus::NeedsReauth
        && let Ok(mut auth) = icv_icloud::AuthClient::new(state.realm(l.account.realm), sess)
        && let Ok(Some(login)) = auth.validate().await
        && login.is_trusted()
    {
        let st = auth.state();
        let store = state.inner.sessions.clone();
        tokio::task::spawn_blocking(move || store.save(account, &st))
            .await?
            .map_err(ApiError::internal)?;
        let (actor, now) = (s.actor(), now_ms());
        state
            .db(move |c| {
                c.writer()?
                    .record_account_sign_in(&actor, account, None, now)
            })
            .await?;
        state.account_updated(account);
        state.scheduler().sync_now(account);
        let view = link::done_view(&l.account.apple_id, l.account.realm, owner, account);
        return Ok((StatusCode::OK, Json(view)).into_response());
    }
    let password = match req.password {
        Some(p) => Zeroizing::new(p),
        None => link::stored_password(&state, account)
            .await?
            .ok_or_else(|| ApiError::validation("password", "apple.password_required"))?,
    };
    let mut session = saved.unwrap_or_default();
    session.reset_keeping_trust();
    let (_, view) = link::start(
        &state,
        link::Start {
            user: s.user.id,
            session: s.session.id,
            kind: FlowKind::Reauth { account },
            owner,
            apple_id: l.account.apple_id.clone(),
            realm: l.account.realm,
            password: Some(password),
            store_password: req.store_password.unwrap_or(l.account.save_password),
            session_state: Some(session),
        },
    )
    .await?;
    Ok((StatusCode::CREATED, Json(view)).into_response())
}
