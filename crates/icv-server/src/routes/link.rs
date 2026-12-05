//! Linking an Apple ID from the website, and signing in to Apple again for
//! an account. The sign-in itself is [`crate::link`].
//!
//! * `GET /link`: what the flow needs first (may this user link, the
//!   folders, the defaults).
//! * `POST /apple/sessions` starts a sign-in for a new Apple ID: the
//!   server signs in and asks Apple for a code on the trusted devices.
//!   `POST /apple/sessions/{id}/verify` sends the code; `…/code` asks for
//!   another; `GET` shows where it is; `DELETE` drops it.
//! * `POST /accounts` makes the account from a verified session.
//! * `POST /accounts/{id}/sign-in` signs an existing account in again (its
//!   owner, or an administrator for them: the code goes to the owner's
//!   devices); it continues with the same `verify` and `code` steps.

use std::path::PathBuf;

use axum::Json;
use axum::extract::State;
use axum::response::{IntoResponse, Response};
use http::StatusCode;
use icv_catalog::{AccessRole, AccountStatus, NewAccount, Realm, RunCause, UserId, VaultMode};
use icv_engine::{SessionStore, SyncMode};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use zeroize::Zeroizing;

use crate::auth::{SessionAuth, SignedIn};
use crate::backup;
use crate::error::{ApiError, ApiResult, Problem};
use crate::extract::{ApiJson, ApiPath, OptionalJson, parse_id};
use crate::link::{self, AppleSessionView, Purpose};
use crate::messages::{self as m, Message};
use crate::routes::accounts::{
    AccountDetail, FiltersView, ScheduleView, VersionsView, WindowView, check_filters,
    check_schedule, detail, is_self, load,
};
use crate::routes::folders;
use crate::routes::views::{UserSummary, display_name};
use crate::state::AppState;

/// A direct subfolder of an allowed root.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct LinkFolder {
    pub path: String,
    pub name: String,
    /// Equals, contains or lies inside an account's backup folder.
    pub in_use: bool,
}

/// A folder backups may go under, with its disk.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct LinkRoot {
    pub path: String,
    pub total_bytes: u64,
    pub free_bytes: u64,
    pub folders: Vec<LinkFolder>,
}

/// A new account's sync mode.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct NewPolicy {
    /// `vault` or `mirror`.
    pub mode: String,
    pub mirror_after_days: i64,
}

/// The settings a new account starts with.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct LinkDefaults {
    pub template: String,
    pub policy: NewPolicy,
    pub schedule: ScheduleView,
    pub versions: VersionsView,
}

/// What the link flow needs before it starts.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct LinkContext {
    pub allowed: bool,
    /// `link.not_allowed` when not.
    #[schema(value_type = Option<Object>)]
    pub reason: Option<serde_json::Value>,
    /// Administrators choose the owner and the viewers.
    pub can_choose_owner: bool,
    /// Administrators: every user. Others: empty.
    pub people: Vec<UserSummary>,
    pub roots: Vec<LinkRoot>,
    pub defaults: LinkDefaults,
}

/// A schedule of once a day, starting between 02:00 and 06:00.
fn default_schedule() -> icv_engine::Schedule {
    icv_engine::Schedule {
        enabled: true,
        every_minutes: Some(1440),
        cron: None,
        windows: vec![icv_engine::Window {
            start: "02:00".into(),
            end: "06:00".into(),
        }],
    }
}

/// The defaults of a new account.
fn defaults() -> LinkDefaults {
    let s = default_schedule();
    LinkDefaults {
        template: icv_engine::DEFAULT_TEMPLATE.to_owned(),
        policy: NewPolicy {
            mode: "vault".into(),
            mirror_after_days: 7,
        },
        schedule: ScheduleView {
            enabled: s.enabled,
            every_minutes: s.every_minutes,
            cron: s.cron,
            windows: s
                .windows
                .into_iter()
                .map(|w| WindowView {
                    start: w.start,
                    end: w.end,
                })
                .collect(),
        },
        versions: VersionsView {
            originals: true,
            edited: true,
            live_videos: true,
            raw_pairs: true,
            renditions: true,
            recently_deleted: true,
        },
    }
}

