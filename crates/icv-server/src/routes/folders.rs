//! Accounts' folders: where an account keeps what it backs up, its moves
//! (after an upgrade, to a new owner, to a folder a person chose), and the
//! checks of a folder before linking.

use std::path::{Path, PathBuf};

use axum::Json;
use axum::extract::State;
use http::StatusCode;
use icv_catalog::{
    Account, FILES_SUBFOLDER, FolderMove, Folders, MoveCause, MoveState, NewFolderMove,
    PHOTOS_SUBFOLDER, Realm, SHARED_ALBUMS_SUBFOLDER, User, UserId,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use utoipa::{IntoParams, ToSchema};

use crate::auth::{Admin, SignedIn};
use crate::backup;
use crate::error::{ApiError, ApiResult, FieldError, Problem};
use crate::extract::{ApiJson, ApiPath, ApiQuery, parse_id};
use crate::routes::accounts::{AccountDetail, detail, load, load_managed};
use crate::routes::views::UserSummary;
use crate::state::AppState;
use crate::util::rfc3339_opt;

/// Where an account keeps what it backs up.
#[derive(Debug, Clone, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AccountFolderView {
    /// The account folder; null while the account still has the older
    /// layout (it moves after an upgrade).
    pub path: Option<String>,
    /// `account` (photos, files and shared albums in the account folder's
    /// fixed subfolders) or `older` (a photos folder and a files folder of
    /// its own).
    pub layout: String,
    /// A person chose the folder (not `<root>/<owner's user
    /// name>/<Apple ID>`): it stays where it is when the owner changes.
    pub custom: bool,
    pub photos: String,
    /// The files folder (null: the older layout before files were turned
    /// on).
    pub files: Option<String>,
    /// Null with the older layout.
    pub shared_albums: Option<String>,
}

pub(crate) fn folder_view(a: &Account) -> AccountFolderView {
    AccountFolderView {
        path: a.base_dir.clone(),
        layout: if a.base_dir.is_some() {
            "account"
        } else {
            "older"
        }
        .into(),
        custom: a.base_dir.is_some() && a.base_custom,
        photos: a.backup_dir.clone(),
        files: a.files_dir.clone(),
        shared_albums: a
            .base_dir
            .as_ref()
            .map(|b| format!("{b}/{SHARED_ALBUMS_SUBFOLDER}")),
    }
}

/// One line of a move: what moves from where to where.
#[derive(Debug, Clone, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct FolderMoveRow {
    /// `photos`, `files`, or `folder` (the whole account folder).
    pub what: String,
    /// Null: nothing to move (it is made new).
    pub from: Option<String>,
    pub to: String,
    /// The entries of `from` move, not the folder itself (`from/*`): the
    /// old photos folder stays, as the owner's folder or the account
    /// folder.
    pub entries: bool,
}

/// Why a move did not happen, as a code and its arguments (paths).
#[derive(Debug, Clone, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct FolderMoveReason {
    /// `target_exists` (the new folder exists and is not this account's;
    /// `path`), `cross_device` (not on the same volume; `path`), `symlink`
    /// (a symbolic link on the path; `path`), `name_taken` (the old folder
    /// holds an entry with the name the move needs; `name`, `path`),
    /// `source_missing` (the old folder is not there; `path`),
    /// `target_in_use` (another account's folders are there; `path`), `io`
    /// (`path`, `error`), `undo_failed` (stuck: undoing failed too).
    pub code: String,
    #[schema(value_type = Object)]
    pub args: Value,
}

