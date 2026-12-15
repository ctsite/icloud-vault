//! The vault in numbers, the allowed backup folders (administrators), the
//! folders a backup may go in, and a preview of the file layout.

use std::path::PathBuf;

use axum::Json;
use axum::extract::State;
use axum::response::{IntoResponse, Response};
use http::StatusCode;
use icv_catalog::AccountId;
use serde::{Deserialize, Serialize};
use utoipa::{IntoParams, ToSchema};

use crate::auth::{Admin, SignedIn};
use crate::backup;
use crate::error::{ApiError, ApiResult, Problem};
use crate::extract::{ApiJson, ApiQuery};
use crate::messages::{self as m, Message};
use crate::state::AppState;

/// The allowed backup roots now.
pub async fn roots(state: &AppState) -> ApiResult<Vec<PathBuf>> {
    let stored = state
        .db(|c| c.reader()?.setting::<Vec<String>>(backup::SETTING))
        .await?;
    Ok(backup::effective(stored, &state.options().backup_roots))
}

/// One account's share of the vault.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AccountVault {
    pub id: String,
    pub name: String,
    /// `owner` or `viewer` (`all` is no longer sent: nobody sees an
    /// account without a grant).
    pub access: String,
    pub freed_bytes: i64,
    pub only_in_vault_count: i64,
    pub trash_count: i64,
}

/// The vault in numbers.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct VaultSummary {
    /// Of the accounts the user owns: bytes of the photos kept here that
    /// are no longer in iCloud (space given back to iCloud).
    pub freed_bytes: i64,
    /// Of the accounts the user owns: photos no longer in iCloud.
    pub only_in_vault_count: i64,
    /// Of the accounts the user owns: items in the vault's trash (hidden
    /// ones only while the hidden photos are open).
    pub trash_count: i64,
    /// How many days removed photos wait in the vault's trash before they
    /// are deleted from the NAS: the shortest period of the accounts the
    /// user owns (else of those they see; 30 without any). Each item in
    /// the trash carries its own `purgeAt`.
    pub trash_days: i64,
    /// Every account whose photos the user sees, as far as they see
    /// them (hidden photos count only after the password was entered
    /// again).
    pub accounts: Vec<AccountVault>,
    /// The files (the backup of iCloud Drive) of the accounts the user
    /// owns.
    pub files: VaultFiles,
    /// The backup health of every account whose photos the user sees,
    /// and for administrators of every account (`access: none` where they
    /// do not see its photos): figures only.
    pub backup_health: Vec<AccountBackupHealth>,
}

/// One account's backup health, for the overview and the vault page.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AccountBackupHealth {
    pub id: String,
    pub name: String,
    /// `owner`, `viewer` or `none` (an administrator who manages it
    /// without seeing its photos).
    pub access: String,
    /// The account's state, as in its summary (`disabled` when turned
    /// off).
    pub status: String,
    /// Its photos and videos (the shared albums are in the account's
    /// `sharedAlbums.health`).
    pub health: crate::routes::backup_health::BackupHealthView,
}

/// The files of the user's own accounts in the vault.
#[derive(Debug, Default, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct VaultFiles {
    pub only_in_vault_count: i64,
    pub only_in_vault_bytes: i64,
    pub trash_count: i64,
}

/// The vault in numbers, for the overview and Me.
#[utoipa::path(get, path = "/api/v1/vault/summary", tag = "accounts",
    responses((status = 200, body = VaultSummary), (status = 401, body = Problem)),
    security(("session" = [])))]