/// Whether the user may link, as `(allowed, admin)`.
async fn may_link(state: &AppState, s: &SessionAuth) -> ApiResult<(bool, bool)> {
    let admin = s.user.role.is_admin();
    let allowed: bool = state
        .db(|c| {
            Ok(c.reader()?
                .setting::<bool>(icv_catalog::SETTING_USERS_MAY_LINK)?
                .unwrap_or(true))
        })
        .await?;
    Ok((admin || allowed, admin))
}

fn not_allowed() -> ApiError {
    ApiError::new(StatusCode::FORBIDDEN, "link.not_allowed")
}

/// What linking needs before it starts: whether this user may, the
/// folders a backup may go in, the defaults.
#[utoipa::path(get, path = "/api/v1/link", tag = "link",
    responses((status = 200, body = LinkContext), (status = 401, body = Problem)),
    security(("session" = [])))]
pub async fn link_context(
    State(state): State<AppState>,
    SignedIn(s): SignedIn,
) -> ApiResult<Json<LinkContext>> {
    let (allowed, admin) = may_link(&state, &s).await?;
    let (users, accounts) = state
        .db(|c| {
            let r = c.reader()?;
            Ok((r.users()?, r.accounts()?))
        })
        .await?;
    let people = if admin {
        users
            .iter()
            .filter(|u| !u.disabled)
            .map(UserSummary::from)
            .collect()
    } else {
        Vec::new()
    };
    let roots = if allowed {
        crate::routes::vault::roots(&state).await?
    } else {
        Vec::new()
    };
    let dirs: Vec<PathBuf> = accounts
        .iter()
        .map(|a| PathBuf::from(&a.backup_dir))
        .collect();
    let roots = tokio::task::spawn_blocking(move || {
        roots
            .into_iter()
            .map(|r| {
                let (total, free) = backup::disk_bytes(&r).unwrap_or((0, 0));
                let mut folders = Vec::new();
                if let Ok(rd) = std::fs::read_dir(&r) {
                    for e in rd.flatten().take(2000) {
                        let name = e.file_name().to_string_lossy().into_owned();
                        // Real folders only: a link could lead out of the root.
                        if name.starts_with('.') || !e.file_type().is_ok_and(|t| t.is_dir()) {
                            continue;
                        }
                        let p = r.join(&name);
                        let in_use = dirs.iter().any(|d| p.starts_with(d) || d.starts_with(&p));
                        folders.push(LinkFolder {
                            path: p.display().to_string(),
                            name,
                            in_use,
                        });
                    }
                }
                folders.sort_by(|a, b| a.name.cmp(&b.name));
                LinkRoot {
                    path: r.display().to_string(),
                    total_bytes: total,
                    free_bytes: free,
                    folders,
                }
            })
            .collect()
    })
    .await?;
    let reason = (!allowed).then(|| {
        serde_json::json!({
            "code": "link.not_allowed",
            "message": m::LINK_NOT_ALLOWED.text(),
            "args": {},
        })
    });
    Ok(Json(LinkContext {
        allowed,
        reason,
        can_choose_owner: admin,
        people,
        roots,
        defaults: defaults(),
    }))
}

/// Starting a sign-in for a new Apple ID.
#[derive(Deserialize, ToSchema)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct StartLink {
    pub apple_id: String,
    pub password: String,
    /// `global` (default) or `china`.
    pub realm: Option<String>,
    /// Keep the password (sealed) with the account, so the service can
    /// sign in again by itself while Apple's trust lasts. Default true.
    pub keep_password: Option<bool>,
}

impl std::fmt::Debug for StartLink {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("StartLink")
            .field("apple_id", &self.apple_id)
            .finish_non_exhaustive()
    }
}

