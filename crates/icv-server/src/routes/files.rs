//! Files: the backup of iCloud Drive (`docs/api/files.md`). The drives a
//! caller sees, their folders, an item's details, its content, preview,
//! text and kept versions, ZIP archives of a selection, removing from the
//! vault, the files' own trash and what left iCloud, search, and each
//! account's files settings.
//!
//! Every read goes through the catalog with the caller's `Viewer`, which
//! narrows it to the accounts whose files the caller sees (the owner,
//! viewers with files; API tokens with `drive:read`).
//! Anything else answers `404 not_found`, the same as what does not exist.
//! Contents are served from the paths the catalog recorded, opened below
//! the account's files folder without following links; `view` sends only
//! types a browser shows safely (PDF, images, video, audio), never HTML or
//! SVG, and `content` is always an attachment.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::time::{Duration, Instant};

use axum::Json;
use axum::extract::State;
use axum::response::{IntoResponse, Response};
use http::{HeaderMap, StatusCode};
use icv_catalog::{
    AccountId, AccountStatus, Area, Crumb, DriveEntry, DriveFigures, DriveItemId, DriveKind,
    DriveRow, DriveSort, FileState, FilesConfig, IcloudState, UserId,
};
use icv_engine::{EstimateError, FILES_UNAVAILABLE, FilesOptions, FilesPurge};
use serde::{Deserialize, Serialize};
use utoipa::{IntoParams, ToSchema};

use crate::auth::{Caller, SignedIn};
use crate::error::{ApiError, ApiResult, Problem};
use crate::extract::{ApiJson, ApiPath, ApiQuery};
use crate::files::{self, Caching, Serve};
use crate::routes::library::viewer_of;
use crate::routes::photos::ArchiveEntry;
use crate::routes::views::UserSummary;
use crate::state::AppState;
use crate::util::{hex, now_ms, random_token, rfc3339, rfc3339_opt, sha256};
use crate::zip::DosTime;

/// Items a request may name.
const MAX_IDS: usize = 10_000;
/// Items an archive request may name.
const MAX_ZIP_IDS: usize = 1_000;
/// Over this many files or bytes an archive is confirmed first.
const ZIP_CONFIRM_FILES: u64 = 1_000;
const ZIP_CONFIRM_BYTES: u64 = 2 * 1024 * 1024 * 1024;
/// How much of a text file is shown.
const TEXT_LIMIT: u64 = 1024 * 1024;
/// How long an archive ticket lasts, and how many a caller may hold.
const TICKET_LIFETIME: Duration = Duration::from_secs(10 * 60);
const TICKETS_PER_CALLER: usize = 20;

// ---------------------------------------------------------------------------
// Kinds of files

/// The media type an extension suggests.
pub fn content_type_of(ext: Option<&str>) -> Option<&'static str> {
    Some(match ext?.to_ascii_lowercase().as_str() {
        "pdf" => "application/pdf",
        "jpg" | "jpeg" => "image/jpeg",
        "png" => "image/png",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "heic" => "image/heic",
        "heif" => "image/heif",
        "tif" | "tiff" => "image/tiff",
        "bmp" => "image/bmp",
        "svg" => "image/svg+xml",
        "mov" => "video/quicktime",
        "mp4" | "m4v" => "video/mp4",
        "webm" => "video/webm",
        "mp3" => "audio/mpeg",
        "m4a" | "aac" => "audio/mp4",
        "wav" => "audio/wav",
        "ogg" | "oga" => "audio/ogg",
        "flac" => "audio/flac",
        "txt" | "text" | "log" => "text/plain",
        "md" | "markdown" => "text/markdown",
        "csv" => "text/csv",
        "tsv" => "text/tab-separated-values",
        "json" => "application/json",
        "xml" => "application/xml",
        "html" | "htm" => "text/html",
        "css" => "text/css",
        "js" => "text/javascript",
        "rtf" => "application/rtf",
        "zip" => "application/zip",
        "pages" => "application/vnd.apple.pages",
        "numbers" => "application/vnd.apple.numbers",
        "key" => "application/vnd.apple.keynote",
        "doc" => "application/msword",
        "docx" => "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
        "xls" => "application/vnd.ms-excel",
        "xlsx" => "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        "ppt" => "application/vnd.ms-powerpoint",
        "pptx" => "application/vnd.openxmlformats-officedocument.presentationml.presentation",
        _ => return None,
    })
}

/// What a preview of a file is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PreviewKind {
    /// An image a browser shows as it is.
    Image,
    /// An image shown through a JPEG or WebP of it.
    ImageConverted,
    Pdf,
    Video,
    Audio,
    Text,
    None,
}

impl PreviewKind {
    fn word(self) -> &'static str {
        match self {
            Self::Image | Self::ImageConverted => "image",
            Self::Pdf => "pdf",
            Self::Video => "video",
            Self::Audio => "audio",
            Self::Text => "text",
            Self::None => "none",
        }
    }
}

fn kind_by_extension(ext: Option<&str>) -> PreviewKind {
    match ext.map(str::to_ascii_lowercase).as_deref() {
        Some("jpg" | "jpeg" | "png" | "gif" | "webp") => PreviewKind::Image,
        Some("heic" | "heif" | "tif" | "tiff" | "bmp" | "dng" | "cr2" | "cr3" | "nef" | "arw") => {
            PreviewKind::ImageConverted
        }
        Some("pdf") => PreviewKind::Pdf,
        Some("mp4" | "m4v" | "mov" | "webm") => PreviewKind::Video,
        Some("mp3" | "m4a" | "aac" | "wav" | "ogg" | "oga" | "flac") => PreviewKind::Audio,
        Some(
            "txt" | "text" | "log" | "md" | "markdown" | "csv" | "tsv" | "json" | "xml" | "yaml"
            | "yml" | "ini" | "conf" | "cfg" | "toml" | "sh" | "py" | "rs" | "js" | "ts" | "swift"
            | "c" | "h" | "cpp" | "java" | "go" | "rb" | "css" | "html" | "htm" | "sql",
        ) => PreviewKind::Text,
        _ => PreviewKind::None,
    }
}

/// The media type `view` sends for a kind (never one a browser would run).
fn view_type(kind: PreviewKind, ext: Option<&str>) -> &'static str {
    match kind {
        PreviewKind::Image | PreviewKind::Video | PreviewKind::Audio | PreviewKind::Pdf => {
            match content_type_of(ext) {
                Some(t)
                    if t != "image/svg+xml"
                        && (t.starts_with("image/")
                            || t.starts_with("video/")
                            || t.starts_with("audio/")
                            || t == "application/pdf") =>
                {
                    t
                }
                _ => "application/octet-stream",
            }
        }
        _ => "application/octet-stream",
    }
}

// ---------------------------------------------------------------------------
// Views