pub async fn vault_summary(
    State(state): State<AppState>,
    SignedIn(s): SignedIn,
) -> ApiResult<Json<VaultSummary>> {
    let viewer = s.viewer.clone().ok_or_else(ApiError::unauthenticated)?;
    let me = s.user.id;
    let admin = s.user.role.is_admin();
    let recent = crate::routes::backup_health::recent_since(&state);
    let health = state
        .db(move |c| {
            c.reader()?.consistent(|r| {
                let mut figures = r.accounts_health(recent)?;
                let mut out = Vec::new();
                for a in r.accounts()? {
                    let role = r
                        .account_grants(a.id)?
                        .into_iter()
                        .find(|g| g.user == me)
                        .map(|g| g.role);
                    if role.is_none() && !admin {
                        continue;
                    }
                    let f = figures.remove(&a.id).unwrap_or_default();
                    out.push((a, role, f));
                }
                Ok(out)
            })
        })
        .await?;
    let v2 = viewer.clone();
    let files = state
        .db(move |c| {
            let r = c.reader()?;
            let owned = r.owned_accounts(me)?;
            r.drive_vault_summary(&v2, &owned)
        })
        .await?;
    let rows = state
        .db(move |c| {
            let r = c.reader()?;
            let only = r.vault_only(&viewer)?;
            let mut out = Vec::new();
            for v in only {
                let Some(a) = r.account(v.account)? else {
                    continue;
                };
                // As far as the user sees the trash (hidden items only
                // while the hidden photos are open).
                let one = [v.account];
                let trash = r
                    .counts(
                        &viewer,
                        &icv_catalog::Narrowing {
                            accounts: Some(&one),
                            ..icv_catalog::Narrowing::default()
                        },
                    )?
                    .trash;
                let role = r
                    .account_grants(v.account)?
                    .into_iter()
                    .find(|g| g.user == me)
                    .map(|g| g.role);
                out.push((
                    a.id,
                    a.display_name,
                    role,
                    v.bytes,
                    v.items,
                    trash,
                    a.policy.trash_days,
                ));
            }
            Ok(out)
        })
        .await?;
    let mut sum = VaultSummary {
        freed_bytes: 0,
        only_in_vault_count: 0,
        trash_count: 0,
        trash_days: icv_catalog::VaultPolicy::default().trash_days,
        accounts: Vec::new(),
        files: VaultFiles {
            only_in_vault_count: files.only_in_vault,
            only_in_vault_bytes: files.only_in_vault_bytes,
            trash_count: files.trash,
        },
        backup_health: health
            .iter()
            .map(|(a, role, f)| AccountBackupHealth {
                id: a.id.to_string(),
                name: a.display_name.clone(),
                access: match role {
                    Some(icv_catalog::AccessRole::Owner) => "owner",
                    Some(icv_catalog::AccessRole::Viewer) => "viewer",
                    None => "none",
                }
                .into(),
                status: crate::routes::accounts::status_word(a).into(),
                health: crate::routes::backup_health::health_view(&state, a, &f.photos),
            })
            .collect(),
    };
    let owned_days = rows
        .iter()
        .filter(|r| r.2 == Some(icv_catalog::AccessRole::Owner))
        .map(|r| r.6)
        .min();
    if let Some(d) = owned_days.or_else(|| rows.iter().map(|r| r.6).min()) {
        sum.trash_days = d;
    }
    for (id, name, role, bytes, items, trash, _) in rows {
        let access = match role {
            Some(icv_catalog::AccessRole::Owner) => "owner",
            Some(icv_catalog::AccessRole::Viewer) | None => "viewer",
        };
        if access == "owner" {
            sum.freed_bytes += bytes;
            sum.only_in_vault_count += items;
            sum.trash_count += trash;
        }
        sum.accounts.push(AccountVault {
            id: id.to_string(),
            name,
            access: access.into(),
            freed_bytes: bytes,
            only_in_vault_count: items,
            trash_count: trash,
        });
    }
    Ok(Json(sum))
}

/// An account backing up under a root.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct RootAccount {
    pub id: String,
    pub name: String,
    pub backup_folder: String,
}

/// An allowed backup root and its disk.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct BackupRoot {
    pub path: String,
    pub total_bytes: u64,
    pub free_bytes: u64,
    /// Accounts whose backup folder is under it.
    pub accounts: Vec<RootAccount>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct BackupRootList {
    pub items: Vec<BackupRoot>,
}

/// Whether `folder` is under `root` (`<root>/...`).
fn under(folder: &str, root: &std::path::Path) -> bool {
    let f = std::path::Path::new(folder);
    f.starts_with(root) && f != root
}

async fn root_views(state: &AppState, list: Vec<PathBuf>) -> ApiResult<Vec<BackupRoot>> {
    let accounts = state.db(|c| c.reader()?.accounts()).await?;
    Ok(tokio::task::spawn_blocking(move || {
        list.into_iter()
            .map(|r| {
                let (total, free) = backup::disk_bytes(&r).unwrap_or((0, 0));
                BackupRoot {
                    path: r.display().to_string(),
                    total_bytes: total,
                    free_bytes: free,
                    accounts: accounts
                        .iter()
                        .filter(|a| under(&a.backup_dir, &r))
                        .map(|a| RootAccount {
                            id: a.id.to_string(),
                            name: a.display_name.clone(),
                            backup_folder: a.backup_dir.clone(),
                        })
                        .collect(),
                }
            })
            .collect()
    })
    .await?)
}

