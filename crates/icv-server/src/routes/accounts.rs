//! iCloud accounts: the list, one account in full, its settings, who can
//! see it, its syncs (now, pause, resume, cancel, history, failures),
//! held deletions in mirror mode, turning it off and removing it.
//!
//! Who may do what:
//! * see an account (list, detail, history): its owner and viewers, and
//!   the administrators (the super administrator included), who manage
//!   every account without seeing the photos of those not shared with them
//!   (`access: none`; the names of its files and albums are left out for
//!   them);
//!   anyone else gets `404`, as if it did not exist;
//! * manage it (settings, syncs, viewers, turning it off): administrators
//!   and the owner; a viewer gets `403`;
//! * remove it: administrators.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

use axum::Json;
use axum::extract::State;
use axum::response::{IntoResponse, Response};
use http::StatusCode;
use icv_catalog::{
    AccessRole, Account, AccountId, AccountStatus, AccountUpdate, Grant, RunCause, SyncRunId, User,
    UserId, VaultMode, VaultPolicy,
};
use icv_engine::{AccountOptions, SyncMode};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use utoipa::{IntoParams, ToSchema};

use crate::auth::{Admin, SessionAuth, SignedIn};
use crate::error::{ApiError, ApiResult, Problem};
use crate::extract::{ApiJson, ApiPath, ApiQuery, OptionalJson, parse_id};
use crate::messages::{self as m, Message};
use crate::routes::views::{UserSummary, display_name};
use crate::state::AppState;
use crate::sync::{StartRefused, SyncProgress};
use crate::util::{now_ms, rfc3339, rfc3339_opt};

/// A message for people with a code for programs.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct MessageView {
    pub code: String,
    /// English, with `{placeholders}` filled from `args` by the website.
    pub message: String,
    #[schema(value_type = Object)]
    pub args: serde_json::Map<String, Value>,
}

impl MessageView {
    pub fn new(code: &str, msg: Message) -> Self {
        Self {
            code: code.to_owned(),
            message: msg.message,
            args: msg.args,
        }
    }
}

/// When an account syncs.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ScheduleView {
    pub enabled: bool,
    /// Every so many minutes (1440: once a day); null with `cron`.
    pub every_minutes: Option<u32>,
    pub cron: Option<String>,
    /// Local times runs must start within, `HH:MM`; empty: any time.
    pub windows: Vec<WindowView>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct WindowView {
    pub start: String,
    pub end: String,
}

/// Which files of each item the account keeps.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct VersionsView {
    pub originals: bool,
    pub edited: bool,
    pub live_videos: bool,
    pub raw_pairs: bool,
    pub renditions: bool,
    pub recently_deleted: bool,
}

/// What to download (everything is recorded); empty means everything.
#[derive(Debug, Clone, Default, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", default)]
pub struct FiltersView {
    pub albums: Vec<String>,
    /// `YYYY-MM-DD`, inclusive.
    pub from: Option<String>,
    pub to: Option<String>,
    /// `photo`, `video`, `live`.
    pub media: Vec<String>,
    /// Only the most recent so many items.
    pub recent: Option<i64>,
}

/// What iCloud deletions do here.
#[derive(Debug, Clone, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PolicyView {
    /// `vault` (deleted in iCloud, kept here) or `mirror`.
    pub mode: String,
    /// Mirror mode: days after leaving iCloud before the trash.
    pub mirror_after_days: i64,
    pub trash_days: i64,
    /// When mirror mode was turned on; null in vault mode.
    pub mirror_since: Option<String>,
}

/// A sync mode to set.
#[derive(Debug, Clone, Deserialize, ToSchema)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct PolicyInput {
    /// `vault` or `mirror`.
    pub mode: String,
    /// 0 to 365.
    pub mirror_after_days: i64,
    /// Days in the vault's trash before the purge, 1 to 365 (addition;
    /// left out: unchanged).
    pub trash_days: Option<i64>,
}

/// Versions to change; the others stay.
#[derive(Debug, Clone, Default, Deserialize, ToSchema)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct VersionsPatch {
    pub originals: Option<bool>,
    pub edited: Option<bool>,
    pub live_videos: Option<bool>,
    pub raw_pairs: Option<bool>,
    pub renditions: Option<bool>,
    pub recently_deleted: Option<bool>,
}

/// An account in a list.
#[derive(Debug, Clone, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AccountSummary {
    pub id: String,
    pub name: String,
    pub apple_id: String,
    /// Null only for an account added with the command line until the
    /// server gives it to the super administrator (at its next start or
    /// at first-run setup).
    pub owner: Option<UserSummary>,
    pub viewers: Vec<UserSummary>,
    /// `owner`, `viewer`, `all` (the super administrator) or `none` (an
    /// administrator who manages it without seeing its photos).
    pub access: String,
    /// `new`, `ok`, `syncing`, `needs_reauth`, `error`, `disabled`.
    pub status: String,
    pub status_since: Option<String>,
    /// Why the account needs someone (`needs_reauth`, `error`); null in
    /// any other state.
    pub status_detail: Option<MessageView>,
    /// Apple asked to slow down and the last run stopped: manual syncs wait
    /// until then (`429 sync.too_soon`). Null when one may start.
    pub sync_wait: Option<SyncWaitView>,
    pub item_count: i64,
    pub last_success_at: Option<String>,
    pub next_run_at: Option<String>,
    /// `vault` or `mirror`.
    pub mode: String,
    /// An estimate only (30 days after the last code): Apple does not say
    /// how long its trust lasts, and it is not renewed by itself. Do not
    /// rely on it; `lastVerifiedAt` is what is known.
    pub trust_expires_at: Option<String>,
    /// When the account last went through the code from a trusted device
    /// (linking, or signing in again with a code); null for an account
    /// whose session was imported, until its first code.
    pub last_verified_at: Option<String>,
    pub sync: Option<SyncProgress>,
    pub held_count: Option<i64>,
    /// The backup of iCloud Drive; null for those who do not see the
    /// account's files.
    pub files: Option<AccountFilesView>,
    /// The ids of the viewers who see the files too.
    pub file_viewers: Vec<String>,
    /// A move of the account's folders not finished, or finished and not
    /// yet put away (details in the account's `folderMove`).
    pub folder_move: Option<FolderMoveBrief>,
    /// Its photos and videos in the vault: how recently they were
    /// confirmed and what checks found missing or damaged (figures only;
    /// the shared albums are in the account's `sharedAlbums.health`).
    pub backup_health: crate::routes::backup_health::BackupHealthView,
}

/// A move of an account's folders, in brief.
#[derive(Debug, Clone, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct FolderMoveBrief {
    /// `upgrade`, `owner`, `choose` or `restore`.
    pub cause: String,
    /// `waiting`, `moving`, `done`, `failed` or `stuck`.
    pub state: String,
    /// Why it did not move (`failed`, `stuck`).
    pub reason: Option<String>,
}

/// How long manual syncs of an account wait after a run stopped because
/// Apple asked to slow down.
#[derive(Debug, Clone, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SyncWaitView {
    /// Manual syncs (and retrying failures) are refused until then.
    pub until: String,
    /// Apple said how long; false: it did not, and the service waits its
    /// own time (15 minutes).
    pub from_apple: bool,
}

/// The backup of an account's iCloud Drive, in short.
#[derive(Debug, Clone, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AccountFilesView {
    pub enabled: bool,
    /// `off`, `first_sync`, `ok`, `needs_reauth`, `unavailable`.
    pub state: String,
    pub file_count: i64,
    pub bytes: i64,
    pub only_in_vault_count: i64,
    /// Mirror mode: files waiting for a decision since then (null when none).
    pub held_at: Option<String>,
}

/// Apple's sign-in for the account.
#[derive(Debug, Clone, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SignInView {
    /// `valid` or `expired`.
    pub state: String,
    /// An estimate only (30 days after the last code): Apple does not say
    /// how long its trust lasts, and it is not renewed by itself. Do not
    /// rely on it; `lastVerifiedAt` is what is known.
    pub trust_expires_at: Option<String>,
    /// When the account last went through the code from a trusted device
    /// (linking, or signing in again with a code); null for an account
    /// whose session was imported, until its first code.
    pub last_verified_at: Option<String>,
    pub password_stored: bool,
    /// `global` or `china`.
    pub realm: String,
    pub signed_in_at: Option<String>,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct BackupFolderView {
    pub path: String,
    pub used_bytes: i64,
    /// Free on its disk; 0 (never null) when the disk cannot be read.
    pub free_bytes: u64,
    pub template: String,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct VaultFigures {
    /// Bytes of the photos kept here that are no longer in iCloud.
    pub freed_bytes: i64,
    pub only_in_vault_count: i64,
    pub trash_count: i64,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct FreeSpaceView {
    pub allowed: bool,
    pub reason: Option<MessageView>,
}

/// Mirror mode held a large deletion back until someone decides.
#[derive(Debug, Clone, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct HeldView {
    pub count: i64,
    pub held_at: String,
    /// The usual number of photos leaving iCloud per day (the last 30).
    pub usual_per_day: i64,
    pub notified: Vec<UserSummary>,
}

/// An account in full.
#[derive(Debug, Clone, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AccountDetail {
    #[serde(flatten)]
    pub summary: AccountSummary,
    pub created_at: String,
    pub enabled: bool,
    pub policy: PolicyView,
    pub schedule: ScheduleView,
    pub versions: VersionsView,
    pub filters: FiltersView,
    /// Requests to iCloud at a time for this account (null: the default).
    pub concurrency: Option<u32>,
    pub sign_in: SignInView,
    /// The photos folder (`folder.photos`), its use and template.
    pub backup_folder: BackupFolderView,
    /// Where the account keeps what it backs up.
    pub folder: crate::routes::folders::AccountFolderView,
    /// A move of its folders not finished, or finished and not yet put
    /// away; null otherwise.
    pub folder_move: Option<crate::routes::folders::FolderMoveView>,
    pub vault: VaultFigures,
    pub free_space: FreeSpaceView,
    pub held: Option<HeldView>,
    /// The account's shared albums: the switch, following iCloud's
    /// deletions, figures (no names) and what waits for a person.
    pub shared_albums: SharedAlbumsSettingsView,
    /// Administrators and the owner.
    pub can_manage: bool,
}

/// An account's shared albums in its settings.
#[derive(Debug, Clone, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SharedAlbumsSettingsView {
    /// The switch: the account's shared albums are synced (default on).
    pub enabled: bool,
    /// Their items follow iCloud's deletions to the vault's trash (from
    /// `followSince` on; default off).
    pub follow: bool,
    pub follow_since: Option<String>,
    /// Why they are not synced although the switch is on (code
    /// `shared_albums.needs_account_folder`: the account still has the
    /// older layout). Null otherwise.
    pub blocked: Option<MessageView>,
    /// Albums shared with the account or by it, kept in the vault.
    pub albums: i64,
    pub owned: i64,
    pub subscribed: i64,
    /// Albums no longer shared with the account (their items stay).
    pub not_shared: i64,
    /// Their items in the vault (not in the trash).
    pub items: i64,
    /// Bytes of their files in the account's `shared-albums/` folder.
    pub bytes: i64,
    /// Albums the last run could not sync.
    pub failing: i64,
    /// Albums whose deletions wait for someone to confirm or keep them
    /// (`/shared-albums/{id}/held/confirm`, `…/keep`).
    pub held: Vec<SharedAlbumHeldView>,
    /// The backup health of their files, apart from the account's photos.
    pub health: crate::routes::backup_health::BackupHealthView,
}