/// A folder or a file.
#[derive(Debug, Clone, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct FileItemView {
    pub id: String,
    pub account_id: String,
    /// `folder` or `file`.
    pub kind: String,
    pub name: String,
    pub extension: Option<String>,
    pub content_type: Option<String>,
    pub app_folder: bool,
    pub size: Option<i64>,
    pub item_count: Option<i64>,
    pub modified_at: Option<String>,
    pub created_at: Option<String>,
    pub in_icloud: bool,
    /// `ready` (folders), `pending`, `downloading`, `verified`,
    /// `downloaded`, `failed`, `skipped`.
    pub state: String,
    /// `image`, `pdf`, `video`, `audio`, `text`, `none`.
    pub preview: String,
    pub thumb: Option<ThumbLink>,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct ThumbLink {
    pub url: String,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct CrumbView {
    pub id: String,
    pub name: String,
}

fn crumbs_view(c: &[Crumb]) -> Vec<CrumbView> {
    c.iter()
        .map(|c| CrumbView {
            id: c.id.to_string(),
            name: c.name.clone(),
        })
        .collect()
}

use icv_engine::{RenditionPurpose, apple_thumb_path};

/// Where a thumbnail or preview made here is kept in the cache.
fn local_rendition_path(e: &DriveEntry, purpose: &str) -> Option<String> {
    let sha = e.content.as_ref()?.sha256.as_ref()?;
    Some(format!(
        "drive/{}/{:03}/{}-{}-{purpose}",
        e.account.get(),
        e.id.get().rem_euclid(1000),
        e.id.get(),
        &hex(sha)[..16]
    ))
}

/// What is known about an item for its view: its preview kind, and
/// whether a thumbnail can be given.
struct Facts {
    preview: PreviewKind,
    thumb: Option<String>,
}

fn facts(state: &AppState, e: &DriveEntry) -> Facts {
    if e.kind == DriveKind::Folder {
        return Facts {
            preview: PreviewKind::None,
            thumb: None,
        };
    }
    let on_nas = e.content.is_some();
    let cache = state.engine().config().cache_dir.clone();
    let apple = e
        .thumb_checksum
        .as_deref()
        .map(|c| apple_thumb_path(e.account, e.id, c))
        .filter(|p| cache.join(p).is_file());
    let by_ext = kind_by_extension(e.extension.as_deref());
    let media = state.engine().has_media();
    let preview = if !on_nas {
        PreviewKind::None
    } else {
        match by_ext {
            PreviewKind::ImageConverted if apple.is_none() && !media => PreviewKind::None,
            k => k,
        }
    };
    let version = e
        .content
        .as_ref()
        .and_then(|c| c.sha256.as_ref())
        .map(|s| hex(s)[..12].to_owned());
    let thumb = if !on_nas {
        None
    } else if let Some(p) = &apple {
        Some(hex(&sha256(p.as_bytes()))[..12].to_owned())
    } else if media
        && matches!(
            by_ext,
            PreviewKind::Image | PreviewKind::ImageConverted | PreviewKind::Video
        )
    {
        version
    } else {
        None
    };
    Facts {
        preview,
        thumb: thumb.map(|v| format!("/api/v1/files/items/{}/thumb?v={v}", e.id)),
    }
}

fn state_word(e: &DriveEntry) -> String {
    match e.file_state() {
        None => "ready".into(),
        Some(FileState::Removed) => "skipped".into(),
        Some(s) => s.as_str().into(),
    }
}

fn item_view(state: &AppState, e: &DriveEntry, item_count: Option<i64>) -> FileItemView {
    let f = facts(state, e);
    FileItemView {
        id: e.id.to_string(),
        account_id: e.account.to_string(),
        kind: e.kind.as_str().into(),
        name: e.name.clone(),
        extension: if e.kind == DriveKind::File {
            e.extension.clone()
        } else {
            None
        },
        content_type: if e.kind == DriveKind::File {
            content_type_of(e.extension.as_deref()).map(str::to_owned)
        } else {
            None
        },
        app_folder: e.app_folder,
        size: if e.kind == DriveKind::File {
            e.size.or(e.content.as_ref().map(|c| c.size))
        } else {
            None
        },
        item_count: if e.kind == DriveKind::Folder {
            item_count
        } else {
            None
        },
        modified_at: rfc3339_opt(e.modified_ms),
        created_at: rfc3339_opt(e.created_ms),
        in_icloud: e.icloud_state == IcloudState::Present,
        state: state_word(e),
        preview: f.preview.word().into(),
        thumb: f.thumb.map(|url| ThumbLink { url }),
    }
}

fn drive_id(text: &str) -> ApiResult<DriveItemId> {
    text.trim()
        .parse::<i64>()
        .ok()
        .filter(|n| *n > 0)
        .map(DriveItemId::new)
        .ok_or_else(ApiError::not_found)
}

fn parse_ids(ids: &[String], max: usize) -> ApiResult<Vec<DriveItemId>> {
    if ids.is_empty() || ids.len() > max {
        return Err(ApiError::validation("ids", "value.invalid"));
    }
    let mut out = Vec::with_capacity(ids.len());
    let mut seen = HashSet::new();
    for t in ids {
        let id = drive_id(t)?;
        if seen.insert(id) {
            out.push(id);
        }
    }
    Ok(out)
}

fn parse_accounts(text: Option<&str>) -> ApiResult<Option<Vec<AccountId>>> {
    let Some(t) = text.filter(|t| !t.trim().is_empty()) else {
        return Ok(None);
    };
    let mut out = Vec::new();
    for part in t.split(',') {
        let n = part
            .trim()
            .parse::<i64>()
            .map_err(|_| ApiError::validation("accounts", "value.invalid"))?;
        out.push(AccountId::new(n));
    }
    Ok(Some(out))
}

fn parse_offset(after: Option<&str>) -> ApiResult<usize> {
    match after {
        None | Some("") => Ok(0),
        Some(t) => t.parse::<usize>().map_err(|_| ApiError::not_found()),
    }
}

fn limit_of(limit: Option<usize>, default: usize, max: usize) -> ApiResult<usize> {
    match limit {
        None => Ok(default),
        Some(n) if (1..=max).contains(&n) => Ok(n),
        Some(_) => Err(ApiError::validation("limit", "value.invalid")),
    }
}

/// The root of an item's files folder.
async fn files_root(state: &AppState, account: AccountId) -> ApiResult<PathBuf> {
    let cfg = state
        .db(move |c| c.reader()?.files_config(account))
        .await?
        .and_then(|c| c.dir)
        .ok_or_else(ApiError::not_found)?;
    Ok(PathBuf::from(cfg))
}

async fn entry_of(state: &AppState, caller: &Caller, id: DriveItemId) -> ApiResult<DriveEntry> {
    let viewer = viewer_of(caller)?;
    state
        .db(move |c| c.reader()?.drive_entries(&viewer, &[id]))
        .await?
        .pop()
        .flatten()
        .ok_or_else(ApiError::not_found)
}

async fn users_by_id(state: &AppState) -> ApiResult<HashMap<UserId, UserSummary>> {
    Ok(state
        .db(|c| c.reader()?.users())
        .await?
        .iter()
        .map(|u| (u.id, UserSummary::from(u)))
        .collect())
}

// ---------------------------------------------------------------------------
// Locations

#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct DriveLocationView {
    pub account_id: String,
    pub name: String,
    pub owner: Option<UserSummary>,
    /// `off`, `first_sync`, `ok`, `needs_reauth`, `unavailable`.
    pub state: String,
    pub root_id: Option<String>,
    pub file_count: i64,
    pub bytes: i64,
    pub can_manage: bool,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct CountView {
    pub count: i64,
}

#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct LocationsView {
    pub drives: Vec<DriveLocationView>,
    pub left_icloud: CountView,
    pub trash: CountView,
}

/// The word for a drive's state.
pub(crate) fn drive_state(config: &FilesConfig, status: AccountStatus) -> &'static str {
    if !config.enabled {
        "off"
    } else if config.state.as_deref() == Some(FILES_UNAVAILABLE) {
        "unavailable"
    } else if status == AccountStatus::NeedsReauth {
        "needs_reauth"
    } else if config.first_sync_at.is_none() {
        "first_sync"
    } else {
        "ok"
    }
}

/// The drives the caller sees, and the counts of the files' trash and of
/// what left iCloud in the last 30 days.
#[utoipa::path(get, path = "/api/v1/files/locations", tag = "files",
    responses((status = 200, body = LocationsView), (status = 403, body = Problem)),
    security(("session" = []), ("bearer" = [])))]
pub async fn files_locations(
    State(state): State<AppState>,
    caller: Caller,
) -> ApiResult<Json<LocationsView>> {
    let viewer = viewer_of(&caller)?;
    let since = now_ms() - 30 * 86_400_000;
    let me = match &caller {
        Caller::User(s) => Some(s.user.clone()),
        Caller::Token(_) => None,
    };
    let (locs, counts, statuses, owners) = state
        .db(move |c| {
            let r = c.reader()?;
            let locs = r.drive_locations(&viewer)?;
            let counts = r.drive_list_counts(&viewer, since)?;
            let mut statuses = HashMap::new();
            let mut owners = HashMap::new();
            for l in &locs {
                if let Some(a) = r.account(l.account)? {
                    statuses.insert(l.account, a.status);
                }
                if let Some(o) = l.owner
                    && let Some(u) = r.user(o)?
                {
                    owners.insert(l.account, UserSummary::from(&u));
                }
            }
            Ok((locs, counts, statuses, owners))
        })
        .await?;
    let drives = locs
        .into_iter()
        .map(|l| {
            let status = statuses
                .get(&l.account)
                .copied()
                .unwrap_or(AccountStatus::Ok);
            let can_manage = me
                .as_ref()
                .is_some_and(|u| u.role.is_admin() || l.owner == Some(u.id));
            DriveLocationView {
                account_id: l.account.to_string(),
                state: drive_state(&l.config, status).into(),
                root_id: l.root.map(|r| r.to_string()),
                owner: owners.get(&l.account).cloned(),
                name: l.name,
                file_count: l.files,
                bytes: l.bytes,
                can_manage,
            }
        })
        .collect();
    Ok(Json(LocationsView {
        drives,
        left_icloud: CountView {
            count: i64::try_from(counts.0).unwrap_or(0),
        },
        trash: CountView {
            count: i64::try_from(counts.1).unwrap_or(0),
        },
    }))
}

// ---------------------------------------------------------------------------
// Folders

#[derive(Debug, Deserialize, IntoParams)]
#[serde(rename_all = "camelCase")]
#[into_params(parameter_in = Query)]
pub struct FolderParams {
    /// `name` (default), `modified`, `size`, `kind`.
    pub sort: Option<String>,
    /// `asc` or `desc`.
    pub order: Option<String>,
    pub after: Option<String>,
    /// 1 to 500, default 200.
    pub limit: Option<usize>,
}

#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct FolderView {
    #[serde(flatten)]
    pub item: FileItemView,
    pub path: Vec<CrumbView>,
}

#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct FolderPageView {
    pub folder: FolderView,
    pub items: Vec<FileItemView>,
    pub next: Option<String>,
    pub total: i64,
}

/// A folder and a page of what is in it (folders first).
#[utoipa::path(get, path = "/api/v1/files/folders/{id}", tag = "files",
    params(("id" = String, Path), FolderParams),
    responses((status = 200, body = FolderPageView), (status = 404, body = Problem), (status = 422, body = Problem)),
    security(("session" = []), ("bearer" = [])))]
pub async fn files_folder(
    State(state): State<AppState>,
    caller: Caller,
    ApiPath(id): ApiPath<String>,
    ApiQuery(q): ApiQuery<FolderParams>,
) -> ApiResult<Json<FolderPageView>> {
    let id = drive_id(&id)?;
    let sort = match q.sort.as_deref() {
        None | Some("name") => DriveSort::Name,
        Some("modified") => DriveSort::Modified,
        Some("size") => DriveSort::Size,
        Some("kind") => DriveSort::Kind,
        Some(_) => return Err(ApiError::validation("sort", "value.invalid")),
    };
    let desc = match q.order.as_deref() {
        None => matches!(sort, DriveSort::Modified | DriveSort::Size),
        Some("asc") => false,
        Some("desc") => true,
        Some(_) => return Err(ApiError::validation("order", "value.invalid")),
    };
    let offset = parse_offset(q.after.as_deref())?;
    let limit = limit_of(q.limit, 200, 500)?;
    let viewer = viewer_of(&caller)?;
    let page = state
        .db(move |c| {
            c.reader()?
                .drive_folder(&viewer, id, sort, desc, offset, limit)
        })
        .await?
        .ok_or_else(ApiError::not_found)?;
    if offset > 0 && offset > page.total {
        return Err(ApiError::not_found());
    }
    let count = i64::try_from(page.total).unwrap_or(0);
    Ok(Json(FolderPageView {
        folder: FolderView {
            item: item_view(&state, &page.folder, Some(count)),
            path: crumbs_view(&page.path),
        },
        items: page
            .items
            .iter()
            .map(|(e, n)| item_view(&state, e, Some(*n)))
            .collect(),
        next: page.next.map(|n| n.to_string()),
        total: count,
    }))
}

// ---------------------------------------------------------------------------
// Details

#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct FileVersionView {
    pub id: String,
    pub size: i64,
    pub modified_at: Option<String>,
    pub replaced_at: String,
    pub purge_at: String,
    pub url: String,
}

#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AccountRef {
    pub id: String,
    pub name: String,
}