/// A move of an account's folders: the last one, while it is not finished
/// or until a person puts its notice away.
#[derive(Debug, Clone, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct FolderMoveView {
    pub id: String,
    /// `upgrade` (to the account folder after an upgrade), `owner` (to the
    /// new owner's folder), `choose` (to a folder a person chose),
    /// `restore` (back to the older layout).
    pub cause: String,
    /// `waiting` (the account syncs as before), `moving` (it does not sync;
    /// it may wait for a sync to end first), `done`, `failed` (nothing
    /// changed; it syncs as before), `stuck` (undoing failed: it does not
    /// sync until a person looks).
    pub state: String,
    /// Waiting: not before this time (and only once an upgrade can no
    /// longer be rolled back: see `waitsForUpgrade`).
    pub not_before: Option<String>,
    /// Waiting: an upgrade could still be rolled back, or one is under way.
    pub waits_for_upgrade: bool,
    pub started_at: Option<String>,
    pub finished_at: Option<String>,
    /// Done: how long it took.
    pub duration_ms: Option<i64>,
    pub rows: Vec<FolderMoveRow>,
    /// In place: the old photos folder that stays, as the owner's folder
    /// (or the account folder).
    pub stays: Option<String>,
    /// The new account folder; null when moving back to the older layout.
    pub to: Option<String>,
    pub reason: Option<FolderMoveReason>,
    /// An owner change: the owners before and after.
    pub owner_before: Option<UserSummary>,
    pub owner_after: Option<UserSummary>,
}

fn rows_of(m: &FolderMove) -> (Vec<FolderMoveRow>, Option<String>) {
    match (&m.from.base, &m.to.base) {
        (Some(a), Some(b)) => (
            vec![FolderMoveRow {
                what: "folder".into(),
                from: Some(a.clone()),
                to: b.clone(),
                entries: false,
            }],
            None,
        ),
        _ => {
            let in_place =
                m.to.base
                    .as_deref()
                    .is_some_and(|b| Path::new(b).starts_with(&m.from.photos));
            let mut rows = vec![FolderMoveRow {
                what: "photos".into(),
                from: Some(m.from.photos.clone()),
                to: m.to.photos.clone(),
                entries: in_place,
            }];
            if let Some(to) = &m.to.files {
                rows.push(FolderMoveRow {
                    what: "files".into(),
                    from: m.from.files.clone(),
                    to: to.clone(),
                    entries: false,
                });
            }
            (rows, in_place.then(|| m.from.photos.clone()))
        }
    }
}

pub(crate) fn move_view(
    state: &AppState,
    m: &FolderMove,
    users: &std::collections::HashMap<UserId, User>,
) -> FolderMoveView {
    let (rows, stays) = rows_of(m);
    let waiting = m.state == MoveState::Waiting;
    let user = |u: Option<UserId>| u.and_then(|u| users.get(&u)).map(UserSummary::from);
    FolderMoveView {
        id: m.id.to_string(),
        cause: m.cause.as_str().into(),
        state: match m.state {
            MoveState::Undoing => "moving",
            s => s.as_str(),
        }
        .into(),
        not_before: waiting.then(|| crate::util::rfc3339(crate::folders::not_before(state, m))),
        waits_for_upgrade: waiting && crate::folders::rollback_possible(state),
        started_at: rfc3339_opt(m.started_at),
        finished_at: rfc3339_opt(m.finished_at),
        duration_ms: (m.state == MoveState::Done)
            .then(|| m.finished_at.zip(m.started_at).map(|(f, s)| f - s))
            .flatten(),
        rows,
        stays,
        to: m.to.base.clone(),
        reason: m
            .reason
            .as_ref()
            .filter(|_| !waiting)
            .map(|c| FolderMoveReason {
                code: c.clone(),
                args: m.reason_args.clone(),
            }),
        owner_before: user(m.owner_before),
        owner_after: user(m.owner_after),
    }
}

/// The move to show for an account: one not finished, or the last
/// finished one until its notice is put away.
pub(crate) fn shown(m: Option<FolderMove>) -> Option<FolderMove> {
    m.filter(|m| m.state.is_open() || m.dismissed_at.is_none())
}

fn folder_moving() -> ApiError {
    ApiError::new(StatusCode::CONFLICT, "account.folder_moving")
}

/// A move the catalog refused: one is open already, or the folder is
/// another account's.
fn move_refused(e: ApiError) -> ApiError {
    if e.code != "conflict" {
        return e;
    }
    if e.detail.as_deref().is_some_and(|d| d.contains("moving")) {
        folder_moving()
    } else {
        ApiError::validation("folder", "folder.in_use")
    }
}