/// The folders under which accounts' backup folders may go, with their
/// disks and the accounts under each (administrators).
#[utoipa::path(get, path = "/api/v1/settings/roots", tag = "settings",
    responses((status = 200, body = BackupRootList), (status = 403, body = Problem)),
    security(("session" = [])))]
pub async fn list_roots(
    State(state): State<AppState>,
    _admin: Admin,
) -> ApiResult<Json<BackupRootList>> {
    let list = roots(&state).await?;
    Ok(Json(BackupRootList {
        items: root_views(&state, list).await?,
    }))
}

/// A folder to allow.
#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct NewRoot {
    pub path: String,
}

/// Folders of the system and of the service itself: never a root, nor
/// inside one of these trees.
const SYSTEM_TREES: &[&str] = &[
    "/etc", "/usr", "/proc", "/sys", "/dev", "/bin", "/sbin", "/lib", "/lib32", "/lib64", "/boot",
    "/run", "/root",
];
/// Folders that may hold roots, but are not one themselves (`/data` and
/// `/cache` are the container's usual data and cache folders).
const SYSTEM_EXACT: &[&str] = &[
    "/", "/var", "/tmp", "/home", "/opt", "/srv", "/mnt", "/media", "/data", "/cache",
];

fn root_refusal(code: &'static str, key: m::Key, path: &str) -> ApiError {
    ApiError::new(StatusCode::UNPROCESSABLE_ENTITY, "validation.failed").field_message(
        "path",
        code,
        Message::new(key).arg("path", path),
    )
}

/// Checks a root to allow; `current` are the roots allowed now.
fn check_new_root(path: &str, current: &[PathBuf], own: &[PathBuf]) -> ApiResult<PathBuf> {
    let t = path.trim();
    let t = if t.len() > 1 {
        t.trim_end_matches('/')
    } else {
        t
    };
    if !t.starts_with('/') {
        return Err(root_refusal("root.not_absolute", m::PATH_NOT_ABSOLUTE, t));
    }
    let p = backup::lexical(t)
        .map_err(|_| root_refusal("root.not_absolute", m::BACKUP_PATH_INVALID, t))?;
    let shown = p.display().to_string();
    // Also where the path really leads (a link on the way could lead
    // into a system folder), and the service's own data and cache
    // folders: neither them, inside them, nor around them.
    let real = std::fs::canonicalize(&p).ok();
    let real_own: Vec<PathBuf> = own
        .iter()
        .map(|o| std::fs::canonicalize(o).unwrap_or_else(|_| o.clone()))
        .collect();
    let system_at = |q: &std::path::Path, owns: &[PathBuf]| {
        SYSTEM_EXACT.iter().any(|s| q == std::path::Path::new(s))
            || SYSTEM_TREES.iter().any(|s| q.starts_with(s))
            || owns.iter().any(|o| o.starts_with(q) || q.starts_with(o))
    };
    if system_at(&p, own) || real.as_deref().is_some_and(|r| system_at(r, &real_own)) {
        return Err(root_refusal("root.system", m::ROOT_SYSTEM, &shown));
    }
    if let Some(other) = current
        .iter()
        .find(|c| p.starts_with(c) || c.starts_with(&p))
    {
        return Err(
            ApiError::new(StatusCode::UNPROCESSABLE_ENTITY, "validation.failed").field_message(
                "path",
                "root.overlaps",
                Message::new(m::ROOT_OVERLAPS)
                    .arg("path", shown.as_str())
                    .arg("other", other.display().to_string()),
            ),
        );
    }
    let checked = backup::check_root(&shown, &[])
        .map_err(|_| root_refusal("root.missing", m::ROOT_MISSING, &shown))?;
    if rustix::fs::access(&checked, rustix::fs::Access::WRITE_OK).is_err() {
        return Err(root_refusal(
            "root.not_writable",
            m::ROOT_NOT_WRITABLE,
            &shown,
        ));
    }
    Ok(checked)
}