/// A shared album whose deletions wait for someone.
#[derive(Debug, Clone, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SharedAlbumHeldView {
    /// The shared album's id.
    pub id: String,
    /// Its name, for those who see the account's photos; null otherwise.
    pub name: Option<String>,
    pub since: String,
    /// Items that would go to the trash.
    pub count: i64,
    /// The whole album is no longer shared with the account.
    pub whole: bool,
}

/// A list of accounts.
#[derive(Debug, Serialize, ToSchema)]
pub struct AccountList {
    pub items: Vec<AccountSummary>,
}

/// How a user stands to an account.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Standing {
    pub grant: Option<AccessRole>,
    pub admin: bool,
    /// A viewer who sees the files too (the owner always does).
    pub files: bool,
}

impl Standing {
    pub fn of(user: &User, grants: &[Grant]) -> Self {
        Self {
            grant: grants.iter().find(|g| g.user == user.id).map(|g| g.role),
            admin: user.role.is_admin(),
            files: grants.iter().any(|g| g.user == user.id && g.files),
        }
    }

    /// Whether the user sees the account's files (the backup of iCloud
    /// Drive): its owner, a viewer with files. Administrators, the super
    /// administrator included, only manage what they do not see.
    pub fn sees_files(self) -> bool {
        self.grant == Some(AccessRole::Owner) || self.files
    }

    /// Whether the user sees the account's photos: its owner and viewers.
    pub fn sees_photos(self) -> bool {
        self.grant.is_some()
    }

    pub fn may_open(self) -> bool {
        self.grant.is_some() || self.admin
    }

    pub fn may_manage(self) -> bool {
        self.admin || self.grant == Some(AccessRole::Owner)
    }

    fn word(self) -> &'static str {
        match self.grant {
            Some(AccessRole::Owner) => "owner",
            Some(AccessRole::Viewer) => "viewer",
            None => "none",
        }
    }
}

/// Whether `user` is the caller: the user the session is, or the super
/// administrator signed in as them. Nobody gives either access.
pub(crate) fn is_self(s: &SessionAuth, user: UserId) -> bool {
    s.user.id == user || s.real().id == user
}

/// Nobody gives themself access to an account, administrators included.
pub(crate) fn self_grant_forbidden() -> ApiError {
    ApiError::new(StatusCode::FORBIDDEN, "access.self_grant_forbidden")
}

/// An account with what is needed to show it.
pub(crate) struct Loaded {
    pub account: Account,
    pub grants: Vec<Grant>,
    pub users: HashMap<UserId, User>,
    pub standing: Standing,
    /// The backup of iCloud Drive: its settings and figures.
    pub files: Option<(icv_catalog::FilesConfig, icv_catalog::DriveFigures)>,
    /// The move of its folders to show (see [`crate::routes::folders::shown`]).
    pub folder_move: Option<icv_catalog::FolderMove>,
}

pub(crate) fn account_id(id: &str) -> Result<AccountId, ApiError> {
    parse_id("id", id)
        .map(AccountId::new)
        .map_err(|_| ApiError::not_found())
}

/// Loads an account the user may open (404 otherwise).
pub(crate) async fn load(state: &AppState, s: &SessionAuth, id: &str) -> ApiResult<Loaded> {
    let id = account_id(id)?;
    let me = s.user.id;
    let found = state
        .db(move |c| {
            // One snapshot: the account's folders and its latest move agree
            // even when the move finishes in between.
            c.reader()?.consistent(|r| {
                let Some(account) = r.account(id)? else {
                    return Ok(None);
                };
                let grants = r.account_grants(id)?;
                let users: HashMap<UserId, User> =
                    r.users()?.into_iter().map(|u| (u.id, u)).collect();
                let files = r.files_config(id)?.map(|f| (f, r.drive_figures(id)));
                let files = match files {
                    Some((f, Ok(d))) => Some((f, d)),
                    Some((_, Err(e))) => return Err(e),
                    None => None,
                };
                let moved = crate::routes::folders::shown(r.latest_folder_move(id)?);
                Ok(Some((account, grants, users, files, moved)))
            })
        })
        .await?;
    let Some((account, grants, users, files, folder_move)) = found else {
        return Err(ApiError::not_found());
    };
    let user = users.get(&me).ok_or_else(ApiError::unauthenticated)?;
    let standing = Standing::of(user, &grants);
    if !standing.may_open() {
        return Err(ApiError::not_found());
    }
    Ok(Loaded {
        account,
        grants,
        users,
        standing,
        files,
        folder_move,
    })
}

/// Loads an account the user may manage (404 if they may not open it,
/// 403 if they only view it).
pub(crate) async fn load_managed(state: &AppState, s: &SessionAuth, id: &str) -> ApiResult<Loaded> {
    let l = load(state, s, id).await?;
    if !l.standing.may_manage() {
        return Err(ApiError::forbidden());
    }
    Ok(l)
}

pub(crate) fn status_word(a: &Account) -> &'static str {
    if !a.enabled {
        return "disabled";
    }
    a.status.as_str()
}

fn summary_of(
    state: &AppState,
    l: &Loaded,
    items: i64,
    next: Option<i64>,
    held: Option<i64>,
    health: &icv_catalog::HealthFigures,
) -> AccountSummary {
    let a = &l.account;
    let now = state.now_ms();
    let owner = a.owner.and_then(|o| l.users.get(&o)).map(UserSummary::from);
    let viewers = l
        .grants
        .iter()
        .filter(|g| g.role == AccessRole::Viewer)
        .filter_map(|g| l.users.get(&g.user))
        .map(UserSummary::from)
        .collect();
    let trust = a
        .trust_expires_at
        .filter(|t| *t > now && a.status != AccountStatus::NeedsReauth);
    let owner_user = a.owner.and_then(|o| l.users.get(&o));
    let sync_wait = throttle_wait(a, now, state.options().apple_limits.after_throttled).map(
        |(until, from_apple)| SyncWaitView {
            until: rfc3339(until),
            from_apple,
        },
    );
    AccountSummary {
        id: a.id.to_string(),
        name: a.display_name.clone(),
        apple_id: a.apple_id.clone(),
        owner,
        viewers,
        access: l.standing.word().into(),
        status: status_word(a).into(),
        status_since: rfc3339_opt(a.status_since),
        status_detail: status_detail(a, owner_user),
        sync_wait,
        item_count: items,
        last_success_at: rfc3339_opt(a.last_success_at),
        next_run_at: next.filter(|_| a.enabled).map(rfc3339),
        mode: a.policy.mode.as_str().into(),
        trust_expires_at: rfc3339_opt(trust),
        last_verified_at: rfc3339_opt(a.last_verified_at),
        sync: state.progress(a.id).map(|p| {
            if l.standing.sees_files() {
                p
            } else {
                crate::sync::without_files(p)
            }
        }),
        held_count: held,
        files: l
            .files
            .as_ref()
            .filter(|_| l.standing.sees_files())
            .map(|(cfg, f)| AccountFilesView {
                enabled: cfg.enabled,
                state: crate::routes::files::drive_state(cfg, a.status).into(),
                file_count: f.files,
                bytes: f.bytes,
                only_in_vault_count: f.only_in_vault,
                held_at: rfc3339_opt(cfg.held_at),
            }),
        file_viewers: l
            .grants
            .iter()
            .filter(|g| g.role == AccessRole::Viewer && g.files)
            .map(|g| g.user.to_string())
            .collect(),
        folder_move: l.folder_move.as_ref().map(|m| FolderMoveBrief {
            cause: m.cause.as_str().into(),
            state: match m.state {
                icv_catalog::MoveState::Undoing => "moving",
                s => s.as_str(),
            }
            .into(),
            reason: m
                .reason
                .clone()
                .filter(|_| !m.state.is_open() || m.state == icv_catalog::MoveState::Stuck),
        }),
        backup_health: crate::routes::backup_health::health_view(state, a, health),
    }
}

/// The schedule as stored, for the website.
fn schedule_view(v: &Value) -> ScheduleView {
    let s: icv_engine::Schedule = serde_json::from_value(if v.is_object() {
        v.clone()
    } else {
        serde_json::json!({})
    })
    .unwrap_or_default();
    ScheduleView {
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
    }
}

fn options_of(v: &Value) -> AccountOptions {
    serde_json::from_value(if v.is_object() {
        v.clone()
    } else {
        serde_json::json!({})
    })
    .unwrap_or_default()
}

fn versions_view(o: &AccountOptions) -> VersionsView {
    let v = o.versions;
    VersionsView {
        originals: v.originals,
        edited: v.edited,
        live_videos: v.live_videos,
        raw_pairs: v.raw_pairs,
        renditions: v.renditions,
        recently_deleted: v.recently_deleted,
    }
}

fn filters_view(v: &Value) -> FiltersView {
    let f: icv_engine::Filters = serde_json::from_value(if v.is_object() {
        v.clone()
    } else {
        serde_json::json!({})
    })
    .unwrap_or_default();
    FiltersView {
        albums: f.albums,
        from: f.from,
        to: f.to,
        media: f.media,
        recent: f.recent.and_then(|n| i64::try_from(n).ok()),
    }
}

/// Why an account is in its state, as a message.
fn status_detail(a: &Account, owner: Option<&User>) -> Option<MessageView> {
    let code = a.status_code.clone().or_else(|| match a.status {
        AccountStatus::NeedsReauth => Some("account.session_expired".into()),
        AccountStatus::Error => Some("sync.failed".into()),
        _ => None,
    })?;
    if !a.enabled || !matches!(a.status, AccountStatus::NeedsReauth | AccountStatus::Error) {
        return None;
    }
    let msg = completed(&code, &a.status_args, a, owner, a.status_since);
    Some(MessageView::new(&code, msg))
}

/// While manual syncs of the account wait after Apple asked to slow down:
/// the end of the wait (ms since the epoch) and whether Apple named it.
/// The wait follows a run that stopped for it (the account in `error` with
/// `sync.throttled`), counted from then: as long as Apple asked, or
/// `fallback` when it gave no time. Scheduled runs do not wait for it.
pub(crate) fn throttle_wait(a: &Account, now: i64, fallback: Duration) -> Option<(i64, bool)> {
    if !a.enabled
        || a.status != AccountStatus::Error
        || a.status_code.as_deref() != Some("sync.throttled")
    {
        return None;
    }
    let since = a.status_since?;
    let asked = a
        .status_args
        .get("retryAfterSeconds")
        .and_then(Value::as_u64);
    let seconds = asked.unwrap_or(fallback.as_secs());
    let until = since.saturating_add(
        i64::try_from(seconds)
            .unwrap_or(i64::MAX)
            .saturating_mul(1000),
    );
    (until > now).then_some((until, asked.is_some()))
}