#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct FileDetailView {
    #[serde(flatten)]
    pub item: FileItemView,
    pub path: Vec<CrumbView>,
    pub account: AccountRef,
    pub backup_path: Option<String>,
    /// `present`, `recently_deleted`, `gone`.
    pub icloud_state: String,
    pub left_icloud_at: Option<String>,
    /// In iCloud's Recently Deleted: when iCloud empties it from there.
    pub icloud_expires_at: Option<String>,
    /// `matched` or `unchecked`; null while not on the NAS.
    pub checksum: Option<String>,
    pub sha256: Option<String>,
    pub trashed_at: Option<String>,
    pub trashed_by: Option<UserSummary>,
    pub purge_at: Option<String>,
    pub versions: Vec<FileVersionView>,
    pub content_url: Option<String>,
    pub view_url: Option<String>,
    pub text_url: Option<String>,
    pub can_remove: bool,
}

/// Whether the caller may change the files of an account: its owner only,
/// whatever their role.
fn may_change(r: &icv_catalog::Reader<'_>, caller: &Caller, account: AccountId) -> bool {
    let Caller::User(s) = caller else {
        return false;
    };
    r.account_grants(account).is_ok_and(|g| {
        g.iter()
            .any(|g| g.user == s.user.id && g.role == icv_catalog::AccessRole::Owner)
    })
}

/// One item in full: where it is, where it is stored, its checksum and its
/// kept versions.
#[utoipa::path(get, path = "/api/v1/files/items/{id}", tag = "files",
    params(("id" = String, Path)),
    responses((status = 200, body = FileDetailView), (status = 404, body = Problem)),
    security(("session" = []), ("bearer" = [])))]
pub async fn files_item(
    State(state): State<AppState>,
    caller: Caller,
    ApiPath(id): ApiPath<String>,
) -> ApiResult<Json<FileDetailView>> {
    let id = drive_id(&id)?;
    let viewer = viewer_of(&caller)?;
    let c2 = match &caller {
        Caller::User(s) => Some(s.clone()),
        Caller::Token(_) => None,
    };
    let (d, can_remove, trashed_by) = state
        .db(move |c| {
            let r = c.reader()?;
            let Some(d) = r.drive_detail(&viewer, id)? else {
                return Ok(None);
            };
            let can = c2
                .map(|s| may_change(&r, &Caller::User(s), d.entry.account))
                .unwrap_or(false);
            let by = match d.entry.trashed_by {
                Some(u) => r.user(u)?.map(|u| UserSummary::from(&u)),
                None => None,
            };
            Ok(Some((d, can, by)))
        })
        .await?
        .ok_or_else(ApiError::not_found)?;
    let e = &d.entry;
    let f = facts(&state, e);
    let base = format!("/api/v1/files/items/{}", e.id);
    let version = e
        .content
        .as_ref()
        .and_then(|c| c.sha256.as_ref())
        .map(|s| hex(s)[..12].to_owned())
        .unwrap_or_default();
    let on_nas = e.content.is_some() && e.kind == DriveKind::File;
    let item = item_view(&state, e, d.item_count);
    Ok(Json(FileDetailView {
        path: crumbs_view(&d.path),
        account: AccountRef {
            id: e.account.to_string(),
            name: d.account_name.clone(),
        },
        backup_path: match (&d.files_dir, &e.local_path) {
            (Some(dir), Some(p)) => Some(format!("{}/{p}", dir.trim_end_matches('/'))),
            _ => None,
        },
        icloud_state: icloud_word(e.icloud_state).into(),
        left_icloud_at: rfc3339_opt(e.left_icloud_at),
        icloud_expires_at: rfc3339_opt(e.icloud_expires_at),
        checksum: e.content.as_ref().map(|c| {
            if c.checksum_ok == Some(true) {
                "matched".into()
            } else {
                "unchecked".into()
            }
        }),
        sha256: e
            .content
            .as_ref()
            .and_then(|c| c.sha256.as_ref())
            .map(|s| hex(s)),
        trashed_at: rfc3339_opt(e.trashed_at),
        trashed_by,
        purge_at: e.trashed_at.map(|t| rfc3339(t + d.trash_days * 86_400_000)),
        versions: d
            .versions
            .iter()
            .map(|v| FileVersionView {
                id: v.file.to_string(),
                size: v.size,
                modified_at: rfc3339_opt(v.modified_ms),
                replaced_at: rfc3339(v.replaced_at),
                purge_at: rfc3339(v.purge_at),
                url: format!("{base}/versions/{}", v.file),
            })
            .collect(),
        content_url: on_nas.then(|| format!("{base}/content?v={version}")),
        view_url: matches!(
            f.preview,
            PreviewKind::Image
                | PreviewKind::ImageConverted
                | PreviewKind::Pdf
                | PreviewKind::Video
                | PreviewKind::Audio
        )
        .then(|| format!("{base}/view?v={version}")),
        text_url: (f.preview == PreviewKind::Text).then(|| format!("{base}/text")),
        can_remove: can_remove && e.area != Area::Trash,
        item,
    }))
}

fn icloud_word(s: IcloudState) -> &'static str {
    match s {
        IcloudState::Present => "present",
        IcloudState::RecentlyDeleted => "recently_deleted",
        IcloudState::Gone => "gone",
    }
}

// ---------------------------------------------------------------------------
// Contents

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct VersionParam {
    /// The content's version (any value; it only makes the URL change).
    pub v: Option<String>,
}

/// A file's content on the NAS: its root and path.
async fn content_of(state: &AppState, e: &DriveEntry) -> ApiResult<(PathBuf, String)> {
    let c = e
        .content
        .as_ref()
        .filter(|_| e.kind == DriveKind::File)
        .ok_or_else(ApiError::not_found)?;
    Ok((files_root(state, e.account).await?, c.local_path.clone()))
}

fn etag_of(e: &DriveEntry) -> String {
    e.content
        .as_ref()
        .and_then(|c| c.sha256.as_ref())
        .map(|s| hex(s))
        .unwrap_or_else(|| format!("drive-{}", e.id))
}

/// The file as an attachment (Range supported).
#[utoipa::path(get, path = "/api/v1/files/items/{id}/content", tag = "files",
    params(("id" = String, Path), VersionParam),
    responses((status = 200, description = "The file"), (status = 206, description = "A range of it"),
        (status = 404, body = Problem)),
    security(("session" = []), ("bearer" = [])))]
pub async fn files_content(
    State(state): State<AppState>,
    caller: Caller,
    headers: HeaderMap,
    ApiPath(id): ApiPath<String>,
    ApiQuery(_q): ApiQuery<VersionParam>,
) -> ApiResult<Response> {
    let e = entry_of(&state, &caller, drive_id(&id)?).await?;
    let (root, rel) = content_of(&state, &e).await?;
    files::serve_file(
        &headers,
        root,
        rel,
        Serve {
            content_type: content_type_of(e.extension.as_deref())
                .filter(|t| !t.starts_with("text/html") && *t != "image/svg+xml")
                .unwrap_or("application/octet-stream")
                .to_owned(),
            etag: etag_of(&e),
            caching: Caching::Immutable,
            attachment: Some(e.name.clone()),
        },
    )
    .await
}

/// An earlier content kept after a change in iCloud, as an attachment.
#[utoipa::path(get, path = "/api/v1/files/items/{id}/versions/{versionId}", tag = "files",
    params(("id" = String, Path), ("versionId" = String, Path)),
    responses((status = 200, description = "The file"), (status = 404, body = Problem)),
    security(("session" = []), ("bearer" = [])))]
pub async fn files_version(
    State(state): State<AppState>,
    caller: Caller,
    headers: HeaderMap,
    ApiPath((id, version)): ApiPath<(String, String)>,
) -> ApiResult<Response> {
    let id = drive_id(&id)?;
    let vid = version
        .trim()
        .parse::<i64>()
        .ok()
        .map(icv_catalog::DriveFileId::new)
        .ok_or_else(ApiError::not_found)?;
    let viewer = viewer_of(&caller)?;
    let (e, v) = state
        .db(move |c| c.reader()?.drive_version(&viewer, id, vid))
        .await?
        .ok_or_else(ApiError::not_found)?;
    let root = files_root(&state, e.account).await?;
    files::serve_file(
        &headers,
        root,
        v.local_path.clone(),
        Serve {
            content_type: "application/octet-stream".into(),
            etag: format!("drive-version-{}", v.file),
            caching: Caching::Immutable,
            attachment: Some(e.name.clone()),
        },
    )
    .await
}

/// A preview image made here (or found in the cache), for images a
/// browser cannot show and for thumbnails.
async fn rendition(
    state: &AppState,
    e: &DriveEntry,
    purpose: RenditionPurpose,
) -> ApiResult<Option<(PathBuf, String, String)>> {
    let cache = state.engine().config().cache_dir.clone();
    // Apple's preview first.
    if let Some(c) = &e.thumb_checksum {
        let p = apple_thumb_path(e.account, e.id, c);
        if cache.join(&p).is_file() {
            return Ok(Some((cache, p, "image/jpeg".into())));
        }
    }
    let Some(stem) = local_rendition_path(e, purpose.as_str()) else {
        return Ok(None);
    };
    for (ext, mime) in [("webp", "image/webp"), ("jpg", "image/jpeg")] {
        let p = format!("{stem}.{ext}");
        if cache.join(&p).is_file() {
            return Ok(Some((cache, p, mime.into())));
        }
    }
    if !state.engine().has_media() {
        return Ok(None);
    }
    let (root, rel) = content_of(state, e).await?;
    let video = kind_by_extension(e.extension.as_deref()) == PreviewKind::Video;
    let made = state
        .engine()
        .drive_rendition(root, rel, cache.clone(), stem.clone(), purpose, video)
        .await
        .map_err(ApiError::internal)?;
    Ok(made.map(|(p, mime)| (cache, p, mime)))
}

/// The item inline for its preview: PDF, images, video and audio as they
/// are, other images as a JPEG or WebP of them. Never HTML or SVG.
#[utoipa::path(get, path = "/api/v1/files/items/{id}/view", tag = "files",
    params(("id" = String, Path), VersionParam),
    responses((status = 200, description = "The file"), (status = 206, description = "A range of it"),
        (status = 404, body = Problem), (status = 409, body = Problem)),
    security(("session" = []), ("bearer" = [])))]