/// Checks a folder an account's folder may be, as the website words it.
pub(crate) fn check_account_folder(
    field: &str,
    path: &str,
    roots: &[PathBuf],
) -> ApiResult<PathBuf> {
    let p = backup::check_folder(path.trim_end_matches('/'), roots).map_err(|r| {
        let code = match r.code {
            "backup.outside_roots" | "backup.no_roots" => "folder.outside_roots",
            "backup.path_invalid" => "folder.name_invalid",
            _ => return r.on(field),
        };
        ApiError::validation(field, code)
    })?;
    // The account folder may be there already, empty.
    match std::fs::symlink_metadata(&p) {
        Ok(m) if m.is_dir() => {
            let empty = std::fs::read_dir(&p)
                .map(|mut d| d.next().is_none())
                .unwrap_or(false);
            if !empty {
                return Err(ApiError::validation(field, "folder.not_empty"));
            }
        }
        Ok(_) => return Err(ApiError::validation(field, "folder.not_empty")),
        Err(_) => {}
    }
    Ok(p)
}

/// Makes an account folder and its fixed subfolders.
pub(crate) fn make_account_folder(base: &Path) -> std::io::Result<()> {
    for sub in [PHOTOS_SUBFOLDER, FILES_SUBFOLDER, SHARED_ALBUMS_SUBFOLDER] {
        std::fs::create_dir_all(base.join(sub))?;
    }
    Ok(())
}

/// Takes back what [`make_account_folder`] made: its subfolders while
/// empty, and the folder itself when it did not exist before and is empty.
pub(crate) fn unmake_account_folder(base: &Path, existed: bool) {
    for sub in [PHOTOS_SUBFOLDER, FILES_SUBFOLDER, SHARED_ALBUMS_SUBFOLDER] {
        let _ = std::fs::remove_dir(base.join(sub));
    }
    if !existed {
        let _ = std::fs::remove_dir(base);
    }
}

/// The default account folder of a new account: in the first backup root,
/// `<root>/<owner's user name>/<Apple ID>` (`-china` after the Apple ID
/// in the China realm when it is linked in the other realm too).
pub(crate) fn link_default(
    roots: &[PathBuf],
    owner: &str,
    apple_id: &str,
    realm: Realm,
    all: &[Account],
) -> Option<PathBuf> {
    let root = roots.first()?;
    let twin = all
        .iter()
        .any(|a| a.realm != realm && a.apple_id.trim().eq_ignore_ascii_case(apple_id.trim()));
    Some(icv_engine::folders::default_account_folder(
        root, owner, apple_id, realm, twin,
    ))
}

/// A folder to check for a new account.
#[derive(Debug, Deserialize, IntoParams)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
#[into_params(parameter_in = Query)]
pub struct LinkFolderQuery {
    /// A verified `link` sign-in of this user.
    pub session: String,
    /// The owner (users: themselves).
    pub owner_id: String,
    /// The folder to check; without it, the default.
    pub folder: Option<String>,
}

/// The account folder of a new account, checked.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct LinkFolderCheck {
    /// The default: `<root>/<owner's user name>/<Apple ID>` in the first
    /// backup root (null: no backup root).
    pub default: Option<String>,
    /// The folder checked (the default when none was given).
    pub path: Option<String>,
    /// Not the default: it stays where it is when the owner changes.
    pub custom: bool,
    /// It is not there yet (it is made when the account is linked).
    pub new: bool,
    /// The fixed subfolders it will hold.
    pub photos: Option<String>,
    pub files: Option<String>,
    pub shared_albums: Option<String>,
    /// Free on its disk.
    pub free_bytes: u64,
    /// Why it cannot be used (as in a 422 answer's `fields`), or null.
    pub error: Option<FieldError>,
}

/// Checks the account folder of a new account (the link flow's folder
/// step): the default for the owner and the Apple ID signed in, or one
/// typed.
#[utoipa::path(get, path = "/api/v1/link/folder", tag = "link", params(LinkFolderQuery),
    responses((status = 200, body = LinkFolderCheck), (status = 403, body = Problem),
              (status = 404, body = Problem), (status = 422, body = Problem)),
    security(("session" = [])))]