/// Allows backups under a folder mounted into the container. Audited.
#[utoipa::path(post, path = "/api/v1/settings/roots", tag = "settings", request_body = NewRoot,
    responses((status = 201, body = BackupRoot), (status = 403, body = Problem), (status = 422, body = Problem)),
    security(("session" = []), ("csrf" = [])))]
pub async fn add_root(
    State(state): State<AppState>,
    Admin(s): Admin,
    ApiJson(req): ApiJson<NewRoot>,
) -> ApiResult<Response> {
    let mut current = roots(&state).await?;
    let own = vec![
        state.options().data_dir.clone(),
        state.engine().config().cache_dir.clone(),
    ];
    let path = req.path;
    let (checked, current2) = tokio::task::spawn_blocking(move || {
        check_new_root(&path, &current, &own).map(|p| (p, current))
    })
    .await??;
    current = current2;
    current.push(checked.clone());
    save_roots(&state, &s, current, "roots.add", &checked).await?;
    let view = root_views(&state, vec![checked]).await?.pop();
    Ok((StatusCode::CREATED, Json(view)).into_response())
}

async fn save_roots(
    state: &AppState,
    s: &crate::auth::SessionAuth,
    list: Vec<PathBuf>,
    action: &'static str,
    path: &std::path::Path,
) -> ApiResult<()> {
    let texts: Vec<String> = list.iter().map(|p| p.display().to_string()).collect();
    let actor = s.actor();
    let now = state.now_ms();
    let saved = texts.clone();
    state
        .db(move |c| {
            c.writer()?
                .set_setting(&actor, backup::SETTING, &saved, now)
        })
        .await?;
    backup::share_with_engine(state, &texts);
    crate::routes::session::audit(
        state,
        s.actor(),
        icv_catalog::AuditEntry::new(action)
            .detail(serde_json::json!({ "path": path.display().to_string() })),
    )
    .await;
    Ok(())
}

/// Which root to remove.
#[derive(Debug, Deserialize, IntoParams)]
#[serde(deny_unknown_fields)]
#[into_params(parameter_in = Query)]
pub struct RootQuery {
    pub path: String,
}

/// Stops allowing backups under a folder (its files stay). Not while
/// accounts back up under it, and not the last one. Audited.
#[utoipa::path(delete, path = "/api/v1/settings/roots", tag = "settings", params(RootQuery),
    responses((status = 204), (status = 403, body = Problem), (status = 404, body = Problem),
              (status = 409, body = Problem)),
    security(("session" = []), ("csrf" = [])))]
pub async fn remove_root(
    State(state): State<AppState>,
    Admin(s): Admin,
    ApiQuery(q): ApiQuery<RootQuery>,
) -> ApiResult<StatusCode> {
    let mut current = roots(&state).await?;
    let t = q.path.trim();
    let t = if t.len() > 1 {
        t.trim_end_matches('/')
    } else {
        t
    };
    let Some(pos) = current.iter().position(|r| r == std::path::Path::new(t)) else {
        return Err(ApiError::not_found());
    };
    let root = current[pos].clone();
    let shown = root.display().to_string();
    let r2 = root.clone();
    let count = state
        .db(move |c| {
            let r = c.reader()?;
            let mut n = 0;
            for a in r.accounts()? {
                let files_under = r
                    .files_config(a.id)?
                    .and_then(|f| f.dir)
                    .is_some_and(|d| under(&d, &r2));
                if under(&a.backup_dir, &r2) || files_under {
                    n += 1;
                }
            }
            Ok(n)
        })
        .await?;
    if count > 0 {
        let key = if count == 1 {
            m::ROOT_IN_USE_ONE
        } else {
            m::ROOT_IN_USE
        };
        return Err(ApiError::new(StatusCode::CONFLICT, "root.in_use")
            .with_message(Message::new(key).arg("count", count).arg("path", shown)));
    }
    if current.len() == 1 {
        return Err(ApiError::new(StatusCode::CONFLICT, "root.last"));
    }
    current.remove(pos);
    save_roots(&state, &s, current, "roots.remove", &root).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Which folder to list.
#[derive(Debug, Deserialize, IntoParams)]
#[serde(deny_unknown_fields)]
#[into_params(parameter_in = Query)]
pub struct FolderQuery {
    /// A root or a folder inside one; left out: the roots.
    pub path: Option<String>,
}

/// A folder a backup may go in.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct FolderEntry {
    pub path: String,
    pub free_bytes: Option<u64>,
    /// Already the backup folder of an account (or inside or around one).
    pub in_use: bool,
    /// That account's name, when the user may see it.
    pub in_use_by: Option<String>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct FolderList {
    /// The folder listed; null for the roots.
    pub path: Option<String>,
    pub items: Vec<FolderEntry>,
}

/// Lists the allowed roots, or the folders in one (for choosing a backup
/// folder). Administrators, and users while they may link accounts.
#[utoipa::path(get, path = "/api/v1/backup-folders", tag = "accounts", params(FolderQuery),
    responses((status = 200, body = FolderList), (status = 403, body = Problem), (status = 422, body = Problem)),
    security(("session" = [])))]