pub async fn files_view(
    State(state): State<AppState>,
    caller: Caller,
    headers: HeaderMap,
    ApiPath(id): ApiPath<String>,
    ApiQuery(_q): ApiQuery<VersionParam>,
) -> ApiResult<Response> {
    let e = entry_of(&state, &caller, drive_id(&id)?).await?;
    let f = facts(&state, &e);
    match f.preview {
        PreviewKind::Image | PreviewKind::Pdf | PreviewKind::Video | PreviewKind::Audio => {
            let (root, rel) = content_of(&state, &e).await?;
            files::serve_file(
                &headers,
                root,
                rel,
                Serve {
                    content_type: view_type(f.preview, e.extension.as_deref()).into(),
                    etag: etag_of(&e),
                    caching: Caching::Immutable,
                    attachment: None,
                },
            )
            .await
        }
        PreviewKind::ImageConverted => {
            let (root, rel, mime) = rendition(&state, &e, RenditionPurpose::Preview)
                .await?
                .ok_or_else(ApiError::not_found)?;
            files::serve_file(
                &headers,
                root,
                rel.clone(),
                Serve {
                    content_type: mime,
                    etag: hex(&sha256(rel.as_bytes())),
                    caching: Caching::Immutable,
                    attachment: None,
                },
            )
            .await
        }
        PreviewKind::Text | PreviewKind::None => {
            if e.content.is_none() && e.kind == DriveKind::File {
                return Err(ApiError::not_found());
            }
            Err(ApiError::new(StatusCode::CONFLICT, "files.no_preview"))
        }
    }
}

/// The item's thumbnail: Apple's preview, or one made here.
#[utoipa::path(get, path = "/api/v1/files/items/{id}/thumb", tag = "files",
    params(("id" = String, Path), VersionParam),
    responses((status = 200, description = "An image"), (status = 404, body = Problem)),
    security(("session" = []), ("bearer" = [])))]
pub async fn files_thumb(
    State(state): State<AppState>,
    caller: Caller,
    headers: HeaderMap,
    ApiPath(id): ApiPath<String>,
    ApiQuery(_q): ApiQuery<VersionParam>,
) -> ApiResult<Response> {
    let e = entry_of(&state, &caller, drive_id(&id)?).await?;
    if e.kind != DriveKind::File || e.content.is_none() {
        return Err(ApiError::not_found());
    }
    let (root, rel, mime) = rendition(&state, &e, RenditionPurpose::Thumb)
        .await?
        .ok_or_else(ApiError::not_found)?;
    files::serve_file(
        &headers,
        root,
        rel.clone(),
        Serve {
            content_type: mime,
            etag: hex(&sha256(rel.as_bytes())),
            caching: Caching::Immutable,
            attachment: None,
        },
    )
    .await
}

#[derive(Debug, Serialize, ToSchema)]
pub struct TextView {
    pub text: String,
    pub truncated: bool,
    pub size: u64,
}

/// The first MiB of a text file, as UTF-8 (invalid bytes replaced).
#[utoipa::path(get, path = "/api/v1/files/items/{id}/text", tag = "files",
    params(("id" = String, Path)),
    responses((status = 200, body = TextView), (status = 404, body = Problem), (status = 409, body = Problem)),
    security(("session" = []), ("bearer" = [])))]
pub async fn files_text(
    State(state): State<AppState>,
    caller: Caller,
    ApiPath(id): ApiPath<String>,
) -> ApiResult<Response> {
    let e = entry_of(&state, &caller, drive_id(&id)?).await?;
    let (root, rel) = content_of(&state, &e).await?;
    if facts(&state, &e).preview != PreviewKind::Text {
        return Err(ApiError::new(StatusCode::CONFLICT, "files.no_preview"));
    }
    let read = tokio::task::spawn_blocking(move || -> std::io::Result<(Vec<u8>, u64)> {
        use std::io::Read;
        let opened = files::open_under(&root, &rel)?;
        let mut buf = Vec::new();
        (&opened.file).take(TEXT_LIMIT).read_to_end(&mut buf)?;
        Ok((buf, opened.len))
    })
    .await?
    .map_err(|_| ApiError::not_found())?;
    let (bytes, size) = read;
    let mut text = String::from_utf8_lossy(&bytes).into_owned();
    // A cut in the middle of a character is not an invalid byte.
    if size > TEXT_LIMIT && text.ends_with('\u{FFFD}') {
        text.pop();
    }
    let mut resp = Json(TextView {
        truncated: size > TEXT_LIMIT,
        size,
        text,
    })
    .into_response();
    resp.headers_mut().insert(
        http::header::CACHE_CONTROL,
        http::HeaderValue::from_static("private, no-cache"),
    );
    Ok(resp)
}

// ---------------------------------------------------------------------------
// Archives

#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct IdsRequest {
    pub ids: Vec<String>,
}

#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ZipEstimateView {
    pub files: u64,
    pub folders: u64,
    pub bytes: u64,
    pub missing: u64,
    pub confirm_required: bool,
}

/// The files of a selection, with their paths in the archive.
struct ZipPlan {
    entries: Vec<ArchiveEntry>,
    folders: u64,
    missing: u64,
    bytes: u64,
    name: String,
}

async fn zip_plan(state: &AppState, caller: &Caller, ids: Vec<DriveItemId>) -> ApiResult<ZipPlan> {
    let viewer = viewer_of(caller)?;
    let v2 = viewer.clone();
    let (sel, paths) = state
        .db(move |c| {
            let r = c.reader()?;
            let Some(sel) = r.drive_selection(&viewer, &ids)? else {
                return Ok(None);
            };
            let mut paths = HashMap::new();
            for e in sel.chosen.iter().chain(sel.nested.iter()) {
                if let Some(p) = r.drive_path(&v2, e.id)? {
                    paths.insert(e.id, p);
                }
            }
            Ok(Some((sel, paths)))
        })
        .await?
        .ok_or_else(ApiError::not_found)?;
    // Paths in the archive are relative to the folder the chosen items are
    // in (the shortest of their paths).
    let base_len = sel
        .chosen
        .iter()
        .filter_map(|e| paths.get(&e.id).map(Vec::len))
        .min()
        .unwrap_or(0);
    let name = match sel.chosen.as_slice() {
        [one] if one.kind == DriveKind::Folder => one.name.clone(),
        [one, ..] => paths
            .get(&one.id)
            .and_then(|p| p.get(base_len.saturating_sub(1)))
            .map(|c| c.name.clone())
            .unwrap_or_else(|| "Files".into()),
        [] => "Files".into(),
    };
    let mut roots: HashMap<AccountId, PathBuf> = HashMap::new();
    let mut taken: HashSet<String> = HashSet::new();
    let mut plan = ZipPlan {
        entries: Vec::new(),
        folders: 0,
        missing: 0,
        bytes: 0,
        name: format!("{}.zip", crate::files::safe_name(&name)),
    };
    for e in sel.chosen.iter().chain(sel.nested.iter()) {
        if e.area == Area::Trash {
            continue;
        }
        if e.kind == DriveKind::Folder {
            plan.folders += 1;
            continue;
        }
        let Some(c) = &e.content else {
            plan.missing += 1;
            continue;
        };
        let root = match roots.get(&e.account) {
            Some(r) => r.clone(),
            None => {
                let r = files_root(state, e.account).await?;
                roots.insert(e.account, r.clone());
                r
            }
        };
        let folders: Vec<String> = paths
            .get(&e.id)
            .map(|p| {
                p.iter()
                    .skip(base_len)
                    .map(|c| crate::files::safe_name(&c.name))
                    .collect()
            })
            .unwrap_or_default();
        let mut entry_name = folders
            .iter()
            .cloned()
            .chain(std::iter::once(crate::files::safe_name(&e.name)))
            .collect::<Vec<_>>()
            .join("/");
        if !taken.insert(entry_name.to_lowercase()) {
            let (stem, ext) = match entry_name.rfind('.') {
                Some(i) if i > entry_name.rfind('/').map_or(0, |s| s + 1) => {
                    (entry_name[..i].to_owned(), entry_name[i..].to_owned())
                }
                _ => (entry_name.clone(), String::new()),
            };
            for n in 2.. {
                let candidate = format!("{stem} ({n}){ext}");
                if taken.insert(candidate.to_lowercase()) {
                    entry_name = candidate;
                    break;
                }
            }
        }
        plan.bytes += u64::try_from(c.size).unwrap_or(0);
        plan.entries.push(ArchiveEntry {
            root,
            path: c.local_path.clone(),
            name: entry_name,
            time: DosTime::from_local_ms(e.modified_ms.unwrap_or_else(now_ms)),
        });
    }
    Ok(plan)
}

fn confirm_required(files: u64, bytes: u64) -> bool {
    files > ZIP_CONFIRM_FILES || bytes > ZIP_CONFIRM_BYTES
}

/// What an archive of these items would hold, before asking for it.
#[utoipa::path(post, path = "/api/v1/files/zip/estimate", tag = "files", request_body = IdsRequest,
    responses((status = 200, body = ZipEstimateView), (status = 404, body = Problem), (status = 422, body = Problem)),
    security(("session" = []), ("csrf" = []), ("bearer" = [])))]
pub async fn files_zip_estimate(
    State(state): State<AppState>,
    caller: Caller,
    ApiJson(req): ApiJson<IdsRequest>,
) -> ApiResult<Json<ZipEstimateView>> {
    let ids = parse_ids(&req.ids, MAX_ZIP_IDS)?;
    let plan = zip_plan(&state, &caller, ids).await?;
    let files = plan.entries.len() as u64;
    Ok(Json(ZipEstimateView {
        files,
        folders: plan.folders,
        bytes: plan.bytes,
        missing: plan.missing,
        confirm_required: confirm_required(files, plan.bytes),
    }))
}

/// A ticket for a files archive.
#[derive(Debug, Clone)]
pub struct FileTicket {
    owner: String,
    ids: Vec<DriveItemId>,
    filename: String,
    expires: Instant,
}