pub async fn link_folder(
    State(state): State<AppState>,
    SignedIn(s): SignedIn,
    ApiQuery(q): ApiQuery<LinkFolderQuery>,
) -> ApiResult<Json<LinkFolderCheck>> {
    let f = crate::link::find(&state, &q.session, &s)?;
    let verified = crate::link::verified(&f).await?;
    let owner = parse_id("ownerId", &q.owner_id)
        .ok()
        .map(UserId::new)
        .ok_or_else(|| ApiError::validation("ownerId", "owner.required"))?;
    if owner != s.user.id && !s.user.role.is_admin() {
        return Err(ApiError::forbidden());
    }
    let (user, all) = state
        .db(move |c| {
            let r = c.reader()?;
            Ok((r.user(owner)?, r.accounts()?))
        })
        .await?;
    let user = user
        .filter(|u| !u.disabled)
        .ok_or_else(|| ApiError::validation("ownerId", "owner.required"))?;
    let roots = crate::routes::vault::roots(&state).await?;
    let default = link_default(
        &roots,
        &user.username,
        &verified.apple_id,
        verified.realm,
        &all,
    );
    let wanted = q
        .folder
        .clone()
        .filter(|f| !f.trim().is_empty())
        .or_else(|| default.as_ref().map(|d| d.display().to_string()));
    let mut out = LinkFolderCheck {
        default: default.as_ref().map(|d| d.display().to_string()),
        path: None,
        custom: false,
        new: true,
        photos: None,
        files: None,
        shared_albums: None,
        free_bytes: 0,
        error: None,
    };
    let Some(wanted) = wanted else {
        out.error = Some(field_error(ApiError::validation(
            "folder",
            "folder.outside_roots",
        )));
        return Ok(Json(out));
    };
    let checked = tokio::task::spawn_blocking({
        let roots = roots.clone();
        move || check_account_folder("folder", &wanted, &roots).map(|p| (p.exists(), p))
    })
    .await?;
    match checked {
        Ok((exists, p)) => {
            let text = p.display().to_string();
            let free = state
                .db({
                    let text = text.clone();
                    move |c| c.reader()?.account_folder_free(&text, None)
                })
                .await?;
            if !free {
                out.error = Some(field_error(ApiError::validation("folder", "folder.in_use")));
            }
            out.custom = default.as_deref() != Some(p.as_path());
            out.new = !exists;
            out.photos = Some(format!("{text}/{PHOTOS_SUBFOLDER}"));
            out.files = Some(format!("{text}/{FILES_SUBFOLDER}"));
            out.shared_albums = Some(format!("{text}/{SHARED_ALBUMS_SUBFOLDER}"));
            out.free_bytes = nearest_free(&p);
            out.path = Some(text);
        }
        Err(e) => {
            out.path = q.folder.clone();
            out.error = Some(field_error(e));
        }
    }
    Ok(Json(out))
}

/// Free bytes on the disk of a folder or of its nearest existing parent.
fn nearest_free(p: &Path) -> u64 {
    let mut p = p.to_path_buf();
    loop {
        if p.exists() {
            return backup::free_bytes(&p).unwrap_or(0);
        }
        if !p.pop() {
            return 0;
        }
    }
}

fn field_error(e: ApiError) -> FieldError {
    match e.fields.into_values().next() {
        Some(f) => f,
        None => FieldError {
            code: e.code.to_owned(),
            message: e.message.message,
            args: e.message.args,
        },
    }
}

/// Moves the account's folders again after a move failed: to the same
/// folder, or, for a default place, to the default for the owner now.
/// Administrators or the owner.
#[utoipa::path(post, path = "/api/v1/accounts/{id}/folder/retry", tag = "accounts",
    params(("id" = String, Path)),
    responses((status = 200, body = AccountDetail), (status = 403, body = Problem),
              (status = 404, body = Problem), (status = 409, body = Problem)),
    security(("session" = []), ("csrf" = [])))]