fn check_apple_id(id: &str) -> ApiResult<String> {
    let t = id.trim();
    if t.is_empty() {
        return Err(ApiError::validation("appleId", "apple_id.required"));
    }
    let digits = t.trim_start_matches('+');
    let phone = !digits.is_empty()
        && digits
            .chars()
            .all(|c| c.is_ascii_digit() || c == ' ' || c == '-')
        && digits.chars().filter(char::is_ascii_digit).count() >= 6;
    let email = t.len() <= 320
        && t.split_once('@').is_some_and(|(a, b)| {
            !a.is_empty() && b.contains('.') && !b.starts_with('.') && !b.ends_with('.')
        })
        && !t.chars().any(|c| c.is_whitespace() || c.is_control());
    if !(email || phone) {
        return Err(ApiError::validation("appleId", "apple_id.invalid"));
    }
    Ok(t.to_owned())
}

fn check_password(p: &str) -> ApiResult<()> {
    if p.is_empty() {
        return Err(ApiError::validation("password", "apple.password_required"));
    }
    if p.len() > 1024 {
        return Err(ApiError::validation("password", "value.invalid"));
    }
    Ok(())
}

fn parse_realm(r: Option<&str>) -> ApiResult<Realm> {
    match r {
        None | Some("global") => Ok(Realm::Global),
        Some("china") => Ok(Realm::China),
        Some(_) => Err(ApiError::validation("realm", "value.invalid")),
    }
}

/// `409 apple.already_linked` when the Apple ID is linked already (naming
/// the account when the user may see it).
async fn not_linked_yet(
    state: &AppState,
    s: &SessionAuth,
    apple_id: &str,
    realm: Realm,
) -> ApiResult<()> {
    let key = apple_id.to_lowercase();
    let me = s.user.id;
    let found = state
        .db(move |c| {
            let r = c.reader()?;
            let Some(a) = r
                .accounts()?
                .into_iter()
                .find(|a| a.apple_id.to_lowercase() == key && a.realm == realm)
            else {
                return Ok(None);
            };
            let sees = r.account_grants(a.id)?.iter().any(|g| g.user == me)
                || r.user(me)?.is_some_and(|u| u.role.is_admin());
            Ok(Some((a.display_name, sees)))
        })
        .await?;
    match found {
        None => Ok(()),
        Some((name, true)) => Err(ApiError::new(StatusCode::CONFLICT, "apple.already_linked")
            .with_message(Message::new(m::APPLE_ALREADY_LINKED).arg("account", name))),
        Some((_, false)) => Err(ApiError::new(StatusCode::CONFLICT, "apple.already_linked")),
    }
}

/// Starts signing in to Apple for a new Apple ID: SRP, then a code on the
/// trusted devices (`code_sent`).
#[utoipa::path(post, path = "/api/v1/apple/sessions", tag = "link", request_body = StartLink,
    responses((status = 201, body = AppleSessionView), (status = 403, body = Problem),
              (status = 409, body = Problem), (status = 422, body = Problem),
              (status = 429, body = Problem), (status = 502, body = Problem)),
    security(("session" = []), ("csrf" = [])))]
pub async fn start_apple_session(
    State(state): State<AppState>,
    SignedIn(s): SignedIn,
    ApiJson(req): ApiJson<StartLink>,
) -> ApiResult<Response> {
    let (allowed, _) = may_link(&state, &s).await?;
    if !allowed {
        return Err(not_allowed());
    }
    let apple_id = check_apple_id(&req.apple_id)?;
    check_password(&req.password)?;
    let realm = parse_realm(req.realm.as_deref())?;
    not_linked_yet(&state, &s, &apple_id, realm).await?;
    let view = link::start(
        &state,
        link::Start {
            user: s.user.id,
            web_session: s.session.id,
            acting: s.acting.as_ref().map(|a| (a.by.id, a.since)),
            purpose: Purpose::Link,
            apple_id,
            realm,
            password: Zeroizing::new(req.password),
            typed: true,
            keep_password: req.keep_password.unwrap_or(true),
            session_state: None,
        },
    )
    .await?;
    Ok((StatusCode::CREATED, Json(view)).into_response())
}

/// Where a sign-in is.
#[utoipa::path(get, path = "/api/v1/apple/sessions/{id}", tag = "link",
    params(("id" = String, Path)),
    responses((status = 200, body = AppleSessionView), (status = 410, body = Problem)),
    security(("session" = [])))]