/// The files archive tickets handed out, by their secret.
#[derive(Default)]
pub struct FileTickets {
    map: std::sync::Mutex<HashMap<String, FileTicket>>,
}

impl FileTickets {
    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<String, FileTicket>> {
        self.map
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct ZipRequest {
    pub ids: Vec<String>,
    /// Required (true) for archives over 2 GB or 1,000 files.
    pub confirm: Option<bool>,
}

#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ZipTicketView {
    pub url: String,
    pub filename: String,
    pub expires_at: String,
}

/// A short-lived URL of a ZIP archive of the chosen items (folders with
/// what is in them), keeping the folders.
#[utoipa::path(post, path = "/api/v1/files/zip", tag = "files", request_body = ZipRequest,
    responses((status = 201, body = ZipTicketView), (status = 404, body = Problem), (status = 409, body = Problem),
        (status = 422, body = Problem)),
    security(("session" = []), ("csrf" = []), ("bearer" = [])))]
pub async fn files_zip_create(
    State(state): State<AppState>,
    caller: Caller,
    ApiJson(req): ApiJson<ZipRequest>,
) -> ApiResult<Response> {
    let ids = parse_ids(&req.ids, MAX_ZIP_IDS)?;
    let plan = zip_plan(&state, &caller, ids.clone()).await?;
    let files = plan.entries.len() as u64;
    if confirm_required(files, plan.bytes) && req.confirm != Some(true) {
        return Err(ApiError::new(StatusCode::CONFLICT, "files.zip_large")
            .arg("count", files)
            .arg("sizeBytes", plan.bytes));
    }
    let owner = crate::archive::principal_key(&caller);
    let token = random_token();
    {
        let mut t = state.inner.file_tickets.lock();
        let now = Instant::now();
        t.retain(|_, v| v.expires > now);
        if t.values().filter(|v| v.owner == owner).count() >= TICKETS_PER_CALLER {
            return Err(ApiError::rate_limited(60));
        }
        t.insert(
            token.clone(),
            FileTicket {
                owner,
                ids,
                filename: plan.name.clone(),
                expires: now + TICKET_LIFETIME,
            },
        );
    }
    let lifetime_ms = i64::try_from(TICKET_LIFETIME.as_millis()).unwrap_or(600_000);
    Ok((
        StatusCode::CREATED,
        Json(ZipTicketView {
            url: format!("/api/v1/files/zip/{token}"),
            filename: plan.name,
            expires_at: rfc3339(now_ms() + lifetime_ms),
        }),
    )
        .into_response())
}

/// The archive of a ticket, streamed as it is made; `404` once expired
/// and for anyone but the one who asked.
#[utoipa::path(get, path = "/api/v1/files/zip/{token}", tag = "files",
    params(("token" = String, Path)),
    responses((status = 200, description = "application/zip"), (status = 404, body = Problem),
        (status = 429, body = Problem)),
    security(("session" = []), ("bearer" = [])))]
pub async fn files_zip_get(
    State(state): State<AppState>,
    caller: Caller,
    ApiPath(token): ApiPath<String>,
) -> ApiResult<Response> {
    let ticket = {
        let mut t = state.inner.file_tickets.lock();
        let now = Instant::now();
        t.retain(|_, v| v.expires > now);
        t.get(&token).cloned()
    };
    let Some(ticket) = ticket.filter(|t| t.owner == crate::archive::principal_key(&caller)) else {
        return Err(ApiError::not_found());
    };
    // Checked again: what the caller no longer sees is left out.
    let viewer = viewer_of(&caller)?;
    let ids = ticket.ids.clone();
    let visible: Vec<DriveItemId> = state
        .db(move |c| c.reader()?.drive_entries(&viewer, &ids))
        .await?
        .into_iter()
        .flatten()
        .map(|e| e.id)
        .collect();
    if visible.is_empty() {
        return Err(ApiError::not_found());
    }
    let plan = zip_plan(&state, &caller, visible).await?;
    crate::archive::respond(&state, &caller, plan.entries, &ticket.filename)
}

// ---------------------------------------------------------------------------
// Removing, the trash

/// The chosen items grouped by account: `404` when any is not visible,
/// `403` with `forbidden` when the caller may not change an account.
async fn checked(
    state: &AppState,
    caller: &Caller,
    ids: Vec<DriveItemId>,
    forbidden: &'static str,
) -> ApiResult<Vec<(AccountId, Vec<DriveEntry>)>> {
    let viewer = viewer_of(caller)?;
    let c2 = caller.clone();
    let (entries, allowed) = state
        .db(move |c| {
            let r = c.reader()?;
            let entries = r.drive_entries(&viewer, &ids)?;
            let mut allowed = HashMap::new();
            for e in entries.iter().flatten() {
                allowed
                    .entry(e.account)
                    .or_insert_with(|| may_change(&r, &c2, e.account));
            }
            Ok((entries, allowed))
        })
        .await?;
    if entries.iter().any(Option::is_none) {
        return Err(ApiError::not_found());
    }
    if allowed.values().any(|ok| !ok) {
        return Err(ApiError::new(StatusCode::FORBIDDEN, forbidden));
    }
    let mut out: Vec<(AccountId, Vec<DriveEntry>)> = Vec::new();
    for e in entries.into_iter().flatten() {
        match out.iter_mut().find(|(a, _)| *a == e.account) {
            Some((_, v)) => v.push(e),
            None => out.push((e.account, vec![e])),
        }
    }
    Ok(out)
}

fn engine_error(e: icv_engine::EngineError) -> ApiError {
    match e {
        icv_engine::EngineError::Busy => {
            ApiError::new(StatusCode::CONFLICT, "sync.already_running")
        }
        icv_engine::EngineError::Catalog(c) => c.into(),
        other => ApiError::internal(other),
    }
}

#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct RemovePreviewView {
    pub items: i64,
    pub folders: i64,
    pub nested: i64,
    pub bytes: i64,
    pub vault_only: i64,
    pub vault_only_names: Vec<String>,
}

/// What removing these items would take: what is inside the folders, and
/// which files live only in the vault.
#[utoipa::path(post, path = "/api/v1/files/remove/preview", tag = "files", request_body = IdsRequest,
    responses((status = 200, body = RemovePreviewView), (status = 404, body = Problem), (status = 422, body = Problem)),
    security(("session" = []), ("csrf" = [])))]
pub async fn files_remove_preview(
    State(state): State<AppState>,
    SignedIn(s): SignedIn,
    ApiJson(req): ApiJson<IdsRequest>,
) -> ApiResult<Json<RemovePreviewView>> {
    let ids = parse_ids(&req.ids, MAX_IDS)?;
    let viewer = s.viewer.clone().ok_or_else(ApiError::unauthenticated)?;
    let sel = state
        .db(move |c| c.reader()?.drive_selection(&viewer, &ids))
        .await?
        .ok_or_else(ApiError::not_found)?;
    let mut v = RemovePreviewView {
        items: i64::try_from(sel.chosen.len()).unwrap_or(0),
        folders: i64::try_from(
            sel.chosen
                .iter()
                .filter(|e| e.kind == DriveKind::Folder)
                .count(),
        )
        .unwrap_or(0),
        nested: i64::try_from(sel.nested.len()).unwrap_or(0),
        bytes: 0,
        vault_only: 0,
        vault_only_names: Vec::new(),
    };
    for e in sel.chosen.iter().chain(sel.nested.iter()) {
        v.bytes += e.content.as_ref().map_or(0, |c| c.size);
        if e.kind == DriveKind::File && e.icloud_state != IcloudState::Present {
            v.vault_only += 1;
            if v.vault_only_names.len() < 3 {
                v.vault_only_names.push(e.name.clone());
            }
        }
    }
    Ok(Json(v))
}

#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct RemoveResultView {
    pub removed: i64,
    pub nested: i64,
    pub vault_only: i64,
}

/// Removes items from the vault: each goes to the files' trash, a folder
/// with what is in it. iCloud is not touched.
#[utoipa::path(post, path = "/api/v1/files/remove", tag = "files", request_body = IdsRequest,
    responses((status = 200, body = RemoveResultView), (status = 403, body = Problem), (status = 404, body = Problem),
        (status = 422, body = Problem)),
    security(("session" = []), ("csrf" = [])))]
pub async fn files_remove(
    State(state): State<AppState>,
    SignedIn(s): SignedIn,
    ApiJson(req): ApiJson<IdsRequest>,
) -> ApiResult<Json<RemoveResultView>> {
    let ids = parse_ids(&req.ids, MAX_IDS)?;
    let caller = Caller::User(s.clone());
    let groups = checked(&state, &caller, ids.clone(), "files.remove_forbidden").await?;
    let viewer = s.viewer.clone().ok_or_else(ApiError::unauthenticated)?;
    let sel = state
        .db(move |c| c.reader()?.drive_selection(&viewer, &ids))
        .await?
        .ok_or_else(ApiError::not_found)?;
    let nested = i64::try_from(sel.nested.len()).unwrap_or(0);
    let vault_only = i64::try_from(
        sel.chosen
            .iter()
            .chain(sel.nested.iter())
            .filter(|e| e.kind == DriveKind::File && e.icloud_state != IcloudState::Present)
            .count(),
    )
    .unwrap_or(0);
    let actor = s.actor();
    let mut removed = 0i64;
    for (account, items) in groups {
        let ids: Vec<DriveItemId> = items
            .iter()
            .filter(|e| e.area != Area::Trash)
            .map(|e| e.id)
            .collect();
        if ids.is_empty() {
            continue;
        }
        let n = state
            .engine()
            .trash_files(&actor, account, ids)
            .await
            .map_err(engine_error)?;
        removed += i64::try_from(n).unwrap_or(0);
    }
    Ok(Json(RemoveResultView {
        removed,
        nested,
        vault_only,
    }))
}

#[derive(Debug, Deserialize, IntoParams)]
#[serde(rename_all = "camelCase")]
#[into_params(parameter_in = Query)]
pub struct FilesListParams {
    /// Comma-separated account ids.
    pub accounts: Option<String>,
    /// One account id (links from the account pages).
    pub account: Option<String>,
    pub after: Option<String>,
    pub limit: Option<usize>,
    /// What left iCloud: 1 to 90 days (default 30).
    pub days: Option<i64>,
}