pub async fn retry_folder_move(
    State(state): State<AppState>,
    SignedIn(s): SignedIn,
    ApiPath(id): ApiPath<String>,
) -> ApiResult<Json<AccountDetail>> {
    let l = load_managed(&state, &s, &id).await?;
    let account = l.account.id;
    let last = state
        .db(move |c| c.reader()?.latest_folder_move(account))
        .await?;
    let Some(last) = last.filter(|m| m.state == MoveState::Failed) else {
        return Err(ApiError::new(
            StatusCode::CONFLICT,
            "folder.nothing_to_retry",
        ));
    };
    let mut to = last.to.clone();
    if !last.to_custom
        && last.cause != MoveCause::Restore
        && let Some(owner) = l.account.owner.and_then(|o| l.users.get(&o))
    {
        let roots = crate::routes::vault::roots(&state).await?;
        let all = state.db(|c| c.reader()?.accounts()).await?;
        let d = crate::folders::default_folder(&l.account, &owner.username, &all, &roots);
        to = Folders::of_base(&d.display().to_string());
    }
    let (actor, now) = (s.actor(), state.now_ms());
    let m = NewFolderMove {
        account,
        cause: last.cause,
        to,
        to_custom: last.to_custom,
        plan_seq: last.plan_seq,
        plan_group: last.plan_group,
        not_before: now,
        owner_before: last.owner_before,
        owner_after: last.owner_after,
    };
    state
        .db(move |c| c.writer()?.request_folder_move(&actor, &m, now))
        .await
        .map_err(move_refused)?;
    crate::folders::wake(&state);
    state.account_updated(account);
    let l = load(&state, &s, &id).await?;
    Ok(Json(detail(&state, &l, s.user.id).await?))
}

/// Another account folder.
#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct FolderChoice {
    /// Absolute, strictly inside a backup root, not another account's; may
    /// exist only empty. Made when missing.
    pub folder: String,
}

/// Moves the account's folders to another account folder (the whole
/// folder; an account of the older layout moves into it). Administrators
/// or the owner. Answers at once; the move runs in the background, and the
/// account does not sync meanwhile.
#[utoipa::path(put, path = "/api/v1/accounts/{id}/folder", tag = "accounts",
    params(("id" = String, Path)), request_body = FolderChoice,
    responses((status = 200, body = AccountDetail), (status = 403, body = Problem),
              (status = 404, body = Problem), (status = 409, body = Problem),
              (status = 422, body = Problem)),
    security(("session" = []), ("csrf" = [])))]
pub async fn choose_folder(
    State(state): State<AppState>,
    SignedIn(s): SignedIn,
    ApiPath(id): ApiPath<String>,
    ApiJson(req): ApiJson<FolderChoice>,
) -> ApiResult<Json<AccountDetail>> {
    let l = load_managed(&state, &s, &id).await?;
    let account = l.account.id;
    let roots = crate::routes::vault::roots(&state).await?;
    let same = backup::lexical(req.folder.trim_end_matches('/'))
        .is_ok_and(|p| l.account.base_dir.as_deref().map(Path::new) == Some(p.as_path()));
    if same {
        return Err(ApiError::validation("folder", "folder.unchanged"));
    }
    let p = {
        let (roots, wanted) = (roots.clone(), req.folder.clone());
        tokio::task::spawn_blocking(move || check_account_folder("folder", &wanted, &roots))
            .await??
    };
    let text = p.display().to_string();
    let all = state.db(|c| c.reader()?.accounts()).await?;
    let default = l
        .account
        .owner
        .and_then(|o| l.users.get(&o))
        .map(|o| crate::folders::default_folder(&l.account, &o.username, &all, &roots));
    let (actor, now) = (s.actor(), state.now_ms());
    let m = NewFolderMove {
        account,
        cause: MoveCause::Choose,
        to: Folders::of_base(&text),
        to_custom: default.as_deref() != Some(p.as_path()),
        plan_seq: 0,
        plan_group: icv_engine::folders::GROUP_OTHER,
        not_before: now,
        owner_before: None,
        owner_after: None,
    };
    state
        .db(move |c| {
            let r = c.reader()?;
            if r.latest_folder_move(account)?
                .is_some_and(|m| m.state.is_open())
            {
                return Err(icv_catalog::Error::Conflict("moving".into()));
            }
            c.writer()?.request_folder_move(&actor, &m, now)
        })
        .await
        .map_err(move_refused)?;
    crate::folders::wake(&state);
    state.account_updated(account);
    let l = load(&state, &s, &id).await?;
    Ok(Json(detail(&state, &l, s.user.id).await?))
}