/// Whether runs started by people wait now (Apple asked to slow down and
/// a run stopped for it): those that only come along with another change
/// (turning the files on, letting held deletions go) are then left to the
/// schedule instead of being refused.
pub(crate) fn manual_runs_wait(state: &AppState, a: &Account) -> bool {
    throttle_wait(
        a,
        state.now_ms(),
        state.options().apple_limits.after_throttled,
    )
    .is_some()
}

/// The message of a code with its stored arguments, and what they leave
/// out filled from the account: its owner's name, when (`expiredAt`, an
/// RFC 3339 time: the stored one, else `at`), the free space of its backup
/// folder. A placeholder nothing fills gets "?".
fn completed(
    code: &str,
    args: &Value,
    a: &Account,
    owner: Option<&User>,
    at: Option<i64>,
) -> Message {
    let mut msg = Message::new(m::of_code(code));
    if let Value::Object(args) = args {
        for (k, v) in args {
            msg = msg.arg(k, v.clone());
        }
    }
    for p in m::of_code(code).placeholders() {
        if msg.args.contains_key(p) && p != "expiredAt" {
            continue;
        }
        let v: Value = match p {
            "owner" => owner.map_or("?".into(), |u| u.display_name.clone()).into(),
            "expiredAt" => {
                let at = msg.args.get("expiredAt").and_then(Value::as_i64).or(at);
                match (at, msg.args.get("expiredAt")) {
                    (Some(t), _) => Value::from(rfc3339(t)),
                    (None, Some(Value::String(s))) => Value::from(s.clone()),
                    (None, _) => Value::from("?"),
                }
            }
            "freeBytes" => crate::backup::free_bytes(Path::new(&a.backup_dir))
                .map_or(Value::from(0), Value::from),
            "failures" => Value::from(1),
            _ => Value::from("?"),
        };
        msg = msg.arg(p, v);
    }
    msg
}

fn free_space_view(l: &Loaded, me: UserId) -> FreeSpaceView {
    let a = &l.account;
    let owner = a
        .owner
        .and_then(|o| l.users.get(&o))
        .map(|u| u.display_name.clone());
    let reason = crate::free_space::refusal(a, me, owner.as_deref())
        .map(|e| MessageView::new(e.code, e.message));
    FreeSpaceView {
        allowed: reason.is_none(),
        reason,
    }
}

/// Builds the full view of an account.
pub(crate) async fn detail(state: &AppState, l: &Loaded, me: UserId) -> ApiResult<AccountDetail> {
    let a = l.account.clone();
    let id = a.id;
    let now = state.now_ms();
    let mirror_before = a.policy.mirror_before(now).unwrap_or(now);
    let sees = l.standing.sees_photos();
    let recent = crate::routes::backup_health::recent_since(state);
    let (figures, only, held, usual, password, shared, shared_names, health) = state
        .db(move |c| {
            let r = c.reader()?;
            let health = r.account_health(id, recent)?;
            let shared = r.shared_albums_figures(id)?;
            let mut names = HashMap::new();
            if sees {
                for row in r.shared_album_rows(id)? {
                    if shared.held.iter().any(|h| h.library == row.library) {
                        names.insert(row.library, row.name);
                    }
                }
            }
            let figures = r.account_figures(id)?;
            let only = r.vault_only_of_account(id)?;
            let held = if a.deletions_held_at.is_some() {
                Some(r.mirror_summary(id, mirror_before)?)
            } else {
                None
            };
            let usual = if held.is_some() {
                let month = r.left_icloud_of_account(id, now - 30 * 86_400_000, 100_000)?;
                i64::try_from(month.len()).unwrap_or(0) / 30
            } else {
                0
            };
            let password = r
                .account_secret(id, crate::link::PASSWORD_SECRET)?
                .is_some();
            Ok((figures, only, held, usual, password, shared, names, health))
        })
        .await?;
    let next = state
        .scheduler()
        .due()
        .await
        .ok()
        .and_then(|d| d.get(&id).copied());
    let a = &l.account;
    let summary = summary_of(
        state,
        l,
        figures.items,
        next,
        held.as_ref().map(|h| h.due),
        &health.photos,
    );
    let options = options_of(&a.options);
    let notified: Vec<UserSummary> = l
        .users
        .values()
        .filter(|u| !u.disabled && (u.role.is_admin() || Some(u.id) == a.owner))
        .map(UserSummary::from)
        .collect();
    Ok(AccountDetail {
        created_at: rfc3339(a.created_at),
        enabled: a.enabled,
        policy: PolicyView {
            mode: a.policy.mode.as_str().into(),
            mirror_after_days: a.policy.mirror_after_days,
            trash_days: a.policy.trash_days,
            mirror_since: rfc3339_opt(
                a.mirror_since
                    .filter(|_| a.policy.mode == VaultMode::Mirror),
            ),
        },
        schedule: schedule_view(&a.schedule),
        versions: versions_view(&options),
        filters: {
            // Album names are the library's: not for those who only manage
            // the account.
            let mut f = filters_view(&a.filters);
            if !l.standing.sees_photos() {
                f.albums.clear();
            }
            f
        },
        concurrency: options.concurrency.and_then(|c| u32::try_from(c).ok()),
        sign_in: SignInView {
            state: if a.status == AccountStatus::NeedsReauth {
                "expired"
            } else {
                "valid"
            }
            .into(),
            trust_expires_at: summary.trust_expires_at.clone(),
            last_verified_at: rfc3339_opt(a.last_verified_at),
            password_stored: a.save_password && password,
            realm: a.realm.as_str().into(),
            signed_in_at: rfc3339_opt(a.signed_in_at),
        },
        backup_folder: BackupFolderView {
            path: a.backup_dir.clone(),
            used_bytes: figures.backup_bytes,
            free_bytes: crate::backup::free_bytes(Path::new(&a.backup_dir)).unwrap_or(0),
            template: a.layout_template.clone(),
        },
        folder: crate::routes::folders::folder_view(a),
        folder_move: l
            .folder_move
            .as_ref()
            .map(|m| crate::routes::folders::move_view(state, m, &l.users)),
        vault: VaultFigures {
            freed_bytes: only.bytes,
            only_in_vault_count: only.items,
            trash_count: figures.trash,
        },
        free_space: free_space_view(l, me),
        held: match (held, a.deletions_held_at) {
            (Some(h), Some(at)) => Some(HeldView {
                count: h.due,
                held_at: rfc3339(at),
                usual_per_day: usual,
                notified,
            }),
            _ => None,
        },
        shared_albums: SharedAlbumsSettingsView {
            enabled: a.shared_albums,
            follow: a.shared_follow,
            follow_since: rfc3339_opt(a.shared_follow_since.filter(|_| a.shared_follow)),
            blocked: (a.shared_albums && a.base_dir.is_none()).then(|| {
                let code = icv_engine::shared::NEEDS_ACCOUNT_FOLDER;
                MessageView::new(code, Message::new(crate::messages::of_code(code)))
            }),
            albums: shared.albums,
            owned: shared.owned,
            subscribed: shared.subscribed,
            not_shared: shared.unshared,
            items: shared.items,
            bytes: shared.bytes,
            failing: shared.failing,
            held: shared
                .held
                .iter()
                .map(|h| SharedAlbumHeldView {
                    id: h.library.to_string(),
                    name: shared_names.get(&h.library).cloned().flatten(),
                    since: rfc3339(h.since),
                    count: h.items,
                    whole: h.whole,
                })
                .collect(),
            health: crate::routes::backup_health::health_view(state, a, &health.shared_albums),
        },
        can_manage: l.standing.may_manage(),
        summary,
    })
}

/// Which accounts to list.
#[derive(Debug, Deserialize, IntoParams)]
#[serde(deny_unknown_fields)]
#[into_params(parameter_in = Query)]
pub struct ListQuery {
    /// `manage`: administrators get every account, also those whose
    /// photos they cannot see.
    pub scope: Option<String>,
}

/// The iCloud accounts the user may see: owned, shared with them, or
/// every one for the super administrator. Administrators pass
/// `?scope=manage` for every account (`access: none` where they cannot
/// see its photos).
#[utoipa::path(get, path = "/api/v1/accounts", tag = "accounts", params(ListQuery),
    responses((status = 200, body = AccountList), (status = 401, body = Problem), (status = 403, body = Problem)),
    security(("session" = [])))]
pub async fn list_accounts(
    State(state): State<AppState>,
    SignedIn(s): SignedIn,
    ApiQuery(q): ApiQuery<ListQuery>,
) -> ApiResult<Json<AccountList>> {
    let manage = match q.scope.as_deref() {
        None | Some("") => false,
        Some("manage") => true,
        Some(_) => return Err(ApiError::validation("scope", "value.invalid")),
    };
    if manage && !s.user.role.is_admin() {
        return Err(ApiError::forbidden());
    }
    let me = s.user.id;
    let now = state.now_ms();
    let recent = crate::routes::backup_health::recent_since(&state);
    let rows = state
        .db(move |c| {
            // One snapshot, as for one account (see `load`).
            c.reader()?.consistent(|r| {
                let users: HashMap<UserId, User> =
                    r.users()?.into_iter().map(|u| (u.id, u)).collect();
                let mut health = r.accounts_health(recent)?;
                let mut out = Vec::new();
                for a in r.accounts()? {
                    let grants = r.account_grants(a.id)?;
                    let figures = r.account_figures(a.id)?;
                    let files = match r.files_config(a.id)? {
                        Some(f) => Some((f, r.drive_figures(a.id)?)),
                        None => None,
                    };
                    let held = if a.deletions_held_at.is_some() {
                        Some(
                            r.mirror_summary(a.id, a.policy.mirror_before(now).unwrap_or(0))?
                                .due,
                        )
                    } else {
                        None
                    };
                    let moved = crate::routes::folders::shown(r.latest_folder_move(a.id)?);
                    let h = health.remove(&a.id).unwrap_or_default();
                    out.push((a, grants, figures.items, held, files, moved, h));
                }
                Ok((out, users))
            })
        })
        .await?;
    let (rows, users) = rows;
    let me_user = users
        .get(&me)
        .cloned()
        .ok_or_else(ApiError::unauthenticated)?;
    let due = state.scheduler().due().await.unwrap_or_default();
    let mut items = Vec::new();
    for (account, grants, count, held, files, folder_move, health) in rows {
        let standing = Standing::of(&me_user, &grants);
        let shown = if manage { true } else { standing.sees_photos() };
        if !shown {
            continue;
        }
        let next = due.get(&account.id).copied();
        let l = Loaded {
            account,
            grants,
            users: users.clone(),
            standing,
            files,
            folder_move,
        };
        items.push(summary_of(&state, &l, count, next, held, &health.photos));
    }
    Ok(Json(AccountList { items }))
}

