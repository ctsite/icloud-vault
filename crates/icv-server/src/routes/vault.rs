//! The vault in numbers, the allowed backup folders (administrators), the
//! folders a backup may go in, and a preview of the file layout.

use std::path::PathBuf;

use axum::Json;
use axum::extract::State;
use icv_catalog::AccountId;
use serde::{Deserialize, Serialize};
use utoipa::{IntoParams, ToSchema};

use crate::auth::{Admin, SignedIn};
use crate::backup::{self, RootView};
use crate::error::{ApiError, ApiResult, Problem};
use crate::extract::{ApiJson, ApiQuery};
use crate::state::AppState;
use crate::util::now_ms;

/// The allowed backup roots now.
pub async fn roots(state: &AppState) -> ApiResult<Vec<PathBuf>> {
    let stored = state
        .db(|c| c.reader()?.setting::<Vec<String>>(backup::SETTING))
        .await?;
    Ok(backup::effective(stored, &state.options().photo_roots))
}

/// One account's share of the vault.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AccountVault {
    pub id: String,
    pub name: String,
    /// `owner`, `viewer` or `all`.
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
    /// Of the accounts the user owns: items in the vault's trash.
    pub trash_count: i64,
    /// Every account whose photos the user sees, as far as they see
    /// them (hidden photos count only after the password was entered
    /// again).
    pub accounts: Vec<AccountVault>,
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
    let rows = state
        .db(move |c| {
            let r = c.reader()?;
            let only = r.vault_only(&viewer)?;
            let mut out = Vec::new();
            for v in only {
                let Some(a) = r.account(v.account)? else {
                    continue;
                };
                let trash = r.account_figures(v.account)?.trash;
                let role = r
                    .account_grants(v.account)?
                    .into_iter()
                    .find(|g| g.user == me)
                    .map(|g| g.role);
                out.push((a.id, a.display_name, role, v.bytes, v.items, trash));
            }
            Ok(out)
        })
        .await?;
    let mut sum = VaultSummary {
        freed_bytes: 0,
        only_in_vault_count: 0,
        trash_count: 0,
        accounts: Vec::new(),
    };
    for (id, name, role, bytes, items, trash) in rows {
        let access = match role {
            Some(icv_catalog::AccessRole::Owner) => "owner",
            Some(icv_catalog::AccessRole::Viewer) => "viewer",
            None => "all",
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

/// The allowed backup folders.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct BackupRoots {
    pub roots: Vec<RootView>,
    /// The photo folders mounted into the container: roots must lie inside
    /// one (empty: any folder).
    pub mounts: Vec<String>,
    /// The roots were never set: the mounts are used.
    pub from_mounts: bool,
}

/// The allowed backup folders (administrators).
#[utoipa::path(get, path = "/api/v1/settings/backup-roots", tag = "settings",
    responses((status = 200, body = BackupRoots), (status = 403, body = Problem)),
    security(("session" = [])))]
pub async fn get_backup_roots(
    State(state): State<AppState>,
    _admin: Admin,
) -> ApiResult<Json<BackupRoots>> {
    let stored = state
        .db(|c| c.reader()?.setting::<Vec<String>>(backup::SETTING))
        .await?;
    let from_mounts = stored.is_none();
    let list = backup::effective(stored, &state.options().photo_roots);
    Ok(Json(BackupRoots {
        roots: list.iter().map(|p| backup::root_view(p)).collect(),
        mounts: state
            .options()
            .photo_roots
            .iter()
            .map(|p| p.display().to_string())
            .collect(),
        from_mounts,
    }))
}

/// New allowed backup folders.
#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct BackupRootsChange {
    pub roots: Vec<String>,
}

/// Sets the allowed backup folders: existing folders, inside the mounts,
/// not through symbolic links. Accounts already elsewhere keep syncing
/// where they are.
#[utoipa::path(put, path = "/api/v1/settings/backup-roots", tag = "settings",
    request_body = BackupRootsChange,
    responses((status = 200, body = BackupRoots), (status = 403, body = Problem), (status = 422, body = Problem)),
    security(("session" = []), ("csrf" = [])))]
pub async fn set_backup_roots(
    State(state): State<AppState>,
    Admin(s): Admin,
    ApiJson(req): ApiJson<BackupRootsChange>,
) -> ApiResult<Json<BackupRoots>> {
    if req.roots.len() > 32 {
        return Err(ApiError::validation("roots", "value.invalid"));
    }
    let mounts = state.options().photo_roots.clone();
    let mut list: Vec<String> = Vec::new();
    for (i, r) in req.roots.iter().enumerate() {
        let p = backup::check_root(r, &mounts).map_err(|e| e.on(&format!("roots[{i}]")))?;
        let t = p.display().to_string();
        if !list.contains(&t) {
            list.push(t);
        }
    }
    let actor = s.actor();
    let now = now_ms();
    state
        .db(move |c| c.writer()?.set_setting(&actor, backup::SETTING, &list, now))
        .await?;
    get_backup_roots(State(state), Admin(s)).await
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
        return Err(ApiError::new(http::StatusCode::FORBIDDEN, "link.disabled"));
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
    /// Shown in front of the examples when given.
    pub backup_folder: Option<String>,
}

/// Where a few example files would go.
#[derive(Debug, Serialize, ToSchema)]
pub struct LayoutPreview {
    pub template: String,
    pub examples: Vec<String>,
}

/// Where a few example files would go with a file layout (`422
/// template.invalid` for one that cannot be used).
#[utoipa::path(post, path = "/api/v1/accounts/layout-preview", tag = "accounts",
    request_body = LayoutPreviewRequest,
    responses((status = 200, body = LayoutPreview), (status = 422, body = Problem)),
    security(("session" = []), ("csrf" = [])))]
pub async fn layout_preview(
    State(_state): State<AppState>,
    SignedIn(_s): SignedIn,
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
    let prefix = req
        .backup_folder
        .as_deref()
        .and_then(|b| backup::lexical(b).ok())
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
                account: "iCloud",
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