pub async fn get_apple_session(
    State(state): State<AppState>,
    SignedIn(s): SignedIn,
    ApiPath(id): ApiPath<String>,
) -> ApiResult<Json<AppleSessionView>> {
    let f = link::find(&state, &id, &s)?;
    Ok(Json(link::view(&state, &f).await))
}

/// Drops a sign-in (and the password it held); also when it is gone.
#[utoipa::path(delete, path = "/api/v1/apple/sessions/{id}", tag = "link",
    params(("id" = String, Path)),
    responses((status = 204)),
    security(("session" = []), ("csrf" = [])))]
pub async fn drop_apple_session(
    State(state): State<AppState>,
    SignedIn(s): SignedIn,
    ApiPath(id): ApiPath<String>,
) -> ApiResult<StatusCode> {
    if link::find(&state, &id, &s).is_ok() {
        link::abandon(&state, &id);
    }
    Ok(StatusCode::NO_CONTENT)
}

/// The code shown on the trusted devices.
#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct CodeEntry {
    pub code: String,
}

/// Sends the code. Right: `verified` (signing in again: the account is
/// renewed and the sign-in ends). Wrong or expired: `422` on `code`; the
/// fifth wrong one ends the sign-in (`409 apple.too_many_codes`).
#[utoipa::path(post, path = "/api/v1/apple/sessions/{id}/verify", tag = "link",
    params(("id" = String, Path)), request_body = CodeEntry,
    responses((status = 200, body = AppleSessionView), (status = 409, body = Problem),
              (status = 410, body = Problem), (status = 422, body = Problem), (status = 502, body = Problem)),
    security(("session" = []), ("csrf" = [])))]
pub async fn verify_code(
    State(state): State<AppState>,
    SignedIn(s): SignedIn,
    ApiPath(id): ApiPath<String>,
    ApiJson(req): ApiJson<CodeEntry>,
) -> ApiResult<Json<AppleSessionView>> {
    let f = link::find(&state, &id, &s)?;
    Ok(Json(link::submit_code(&state, &f, &req.code).await?))
}

/// Asks the trusted devices for another code; the one before stops
/// working. Not sooner than 30 seconds after the last.
#[utoipa::path(post, path = "/api/v1/apple/sessions/{id}/code", tag = "link",
    params(("id" = String, Path)),
    responses((status = 200, body = AppleSessionView), (status = 410, body = Problem),
              (status = 429, body = Problem)),
    security(("session" = []), ("csrf" = [])))]
pub async fn another_code(
    State(state): State<AppState>,
    SignedIn(s): SignedIn,
    ApiPath(id): ApiPath<String>,
) -> ApiResult<Json<AppleSessionView>> {
    let f = link::find(&state, &id, &s)?;
    Ok(Json(link::resend(&state, &f).await?))
}

/// A new account from a verified sign-in.
#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct NewAccountRequest {
    /// A verified `link` sign-in of this user.
    pub session: String,
    pub name: String,
    /// Users: themselves.
    pub owner_id: String,
    #[serde(default)]
    pub viewer_ids: Vec<String>,
    /// The account folder: absolute, strictly inside a backup root, not
    /// overlapping another account's folders; it may exist only empty.
    /// Made when missing, with its `photos`, `files` and `shared-albums`
    /// subfolders. Without it: the default (`GET /api/v1/link/folder`).
    pub account_folder: Option<String>,
    /// Replaced by `accountFolder`; refused (`folder.field_replaced`).
    pub backup_folder: Option<String>,
    pub template: Option<String>,
    pub policy: Option<NewPolicy>,
    pub schedule: Option<ScheduleView>,
    pub versions: Option<VersionsView>,
    pub filters: Option<FiltersView>,
    /// `sync` (default) or `dry_run`; `none` (addition): no run now.
    pub first_run: Option<String>,
    /// Sync the account's shared albums (addition; default on).
    pub shared_albums: Option<bool>,
}

/// Makes the account of a verified sign-in: owner and viewers, settings,
/// the sealed session (and password, when kept), the trust; then starts
/// its first sync or a dry run.
#[utoipa::path(post, path = "/api/v1/accounts", tag = "link", request_body = NewAccountRequest,
    responses((status = 201, body = AccountDetail), (status = 403, body = Problem),
              (status = 409, body = Problem), (status = 410, body = Problem), (status = 422, body = Problem)),
    security(("session" = []), ("csrf" = [])))]