/// One account in full.
#[utoipa::path(get, path = "/api/v1/accounts/{id}", tag = "accounts",
    params(("id" = String, Path)),
    responses((status = 200, body = AccountDetail), (status = 404, body = Problem)),
    security(("session" = [])))]
pub async fn get_account(
    State(state): State<AppState>,
    SignedIn(s): SignedIn,
    ApiPath(id): ApiPath<String>,
) -> ApiResult<Json<AccountDetail>> {
    let l = load(&state, &s, &id).await?;
    Ok(Json(detail(&state, &l, s.user.id).await?))
}

/// The fewest minutes between scheduled runs (Apple dislikes more), and
/// the most (a week).
pub const MIN_EVERY_MINUTES: u32 = 15;
pub const MAX_EVERY_MINUTES: u32 = 10_080;

fn valid_date(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() == 10
        && b[4] == b'-'
        && b[7] == b'-'
        && s[..4].parse::<u32>().is_ok()
        && s[5..7].parse::<u32>().is_ok_and(|m| (1..=12).contains(&m))
        && s[8..].parse::<u32>().is_ok_and(|d| (1..=31).contains(&d))
}

fn hm(s: &str) -> Option<u32> {
    let (h, m) = s.trim().split_once(':')?;
    let (h, m): (u32, u32) = (h.parse().ok()?, m.parse().ok()?);
    (h < 24 && m < 60 && s.trim().len() == 5).then_some(h * 60 + m)
}

/// Checks a schedule; the problems go into `err` (fields
/// `schedule.everyMinutes`, `schedule.cron`, `schedule.windows`).
pub(crate) fn check_schedule(s: &ScheduleView, err: &mut ApiError) -> Option<Value> {
    let cron = s.cron.clone().filter(|c| !c.trim().is_empty());
    let mut ok = true;
    match &cron {
        Some(c) => {
            if icv_engine::Cron::parse(c).is_err() {
                *err = err.clone().field("schedule.cron", "schedule.cron_invalid");
                ok = false;
            }
        }
        None => {
            if !s
                .every_minutes
                .is_some_and(|n| (MIN_EVERY_MINUTES..=MAX_EVERY_MINUTES).contains(&n))
            {
                *err = err
                    .clone()
                    .field("schedule.everyMinutes", "schedule.interval_invalid");
                ok = false;
            }
        }
    }
    let windows_ok = s.windows.len() <= 8
        && s.windows.iter().all(|w| match (hm(&w.start), hm(&w.end)) {
            (Some(a), Some(b)) => a != b,
            _ => false,
        });
    if !windows_ok {
        *err = err
            .clone()
            .field("schedule.windows", "schedule.window_invalid");
        ok = false;
    }
    if !ok {
        return None;
    }
    let stored = icv_engine::Schedule {
        enabled: s.enabled,
        every_minutes: if cron.is_some() {
            None
        } else {
            s.every_minutes
        },
        cron,
        windows: s
            .windows
            .iter()
            .map(|w| icv_engine::Window {
                start: w.start.trim().to_owned(),
                end: w.end.trim().to_owned(),
            })
            .collect(),
    };
    serde_json::to_value(&stored).ok()
}

/// Checks filters; the problems go into `err` (fields `filters.…`).
pub(crate) fn check_filters(f: &FiltersView, err: &mut ApiError) -> Option<Value> {
    let mut ok = true;
    for (name, v) in [("filters.from", &f.from), ("filters.to", &f.to)] {
        if v.as_deref().is_some_and(|d| !valid_date(d)) {
            *err = err.clone().field(name, "filters.date_invalid");
            ok = false;
        }
    }
    if ok
        && let (Some(a), Some(b)) = (&f.from, &f.to)
        && a > b
    {
        *err = err.clone().field("filters.to", "filters.range_invalid");
        ok = false;
    }
    if f.recent.is_some_and(|n| n < 1) {
        *err = err
            .clone()
            .field("filters.recent", "filters.recent_invalid");
        ok = false;
    }
    if !f
        .media
        .iter()
        .all(|x| matches!(x.as_str(), "photo" | "video" | "live"))
    {
        *err = err.clone().field("filters.media", "filters.media_invalid");
        ok = false;
    }
    if f.albums.len() > 100 || f.albums.iter().any(|a| a.is_empty() || a.len() > 200) {
        *err = err.clone().field("filters.albums", "value.invalid");
        ok = false;
    }
    ok.then(|| {
        serde_json::json!({
            "albums": f.albums, "from": f.from, "to": f.to, "media": f.media,
            "recent": f.recent,
        })
    })
}

/// Changes to an account; missing fields stay.
#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct AccountChange {
    /// 1 to 100 characters.
    pub name: Option<String>,
    /// With cron set, `everyMinutes` is ignored.
    pub schedule: Option<ScheduleView>,
    pub policy: Option<PolicyInput>,
    /// Required when `policy` turns mirror mode on: it then deletes here
    /// what is deleted in iCloud from now on (not what left before).
    pub confirm_mirror: Option<bool>,
    /// Merged into the versions kept.
    pub versions: Option<VersionsPatch>,
    pub filters: Option<FiltersView>,
    /// Turns the account off (a run in progress stops) or on.
    /// Administrators only.
    pub enabled: Option<bool>,
    /// The file layout (addition).
    pub template: Option<String>,
    /// Requests to iCloud at a time, 1 to the service's limit; null for
    /// the default (addition).
    #[serde(default, deserialize_with = "crate::routes::views::double_option")]
    #[schema(value_type = Option<u32>)]
    pub concurrency: Option<Option<u32>>,
    /// `false` forgets the stored Apple ID password (addition). To keep
    /// one, sign in again with it.
    pub save_password: Option<bool>,
    /// The switch for the account's shared albums (addition). Off: they
    /// are no longer synced; what was synced stays.
    pub shared_albums: Option<bool>,
    /// Shared albums follow iCloud's deletions to the vault's trash, from
    /// now on (addition).
    pub shared_albums_follow: Option<bool>,
}

/// Changes an account: its name, schedule, sync mode, versions, filters,
/// its shared albums' switch and whether they follow iCloud's deletions;
/// administrators also turn it off and on. Turning mirror mode on needs
/// `confirmMirror` (`409 account.mirror_unconfirmed`); it applies to
/// photos that leave iCloud from then on.
#[utoipa::path(patch, path = "/api/v1/accounts/{id}", tag = "accounts",
    params(("id" = String, Path)), request_body = AccountChange,
    responses((status = 200, body = AccountDetail), (status = 403, body = Problem),
              (status = 404, body = Problem), (status = 409, body = Problem), (status = 422, body = Problem)),
    security(("session" = []), ("csrf" = [])))]
pub async fn update_account(
    State(state): State<AppState>,
    SignedIn(s): SignedIn,
    ApiPath(id): ApiPath<String>,
    ApiJson(req): ApiJson<AccountChange>,
) -> ApiResult<Json<AccountDetail>> {
    let l = load_managed(&state, &s, &id).await?;
    if req.enabled.is_some() && !l.standing.admin {
        return Err(ApiError::forbidden());
    }
    let account = l.account.id;
    let mut err = ApiError::new(StatusCode::UNPROCESSABLE_ENTITY, "validation.failed");
    let name = match &req.name {
        Some(n) => {
            let v = display_name(n);
            if v.is_none() {
                err = err.field("name", "name.invalid");
            }
            v
        }
        None => None,
    };
    let schedule = req
        .schedule
        .as_ref()
        .and_then(|x| check_schedule(x, &mut err));
    let mut filters = req
        .filters
        .as_ref()
        .and_then(|x| check_filters(x, &mut err));
    // Those who do not see the photos do not see the album names either,
    // so the albums stay as they are when they change the filters.
    if !l.standing.sees_photos()
        && let Some(Value::Object(f)) = &mut filters
    {
        f.insert(
            "albums".into(),
            serde_json::json!(filters_view(&l.account.filters).albums),
        );
    }
    if let Some(t) = &req.template
        && (t.len() > 300 || icv_engine::Template::parse(t).is_err())
    {
        err = err.field("template", "template.invalid");
    }
    let limit = state.engine().config().account_concurrency.max(1);
    let mut options = options_of(&l.account.options);
    if let Some(v) = &req.versions {
        let o = &mut options.versions;
        for (field, value) in [
            (&mut o.originals, v.originals),
            (&mut o.edited, v.edited),
            (&mut o.live_videos, v.live_videos),
            (&mut o.raw_pairs, v.raw_pairs),
            (&mut o.renditions, v.renditions),
            (&mut o.recently_deleted, v.recently_deleted),
        ] {
            if let Some(x) = value {
                *field = x;
            }
        }
    }
    if let Some(c) = req.concurrency {
        match c {
            Some(n) if n == 0 || n as usize > limit => {
                err = err.field_message(
                    "concurrency",
                    "range.invalid",
                    Message::new(m::RANGE_INVALID)
                        .arg("min", 1)
                        .arg("max", limit),
                );
            }
            n => options.concurrency = n.map(|n| n as usize),
        }
    }
    let policy = match &req.policy {
        Some(p) => {
            let mode = VaultMode::parse(&p.mode).ok();
            if mode.is_none() {
                err = err.field("policy.mode", "value.invalid");
            }
            if !(0..=365).contains(&p.mirror_after_days) {
                err = err.field("policy.mirrorAfterDays", "policy.days_invalid");
            }
            if p.trash_days.is_some_and(|d| !(1..=365).contains(&d)) {
                err = err.field_message(
                    "policy.trashDays",
                    "range.invalid",
                    Message::new(m::RANGE_INVALID).arg("min", 1).arg("max", 365),
                );
            }
            mode.map(|mode| VaultPolicy {
                mode,
                mirror_after_days: p.mirror_after_days,
                trash_days: p.trash_days.unwrap_or(l.account.policy.trash_days),
            })
        }
        None => None,
    };
    if req.save_password == Some(true) && !l.account.save_password {
        err = err.field("savePassword", "value.invalid");
    }
    if !err.fields.is_empty() {
        return Err(err);
    }
    if let Some(p) = &policy
        && p.mode == VaultMode::Mirror
        && l.account.policy.mode != VaultMode::Mirror
        && req.confirm_mirror != Some(true)
    {
        return Err(ApiError::new(
            StatusCode::CONFLICT,
            "account.mirror_unconfirmed",
        ));
    }
    // Not while it frees iCloud space: what leaves iCloud would leave the
    // vault too (the catalog checks again when it writes).
    if let Some(p) = &policy
        && p.mode == VaultMode::Mirror
        && l.account.policy.mode != VaultMode::Mirror
        && state
            .db(move |c| c.reader()?.active_free_space_run(account))
            .await?
            .is_some()
    {
        return Err(ApiError::new(StatusCode::CONFLICT, "account.freeing_space"));
    }
    let options = (req.versions.is_some() || req.concurrency.is_some())
        .then(|| serde_json::to_value(&options))
        .transpose()
        .map_err(ApiError::internal)?;
    let actor = s.actor();
    let now = state.now_ms();
    let enabled = req.enabled;
    let forget_password = req.save_password == Some(false);
    let template = req.template.clone();
    let (shared_albums, shared_follow) = (req.shared_albums, req.shared_albums_follow);
    state
        .db(move |c| {
            let mut w = c.writer()?;
            let update = AccountUpdate {
                display_name: name.as_deref(),
                layout_template: template.as_deref(),
                schedule: schedule.clone(),
                filters: filters.clone(),
                options: options.clone(),
                save_password: forget_password.then_some(false),
                shared_albums,
                shared_follow,
                ..AccountUpdate::default()
            };
            let any = update.display_name.is_some()
                || update.layout_template.is_some()
                || update.schedule.is_some()
                || update.filters.is_some()
                || update.options.is_some()
                || update.save_password.is_some()
                || update.shared_albums.is_some()
                || update.shared_follow.is_some();
            if any {
                w.update_account(&actor, account, &update, now)?;
            }
            if let Some(p) = &policy {
                w.set_vault_policy(&actor, account, p, now)?;
            }
            if let Some(e) = enabled {
                w.set_account_enabled(&actor, account, e, now)?;
            }
            Ok(())
        })
        .await?;
    if enabled == Some(false) {
        state.engine().cancel(account);
    }
    state.account_updated(account);
    let l = load(&state, &s, &id).await?;
    Ok(Json(detail(&state, &l, s.user.id).await?))
}