pub async fn list_folders(
    State(state): State<AppState>,
    SignedIn(s): SignedIn,
    ApiQuery(q): ApiQuery<FolderQuery>,
) -> ApiResult<Json<FolderList>> {
    let admin = s.user.role.is_admin();
    let me = s.user.id;
    let (allowed, accounts, mine) = state
        .db(move |c| {
            let r = c.reader()?;
            let allowed: bool = r
                .setting::<bool>(icv_catalog::SETTING_USERS_MAY_LINK)?
                .unwrap_or(true);
            let mine: Vec<AccountId> = r.user_grants(me)?.into_iter().map(|g| g.account).collect();
            Ok((allowed, r.accounts()?, mine))
        })
        .await?;
    if !admin && !allowed {
        return Err(ApiError::new(StatusCode::FORBIDDEN, "link.not_allowed"));
    }
    let roots = roots(&state).await?;
    let used = |p: &std::path::Path| -> (bool, Option<String>) {
        for a in &accounts {
            let d = std::path::Path::new(&a.backup_dir);
            if p.starts_with(d) || d.starts_with(p) {
                let visible = admin || mine.contains(&a.id);
                return (true, visible.then(|| a.display_name.clone()));
            }
        }
        (false, None)
    };
    let entry = |p: PathBuf| {
        let (in_use, by) = used(&p);
        FolderEntry {
            free_bytes: backup::free_bytes(&p),
            path: p.display().to_string(),
            in_use: in_use && !roots.contains(&p),
            in_use_by: by.filter(|_| !roots.contains(&p)),
        }
    };
    let Some(path) = q.path else {
        return Ok(Json(FolderList {
            path: None,
            items: roots.iter().cloned().map(entry).collect(),
        }));
    };
    let dir = backup::lexical(&path).map_err(|r| r.on("path"))?;
    let inside = roots.iter().any(|r| dir.starts_with(r));
    if !inside {
        return Err(backup::check_folder(&path, &roots).err().map_or_else(
            || ApiError::validation("path", "backup.path_invalid"),
            |r| r.on("path"),
        ));
    }
    if !roots.contains(&dir) {
        backup::check_folder(&path, &roots).map_err(|r| r.on("path"))?;
    }
    let d2 = dir.clone();
    let names = tokio::task::spawn_blocking(move || {
        let mut out = Vec::new();
        if let Ok(rd) = std::fs::read_dir(&d2) {
            for e in rd.flatten().take(2000) {
                let name = e.file_name().to_string_lossy().into_owned();
                if name.starts_with('.') {
                    continue;
                }
                // Real folders only: a link could lead out of the roots.
                if e.file_type().is_ok_and(|t| t.is_dir()) {
                    out.push(d2.join(name));
                }
            }
        }
        out.sort();
        out
    })
    .await?;
    Ok(Json(FolderList {
        path: Some(dir.display().to_string()),
        items: names.into_iter().map(entry).collect(),
    }))
}

/// A layout to preview.
#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct LayoutPreviewRequest {
    pub template: String,
    /// The photos folder: shown in front of the examples when given.
    pub backup_folder: Option<String>,
    /// An account folder: its `photos/` is shown in front of the examples
    /// (instead of `backupFolder`; addition).
    pub account_folder: Option<String>,
    /// The account's name as typed (linking, or changing it): fills
    /// `{account}` (addition).
    pub account_name: Option<String>,
    /// An existing account whose name fills `{account}` when no
    /// `accountName` is given (addition; one the caller may manage).
    pub account_id: Option<String>,
}

/// Where a few example files would go.
#[derive(Debug, Serialize, ToSchema)]
pub struct LayoutPreview {
    pub template: String,
    pub examples: Vec<String>,
}