impl FilesListParams {
    fn accounts(&self) -> ApiResult<Option<Vec<AccountId>>> {
        match (&self.accounts, &self.account) {
            (Some(a), _) => parse_accounts(Some(a)),
            (None, Some(a)) => parse_accounts(Some(a)),
            _ => Ok(None),
        }
    }
}

#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct TrashRowView {
    #[serde(flatten)]
    pub item: FileItemView,
    pub original_path: Vec<CrumbView>,
    pub trashed_at: String,
    pub trashed_by: Option<UserSummary>,
    pub purge_at: String,
    pub nested: i64,
    pub bytes: i64,
}

#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct TrashPageView {
    pub items: Vec<TrashRowView>,
    pub next: Option<String>,
    pub total: i64,
    pub trash_days: i64,
}

/// The files' trash over the drives the caller sees, the most recently
/// removed first.
#[utoipa::path(get, path = "/api/v1/files/trash", tag = "files", params(FilesListParams),
    responses((status = 200, body = TrashPageView), (status = 422, body = Problem)),
    security(("session" = []), ("bearer" = [])))]
pub async fn files_trash(
    State(state): State<AppState>,
    caller: Caller,
    ApiQuery(q): ApiQuery<FilesListParams>,
) -> ApiResult<Json<TrashPageView>> {
    let accounts = q.accounts()?;
    let offset = parse_offset(q.after.as_deref())?;
    let limit = limit_of(q.limit, 200, 500)?;
    let viewer = viewer_of(&caller)?;
    let me = match &caller {
        Caller::User(s) => Some(s.user.id),
        Caller::Token(_) => None,
    };
    let (page, days) = state
        .db(move |c| {
            let r = c.reader()?;
            let page = r.drive_trash(&viewer, accounts.as_deref(), offset, limit)?;
            // The shortest period of the user's own accounts (else 30).
            let mut days: Option<i64> = None;
            if let Some(me) = me {
                for a in r.owned_accounts(me)? {
                    if let Some(acct) = r.account(a)? {
                        days = Some(
                            days.map_or(acct.policy.trash_days, |d| d.min(acct.policy.trash_days)),
                        );
                    }
                }
            }
            Ok((page, days.unwrap_or(30)))
        })
        .await?;
    let users = users_by_id(&state).await?;
    Ok(Json(TrashPageView {
        items: page
            .items
            .iter()
            .map(|r| trash_row(&state, r, &users))
            .collect(),
        next: page.next.map(|n| n.to_string()),
        total: i64::try_from(page.total).unwrap_or(0),
        trash_days: days,
    }))
}

fn trash_row(state: &AppState, r: &DriveRow, users: &HashMap<UserId, UserSummary>) -> TrashRowView {
    TrashRowView {
        item: item_view(state, &r.entry, None),
        original_path: crumbs_view(&r.path),
        trashed_at: rfc3339(r.entry.trashed_at.unwrap_or(0)),
        trashed_by: r.entry.trashed_by.and_then(|u| users.get(&u).cloned()),
        purge_at: rfc3339(r.purge_at.unwrap_or(0)),
        nested: r.nested,
        bytes: r.bytes,
    }
}

#[derive(Debug, Serialize, ToSchema)]
pub struct RestoredView {
    pub restored: i64,
}

/// Brings rows of the files' trash back where they were.
#[utoipa::path(post, path = "/api/v1/files/trash/restore", tag = "files", request_body = IdsRequest,
    responses((status = 200, body = RestoredView), (status = 403, body = Problem), (status = 404, body = Problem),
        (status = 422, body = Problem)),
    security(("session" = []), ("csrf" = [])))]
pub async fn files_trash_restore(
    State(state): State<AppState>,
    SignedIn(s): SignedIn,
    ApiJson(req): ApiJson<IdsRequest>,
) -> ApiResult<Json<RestoredView>> {
    let ids = parse_ids(&req.ids, MAX_IDS)?;
    let groups = checked(
        &state,
        &Caller::User(s.clone()),
        ids,
        "files.trash_forbidden",
    )
    .await?;
    let actor = s.actor();
    let mut restored = 0i64;
    for (account, items) in groups {
        let ids: Vec<DriveItemId> = items
            .iter()
            .filter(|e| e.area == Area::Trash)
            .map(|e| e.id)
            .collect();
        if ids.is_empty() {
            continue;
        }
        let n = state
            .engine()
            .restore_files(&actor, account, ids)
            .await
            .map_err(engine_error)?;
        restored += i64::try_from(n).unwrap_or(0);
    }
    Ok(Json(RestoredView { restored }))
}

#[derive(Debug, Serialize, ToSchema)]
pub struct PurgedView {
    pub purged: i64,
}

/// Clears rows of the files' trash now: their files leave the NAS.
#[utoipa::path(post, path = "/api/v1/files/trash/purge", tag = "files", request_body = IdsRequest,
    responses((status = 200, body = PurgedView), (status = 403, body = Problem), (status = 404, body = Problem),
        (status = 409, body = Problem), (status = 422, body = Problem)),
    security(("session" = []), ("csrf" = [])))]
pub async fn files_trash_purge(
    State(state): State<AppState>,
    SignedIn(s): SignedIn,
    ApiJson(req): ApiJson<IdsRequest>,
) -> ApiResult<Json<PurgedView>> {
    let ids = parse_ids(&req.ids, MAX_IDS)?;
    let groups = checked(
        &state,
        &Caller::User(s.clone()),
        ids,
        "files.trash_forbidden",
    )
    .await?;
    for (account, _) in &groups {
        if state.engine().is_running(*account) {
            return Err(ApiError::new(StatusCode::CONFLICT, "sync.already_running"));
        }
    }
    let actor = s.actor();
    let mut purged = 0i64;
    for (account, items) in groups {
        let ids: Vec<DriveItemId> = items
            .iter()
            .filter(|e| e.area == Area::Trash && e.trash_root == Some(e.id))
            .map(|e| e.id)
            .collect();
        if ids.is_empty() {
            continue;
        }
        let n = state
            .engine()
            .purge_files(&actor, account, FilesPurge::Items(ids))
            .await
            .map_err(engine_error)?;
        purged += i64::try_from(n).unwrap_or(0);
    }
    Ok(Json(PurgedView { purged }))
}

#[derive(Debug, Default, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct EmptyRequest {
    pub accounts: Option<Vec<String>>,
}

/// Empties the files' trash of the accounts the caller may clear (or of
/// the named ones).
#[utoipa::path(post, path = "/api/v1/files/trash/empty", tag = "files", request_body = EmptyRequest,
    responses((status = 200, body = PurgedView), (status = 403, body = Problem), (status = 404, body = Problem),
        (status = 409, body = Problem), (status = 422, body = Problem)),
    security(("session" = []), ("csrf" = [])))]
pub async fn files_trash_empty(
    State(state): State<AppState>,
    SignedIn(s): SignedIn,
    crate::extract::OptionalJson(req): crate::extract::OptionalJson<EmptyRequest>,
) -> ApiResult<Json<PurgedView>> {
    let viewer = s.viewer.clone().ok_or_else(ApiError::unauthenticated)?;
    let caller = Caller::User(s.clone());
    let named = match req.and_then(|r| r.accounts) {
        Some(list) if list.is_empty() => {
            return Err(ApiError::validation("accounts", "value.invalid"));
        }
        Some(list) => {
            let mut out = Vec::new();
            for t in list {
                out.push(AccountId::new(
                    t.trim().parse::<i64>().map_err(|_| ApiError::not_found())?,
                ));
            }
            Some(out)
        }
        None => None,
    };
    let c2 = caller.clone();
    let accounts: Vec<AccountId> = state
        .db(move |c| {
            let r = c.reader()?;
            let visible = r.visible_drive_accounts(&viewer)?;
            match named {
                Some(list) => {
                    for a in &list {
                        if !visible.contains(a) {
                            return Err(icv_catalog::Error::NotFound("account"));
                        }
                        if !may_change(&r, &c2, *a) {
                            return Err(icv_catalog::Error::Forbidden("trash"));
                        }
                    }
                    Ok(list)
                }
                None => Ok(visible
                    .into_iter()
                    .filter(|a| may_change(&r, &c2, *a))
                    .collect()),
            }
        })
        .await
        .map_err(|e| match e {
            ApiError {
                code: "auth.forbidden",
                ..
            } => ApiError::new(StatusCode::FORBIDDEN, "files.trash_forbidden"),
            other => other,
        })?;
    for a in &accounts {
        if state.engine().is_running(*a) {
            return Err(ApiError::new(StatusCode::CONFLICT, "sync.already_running"));
        }
    }
    let actor = s.actor();
    let mut purged = 0i64;
    for a in accounts {
        purged += i64::try_from(
            state
                .engine()
                .purge_files(&actor, a, FilesPurge::All)
                .await
                .map_err(engine_error)?,
        )
        .unwrap_or(0);
    }
    Ok(Json(PurgedView { purged }))
}

#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct LeftRowView {
    #[serde(flatten)]
    pub item: FileItemView,
    pub path: Vec<CrumbView>,
    pub left_icloud_at: String,
    pub nested: i64,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct LeftPageView {
    pub items: Vec<LeftRowView>,
    pub next: Option<String>,
}

/// What left iCloud in the last days and is still in the vault, one row
/// per topmost item, the most recent first.
#[utoipa::path(get, path = "/api/v1/files/left-icloud", tag = "files", params(FilesListParams),
    responses((status = 200, body = LeftPageView), (status = 422, body = Problem)),
    security(("session" = []), ("bearer" = [])))]