/// Puts a user among an account's viewers (again). Nobody adds themself or
/// changes their own access here (`403 access.self_grant_forbidden`);
/// removing themself is allowed.
#[utoipa::path(put, path = "/api/v1/accounts/{id}/viewers/{userId}", tag = "accounts",
    params(("id" = String, Path), ("userId" = String, Path)),
    responses((status = 200, body = AccountDetail), (status = 403, body = Problem),
              (status = 404, body = Problem), (status = 409, body = Problem)),
    security(("session" = []), ("csrf" = [])))]
pub async fn add_viewer(
    State(state): State<AppState>,
    SignedIn(s): SignedIn,
    ApiPath((id, user)): ApiPath<(String, String)>,
    OptionalJson(req): OptionalJson<ViewerRequest>,
) -> ApiResult<Json<AccountDetail>> {
    let l = load_managed(&state, &s, &id).await?;
    let user = UserId::new(parse_id("userId", &user).map_err(|_| ApiError::not_found())?);
    if !l.users.get(&user).is_some_and(|u| !u.disabled) {
        return Err(ApiError::not_found());
    }
    if l.account.owner == Some(user) {
        return Err(ApiError::new(
            StatusCode::CONFLICT,
            "account.owner_is_not_viewer",
        ));
    }
    if is_self(&s, user) {
        return Err(self_grant_forbidden());
    }
    let files = req.and_then(|r| r.files);
    let (actor, account, now) = (s.actor(), l.account.id, state.now_ms());
    let mut changed = false;
    if !l.grants.iter().any(|g| g.user == user) {
        let a = actor.clone();
        state
            .db(move |c| {
                c.writer()?
                    .grant_access(&a, account, user, AccessRole::Viewer, now)
            })
            .await?;
        changed = true;
    }
    if let Some(files) = files {
        changed |= state
            .db(move |c| {
                c.writer()?
                    .set_viewer_files(&actor, account, user, files, now)
            })
            .await?;
    }
    if changed {
        state.access_changed();
        state.account_updated(account);
    }
    let l = load(&state, &s, &id).await?;
    Ok(Json(detail(&state, &l, s.user.id).await?))
}

/// What a viewer may see besides the photos.
#[derive(Debug, Default, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct ViewerRequest {
    /// The account's files too (the backup of iCloud Drive). Left out: a
    /// new viewer sees the photos only, an existing one keeps what they had.
    pub files: Option<bool>,
}

/// The new owner of an account.
#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct OwnerChange {
    pub user_id: String,
}

/// Gives an account another owner (administrators; audited). The owner
/// before stays a viewer, so nobody loses sight of the photos unasked;
/// remove them as a viewer if they should not see it any longer. The
/// account folder moves to the new owner's folder unless a person chose
/// it; while the account's folders move, `409 account.folder_moving`.
#[utoipa::path(put, path = "/api/v1/accounts/{id}/owner", tag = "accounts",
    params(("id" = String, Path)), request_body = OwnerChange,
    responses((status = 200, body = AccountDetail), (status = 403, body = Problem),
              (status = 404, body = Problem), (status = 409, body = Problem),
              (status = 422, body = Problem)),
    security(("session" = []), ("csrf" = [])))]
pub async fn change_owner(
    State(state): State<AppState>,
    Admin(s): Admin,
    ApiPath(id): ApiPath<String>,
    ApiJson(req): ApiJson<OwnerChange>,
) -> ApiResult<Json<AccountDetail>> {
    let l = load(&state, &s, &id).await?;
    let user = parse_id("userId", &req.user_id)
        .ok()
        .map(UserId::new)
        .filter(|u| l.users.get(u).is_some_and(|x| !x.disabled))
        .ok_or_else(|| ApiError::validation("userId", "owner.required"))?;
    if l.account.owner != Some(user) {
        if is_self(&s, user) {
            return Err(self_grant_forbidden());
        }
        if l.folder_move
            .as_ref()
            .is_some_and(|m| m.state.blocks_sync())
        {
            return Err(ApiError::new(StatusCode::CONFLICT, "account.folder_moving"));
        }
        let (actor, account, now) = (s.actor(), l.account.id, state.now_ms());
        state
            .db(move |c| {
                c.writer()?
                    .grant_access(&actor, account, user, AccessRole::Owner, now)
            })
            .await?;
        // The account folder goes to the new owner's folder (one a person
        // chose stays).
        crate::folders::owner_changed(&state, account, l.account.owner, user).await;
        state.access_changed();
        state.account_updated(account);
    }
    let l = load(&state, &s, &id).await?;
    Ok(Json(detail(&state, &l, s.user.id).await?))
}

/// Takes a viewer's access away.
#[utoipa::path(delete, path = "/api/v1/accounts/{id}/viewers/{userId}", tag = "accounts",
    params(("id" = String, Path), ("userId" = String, Path)),
    responses((status = 200, body = AccountDetail), (status = 403, body = Problem), (status = 404, body = Problem)),
    security(("session" = []), ("csrf" = [])))]
pub async fn remove_viewer(
    State(state): State<AppState>,
    SignedIn(s): SignedIn,
    ApiPath((id, user)): ApiPath<(String, String)>,
) -> ApiResult<Json<AccountDetail>> {
    let l = load_managed(&state, &s, &id).await?;
    let user = UserId::new(parse_id("userId", &user).map_err(|_| ApiError::not_found())?);
    if !l
        .grants
        .iter()
        .any(|g| g.user == user && g.role == AccessRole::Viewer)
    {
        return Err(ApiError::not_found());
    }
    let (actor, account, now) = (s.actor(), l.account.id, state.now_ms());
    state
        .db(move |c| c.writer()?.revoke_access(&actor, account, user, now))
        .await?;
    state.access_changed();
    state.account_updated(account);
    let l = load(&state, &s, &id).await?;
    Ok(Json(detail(&state, &l, s.user.id).await?))
}

/// What to sync now.
#[derive(Debug, Default, Deserialize, ToSchema)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct SyncNow {
    /// Only list what a sync would do; write nothing.
    #[serde(default)]
    pub dry_run: bool,
}

fn refused(r: StartRefused) -> ApiError {
    match r {
        StartRefused::AlreadyRunning => ApiError::new(StatusCode::CONFLICT, "sync.already_running"),
        StartRefused::NoSession => ApiError::new(StatusCode::CONFLICT, "account.no_session"),
        StartRefused::FolderMoving => ApiError::new(StatusCode::CONFLICT, "account.folder_moving"),
        StartRefused::Other(why) => ApiError::new(StatusCode::CONFLICT, "conflict").detail(why),
    }
}

/// Whether a manual run may start now: not for an account turned off or
/// waiting to be signed in to again, nor while Apple's request to slow
/// down lasts (nothing is sent to Apple then; scheduled runs go on).
fn may_sync(state: &AppState, a: &Account) -> ApiResult<()> {
    if !a.enabled {
        return Err(ApiError::new(StatusCode::CONFLICT, "account.disabled"));
    }
    if a.status == AccountStatus::NeedsReauth {
        return Err(ApiError::new(StatusCode::CONFLICT, "account.needs_reauth"));
    }
    let now = state.now_ms();
    if let Some((until, _)) = throttle_wait(a, now, state.options().apple_limits.after_throttled) {
        let left = u64::try_from(until.saturating_sub(now))
            .unwrap_or(0)
            .div_ceil(1000);
        return Err(
            ApiError::new(StatusCode::TOO_MANY_REQUESTS, "sync.too_soon")
                .retry_after(left)
                .arg("retryAt", rfc3339(until)),
        );
    }
    Ok(())
}

/// A minimal progress of a run that finished as soon as it started.
async fn progress_or_run(state: &AppState, account: AccountId, run: SyncRunId) -> SyncProgress {
    if let Some(p) = state.progress(account) {
        return p;
    }
    let row = state
        .db(move |c| c.reader()?.sync_run(run))
        .await
        .ok()
        .flatten();
    SyncProgress {
        run_id: run.to_string(),
        stage: "organizing".into(),
        state: "running".into(),
        cause: row.as_ref().map_or("manual", |r| r.cause.as_str()).into(),
        kind: row
            .as_ref()
            .map_or("incremental", |r| r.kind.as_str())
            .into(),
        started_at: rfc3339(row.as_ref().map_or_else(now_ms, |r| r.started_at)),
        started_by: None,
        done: 0,
        total: None,
        bytes_downloaded: 0,
        bytes_per_second: None,
        seconds_left: None,
        current_file: None,
        failed: 0,
        files: None,
        waiting_until: None,
    }
}

/// Starts a sync now (or a dry run, which only lists what a sync would
/// do). Answers once the run is recorded.
#[utoipa::path(post, path = "/api/v1/accounts/{id}/sync", tag = "accounts",
    params(("id" = String, Path)), request_body(content = Option<SyncNow>),
    responses((status = 202, body = SyncProgress), (status = 403, body = Problem),
              (status = 404, body = Problem), (status = 409, body = Problem),
              (status = 429, body = Problem, description = "`sync.too_soon`: Apple asked to slow down; args `retryAfterSeconds`, `retryAt`")),
    security(("session" = []), ("csrf" = [])))]