/// Where a few example files would go with a file layout (`422
/// template.invalid` for one that cannot be used). `{account}` is the
/// account's name (`accountName`, else the account `accountId`'s), else
/// "iCloud".
#[utoipa::path(post, path = "/api/v1/accounts/layout-preview", tag = "accounts",
    request_body = LayoutPreviewRequest,
    responses((status = 200, body = LayoutPreview), (status = 422, body = Problem)),
    security(("session" = []), ("csrf" = [])))]
pub async fn layout_preview(
    State(state): State<AppState>,
    SignedIn(s): SignedIn,
    ApiJson(req): ApiJson<LayoutPreviewRequest>,
) -> ApiResult<Json<LayoutPreview>> {
    use icv_catalog::{FileKind, MediaKind};
    use icv_engine::layout::FileFacts;
    if req.template.len() > 300 {
        return Err(ApiError::validation("template", "template.invalid"));
    }
    let t = icv_engine::Template::parse(&req.template)
        .map_err(|_| ApiError::validation("template", "template.invalid"))?;
    // 2026-11-23 10:12 and 2025-08-10 18:40, local time.
    let samples: [(i64, &str, &str, MediaKind, Option<&str>); 3] = [
        (
            1_795_428_720_000,
            "IMG_5012.HEIC",
            "public.heic",
            MediaKind::Photo,
            None,
        ),
        (
            1_754_851_200_000,
            "IMG_3301.JPG",
            "public.jpeg",
            MediaKind::Photo,
            Some("Summer"),
        ),
        (
            1_735_732_800_000,
            "IMG_0420.MOV",
            "com.apple.quicktime-movie",
            MediaKind::Video,
            None,
        ),
    ];
    let account = match (
        req.account_name
            .as_deref()
            .map(str::trim)
            .filter(|n| !n.is_empty()),
        &req.account_id,
    ) {
        (Some(name), _) => name.chars().take(200).collect(),
        (None, Some(id)) => {
            crate::routes::accounts::load_managed(&state, &s, id)
                .await?
                .account
                .display_name
        }
        (None, None) => "iCloud".to_owned(),
    };
    let prefix = match (&req.account_folder, &req.backup_folder) {
        (Some(a), _) => backup::lexical(a)
            .ok()
            .map(|p| p.join(icv_catalog::PHOTOS_SUBFOLDER)),
        (None, Some(b)) => backup::lexical(b).ok(),
        (None, None) => None,
    }
    .map(|p| p.display().to_string());
    let examples = samples
        .iter()
        .enumerate()
        .map(|(i, (ms, name, uti, media, album))| {
            let item = format!("example-{i}");
            let rel = t.render(&FileFacts {
                local_ms: Some(*ms),
                filename: Some(name),
                kind: FileKind::Original,
                uti: Some(uti),
                album: *album,
                account: &account,
                media: *media,
                live: false,
                item: &item,
            });
            match &prefix {
                Some(p) => format!("{}/{rel}", p.trim_end_matches('/')),
                None => rel,
            }
        })
        .collect();
    Ok(Json(LayoutPreview {
        template: t.as_str().to_owned(),
        examples,
    }))
}

/// An account's backup folder on a root's disk.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct StorageAccount {
    pub id: String,
    pub name: String,
    /// `photosBytes` plus `filesBytes` under this root.
    pub used_bytes: i64,
    pub photos_bytes: i64,
    pub files_bytes: i64,
    pub disabled: bool,
}

/// An allowed backup root and its disk.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct StorageRoot {
    pub path: String,
    pub total_bytes: u64,
    pub free_bytes: u64,
    pub accounts: Vec<StorageAccount>,
}

/// Thumbnails, previews and Apple's renditions.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct StorageCache {
    pub path: String,
    pub used_bytes: u64,
}

/// Where the backups and the cache are, and how full their disks are.
#[derive(Debug, Serialize, ToSchema)]
pub struct StorageSummary {
    pub roots: Vec<StorageRoot>,
    pub cache: StorageCache,
    pub totals: StorageTotals,
}

/// Everything in three parts: photos, files, the cache.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct StorageTotals {
    pub photos_bytes: i64,
    pub files_bytes: i64,
    pub cache_bytes: u64,
}