pub async fn files_left_icloud(
    State(state): State<AppState>,
    caller: Caller,
    ApiQuery(q): ApiQuery<FilesListParams>,
) -> ApiResult<Json<LeftPageView>> {
    let accounts = q.accounts()?;
    let offset = parse_offset(q.after.as_deref())?;
    let limit = limit_of(q.limit, 200, 500)?;
    let days = q.days.unwrap_or(30);
    if !(1..=90).contains(&days) {
        return Err(ApiError::validation("days", "value.invalid"));
    }
    let since = now_ms() - days * 86_400_000;
    let viewer = viewer_of(&caller)?;
    let page = state
        .db(move |c| {
            c.reader()?
                .drive_left_icloud(&viewer, accounts.as_deref(), since, offset, limit)
        })
        .await?;
    Ok(Json(LeftPageView {
        items: page
            .items
            .iter()
            .map(|r| LeftRowView {
                item: item_view(&state, &r.entry, None),
                path: crumbs_view(&r.path),
                left_icloud_at: rfc3339(r.entry.left_icloud_at.unwrap_or(0)),
                nested: r.nested,
            })
            .collect(),
        next: page.next.map(|n| n.to_string()),
    }))
}

// ---------------------------------------------------------------------------
// Search

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct SearchParams {
    pub q: Option<String>,
    pub accounts: Option<String>,
    pub after: Option<String>,
    /// 1 to 200, default 50.
    pub limit: Option<usize>,
}

#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SearchRowView {
    #[serde(flatten)]
    pub item: FileItemView,
    pub path: Vec<CrumbView>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct SearchPageView {
    pub items: Vec<SearchRowView>,
    pub total: i64,
    pub next: Option<String>,
}

/// Files and folders matching the words of `q`.
#[utoipa::path(get, path = "/api/v1/files/search", tag = "files", params(SearchParams),
    responses((status = 200, body = SearchPageView), (status = 422, body = Problem)),
    security(("session" = []), ("bearer" = [])))]
pub async fn files_search(
    State(state): State<AppState>,
    caller: Caller,
    ApiQuery(q): ApiQuery<SearchParams>,
) -> ApiResult<Json<SearchPageView>> {
    let accounts = parse_accounts(q.accounts.as_deref())?;
    let offset = parse_offset(q.after.as_deref())?;
    let limit = limit_of(q.limit, 50, 200)?;
    let text = q.q.unwrap_or_default();
    let viewer = viewer_of(&caller)?;
    let page = state
        .db(move |c| {
            c.reader()?
                .drive_search(&viewer, &text, accounts.as_deref(), offset, limit)
        })
        .await?;
    Ok(Json(SearchPageView {
        items: page
            .items
            .iter()
            .map(|r| SearchRowView {
                item: item_view(&state, &r.entry, None),
                path: crumbs_view(&r.path),
            })
            .collect(),
        total: i64::try_from(page.total).unwrap_or(0),
        next: page.next.map(|n| n.to_string()),
    }))
}

/// Up to five files and folders for the search suggestions.
pub(crate) async fn suggestions(
    state: &AppState,
    viewer: icv_catalog::Viewer,
    q: String,
    accounts: Option<Vec<AccountId>>,
) -> ApiResult<Vec<FileSuggestion>> {
    let page = match state
        .db(move |c| {
            c.reader()?
                .drive_search(&viewer, &q, accounts.as_deref(), 0, 5)
        })
        .await
    {
        Ok(p) => p,
        // A token without drive:read gets no files here.
        Err(ApiError {
            code: "auth.forbidden",
            ..
        }) => return Ok(Vec::new()),
        Err(e) => return Err(e),
    };
    Ok(page
        .items
        .iter()
        .map(|r| FileSuggestion {
            id: r.entry.id.to_string(),
            account_id: r.entry.account.to_string(),
            name: r.entry.name.clone(),
            kind: r.entry.kind.as_str().into(),
            path: r.path.iter().map(|c| c.name.clone()).collect(),
            size: if r.entry.kind == DriveKind::File {
                r.entry.size
            } else {
                None
            },
        })
        .collect())
}

/// A file or folder among the search suggestions.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct FileSuggestion {
    pub id: String,
    pub account_id: String,
    pub name: String,
    /// `folder` or `file`.
    pub kind: String,
    pub path: Vec<String>,
    pub size: Option<i64>,
}

// ---------------------------------------------------------------------------
// An account's files settings

#[derive(Debug, Clone, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct FilesSelectionView {
    /// Keys of the top-level folders; null: every one.
    pub folders: Option<Vec<String>>,
    pub new_folders: bool,
    pub exclude: Vec<String>,
    pub max_file_bytes: Option<u64>,
}

/// What the backup of files takes, as a change asks for it.
#[derive(Debug, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct FilesSelectionUpdate {
    /// Keys of the top-level folders; null: every one; left out: as they
    /// are. Only those who see the account's files may change them.
    #[serde(default, deserialize_with = "crate::routes::views::double_option")]
    #[schema(value_type = Option<Vec<String>>)]
    pub folders: Option<Option<Vec<String>>>,
    pub new_folders: bool,
    pub exclude: Vec<String>,
    pub max_file_bytes: Option<u64>,
}

#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct FilesFiguresView {
    pub files: i64,
    pub bytes: i64,
    pub only_in_vault: i64,
    pub only_in_vault_bytes: i64,
    pub trash: i64,
}

#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct FilesSettingsView {
    pub enabled: bool,
    pub state: String,
    /// The files folder: the account folder's `files/` (null: an account
    /// of the older layout before files were turned on).
    pub folder: Option<String>,
    /// Where the files go when turned on: the account folder's `files/`
    /// (an account of the older layout: `<photos folder>-files`, until its
    /// folders move to an account folder).
    pub default_folder: String,
    /// The folder is the account folder's and cannot be chosen.
    pub folder_fixed: bool,
    pub selection: FilesSelectionView,
    pub figures: FilesFiguresView,
    pub last_sync_at: Option<String>,
    pub first_sync_at: Option<String>,
    pub can_manage: bool,
    /// Mirror mode: unusually many files wait for a decision.
    pub held: Option<FilesHeldView>,
}

/// Files mirror mode holds back until someone decides.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct FilesHeldView {
    pub count: i64,
    pub held_at: String,
}

fn figures_view(f: &DriveFigures) -> FilesFiguresView {
    FilesFiguresView {
        files: f.files,
        bytes: f.bytes,
        only_in_vault: f.only_in_vault,
        only_in_vault_bytes: f.only_in_vault_bytes,
        trash: f.trash,
    }
}

/// The default files folder: the account folder's `files/`; for an
/// account of the older layout, beside the photos folder, `<name>-files`.
pub fn default_folder(a: &icv_catalog::Account) -> String {
    match &a.base_dir {
        Some(b) => icv_catalog::subfolders(b).1,
        None => beside(&a.backup_dir),
    }
}

fn beside(photos: &str) -> String {
    format!("{}-files", photos.trim_end_matches('/'))
}

async fn settings_view(
    state: &AppState,
    account: AccountId,
    can_manage: bool,
) -> ApiResult<FilesSettingsView> {
    let (a, config, figures, due) = state
        .db(move |c| {
            let r = c.reader()?;
            let a = r.account(account)?;
            let before = a
                .as_ref()
                .and_then(|a| a.policy.mirror_before(now_ms()))
                .unwrap_or(0);
            Ok((
                a,
                r.files_config(account)?,
                r.drive_figures(account)?,
                r.drive_mirror_summary(account, before)?.due,
            ))
        })
        .await?;
    let (Some(a), Some(config)) = (a, config) else {
        return Err(ApiError::not_found());
    };
    let o = FilesOptions::parse(&config.options).unwrap_or_default();
    Ok(FilesSettingsView {
        enabled: config.enabled,
        state: drive_state(&config, a.status).into(),
        folder: config.dir.clone(),
        default_folder: default_folder(&a),
        folder_fixed: a.base_dir.is_some(),
        selection: FilesSelectionView {
            folders: o.folders,
            new_folders: o.new_folders,
            exclude: o.exclude,
            max_file_bytes: o.max_file_bytes,
        },
        figures: figures_view(&figures),
        last_sync_at: rfc3339_opt(config.synced_at),
        first_sync_at: rfc3339_opt(config.first_sync_at),
        can_manage,
        held: config.held_at.map(|at| FilesHeldView {
            count: due,
            held_at: rfc3339(at),
        }),
    })
}

/// Who may read an account's files settings: those who manage it and
/// those who see its files.
async fn settings_access(
    state: &AppState,
    s: &crate::auth::SessionAuth,
    id: &str,
) -> ApiResult<(AccountId, bool)> {
    let l = crate::routes::accounts::load(state, s, id).await?;
    let sees = l.standing.sees_files();
    let manage = l.standing.may_manage();
    if !sees && !manage {
        return Err(ApiError::not_found());
    }
    Ok((l.account.id, manage))
}

/// The account's files settings and figures.
#[utoipa::path(get, path = "/api/v1/accounts/{id}/files", tag = "files",
    params(("id" = String, Path)),
    responses((status = 200, body = FilesSettingsView), (status = 404, body = Problem)),
    security(("session" = [])))]
pub async fn get_files_settings(
    State(state): State<AppState>,
    SignedIn(s): SignedIn,
    ApiPath(id): ApiPath<String>,
) -> ApiResult<Json<FilesSettingsView>> {
    let (account, manage) = settings_access(&state, &s, &id).await?;
    Ok(Json(settings_view(&state, account, manage).await?))
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct FilesUpdateRequest {
    pub enabled: bool,
    pub folder: Option<String>,
    pub selection: Option<FilesSelectionUpdate>,
    pub start_sync: Option<bool>,
}

/// Turns the backup of the account's files on or off, sets its folder
/// (once) and what it backs up; with `startSync`, a sync starts now.
#[utoipa::path(put, path = "/api/v1/accounts/{id}/files", tag = "files",
    params(("id" = String, Path)), request_body = FilesUpdateRequest,
    responses((status = 200, body = FilesSettingsView), (status = 403, body = Problem), (status = 404, body = Problem),
        (status = 422, body = Problem)),
    security(("session" = []), ("csrf" = [])))]