pub async fn start_sync(
    State(state): State<AppState>,
    SignedIn(s): SignedIn,
    ApiPath(id): ApiPath<String>,
    OptionalJson(req): OptionalJson<SyncNow>,
) -> ApiResult<Response> {
    let l = load_managed(&state, &s, &id).await?;
    may_sync(&state, &l.account)?;
    let mode = if req.unwrap_or_default().dry_run {
        SyncMode::DryRun
    } else {
        SyncMode::Auto
    };
    let account = l.account.id;
    let run = state
        .start_sync(account, mode, RunCause::Manual, Some(s.user.id))
        .await
        .map_err(refused)?;
    let p = progress_or_run(&state, account, run).await;
    Ok((StatusCode::ACCEPTED, Json(p)).into_response())
}

async fn pause_resume(
    state: &AppState,
    s: &SessionAuth,
    id: &str,
    paused: bool,
) -> ApiResult<Json<SyncProgress>> {
    let l = load_managed(state, s, id).await?;
    let account = l.account.id;
    if !state.engine().set_paused(account, paused) {
        return Err(ApiError::new(StatusCode::CONFLICT, "sync.not_running"));
    }
    state.account_updated(account);
    let p = state
        .progress(account)
        .ok_or_else(|| ApiError::new(StatusCode::CONFLICT, "sync.not_running"))?;
    state.publish(crate::state::ServerEvent {
        audience: crate::state::Audience::Account(account),
        event: "sync.progress".into(),
        data: serde_json::json!({ "accountId": account.to_string(), "progress": &p }),
    });
    Ok(Json(p))
}

/// Pauses the running sync: requests under way finish, no new one starts.
#[utoipa::path(post, path = "/api/v1/accounts/{id}/sync/pause", tag = "accounts",
    params(("id" = String, Path)),
    responses((status = 200, body = SyncProgress), (status = 409, body = Problem)),
    security(("session" = []), ("csrf" = [])))]
pub async fn pause_sync(
    State(state): State<AppState>,
    SignedIn(s): SignedIn,
    ApiPath(id): ApiPath<String>,
) -> ApiResult<Json<SyncProgress>> {
    pause_resume(&state, &s, &id, true).await
}

/// Resumes a paused sync.
#[utoipa::path(post, path = "/api/v1/accounts/{id}/sync/resume", tag = "accounts",
    params(("id" = String, Path)),
    responses((status = 200, body = SyncProgress), (status = 409, body = Problem)),
    security(("session" = []), ("csrf" = [])))]
pub async fn resume_sync(
    State(state): State<AppState>,
    SignedIn(s): SignedIn,
    ApiPath(id): ApiPath<String>,
) -> ApiResult<Json<SyncProgress>> {
    pause_resume(&state, &s, &id, false).await
}

/// Cancels the running sync; it stops at its next safe point and ends as
/// `cancelled`.
#[utoipa::path(post, path = "/api/v1/accounts/{id}/sync/cancel", tag = "accounts",
    params(("id" = String, Path)),
    responses((status = 204), (status = 409, body = Problem)),
    security(("session" = []), ("csrf" = [])))]
pub async fn cancel_sync(
    State(state): State<AppState>,
    SignedIn(s): SignedIn,
    ApiPath(id): ApiPath<String>,
) -> ApiResult<StatusCode> {
    let l = load_managed(&state, &s, &id).await?;
    if !state.engine().cancel(l.account.id) {
        return Err(ApiError::new(StatusCode::CONFLICT, "sync.not_running"));
    }
    Ok(StatusCode::NO_CONTENT)
}

/// A finished (or running) sync.
#[derive(Debug, Clone, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SyncRunView {
    pub id: String,
    /// `full`, `incremental`, `dry_run`.
    pub kind: String,
    /// `schedule`, `manual`, `startup`, `retry`.
    pub cause: String,
    /// `running`, `succeeded`, `failed`, `cancelled`, `interrupted`.
    pub status: String,
    pub started_at: String,
    pub finished_at: Option<String>,
    pub started_by: Option<UserSummary>,
    pub counts: RunCounts,
    pub error: Option<MessageView>,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct RunCounts {
    pub added: u64,
    pub updated: u64,
    /// Photos found gone from iCloud (now only in the vault).
    pub left_icloud: u64,
    pub failed: u64,
    pub bytes_downloaded: u64,
    /// The backup of files' part; null when the run did not read the
    /// drive or the caller does not see the account's files.
    pub files: Option<FileCounts>,
}

/// What a run did to the account's files.
#[derive(Debug, Clone, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct FileCounts {
    pub added: u64,
    pub updated: u64,
    pub left_icloud: u64,
    pub failed: u64,
}

/// A page of the sync history.
#[derive(Debug, Serialize, ToSchema)]
pub struct SyncRunList {
    pub items: Vec<SyncRunView>,
    /// Pass as `before` for the next page; null at the end.
    pub next: Option<String>,
}

fn run_view(r: &icv_catalog::SyncRun, l: &Loaded) -> SyncRunView {
    let users = &l.users;
    let apply = &r.counts["apply"];
    let n = |v: &Value| v.as_u64().unwrap_or(0);
    let owner = l.account.owner.and_then(|o| users.get(&o));
    let error = r.error_code.as_deref().map(|code| {
        // A run that ended because Apple's sign-in expired: it expired by
        // the time the run stopped.
        let at = r.finished_at.or(Some(r.started_at));
        MessageView::new(code, completed(code, &r.error_args, &l.account, owner, at))
    });
    SyncRunView {
        id: r.id.to_string(),
        kind: r.kind.as_str().into(),
        cause: r.cause.as_str().into(),
        status: r.status.as_str().into(),
        started_at: rfc3339(r.started_at),
        finished_at: rfc3339_opt(r.finished_at),
        started_by: r
            .started_by
            .and_then(|u| users.get(&u))
            .map(UserSummary::from),
        counts: RunCounts {
            added: n(&apply["assets_new"]),
            updated: n(&apply["assets_changed"]),
            left_icloud: n(&apply["assets_trashed"]) + n(&apply["assets_gone"]),
            failed: n(&r.counts["downloads"]["failed"]),
            bytes_downloaded: n(&r.counts["downloads"]["bytes"]),
            files: r
                .counts
                .get("files")
                .filter(|f| f.is_object() && l.standing.sees_files())
                .map(|f| FileCounts {
                    added: n(&f["downloaded"]).saturating_sub(n(&f["updated"])),
                    updated: n(&f["updated"]),
                    left_icloud: n(&f["left_icloud"]),
                    failed: n(&f["failed"]),
                }),
        },
        error: error.or_else(|| match r.status {
            icv_catalog::RunStatus::Failed => Some(MessageView::new(
                "sync.failed",
                Message::new(m::SYNC_FAILED),
            )),
            icv_catalog::RunStatus::Interrupted => Some(MessageView::new(
                "sync.interrupted",
                Message::new(m::SYNC_INTERRUPTED),
            )),
            _ => None,
        }),
    }
}

/// Which runs to list.
#[derive(Debug, Deserialize, IntoParams)]
#[serde(deny_unknown_fields)]
#[into_params(parameter_in = Query)]
pub struct RunsQuery {
    /// Runs older than this one (the `next` of the previous page).
    pub before: Option<String>,
    /// At most this many (1 to 100, default 20).
    pub limit: Option<usize>,
}

/// The sync history, newest first.
#[utoipa::path(get, path = "/api/v1/accounts/{id}/runs", tag = "accounts",
    params(("id" = String, Path), RunsQuery),
    responses((status = 200, body = SyncRunList), (status = 404, body = Problem)),
    security(("session" = [])))]
pub async fn list_runs(
    State(state): State<AppState>,
    SignedIn(s): SignedIn,
    ApiPath(id): ApiPath<String>,
    ApiQuery(q): ApiQuery<RunsQuery>,
) -> ApiResult<Json<SyncRunList>> {
    let l = load(&state, &s, &id).await?;
    let limit = q.limit.unwrap_or(20).clamp(1, 100);
    let before = match q.before.as_deref() {
        Some(b) => Some(SyncRunId::new(parse_id("before", b)?)),
        None => None,
    };
    let account = l.account.id;
    let rows = state
        .db(move |c| c.reader()?.sync_runs(account, before, limit))
        .await?;
    let next = (rows.len() == limit)
        .then(|| rows.last().map(|r| r.id.to_string()))
        .flatten();
    Ok(Json(SyncRunList {
        items: rows.iter().map(|r| run_view(r, &l)).collect(),
        next,
    }))
}

/// One run, with what a dry run found.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SyncRunDetail {
    #[serde(flatten)]
    pub run: SyncRunView,
    /// A dry run: what a sync would do.
    #[schema(value_type = Option<Object>)]
    pub plan: Option<Value>,
}

/// One run of the sync history.
#[utoipa::path(get, path = "/api/v1/accounts/{id}/runs/{runId}", tag = "accounts",
    params(("id" = String, Path), ("runId" = String, Path)),
    responses((status = 200, body = SyncRunDetail), (status = 404, body = Problem)),
    security(("session" = [])))]
pub async fn get_run(
    State(state): State<AppState>,
    SignedIn(s): SignedIn,
    ApiPath((id, run)): ApiPath<(String, String)>,
) -> ApiResult<Json<SyncRunDetail>> {
    let l = load(&state, &s, &id).await?;
    let run = SyncRunId::new(parse_id("runId", &run).map_err(|_| ApiError::not_found())?);
    let row = state
        .db(move |c| c.reader()?.sync_run(run))
        .await?
        .filter(|r| r.account == l.account.id)
        .ok_or_else(ApiError::not_found)?;
    let plan = row
        .counts
        .get("dry_run")
        .cloned()
        .filter(|v| !v.is_null())
        .map(|mut p| {
            // Sample paths name files: only for those who see the photos.
            if !l.standing.sees_photos()
                && let Some(o) = p.as_object_mut()
            {
                o.remove("sample_paths");
            }
            p
        });
    Ok(Json(SyncRunDetail {
        run: run_view(&row, &l),
        plan,
    }))
}

/// An item a run could not back up.
#[derive(Debug, Clone, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SyncFailureView {
    pub id: String,
    pub run_id: Option<String>,
    /// The file's name; empty (never null) for an administrator who
    /// manages the account without seeing its photos.
    pub file_name: String,
    /// `download`, `verify`, `write`, `media`…
    pub stage: String,
    pub reason: MessageView,
    pub retryable: bool,
    pub created_at: String,
    /// Technical English (not for administrators without access).
    pub detail: Option<String>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct SyncFailureList {
    pub items: Vec<SyncFailureView>,
}

/// The reason of a failure, from its step and its technical text.
/// The engine's step of a failure as the website groups them.
fn failure_stage(stage: &str) -> &str {
    match stage {
        "url" | "request" | "receive" => "download",
        "check" => "verify",
        "prepare" | "place" | "record" => "write",
        other => other,
    }
}