pub async fn create_account(
    State(state): State<AppState>,
    SignedIn(s): SignedIn,
    ApiJson(req): ApiJson<NewAccountRequest>,
) -> ApiResult<Response> {
    let (allowed, admin) = may_link(&state, &s).await?;
    if !allowed {
        return Err(not_allowed());
    }
    let f = link::find(&state, &req.session, &s)?;
    let verified = link::verified(&f).await?;
    let mut err = ApiError::new(StatusCode::UNPROCESSABLE_ENTITY, "validation.failed");
    let name = display_name(&req.name);
    if name.is_none() {
        err = err.field("name", "account.name_required");
    }
    let owner_user = match parse_id("ownerId", &req.owner_id).map(UserId::new) {
        Ok(o) => state
            .db(move |c| c.reader()?.user(o))
            .await?
            .filter(|u| !u.disabled),
        Err(_) => None,
    };
    if owner_user.is_none() {
        err = err.field("ownerId", "owner.required");
    }
    if let Some(o) = &owner_user
        && o.id != s.user.id
        && !admin
    {
        return Err(ApiError::forbidden());
    }
    if req.backup_folder.is_some() {
        err = err.field("backupFolder", "folder.field_replaced");
    }
    let roots = crate::routes::vault::roots(&state).await?;
    let default = owner_user.as_ref().and_then(|o| {
        folders::link_default(&roots, &o.username, &verified.apple_id, verified.realm)
    });
    let wanted = req
        .account_folder
        .clone()
        .filter(|f| !f.trim().is_empty())
        .or_else(|| default.as_ref().map(|d| d.display().to_string()));
    let folder = match wanted.map(|w| folders::check_account_folder("accountFolder", &w, &roots)) {
        Some(Ok(p)) => Some(p),
        Some(Err(e)) => {
            err.fields.extend(e.fields);
            None
        }
        None => {
            err = err.field("accountFolder", "folder.outside_roots");
            None
        }
    };
    // Not another account's (checked again as the account is made).
    if let Some(p) = &folder {
        let text = p.display().to_string();
        if !state
            .db(move |c| c.reader()?.account_folder_free(&text, None))
            .await?
        {
            err = err.field("accountFolder", "folder.in_use");
        }
    }
    let template = req
        .template
        .clone()
        .unwrap_or_else(|| icv_engine::DEFAULT_TEMPLATE.to_owned());
    if template.len() > 300 || icv_engine::Template::parse(&template).is_err() {
        err = err.field("template", "template.invalid");
    }
    let schedule = match &req.schedule {
        Some(sch) => check_schedule(sch, &mut err),
        None => serde_json::to_value(default_schedule()).ok(),
    };
    let filters = match &req.filters {
        Some(fl) => check_filters(fl, &mut err),
        None => Some(serde_json::json!({})),
    };
    let policy = req.policy.clone().unwrap_or(NewPolicy {
        mode: "vault".into(),
        mirror_after_days: 7,
    });
    let mode = VaultMode::parse(&policy.mode).ok();
    if mode.is_none() {
        err = err.field("policy.mode", "value.invalid");
    }
    if !(0..=365).contains(&policy.mirror_after_days) {
        err = err.field("policy.mirrorAfterDays", "policy.days_invalid");
    }
    let first = match req.first_run.as_deref() {
        None | Some("sync") => Some(SyncMode::Auto),
        Some("dry_run") => Some(SyncMode::DryRun),
        // Addition: no run now (the schedule starts the first).
        Some("none") => None,
        Some(_) => {
            err = err.field("firstRun", "value.invalid");
            None
        }
    };
    let viewers = req
        .viewer_ids
        .iter()
        .map(|v| parse_id("viewerIds", v).map(UserId::new))
        .collect::<Result<Vec<_>, _>>()?;
    if !viewers.is_empty() {
        let wanted = viewers.clone();
        let known = state
            .db(move |c| {
                let r = c.reader()?;
                let mut all = true;
                for v in &wanted {
                    all &= r.user(*v)?.is_some_and(|u| !u.disabled);
                }
                Ok(all)
            })
            .await?;
        if !known {
            err = err.field("viewerIds", "value.invalid");
        } else if viewers
            .iter()
            .any(|v| Some(*v) != owner_user.as_ref().map(|o| o.id) && is_self(&s, *v))
        {
            // Nobody adds themself as a viewer of an account they do not own.
            err = err.field("viewerIds", "access.self_grant_forbidden");
        }
    }
    let (Some(name), Some(owner_user), Some(folder), Some(schedule), Some(filters), Some(mode)) =
        (name, owner_user, folder, schedule, filters, mode)
    else {
        return Err(err);
    };
    if !err.fields.is_empty() {
        return Err(err);
    }
    not_linked_yet(&state, &s, &verified.apple_id, verified.realm).await?;
    // The folder first (inside its root, checked above): an account is
    // never left without it.
    let custom = default.as_deref() != Some(folder.as_path());
    let existed = folder.exists();
    let dir = folder.clone();
    tokio::task::spawn_blocking(move || folders::make_account_folder(&dir))
        .await?
        .map_err(|_| ApiError::validation("accountFolder", "backup.unreadable"))?;
    // Taken back when the account is not made, so linking again finds the
    // folder as it was.
    let unmake = {
        let folder = folder.clone();
        move || {
            let folder = folder.clone();
            async move {
                let _ = tokio::task::spawn_blocking(move || {
                    folders::unmake_account_folder(&folder, existed);
                })
                .await;
            }
        }
    };
    let mut options = icv_engine::AccountOptions::default();
    if let Some(v) = &req.versions {
        options.versions = icv_engine::Versions {
            originals: v.originals,
            edited: v.edited,
            live_videos: v.live_videos,
            raw_pairs: v.raw_pairs,
            renditions: v.renditions,
            recently_deleted: v.recently_deleted,
        };
    }
    let options = serde_json::to_value(&options).map_err(ApiError::internal)?;
    let actor = s.actor();
    let now = state.now_ms();
    let folder_text = folder.display().to_string();
    let (apple_id, realm, owner) = (verified.apple_id.clone(), verified.realm, owner_user.id);
    let keep = matches!(verified.password, link::PasswordChoice::Store(_));
    let shared_albums = req.shared_albums;
    let created = state
        .db(move |c| {
            let mut w = c.writer()?;
            let id = w.create_account(
                &actor,
                owner,
                &NewAccount {
                    display_name: &name,
                    apple_id: &apple_id,
                    realm,
                    folder: icv_catalog::AccountFolder::Account {
                        dir: &folder_text,
                        custom,
                    },
                    layout_template: &template,
                    schedule,
                    filters,
                    options,
                    save_password: keep,
                },
                now,
            )?;
            w.set_vault_policy(
                &actor,
                id,
                &icv_catalog::VaultPolicy {
                    mode,
                    mirror_after_days: policy.mirror_after_days,
                    trash_days: icv_catalog::VaultPolicy::default().trash_days,
                },
                now,
            )?;
            for v in &viewers {
                if *v != owner {
                    w.grant_access(&actor, id, *v, AccessRole::Viewer, now)?;
                }
            }
            if shared_albums == Some(false) {
                w.update_account(
                    &actor,
                    id,
                    &icv_catalog::AccountUpdate {
                        shared_albums: Some(false),
                        ..icv_catalog::AccountUpdate::default()
                    },
                    now,
                )?;
            }
            Ok(id)
        })
        .await;
    let created = match created {
        Ok(id) => id,
        Err(e) => {
            unmake().await;
            return Err(if e.code == "conflict" {
                ApiError::validation("accountFolder", "folder.in_use")
            } else {
                e
            });
        }
    };
    if let Err(e) = link::save_signed_in(
        &state,
        created,
        s.actor(),
        Some(verified.session.clone()),
        verified.password.clone(),
        link::SignedIn {
            trusted: verified.trusted,
            with_code: verified.code_verified,
        },
        false,
    )
    .await
    {
        // No account without its session: taken back, so linking again works.
        let now = state.now_ms();
        let _ = state
            .db(move |c| {
                c.writer()?
                    .delete_account(&icv_catalog::Actor::system(), created, now)
            })
            .await;
        unmake().await;
        return Err(e);
    }
    link::finish_link(&state, &f).await;
    state.access_changed();
    state.account_updated(created);
    if first == Some(SyncMode::Auto) {
        crate::notify::first_sync(&state, created, s.user.id, owner_user.display_name.clone())
            .await;
    }
    if let Some(mode) = first {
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
pub struct SignInAgain {
    /// The Apple ID password; without it the stored one is used.
    pub password: Option<String>,
    /// With a password: keep it (default) or stop keeping one.
    pub keep_password: Option<bool>,
}

impl std::fmt::Debug for SignInAgain {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SignInAgain").finish_non_exhaustive()
    }
}

/// Signs an account in to Apple again: the owner, or an administrator for
/// them (the code goes to the owner's devices). A session that still
/// works, or a trust token Apple still accepts, makes it `verified` at
/// once; otherwise it is `code_sent` and continues with `verify`.
#[utoipa::path(post, path = "/api/v1/accounts/{id}/sign-in", tag = "link",
    params(("id" = String, Path)), request_body(content = Option<SignInAgain>),
    responses((status = 201, body = AppleSessionView), (status = 403, body = Problem),
              (status = 404, body = Problem), (status = 409, body = Problem),
              (status = 422, body = Problem), (status = 429, body = Problem), (status = 502, body = Problem)),
    security(("session" = []), ("csrf" = [])))]