/// Bytes of the regular files under `dir` (links not followed; at most
/// `limit` entries looked at).
fn tree_bytes(dir: &std::path::Path, limit: usize) -> u64 {
    let mut total = 0u64;
    let mut seen = 0usize;
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&d) else {
            continue;
        };
        for e in rd.flatten() {
            seen += 1;
            if seen > limit {
                return total;
            }
            let Ok(t) = e.file_type() else { continue };
            if t.is_dir() {
                stack.push(e.path());
            } else if t.is_file() {
                total += e.metadata().map(|m| m.len()).unwrap_or(0);
            }
        }
    }
    total
}

/// The backup roots with their disks and the accounts under each, and
/// the cache. Administrators.
#[utoipa::path(get, path = "/api/v1/storage", tag = "accounts",
    responses((status = 200, body = StorageSummary), (status = 403, body = Problem)),
    security(("session" = [])))]
pub async fn storage(
    State(state): State<AppState>,
    Admin(_admin): Admin,
) -> ApiResult<Json<StorageSummary>> {
    let roots = roots(&state).await?;
    let accounts = state
        .db(|c| {
            let r = c.reader()?;
            let mut out = Vec::new();
            for a in r.accounts()? {
                let used = r.account_figures(a.id)?.backup_bytes;
                let files = r.drive_figures(a.id)?.stored_bytes;
                let dir = r.files_config(a.id)?.and_then(|c| c.dir);
                out.push((a, used, files, dir));
            }
            Ok(out)
        })
        .await?;
    let cache_dir = state.engine().config().cache_dir.clone();
    let summary = tokio::task::spawn_blocking(move || {
        let roots = roots
            .into_iter()
            .map(|root| {
                let (total, free) = backup::disk_bytes(&root).unwrap_or((0, 0));
                StorageRoot {
                    path: root.display().to_string(),
                    total_bytes: total,
                    free_bytes: free,
                    accounts: accounts
                        .iter()
                        .filter_map(|(a, used, files, dir)| {
                            let photos_here =
                                std::path::Path::new(&a.backup_dir).starts_with(&root);
                            let files_here = dir
                                .as_ref()
                                .is_some_and(|d| std::path::Path::new(d).starts_with(&root));
                            if !photos_here && !files_here {
                                return None;
                            }
                            let p = if photos_here { *used } else { 0 };
                            let f = if files_here { *files } else { 0 };
                            Some(StorageAccount {
                                id: a.id.to_string(),
                                name: a.display_name.clone(),
                                used_bytes: p + f,
                                photos_bytes: p,
                                files_bytes: f,
                                disabled: !a.enabled,
                            })
                        })
                        .collect(),
                }
            })
            .collect();
        let cache_bytes = tree_bytes(&cache_dir, 1_000_000);
        StorageSummary {
            totals: StorageTotals {
                photos_bytes: accounts.iter().map(|(_, used, _, _)| *used).sum(),
                files_bytes: accounts.iter().map(|(_, _, f, _)| *f).sum(),
                cache_bytes,
            },
            roots,
            cache: StorageCache {
                path: cache_dir.display().to_string(),
                used_bytes: cache_bytes,
            },
        }
    })
    .await?;
    Ok(Json(summary))
}

/// Something that happened to the backups or to access.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ActivityItem {
    pub id: String,
    pub at: String,
    /// `ok`, `sync`, `neutral` or `err`.
    pub tone: String,
    /// An English message key.
    pub message: String,
    #[schema(value_type = Object)]
    pub args: serde_json::Map<String, serde_json::Value>,
    pub account_id: Option<String>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct ActivityList {
    pub items: Vec<ActivityItem>,
}

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct ActivityQuery {
    /// 1 to 50 (default 10).
    pub limit: Option<usize>,
}

/// The overview's recent activity, newest first: syncs that finished,
/// started for the first time or failed, and viewers added. The audit log
/// keeps the full record. Administrators.
#[utoipa::path(get, path = "/api/v1/activity", tag = "accounts", params(ActivityQuery),
    responses((status = 200, body = ActivityList), (status = 403, body = Problem)),
    security(("session" = [])))]