fn failure_reason(error: &str, stage: &str, attempts: u32) -> MessageView {
    // The engine writes `step: text`. Anything else before a colon may be a
    // file's name or path (`write /x/a.pdf: denied`), never shown: the
    // recorded stage stands in for it.
    let (step, rest) = match error.split_once(": ") {
        Some((step, rest)) if ENGINE_STEPS.contains(&step) => (step, rest),
        _ => (stage, error),
    };
    let low = rest.to_ascii_lowercase();
    // The engine's steps: url, request, receive (download); check
    // (verify); prepare, place, record (write); media.
    let (code, key) = match step {
        "url" | "request" | "receive" | "download"
            if low.contains("timed out") || low.contains("timeout") =>
        {
            ("sync.download_timeout", m::SYNC_DOWNLOAD_TIMEOUT)
        }
        "url" | "request" | "receive" | "download" => {
            ("sync.download_failed", m::SYNC_DOWNLOAD_FAILED)
        }
        "check" | "verify" if low.contains("size") => ("sync.size_mismatch", m::SYNC_SIZE_MISMATCH),
        "check" | "verify" => ("sync.verify_failed", m::SYNC_VERIFY_FAILED),
        "prepare" | "place" | "record" | "write" => {
            ("sync.file_write_failed", m::SYNC_FILE_WRITE_FAILED)
        }
        "media" => ("sync.media_failed", m::SYNC_MEDIA_FAILED),
        other => {
            return MessageView::new(
                "sync.step_failed",
                Message::new(m::SYNC_STEP_FAILED).arg("stage", other.to_owned()),
            );
        }
    };
    let mut msg = Message::new(key);
    if key.placeholders().contains(&"attempts") {
        msg = msg.arg("attempts", attempts);
    }
    MessageView::new(code, msg)
}

/// The steps the engine names at the start of a failure's text.
const ENGINE_STEPS: &[&str] = &[
    "url", "request", "receive", "download", "check", "verify", "prepare", "place", "record",
    "write", "media",
];

/// The items still failing, newest first.
#[utoipa::path(get, path = "/api/v1/accounts/{id}/failures", tag = "accounts",
    params(("id" = String, Path)),
    responses((status = 200, body = SyncFailureList), (status = 404, body = Problem)),
    security(("session" = [])))]
pub async fn list_failures(
    State(state): State<AppState>,
    SignedIn(s): SignedIn,
    ApiPath(id): ApiPath<String>,
) -> ApiResult<Json<SyncFailureList>> {
    let l = load(&state, &s, &id).await?;
    let account = l.account.id;
    let rows = state
        .db(move |c| c.reader()?.sync_failure_details(account, true, 500))
        .await?;
    let attempts = state.engine().config().attempts_per_run;
    let sees_photos = l.standing.sees_photos();
    let sees_files = l.standing.sees_files();
    Ok(Json(SyncFailureList {
        items: rows
            .into_iter()
            .map(|d| {
                let f = d.failure;
                let sees = if f.stage == "files" || f.stage == "files_phase" {
                    sees_files
                } else {
                    sees_photos
                };
                SyncFailureView {
                    id: f.id.to_string(),
                    run_id: f.run.map(|r| r.to_string()),
                    file_name: d.file_name.filter(|_| sees).unwrap_or_default(),
                    reason: failure_reason(&f.error, &f.stage, attempts),
                    stage: failure_stage(&f.stage).to_owned(),
                    retryable: f.retryable,
                    created_at: rfc3339(f.created_at),
                    detail: sees.then_some(f.error),
                }
            })
            .collect(),
    }))
}

/// Which failures to try again (all when left out).
#[derive(Debug, Default, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct RetryRequest {
    pub ids: Option<Vec<String>>,
}

/// What a retry did.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct RetryResult {
    /// Files queued again.
    pub queued: usize,
    /// The run that tries them, when one could start.
    pub sync: Option<SyncProgress>,
}

/// Tries failed items again (one, some, or all): they are queued and a
/// sync starts when none runs.
#[utoipa::path(post, path = "/api/v1/accounts/{id}/failures/retry", tag = "accounts",
    params(("id" = String, Path)), request_body(content = Option<RetryRequest>),
    responses((status = 200, body = RetryResult), (status = 403, body = Problem), (status = 404, body = Problem),
              (status = 429, body = Problem, description = "`sync.too_soon`: Apple asked to slow down; nothing is queued")),
    security(("session" = []), ("csrf" = [])))]
pub async fn retry_failures(
    State(state): State<AppState>,
    SignedIn(s): SignedIn,
    ApiPath(id): ApiPath<String>,
    OptionalJson(req): OptionalJson<RetryRequest>,
) -> ApiResult<Json<RetryResult>> {
    let l = load_managed(&state, &s, &id).await?;
    may_sync(&state, &l.account)?;
    let ids = match req.and_then(|r| r.ids) {
        Some(list) => Some(
            list.iter()
                .map(|i| parse_id("ids", i))
                .collect::<Result<Vec<i64>, _>>()?,
        ),
        None => None,
    };
    let account = l.account.id;
    let now = state.now_ms();
    let queued = state
        .db(move |c| {
            let mut w = c.writer()?;
            let n = w.retry_sync_failures(account, ids.as_deref(), now)?;
            // The files of iCloud Drive that failed are wanted again too.
            Ok(n + w.retry_failed_drive_files(account)?)
        })
        .await?;
    let sync = if !state.engine().is_running(account) {
        match state
            .start_sync(account, SyncMode::Auto, RunCause::Retry, Some(s.user.id))
            .await
        {
            Ok(run) => Some(progress_or_run(&state, account, run).await),
            Err(_) => None,
        }
    } else {
        None
    };
    state.account_updated(account);
    Ok(Json(RetryResult { queued, sync }))
}

/// Users who could be added as viewers. (Named apart from the users
/// list, `UserList`, so the description keeps both.)
#[derive(Debug, Serialize, ToSchema)]
pub struct ViewerCandidateList {
    pub items: Vec<UserSummary>,
}

/// The users who could be added as viewers: everyone enabled but the
/// owner, the viewers and the caller (nobody adds themself; while signed in
/// as someone, neither of the two). Administrators and the owner.
#[utoipa::path(get, path = "/api/v1/accounts/{id}/viewer-candidates", tag = "accounts",
    params(("id" = String, Path)),
    responses((status = 200, body = ViewerCandidateList), (status = 403, body = Problem), (status = 404, body = Problem)),
    security(("session" = [])))]
pub async fn viewer_candidates(
    State(state): State<AppState>,
    SignedIn(s): SignedIn,
    ApiPath(id): ApiPath<String>,
) -> ApiResult<Json<ViewerCandidateList>> {
    let l = load_managed(&state, &s, &id).await?;
    let mut items: Vec<&User> = l
        .users
        .values()
        .filter(|u| !u.disabled && !is_self(&s, u.id))
        .filter(|u| !l.grants.iter().any(|g| g.user == u.id))
        .collect();
    items.sort_by(|a, b| a.display_name.cmp(&b.display_name));
    Ok(Json(ViewerCandidateList {
        items: items.into_iter().map(UserSummary::from).collect(),
    }))
}

/// Mirror mode: lets the held deletions go to the vault's trash (they
/// can still be restored from there during the trash period).
#[utoipa::path(post, path = "/api/v1/accounts/{id}/held/confirm", tag = "accounts",
    params(("id" = String, Path)),
    responses((status = 200, body = AccountDetail), (status = 403, body = Problem), (status = 409, body = Problem)),
    security(("session" = []), ("csrf" = [])))]
pub async fn confirm_held(
    State(state): State<AppState>,
    SignedIn(s): SignedIn,
    ApiPath(id): ApiPath<String>,
) -> ApiResult<Json<AccountDetail>> {
    resolve_held(&state, &s, &id, false).await
}

/// Mirror mode: keeps the held photos for good instead (they leave only
/// if they come back to iCloud and leave it again).
#[utoipa::path(post, path = "/api/v1/accounts/{id}/held/keep", tag = "accounts",
    params(("id" = String, Path)),
    responses((status = 200, body = AccountDetail), (status = 403, body = Problem), (status = 409, body = Problem)),
    security(("session" = []), ("csrf" = [])))]
pub async fn keep_held(
    State(state): State<AppState>,
    SignedIn(s): SignedIn,
    ApiPath(id): ApiPath<String>,
) -> ApiResult<Json<AccountDetail>> {
    resolve_held(&state, &s, &id, true).await
}

async fn resolve_held(
    state: &AppState,
    s: &SessionAuth,
    id: &str,
    keep: bool,
) -> ApiResult<Json<AccountDetail>> {
    let l = load_managed(state, s, id).await?;
    if l.account.deletions_held_at.is_none() {
        return Err(ApiError::new(StatusCode::CONFLICT, "account.nothing_held"));
    }
    let (actor, account, now) = (s.actor(), l.account.id, state.now_ms());
    state
        .db(move |c| {
            c.writer()?
                .resolve_held_deletions(&actor, account, keep, now)
        })
        .await?;
    // The next sync moves them: one now, unless Apple asked to slow down
    // (then the scheduled one).
    if !keep && !manual_runs_wait(state, &l.account) {
        state.scheduler().sync_now(account);
    }
    state.account_updated(account);
    let l = load(state, s, id).await?;
    Ok(Json(detail(state, &l, s.user.id).await?))
}

/// A photo held back in mirror mode.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct HeldItem {
    pub asset_id: String,
    pub taken_at: Option<String>,
    pub left_icloud_at: String,
    /// `photo`, `video`, `live`.
    pub media: String,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct HeldItems {
    pub items: Vec<HeldItem>,
}

/// The photos held back (those who see the account's photos only: they
/// are photos).
#[utoipa::path(get, path = "/api/v1/accounts/{id}/held/items", tag = "accounts",
    params(("id" = String, Path)),
    responses((status = 200, body = HeldItems), (status = 403, body = Problem), (status = 404, body = Problem)),
    security(("session" = [])))]
pub async fn held_items(
    State(state): State<AppState>,
    SignedIn(s): SignedIn,
    ApiPath(id): ApiPath<String>,
) -> ApiResult<Json<HeldItems>> {
    let l = load(&state, &s, &id).await?;
    if !l.standing.sees_photos() {
        return Err(ApiError::forbidden());
    }
    let viewer = s.viewer.clone().ok_or_else(ApiError::unauthenticated)?;
    let account = l.account.id;
    let now = state.now_ms();
    let page = state
        .db(move |c| c.reader()?.left_icloud(&viewer, 3650, None, 1000, now))
        .await?;
    let since = l.account.policy.mirror_before(now).unwrap_or(now);
    Ok(Json(HeldItems {
        items: page
            .items
            .into_iter()
            .filter(|(a, left)| a.account == account && *left <= since)
            .map(|(a, left)| HeldItem {
                asset_id: a.id.to_string(),
                taken_at: rfc3339_opt(a.taken_at),
                left_icloud_at: rfc3339(left),
                media: format!("{:?}", a.media_kind).to_lowercase(),
            })
            .collect(),
    }))
}