pub async fn put_files_settings(
    State(state): State<AppState>,
    SignedIn(s): SignedIn,
    ApiPath(id): ApiPath<String>,
    ApiJson(req): ApiJson<FilesUpdateRequest>,
) -> ApiResult<Json<FilesSettingsView>> {
    let l = crate::routes::accounts::load_managed(&state, &s, &id).await?;
    let account = l.account.id;
    let current = state
        .db(move |c| c.reader()?.files_config(account))
        .await?
        .ok_or_else(ApiError::not_found)?;
    let mut stored = FilesOptions::parse(&current.options).unwrap_or_default();
    // Choosing folders by name is for those who see the account's files
    // (the owner, and viewers with files). Others may change the rest: the
    // folders left out, or sent as they are, stay.
    let folders = req
        .selection
        .as_ref()
        .and_then(|sel| sel.folders.clone())
        .filter(|f| *f != stored.folders);
    if folders.is_some() && !l.standing.sees_files() {
        return Err(ApiError::forbidden().detail("see the account's files first"));
    }
    // The folder: checked like a photos folder, set once.
    let folder = match req.folder.as_deref() {
        Some(f) => {
            if current.dir.as_deref().is_some_and(|d| d != f) {
                return Err(ApiError::validation("folder", "files.folder_fixed"));
            }
            let roots = crate::routes::vault::roots(&state).await?;
            let p = crate::backup::check_folder(f, &roots).map_err(|r| r.on("folder"))?;
            Some(p.display().to_string())
        }
        None => None,
    };
    // Turned on without a folder: the default.
    let folder = match folder {
        None if req.enabled && current.dir.is_none() => {
            let roots = crate::routes::vault::roots(&state).await?;
            let d = default_folder(&l.account);
            let p = crate::backup::check_folder(&d, &roots).map_err(|r| r.on("folder"))?;
            Some(p.display().to_string())
        }
        f => f,
    };
    if l.folder_move
        .as_ref()
        .is_some_and(|m| m.state.blocks_sync())
    {
        return Err(ApiError::new(StatusCode::CONFLICT, "account.folder_moving"));
    }
    let options = match &req.selection {
        Some(sel) => {
            if sel.exclude.len() > 100 || sel.exclude.iter().any(|p| p.is_empty() || p.len() > 200)
            {
                return Err(ApiError::validation("selection.exclude", "value.invalid"));
            }
            if sel.max_file_bytes == Some(0) {
                return Err(
                    ApiError::new(StatusCode::UNPROCESSABLE_ENTITY, "validation.failed")
                        .field_message(
                            "selection.maxFileBytes",
                            "range.invalid",
                            crate::messages::Message::new(crate::messages::RANGE_INVALID)
                                .arg("min", 1)
                                .arg("max", i64::MAX),
                        ),
                );
            }
            if let Some(folders) = folders {
                // Top-level folders iCloud creates after this choice are new.
                if folders.is_some() {
                    stored.chosen_at = Some(now_ms());
                }
                stored.folders = folders;
            }
            stored.new_folders = sel.new_folders;
            stored.exclude = sel.exclude.clone();
            stored.max_file_bytes = sel.max_file_bytes;
            Some(serde_json::to_value(&stored).map_err(ApiError::internal)?)
        }
        None => None,
    };
    let actor = s.actor();
    let now = now_ms();
    let enabled = req.enabled;
    let dir = folder.clone();
    state
        .db(move |c| {
            c.writer()?.set_files_settings(
                &actor,
                account,
                &icv_catalog::FilesUpdate {
                    enabled,
                    dir: dir.as_deref(),
                    options: options.as_ref(),
                },
                now,
            )
        })
        .await
        .map_err(|e| match e.code {
            "conflict" => ApiError::validation("folder", "backup.in_use"),
            _ => e,
        })?;
    state.account_updated(account);
    // A run now, unless Apple asked to slow down (then the scheduled one).
    if req.enabled
        && req.start_sync == Some(true)
        && !state.engine().is_running(account)
        && !crate::routes::accounts::manual_runs_wait(&state, &l.account)
    {
        let _ = state
            .start_sync(
                account,
                icv_engine::SyncMode::Auto,
                icv_catalog::RunCause::Manual,
                Some(s.user.id),
            )
            .await;
    }
    Ok(Json(settings_view(&state, account, true).await?))
}

#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct EstimateFolderView {
    pub key: String,
    pub name: String,
    pub app_folder: bool,
    pub items: Option<i64>,
    pub bytes: Option<i64>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct LooseFilesView {
    pub count: i64,
    pub bytes: i64,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct TotalView {
    pub items: Option<i64>,
    pub bytes: Option<i64>,
}

#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct FilesEstimateView {
    /// Empty for those who do not see the account's files (`foldersHidden`).
    pub folders: Vec<EstimateFolderView>,
    /// The caller manages the account without seeing its files: only the
    /// totals are given.
    pub folders_hidden: bool,
    pub loose_files: LooseFilesView,
    pub total: TotalView,
    pub approximate: bool,
    pub free_bytes: Option<u64>,
}

/// The drive's top level as iCloud has it now, with sizes, for choosing
/// what to back up. It asks iCloud.
#[utoipa::path(get, path = "/api/v1/accounts/{id}/files/estimate", tag = "files",
    params(("id" = String, Path)),
    responses((status = 200, body = FilesEstimateView), (status = 403, body = Problem), (status = 404, body = Problem),
        (status = 409, body = Problem), (status = 503, body = Problem)),
    security(("session" = [])))]
pub async fn files_estimate(
    State(state): State<AppState>,
    SignedIn(s): SignedIn,
    ApiPath(id): ApiPath<String>,
) -> ApiResult<Json<FilesEstimateView>> {
    let l = crate::routes::accounts::load_managed(&state, &s, &id).await?;
    let account = l.account.id;
    let e = state
        .engine()
        .files_estimate(account)
        .await
        .map_err(|e| match e {
            EstimateError::Busy => ApiError::new(StatusCode::CONFLICT, "sync.already_running"),
            EstimateError::NeedsReauth => {
                ApiError::new(StatusCode::CONFLICT, "account.needs_reauth")
            }
            EstimateError::Unavailable => ApiError::new(StatusCode::CONFLICT, "files.unavailable"),
            EstimateError::Throttled { retry_after } => {
                let secs = retry_after.unwrap_or(60);
                ApiError::new(StatusCode::SERVICE_UNAVAILABLE, "files.icloud_busy")
                    .arg("retryAfterSeconds", secs)
            }
            EstimateError::Other(e) => ApiError::internal(e),
        })?;
    let config = state.db(move |c| c.reader()?.files_config(account)).await?;
    let folder = config
        .and_then(|c| c.dir)
        .unwrap_or_else(|| default_folder(&l.account));
    let free = tokio::task::spawn_blocking(move || {
        crate::backup::disk_bytes(std::path::Path::new(&folder)).map(|(_, free)| free)
    })
    .await
    .ok()
    .flatten();
    let (items, bytes) = e.totals();
    // Names are the account's files: only for those who see them.
    let sees = l.standing.sees_files();
    Ok(Json(FilesEstimateView {
        folders_hidden: !sees,
        folders: if sees {
            e.folders
                .into_iter()
                .map(|f| EstimateFolderView {
                    key: f.key,
                    name: f.name,
                    app_folder: f.app_folder,
                    items: f.items,
                    bytes: f.bytes,
                })
                .collect()
        } else {
            Vec::new()
        },
        loose_files: LooseFilesView {
            count: e.loose_files,
            bytes: e.loose_bytes,
        },
        total: TotalView { items, bytes },
        approximate: true,
        free_bytes: free,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn previews_never_send_active_content_inline() {
        assert_eq!(kind_by_extension(Some("html")), PreviewKind::Text);
        assert_eq!(
            view_type(PreviewKind::Text, Some("html")),
            "application/octet-stream"
        );
        assert_eq!(kind_by_extension(Some("svg")), PreviewKind::None);
        assert_eq!(
            view_type(PreviewKind::Image, Some("svg")),
            "application/octet-stream"
        );
        assert_eq!(view_type(PreviewKind::Pdf, Some("pdf")), "application/pdf");
        assert_eq!(kind_by_extension(Some("PDF")), PreviewKind::Pdf);
        assert!(confirm_required(1001, 0));
        assert!(confirm_required(1, 3 << 30));
        assert!(!confirm_required(1000, 2 << 30));
        assert_eq!(beside("/icloud/ming/"), "/icloud/ming-files");
    }
}

/// Mirror mode: lets the files held back go to the files' trash now.
#[utoipa::path(post, path = "/api/v1/accounts/{id}/files/held/confirm", tag = "files",
    params(("id" = String, Path)),
    responses((status = 200, body = FilesSettingsView), (status = 403, body = Problem), (status = 404, body = Problem),
        (status = 409, body = Problem)),
    security(("session" = []), ("csrf" = [])))]
pub async fn confirm_held_files(
    State(state): State<AppState>,
    SignedIn(s): SignedIn,
    ApiPath(id): ApiPath<String>,
) -> ApiResult<Json<FilesSettingsView>> {
    resolve_held(&state, &s, &id, false).await
}

/// Mirror mode: keeps the files held back, for good.
#[utoipa::path(post, path = "/api/v1/accounts/{id}/files/held/keep", tag = "files",
    params(("id" = String, Path)),
    responses((status = 200, body = FilesSettingsView), (status = 403, body = Problem), (status = 404, body = Problem),
        (status = 409, body = Problem)),
    security(("session" = []), ("csrf" = [])))]
pub async fn keep_held_files(
    State(state): State<AppState>,
    SignedIn(s): SignedIn,
    ApiPath(id): ApiPath<String>,
) -> ApiResult<Json<FilesSettingsView>> {
    resolve_held(&state, &s, &id, true).await
}

async fn resolve_held(
    state: &AppState,
    s: &crate::auth::SessionAuth,
    id: &str,
    keep: bool,
) -> ApiResult<Json<FilesSettingsView>> {
    let l = crate::routes::accounts::load_managed(state, s, id).await?;
    let account = l.account.id;
    if !l.files.as_ref().is_some_and(|(c, _)| c.held_at.is_some()) {
        return Err(ApiError::new(StatusCode::CONFLICT, "account.nothing_held"));
    }
    let actor = s.actor();
    if keep {
        state
            .engine()
            .dismiss_file_deletions(&actor, account)
            .await
            .map_err(engine_error)?;
    } else {
        state
            .engine()
            .confirm_file_deletions(&actor, account)
            .await
            .map_err(engine_error)?;
    }
    state.account_updated(account);
    Ok(Json(settings_view(state, account, true).await?))
}