pub async fn activity(
    State(state): State<AppState>,
    Admin(_admin): Admin,
    ApiQuery(q): ApiQuery<ActivityQuery>,
) -> ApiResult<Json<ActivityList>> {
    use crate::messages as m;
    use crate::util::rfc3339;
    use icv_catalog::RunStatus;
    let limit = q.limit.unwrap_or(10).clamp(1, 50);
    let items = state
        .db(move |c| {
            let r = c.reader()?;
            let users: std::collections::HashMap<_, _> = r
                .users()?
                .into_iter()
                .map(|u| (u.id, u.username))
                .collect();
            let accounts = r.accounts()?;
            let names: std::collections::HashMap<_, _> = accounts
                .iter()
                .map(|a| (a.id, a.display_name.clone()))
                .collect();
            let mut items: Vec<(i64, ActivityItem)> = Vec::new();
            let mut item = |at: i64, id: String, tone: &str, key: m::Key, args: serde_json::Value, account: Option<AccountId>| {
                items.push((
                    at,
                    ActivityItem {
                        id,
                        at: rfc3339(at),
                        tone: tone.into(),
                        message: key.text().into(),
                        args: match args {
                            serde_json::Value::Object(o) => o,
                            _ => serde_json::Map::new(),
                        },
                        account_id: account.map(|a| a.to_string()),
                    },
                ));
            };
            for a in &accounts {
                let runs = r.sync_runs(a.id, None, limit)?;
                let first_real = runs
                    .iter()
                    .filter(|x| x.kind != icv_catalog::RunKind::DryRun)
                    .min_by_key(|x| x.id.get());
                for run in &runs {
                    if run.kind == icv_catalog::RunKind::DryRun {
                        continue;
                    }
                    let name = a.display_name.clone();
                    let id = format!("run-{}", run.id);
                    match run.status {
                        RunStatus::Succeeded => item(
                            run.finished_at.unwrap_or(run.started_at),
                            id,
                            "ok",
                            m::ACTIVITY_SYNC_DONE,
                            serde_json::json!({
                                "account": name,
                                "added": run.counts["apply"]["assets_new"].as_u64().unwrap_or(0),
                                "updated": run.counts["apply"]["assets_changed"].as_u64().unwrap_or(0),
                            }),
                            Some(a.id),
                        ),
                        RunStatus::Failed => item(
                            run.finished_at.unwrap_or(run.started_at),
                            id,
                            "err",
                            if run.error_code.as_deref() == Some("sync.disk_full") {
                                m::ACTIVITY_DISK_FULL
                            } else {
                                m::ACTIVITY_SYNC_FAILED
                            },
                            serde_json::json!({ "account": name }),
                            Some(a.id),
                        ),
                        RunStatus::Running
                            if first_real.is_some_and(|f| f.id == run.id)
                                && a.last_success_at.is_none() =>
                        {
                            item(
                                run.started_at,
                                id,
                                "sync",
                                m::NOTE_SYNC_STARTED_TITLE,
                                serde_json::json!({ "account": name }),
                                Some(a.id),
                            );
                        }
                        _ => {}
                    }
                }
            }
            let grants = r.audit_log(&icv_catalog::AuditFilter {
                account: None,
                actions: &[icv_catalog::AuditAction::Exact("access.grant".into())],
                actor: None,
                acting_as: None,
                person: None,
                acting: None,
                since: None,
                before: None,
                limit,
            })?;
            for g in grants {
                if g.detail.get("role").and_then(serde_json::Value::as_str) != Some("viewer") {
                    continue;
                }
                // The names written with the entry (people may be gone).
                let target = g
                    .detail
                    .get("targetName")
                    .and_then(serde_json::Value::as_str)
                    .map(str::to_owned)
                    .or_else(|| {
                        g.target_id
                            .and_then(|t| users.get(&icv_catalog::UserId::new(t)).cloned())
                    })
                    .unwrap_or_default();
                let actor = g
                    .actor_name
                    .clone()
                    .or_else(|| g.actor_user.and_then(|u| users.get(&u).cloned()))
                    .unwrap_or_default();
                let account = g.account.and_then(|a| names.get(&a).cloned()).unwrap_or_default();
                item(
                    g.at,
                    format!("audit-{}", g.id),
                    "neutral",
                    m::ACTIVITY_VIEWER,
                    serde_json::json!({ "actor": actor, "target": target, "account": account }),
                    g.account,
                );
            }
            items.sort_by_key(|a| std::cmp::Reverse(a.0));
            items.truncate(limit);
            Ok(items.into_iter().map(|(_, i)| i).collect())
        })
        .await?;
    Ok(Json(ActivityList { items }))
}