/// Puts the notice of the account's last finished move away (the
/// website's "Got it"). Administrators or the owner.
#[utoipa::path(post, path = "/api/v1/accounts/{id}/folder/dismiss", tag = "accounts",
    params(("id" = String, Path)),
    responses((status = 204), (status = 403, body = Problem), (status = 404, body = Problem)),
    security(("session" = []), ("csrf" = [])))]
pub async fn dismiss_folder_move(
    State(state): State<AppState>,
    SignedIn(s): SignedIn,
    ApiPath(id): ApiPath<String>,
) -> ApiResult<StatusCode> {
    let l = load_managed(&state, &s, &id).await?;
    let (actor, account, now) = (s.actor(), l.account.id, state.now_ms());
    state
        .db(move |c| c.writer()?.dismiss_folder_move(&actor, account, now))
        .await?;
    state.account_updated(account);
    Ok(StatusCode::NO_CONTENT)
}

/// Whom an owner change would give the account to.
#[derive(Debug, Deserialize, IntoParams)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
#[into_params(parameter_in = Query)]
pub struct OwnerPreviewQuery {
    pub user_id: String,
}

/// What an owner change would do to the account's folder.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct OwnerPreview {
    /// The account folder moves to the new owner's folder.
    pub moves: bool,
    /// The account folder was chosen by a person: it stays.
    pub custom: bool,
    /// The account still has the older layout: it moves to the new owner's
    /// folder when its move after the upgrade runs.
    pub older: bool,
    pub from: Option<String>,
    pub to: Option<String>,
}

/// What giving the account to another owner would do to its folder (the
/// owner dialog). Administrators.
#[utoipa::path(get, path = "/api/v1/accounts/{id}/owner/preview", tag = "accounts",
    params(("id" = String, Path), OwnerPreviewQuery),
    responses((status = 200, body = OwnerPreview), (status = 403, body = Problem),
              (status = 404, body = Problem), (status = 422, body = Problem)),
    security(("session" = [])))]
pub async fn owner_preview(
    State(state): State<AppState>,
    Admin(s): Admin,
    ApiPath(id): ApiPath<String>,
    ApiQuery(q): ApiQuery<OwnerPreviewQuery>,
) -> ApiResult<Json<OwnerPreview>> {
    let l = load(&state, &s, &id).await?;
    let user = parse_id("userId", &q.user_id)
        .ok()
        .map(UserId::new)
        .and_then(|u| l.users.get(&u))
        .filter(|u| !u.disabled)
        .ok_or_else(|| ApiError::validation("userId", "owner.required"))?;
    let roots = crate::routes::vault::roots(&state).await?;
    let all = state.db(|c| c.reader()?.accounts()).await?;
    let a = &l.account;
    let to = crate::folders::default_folder(a, &user.username, &all, &roots)
        .display()
        .to_string();
    // A planned move to a folder a person chose goes there all the same.
    let chosen = l
        .folder_move
        .as_ref()
        .is_some_and(|m| m.state == MoveState::Waiting && m.to_custom);
    let custom = chosen || (a.base_dir.is_some() && a.base_custom);
    let older = a.base_dir.is_none();
    let moves = !custom && a.base_dir.as_deref() != Some(to.as_str());
    Ok(Json(OwnerPreview {
        moves,
        custom,
        older,
        from: a.base_dir.clone().or_else(|| Some(a.backup_dir.clone())),
        to: (!custom).then_some(to),
    }))
}