pub async fn sign_in_again(
    State(state): State<AppState>,
    SignedIn(s): SignedIn,
    ApiPath(id): ApiPath<String>,
    OptionalJson(req): OptionalJson<SignInAgain>,
) -> ApiResult<Response> {
    let l = load(&state, &s, &id).await?;
    if !l.standing.may_manage() {
        return Err(ApiError::forbidden());
    }
    let req = req.unwrap_or_default();
    let account = l.account.id;
    let typed = req.password.as_deref().is_some_and(|p| !p.is_empty());
    if let Some(p) = req.password.as_deref().filter(|p| !p.is_empty()) {
        check_password(p)?;
    }
    let keep = if typed {
        req.keep_password.unwrap_or(true)
    } else {
        l.account.save_password
    };
    let store = state.inner.sessions.clone();
    let saved = tokio::task::spawn_blocking(move || store.load(account))
        .await?
        .map_err(ApiError::internal)?;
    // A web session that still works needs no sign-in at all.
    if !typed
        && l.account.status == AccountStatus::NeedsReauth
        && let Some(sess) = saved.clone()
        && let Ok(mut auth) = icv_icloud::AuthClient::new(state.realm(l.account.realm), sess)
        && let Ok(Some(login)) = auth.validate().await
        && login.is_trusted()
    {
        link::save_signed_in(
            &state,
            account,
            s.actor(),
            Some(auth.state()),
            link::PasswordChoice::Keep,
            link::SignedIn::default(),
            true,
        )
        .await?;
        let view = link::verified_view(
            &l.account.apple_id,
            l.account.realm,
            account,
            keep,
            state.now_ms(),
        );
        return Ok((StatusCode::CREATED, Json(view)).into_response());
    }
    let password = match req.password.filter(|p| !p.is_empty()) {
        Some(p) => Zeroizing::new(p),
        None => link::stored_password(&state, account)
            .await?
            .ok_or_else(|| ApiError::validation("password", "apple.password_required"))?,
    };
    let mut session = saved.unwrap_or_default();
    session.reset_keeping_trust();
    let view = link::start(
        &state,
        link::Start {
            user: s.user.id,
            web_session: s.session.id,
            acting: s.acting.as_ref().map(|a| (a.by.id, a.since)),
            purpose: Purpose::SignInAgain { account },
            apple_id: l.account.apple_id.clone(),
            realm: l.account.realm,
            password,
            typed,
            keep_password: keep,
            session_state: Some(session),
        },
    )
    .await?;
    Ok((StatusCode::CREATED, Json(view)).into_response())
}