/// What removing an account would do.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct RemovalPreview {
    pub name: String,
    /// The account folder (null: the older layout).
    pub account_folder: Option<String>,
    /// The photos folder.
    pub backup_folder: String,
    pub items: i64,
    pub files: usize,
    pub backup_bytes: i64,
    /// The files folder of the backup of iCloud Drive, if it was set.
    pub files_folder: Option<String>,
    pub drive_files: usize,
    pub drive_bytes: i64,
}

/// What removing an account would do, before it is done.
#[utoipa::path(get, path = "/api/v1/accounts/{id}/removal", tag = "accounts",
    params(("id" = String, Path)),
    responses((status = 200, body = RemovalPreview), (status = 403, body = Problem), (status = 404, body = Problem)),
    security(("session" = [])))]
pub async fn removal_preview(
    State(state): State<AppState>,
    Admin(s): Admin,
    ApiPath(id): ApiPath<String>,
) -> ApiResult<Json<RemovalPreview>> {
    let l = load(&state, &s, &id).await?;
    let account = l.account.id;
    let (figures, files, drive) = state
        .db(move |c| {
            let r = c.reader()?;
            Ok((
                r.account_figures(account)?,
                r.backup_file_paths(account)?.len(),
                (
                    r.drive_known_paths(account)?.len(),
                    r.drive_figures(account)?.stored_bytes,
                ),
            ))
        })
        .await?;
    Ok(Json(RemovalPreview {
        name: l.account.display_name.clone(),
        account_folder: l.account.base_dir.clone(),
        backup_folder: l.account.backup_dir.clone(),
        items: figures.items,
        files,
        backup_bytes: figures.backup_bytes,
        files_folder: l.files.as_ref().and_then(|(c, _)| c.dir.clone()),
        drive_files: drive.0,
        drive_bytes: drive.1,
    }))
}

/// How to remove an account (optional: without it the files stay).
#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct RemoveAccount {
    /// `keep`: the backed-up files stay in the backup folder (the
    /// default); `erase`: the files this service wrote there are deleted
    /// (nothing else in the folder).
    pub files: String,
    /// The account's name, typed to confirm an erase.
    pub confirm_name: Option<String>,
}

/// What removing did.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct RemovalResult {
    pub files_erased: usize,
    pub files_kept: usize,
}

/// Removes files the catalog recorded for the account, inside its backup
/// folder only, and folders left empty below it. Returns how many went.
fn erase_files(backup_dir: &Path, paths: &[String]) -> usize {
    let mut erased = 0;
    let mut dirs: Vec<PathBuf> = Vec::new();
    for rel in paths {
        let rel_path = Path::new(rel);
        if rel_path.is_absolute()
            || rel_path
                .components()
                .any(|c| !matches!(c, std::path::Component::Normal(_)))
        {
            continue;
        }
        let full = backup_dir.join(rel_path);
        // Refuse links anywhere below the folder.
        let mut here = backup_dir.to_path_buf();
        let mut linked = false;
        for c in rel_path.components() {
            here.push(c);
            if std::fs::symlink_metadata(&here).is_ok_and(|m| m.file_type().is_symlink()) {
                linked = true;
                break;
            }
        }
        if linked {
            continue;
        }
        if std::fs::symlink_metadata(&full).is_ok_and(|m| m.is_file())
            && std::fs::remove_file(&full).is_ok()
        {
            erased += 1;
            let mut d = full.parent().map(Path::to_path_buf);
            while let Some(p) = d {
                if p == backup_dir || !p.starts_with(backup_dir) {
                    break;
                }
                dirs.push(p.clone());
                d = p.parent().map(Path::to_path_buf);
            }
        }
    }
    dirs.sort_by_key(|d| std::cmp::Reverse(d.components().count()));
    dirs.dedup();
    for d in dirs {
        let _ = std::fs::remove_dir(d);
    }
    erased
}

/// Removes an account: what the catalog knows of it, its sessions and
/// settings; a run in progress stops. The backed-up files stay on the
/// disk (`204`). With `files: erase` (and the name typed to confirm) the
/// files this service wrote are deleted too (`200` with what was done).
/// Administrators only.
#[utoipa::path(delete, path = "/api/v1/accounts/{id}", tag = "accounts",
    params(("id" = String, Path)), request_body(content = Option<RemoveAccount>),
    responses((status = 204), (status = 200, body = RemovalResult), (status = 403, body = Problem),
              (status = 404, body = Problem), (status = 409, body = Problem), (status = 422, body = Problem)),
    security(("session" = []), ("csrf" = [])))]
pub async fn remove_account(
    State(state): State<AppState>,
    Admin(s): Admin,
    ApiPath(id): ApiPath<String>,
    OptionalJson(req): OptionalJson<RemoveAccount>,
) -> ApiResult<Response> {
    let l = load(&state, &s, &id).await?;
    let answer_body = req.is_some();
    let erase = match req.as_ref().map(|r| r.files.as_str()) {
        None | Some("keep") => false,
        Some("erase") => true,
        Some(_) => return Err(ApiError::validation("files", "value.invalid")),
    };
    if erase
        && req
            .as_ref()
            .and_then(|r| r.confirm_name.as_deref())
            .map(str::trim)
            != Some(l.account.display_name.trim())
    {
        return Err(ApiError::validation(
            "confirmName",
            "account.remove_confirmation",
        ));
    }
    let account = l.account.id;
    // Stop what runs first.
    state.engine().cancel(account);
    for _ in 0..100 {
        if !state.engine().is_running(account) {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
    if state.engine().is_running(account) {
        return Err(ApiError::new(StatusCode::CONFLICT, "sync.already_running"));
    }
    let (paths, drive_paths) = state
        .db(move |c| {
            let r = c.reader()?;
            Ok((r.backup_file_paths(account)?, r.drive_known_paths(account)?))
        })
        .await?;
    let total = paths.len() + drive_paths.len();
    let files_dir = l
        .files
        .as_ref()
        .and_then(|(c, _)| c.dir.clone())
        .map(PathBuf::from);
    let erased = if erase {
        let dir = PathBuf::from(&l.account.backup_dir);
        let cache = state
            .engine()
            .config()
            .cache_dir
            .join("icloud")
            .join(account.to_string());
        let drive_cache = state
            .engine()
            .config()
            .cache_dir
            .join("drive")
            .join(account.to_string());
        tokio::task::spawn_blocking(move || {
            let mut n = erase_files(&dir, &paths);
            if let Some(fd) = &files_dir {
                n += erase_files(fd, &drive_paths);
            }
            if drive_cache.is_dir()
                && !std::fs::symlink_metadata(&drive_cache)
                    .is_ok_and(|m| m.file_type().is_symlink())
            {
                let _ = std::fs::remove_dir_all(&drive_cache);
            }
            if cache.is_dir()
                && !std::fs::symlink_metadata(&cache).is_ok_and(|m| m.file_type().is_symlink())
            {
                let _ = std::fs::remove_dir_all(&cache);
            }
            n
        })
        .await?
    } else {
        0
    };
    let sessions = state.inner.sessions.clone();
    let _ = tokio::task::spawn_blocking(move || sessions.forget(account)).await;
    let (actor, now) = (s.actor(), state.now_ms());
    state
        .db(move |c| c.writer()?.delete_account(&actor, account, now))
        .await?;
    state.access_changed();
    state.account_updated(account);
    if !answer_body {
        return Ok(StatusCode::NO_CONTENT.into_response());
    }
    Ok(Json(RemovalResult {
        files_erased: erased,
        files_kept: total - erased,
    })
    .into_response())
}

/// The scheduler's view of one account.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ScheduledAccount {
    pub account_id: String,
    pub name: String,
    pub enabled: bool,
    pub status: String,
    pub next_run_at: Option<String>,
    pub running: bool,
    pub paused: bool,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct ScheduleState {
    pub items: Vec<ScheduledAccount>,
}

/// The scheduler: when each account syncs next, what runs now.
#[utoipa::path(get, path = "/api/v1/sync/schedule", tag = "accounts",
    responses((status = 200, body = ScheduleState), (status = 403, body = Problem)),
    security(("session" = [])))]
pub async fn get_schedule(
    State(state): State<AppState>,
    _admin: Admin,
) -> ApiResult<Json<ScheduleState>> {
    let accounts = state.db(|c| c.reader()?.accounts()).await?;
    let due = state.scheduler().due().await.unwrap_or_default();
    Ok(Json(ScheduleState {
        items: accounts
            .into_iter()
            .map(|a| ScheduledAccount {
                account_id: a.id.to_string(),
                next_run_at: due.get(&a.id).copied().filter(|_| a.enabled).map(rfc3339),
                running: state.engine().is_running(a.id),
                paused: state.engine().is_paused(a.id),
                status: status_word(&a).into(),
                enabled: a.enabled,
                name: a.display_name,
            })
            .collect(),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn failure_reasons_from_steps() {
        assert_eq!(
            failure_reason("receive: operation timed out", "download", 3).code,
            "sync.download_timeout"
        );
        assert_eq!(
            failure_reason("check: size 10 differs from 12", "download", 3).code,
            "sync.size_mismatch"
        );
        assert_eq!(
            failure_reason("place: denied", "download", 3).code,
            "sync.file_write_failed"
        );
        assert_eq!(failure_reason("odd", "media", 3).code, "sync.media_failed");
        let r = failure_reason("odd", "lookup", 3);
        assert_eq!(r.code, "sync.step_failed");
        assert_eq!(r.args["stage"], "lookup");
        // What is not a step (a file's path) never becomes the stage.
        let r = failure_reason("write /photos/ann/Taxes.pdf: denied", "files", 3);
        assert_eq!(r.code, "sync.step_failed");
        assert_eq!(r.args["stage"], "files");
        assert!(!serde_json::to_string(&r).unwrap().contains("Taxes"));
    }

    #[test]
    fn dates() {
        assert!(valid_date("2024-02-29"));
        assert!(!valid_date("2024-2-29"));
        assert!(!valid_date("2024-13-01"));
    }

    #[test]
    fn erasing_stays_inside_the_folder() {
        let dir = tempfile::tempdir().unwrap();
        let backup = dir.path().join("b");
        std::fs::create_dir_all(backup.join("2024/01")).unwrap();
        std::fs::write(backup.join("2024/01/a.jpg"), b"x").unwrap();
        std::fs::write(backup.join("mine.txt"), b"keep").unwrap();
        let outside = dir.path().join("outside.jpg");
        std::fs::write(&outside, b"x").unwrap();
        let n = erase_files(
            &backup,
            &[
                "2024/01/a.jpg".into(),
                "../outside.jpg".into(),
                "/etc/passwd".into(),
            ],
        );
        assert_eq!(n, 1);
        assert!(outside.exists());
        assert!(backup.join("mine.txt").exists());
        assert!(!backup.join("2024").exists(), "emptied folders go");
    }
}
