//! One item: its detail, what browsers can show of it (thumbnail, preview,
//! playable video, poster), its files as saved, and archives of them.
//!
//! Every request resolves the item through the catalog with the caller's
//! `Viewer` (URLs name an item and a version, which are not secrets: the
//! permission is checked every time). An item the caller may not see, one
//! that does not exist or was purged, and a hidden one without the hidden
//! photos open all answer `404 not_found`. Files are served from the paths
//! the catalog recorded, opened below their configured root without
//! following links ([`crate::files`]).
//!
//! Before an item's preview is made here, its grid thumbnail stands in
//! (never an original a browser cannot show, such as HEIC or RAW); the URL
//! changes once the preview is there, and `library.changed` (`media`) says
//! so.

use std::collections::HashMap;
use std::path::PathBuf;

use axum::extract::State;
use axum::response::{IntoResponse, Response};
use http::{HeaderMap, HeaderValue, StatusCode, header};
use icv_catalog::{
    Area, AssetId, FileId, FileKind, IcloudState, MediaFlags, MediaItem, MediaKind, Purpose,
    RenditionFile,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use utoipa::{IntoParams, ToSchema};

use crate::auth::Caller;
use crate::error::{ApiError, ApiResult, Problem};
use crate::extract::{ApiPath, ApiQuery};
use crate::files::{self, Caching, Serve};
use crate::routes::library::{AssetSummaryView, ThumbView, summary_view, thumb_view, viewer_of};
use crate::routes::views::PlaceNameView;
use crate::routes::views::UserSummary;
use crate::state::AppState;
use crate::util::{hex, rfc3339, rfc3339_opt, sha256};
use crate::zip::{DosTime, Names};

/// An item's id from the path (one that does not parse names nothing).
fn asset_id(text: &str) -> ApiResult<AssetId> {
    text.trim()
        .parse::<i64>()
        .ok()
        .filter(|n| *n > 0)
        .map(AssetId::new)
        .ok_or_else(ApiError::not_found)
}

/// An item's files, if the caller may see it.
async fn media_item(state: &AppState, caller: &Caller, id: AssetId) -> ApiResult<MediaItem> {
    let viewer = viewer_of(caller)?;
    state
        .db(move |c| c.reader()?.media_item(&viewer, id))
        .await?
        .ok_or_else(ApiError::not_found)
}

/// The folder a file of the account lies under: its backup folder, or the
/// cache.
pub(crate) fn root_of(state: &AppState, root: &str) -> PathBuf {
    if root.is_empty() {
        state.engine().config().cache_dir.clone()
    } else {
        PathBuf::from(root)
    }
}

/// The name of the original without its extension.
fn stem(item: &MediaItem) -> String {
    item.filename
        .as_deref()
        .map(|f| match f.rfind('.') {
            Some(i) if i > 0 => &f[..i],
            _ => f,
        })
        .filter(|s| !s.is_empty())
        .map_or_else(|| format!("item-{}", item.asset), str::to_owned)
}

/// The last component of a stored path: the file's name as saved.
fn base_name(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

/// The media type a rendition is served as. Videos made for browsers are
/// H.264 in MP4 (Apple's renditions are taken to be H.264 too; a QuickTime
/// file holding it plays as MP4).
fn rendition_type(r: &RenditionFile) -> &'static str {
    if r.rendition.purpose == Purpose::Video {
        "video/mp4"
    } else {
        files::media_type(r.rendition.uti.as_deref(), r.rendition.format.as_deref())
    }
}

/// Whether browsers show a still of this type as it is.
fn displayable(uti: Option<&str>) -> bool {
    matches!(
        uti,
        Some("public.jpeg" | "public.png" | "com.compuserve.gif" | "org.webmproject.webp")
    )
}

/// What the viewer shows of a still: the preview, else the thumbnail (it
/// stands in until the preview is made).
fn still_of(item: &MediaItem) -> Option<&RenditionFile> {
    item.rendition(Purpose::Preview)
        .or_else(|| item.rendition(Purpose::Thumb))
}

fn is_live(item: &MediaItem) -> bool {
    item.flags.contains(MediaFlags::LIVE_PHOTO) && item.media_kind != MediaKind::Video
}

/// A file to send: its root, path, type and the name to save it under.
#[derive(Debug, Clone)]
pub(crate) struct Sendable {
    pub root: String,
    pub path: String,
    pub content_type: String,
    pub name: String,
    pub size: Option<i64>,
    /// A strong validator of the content.
    pub etag: String,
}

fn file_etag(f: &icv_catalog::MediaFileRef) -> String {
    match &f.sha256 {
        Some(s) if !s.is_empty() => hex(&s[..s.len().min(16)]),
        _ => format!("f{}s{}", f.file, f.size.unwrap_or(0)),
    }
}

fn sendable_file(f: &icv_catalog::MediaFileRef) -> Sendable {
    Sendable {
        root: f.root.clone(),
        path: f.path.clone(),
        content_type: files::media_type(f.uti.as_deref(), None).into(),
        name: base_name(&f.path).to_owned(),
        size: f.size,
        etag: file_etag(f),
    }
}

/// The web version: what any device opens. A video's playable MP4; for a
/// still, the edited version or the original when browsers show it as it
/// is (full size), else Apple's largest JPEG rendition, else the preview.
pub(crate) fn web_version(item: &MediaItem) -> Option<Sendable> {
    let stem = stem(item);
    let named = |s: Sendable, ext: &str| Sendable {
        name: format!("{stem}.{ext}"),
        ..s
    };
    if item.media_kind == MediaKind::Video {
        let r = item.rendition(Purpose::Video)?;
        return Some(named(rendition_sendable(r), "mp4"));
    }
    if item.edited
        && let Some(f) = item
            .files
            .iter()
            .find(|f| f.kind == FileKind::Full && !f.of_master && displayable(f.uti.as_deref()))
    {
        let s = sendable_file(f);
        let ext = files::extension_of(&s.content_type);
        return Some(named(s, ext));
    }
    if !item.edited
        && let Some(f) = item.file_of_kind(FileKind::Original)
        && displayable(f.uti.as_deref())
    {
        let s = sendable_file(f);
        let ext = files::extension_of(&s.content_type);
        return Some(named(s, ext));
    }
    if !item.edited {
        for kind in [FileKind::Full, FileKind::Large, FileKind::Medium] {
            if let Some(f) = item
                .files
                .iter()
                .find(|f| f.kind == kind && f.of_master && displayable(f.uti.as_deref()))
            {
                let s = sendable_file(f);
                let ext = files::extension_of(&s.content_type);
                return Some(named(s, ext));
            }
        }
    }
    let r = still_of(item)?;
    let s = rendition_sendable(r);
    let ext = files::extension_of(&s.content_type);
    Some(named(s, ext))
}

fn rendition_sendable(r: &RenditionFile) -> Sendable {
    Sendable {
        root: r.root.clone(),
        path: r.path.clone(),
        content_type: rendition_type(r).into(),
        name: base_name(&r.path).to_owned(),
        size: r.rendition.size,
        etag: r.rendition.version.clone(),
    }
}

/// Long caching only for a URL that names the current content.
fn caching_for(asked: Option<&str>, current: &str) -> Caching {
    if asked == Some(current) {
        Caching::Immutable
    } else {
        Caching::Revalidate
    }
}

async fn send(
    state: &AppState,
    headers: &HeaderMap,
    s: Sendable,
    caching: Caching,
    attachment: bool,
) -> ApiResult<Response> {
    let root = root_of(state, &s.root);
    files::serve_file(
        headers,
        root,
        s.path,
        Serve {
            content_type: s.content_type,
            etag: s.etag,
            caching,
            attachment: attachment.then_some(s.name),
        },
    )
    .await
}

/// A rendition's version, given in the URL.
#[derive(Debug, Default, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct VersionParams {
    /// The content's version (from the detail's URL); the answer is
    /// cached for good when it is the current one.
    pub v: Option<String>,
    /// A width the caller would like; only the sizes there are served.
    pub w: Option<String>,
}

async fn send_rendition(
    state: &AppState,
    headers: &HeaderMap,
    item: &MediaItem,
    rendition: Option<&RenditionFile>,
    asked: Option<&str>,
) -> ApiResult<Response> {
    let Some(r) = rendition else {
        crate::media::nudge(state, item.asset);
        return Err(ApiError::not_found());
    };
    let caching = if asked == Some(r.rendition.version.as_str()) {
        Caching::Immutable
    } else {
        Caching::Revalidate
    };
    send(state, headers, rendition_sendable(r), caching, false).await
}

/// The grid thumbnail. The version in the path changes with the content,
/// so the answer is cached for good; `w` is accepted and the one size
/// there is served.
#[utoipa::path(get, path = "/api/v1/assets/{id}/thumb/{v}", tag = "library",
    params(("id" = String, Path), ("v" = String, Path, description = "The thumbnail's version"), ("w" = Option<String>, Query)),
    responses((status = 200, description = "The image"), (status = 304, description = "Not modified"),
        (status = 404, body = Problem)),
    security(("session" = []), ("bearer" = [])))]
pub async fn get_thumb(
    State(state): State<AppState>,
    caller: Caller,
    headers: HeaderMap,
    ApiPath((id, v)): ApiPath<(String, String)>,
) -> ApiResult<Response> {
    let item = media_item(&state, &caller, asset_id(&id)?).await?;
    send_rendition(
        &state,
        &headers,
        &item,
        item.rendition(Purpose::Thumb),
        Some(&v),
    )
    .await
}

/// The still the viewer shows (the edited version when there is one);
/// until it is made, the thumbnail.
#[utoipa::path(get, path = "/api/v1/assets/{id}/preview", tag = "library",
    params(("id" = String, Path), VersionParams),
    responses((status = 200, description = "The image"), (status = 304, description = "Not modified"),
        (status = 404, body = Problem)),
    security(("session" = []), ("bearer" = [])))]
pub async fn get_preview(
    State(state): State<AppState>,
    caller: Caller,
    headers: HeaderMap,
    ApiPath(id): ApiPath<String>,
    ApiQuery(q): ApiQuery<VersionParams>,
) -> ApiResult<Response> {
    let item = media_item(&state, &caller, asset_id(&id)?).await?;
    if item.media_kind == MediaKind::Video {
        return Err(ApiError::not_found());
    }
    send_rendition(&state, &headers, &item, still_of(&item), q.v.as_deref()).await
}

/// A video's playable version (H.264 in MP4). Byte ranges are served.
#[utoipa::path(get, path = "/api/v1/assets/{id}/video", tag = "library",
    params(("id" = String, Path), VersionParams),
    responses((status = 200, description = "The video"), (status = 206, description = "A range of it"),
        (status = 404, body = Problem), (status = 416, description = "No such range")),
    security(("session" = []), ("bearer" = [])))]
pub async fn get_video(
    State(state): State<AppState>,
    caller: Caller,
    headers: HeaderMap,
    ApiPath(id): ApiPath<String>,
    ApiQuery(q): ApiQuery<VersionParams>,
) -> ApiResult<Response> {
    let item = media_item(&state, &caller, asset_id(&id)?).await?;
    if item.media_kind != MediaKind::Video {
        return Err(ApiError::not_found());
    }
    send_rendition(
        &state,
        &headers,
        &item,
        item.rendition(Purpose::Video),
        q.v.as_deref(),
    )
    .await
}

/// A Live Photo's moving part, playable. Byte ranges are served.
#[utoipa::path(get, path = "/api/v1/assets/{id}/live-video", tag = "library",
    params(("id" = String, Path), VersionParams),
    responses((status = 200, description = "The video"), (status = 206, description = "A range of it"),
        (status = 404, body = Problem)),
    security(("session" = []), ("bearer" = [])))]
pub async fn get_live_video(
    State(state): State<AppState>,
    caller: Caller,
    headers: HeaderMap,
    ApiPath(id): ApiPath<String>,
    ApiQuery(q): ApiQuery<VersionParams>,
) -> ApiResult<Response> {
    let item = media_item(&state, &caller, asset_id(&id)?).await?;
    if !is_live(&item) {
        return Err(ApiError::not_found());
    }
    send_rendition(
        &state,
        &headers,
        &item,
        item.rendition(Purpose::Video),
        q.v.as_deref(),
    )
    .await
}

/// A video's still (its first frame); the thumbnail until it is made.
#[utoipa::path(get, path = "/api/v1/assets/{id}/poster", tag = "library",
    params(("id" = String, Path), VersionParams),
    responses((status = 200, description = "The image"), (status = 404, body = Problem)),
    security(("session" = []), ("bearer" = [])))]
pub async fn get_poster(
    State(state): State<AppState>,
    caller: Caller,
    headers: HeaderMap,
    ApiPath(id): ApiPath<String>,
    ApiQuery(q): ApiQuery<VersionParams>,
) -> ApiResult<Response> {
    let item = media_item(&state, &caller, asset_id(&id)?).await?;
    if item.media_kind != MediaKind::Video {
        return Err(ApiError::not_found());
    }
    let r = item
        .rendition(Purpose::Poster)
        .or_else(|| item.rendition(Purpose::Thumb));
    send_rendition(&state, &headers, &item, r, q.v.as_deref()).await
}

/// The web version as an attachment (JPEG or what the NAS made for photos,
/// the playable MP4 for videos).
#[utoipa::path(get, path = "/api/v1/assets/{id}/web", tag = "library",
    params(("id" = String, Path), VersionParams),
    responses((status = 200, description = "The file"), (status = 404, body = Problem)),
    security(("session" = []), ("bearer" = [])))]
pub async fn get_web(
    State(state): State<AppState>,
    caller: Caller,
    headers: HeaderMap,
    ApiPath(id): ApiPath<String>,
    ApiQuery(q): ApiQuery<VersionParams>,
) -> ApiResult<Response> {
    let item = media_item(&state, &caller, asset_id(&id)?).await?;
    let s = web_version(&item).ok_or_else(ApiError::not_found)?;
    let caching = caching_for(q.v.as_deref(), &s.etag);
    send(&state, &headers, s, caching, true).await
}

/// One file of the item as saved (in the backup folder, or one of Apple's
/// renditions in the cache), as an attachment.
#[utoipa::path(get, path = "/api/v1/assets/{id}/files/{fileId}", tag = "library",
    params(("id" = String, Path), ("fileId" = String, Path), VersionParams),
    responses((status = 200, description = "The file"), (status = 206, description = "A range of it"),
        (status = 404, body = Problem)),
    security(("session" = []), ("bearer" = [])))]
pub async fn get_file(
    State(state): State<AppState>,
    caller: Caller,
    headers: HeaderMap,
    ApiPath((id, file)): ApiPath<(String, String)>,
    ApiQuery(q): ApiQuery<VersionParams>,
) -> ApiResult<Response> {
    let item = media_item(&state, &caller, asset_id(&id)?).await?;
    let fid = file
        .trim()
        .parse::<i64>()
        .ok()
        .map(FileId::new)
        .ok_or_else(ApiError::not_found)?;
    let f = item.file(fid).ok_or_else(ApiError::not_found)?;
    let s = sendable_file(f);
    let caching = caching_for(q.v.as_deref(), &s.etag);
    send(&state, &headers, s, caching, true).await
}

/// The original as imported, as an attachment.
#[utoipa::path(get, path = "/api/v1/assets/{id}/original", tag = "library",
    params(("id" = String, Path), VersionParams),
    responses((status = 200, description = "The file"), (status = 404, body = Problem)),
    security(("session" = []), ("bearer" = [])))]
pub async fn get_original(
    State(state): State<AppState>,
    caller: Caller,
    headers: HeaderMap,
    ApiPath(id): ApiPath<String>,
    ApiQuery(q): ApiQuery<VersionParams>,
) -> ApiResult<Response> {
    let item = media_item(&state, &caller, asset_id(&id)?).await?;
    let f = item
        .files
        .iter()
        .find(|f| f.kind == FileKind::Original && f.of_master)
        .or_else(|| item.file_of_kind(FileKind::Original))
        .ok_or_else(ApiError::not_found)?;
    let s = sendable_file(f);
    let caching = caching_for(q.v.as_deref(), &s.etag);
    send(&state, &headers, s, caching, true).await
}

/// One entry of an archive.
#[derive(Debug, Clone)]
pub(crate) struct ArchiveEntry {
    pub root: PathBuf,
    pub path: String,
    pub name: String,
    pub time: DosTime,
}

/// Every backup file of an item, as archive entries.
fn backup_entries(state: &AppState, item: &MediaItem, names: &mut Names) -> Vec<ArchiveEntry> {
    item.files
        .iter()
        .filter(|f| f.destination.is_kept())
        .map(|f| ArchiveEntry {
            root: root_of(state, &f.root),
            path: f.path.clone(),
            name: names.unique(base_name(&f.path)),
            time: DosTime::from_local_ms(item.local_ms),
        })
        .collect()
}

/// Every backup file of the item (originals, edited versions, Live Photo
/// videos), as a ZIP archive streamed as it is made.
#[utoipa::path(get, path = "/api/v1/assets/{id}/archive", tag = "library",
    params(("id" = String, Path)),
    responses((status = 200, description = "application/zip"), (status = 404, body = Problem),
        (status = 429, body = Problem)),
    security(("session" = []), ("bearer" = [])))]
pub async fn get_archive(
    State(state): State<AppState>,
    caller: Caller,
    ApiPath(id): ApiPath<String>,
) -> ApiResult<Response> {
    let item = media_item(&state, &caller, asset_id(&id)?).await?;
    let mut names = Names::default();
    let entries = backup_entries(&state, &item, &mut names);
    if entries.is_empty() {
        return Err(ApiError::not_found());
    }
    let name = format!("{}.zip", stem(&item));
    crate::archive::respond(&state, &caller, entries, &name)
}

// ---------------------------------------------------------------------------
// The detail

#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct LocationView {
    pub latitude: f64,
    pub longitude: f64,
    pub altitude: Option<f64>,
}

#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct MasterView {
    pub filename: Option<String>,
    pub item_type: Option<String>,
    pub width: Option<i64>,
    pub height: Option<i64>,
}

/// A file of the item.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AssetFileView {
    pub id: String,
    /// `original`, `original_alt`, `live_video`, `full`, `large`,
    /// `medium`, `thumb`, `video_full`, `video_medium`, `video_small`,
    /// `live_video_edited`, `sidecar`.
    pub kind: String,
    pub of_master: bool,
    /// `backup` or `cache`.
    pub destination: String,
    pub uti: Option<String>,
    pub width: Option<i64>,
    pub height: Option<i64>,
    pub size: Option<i64>,
    /// `pending`, `downloading`, `downloaded`, `verified`, `failed`,
    /// `skipped`, `removed`.
    pub state: String,
    /// Matched iCloud's checksum; null until checked.
    pub checksum_ok: Option<bool>,
    pub downloaded_at: Option<String>,
    pub verified_at: Option<String>,
    pub removed_from_icloud: bool,
    /// The file's name as saved.
    pub name: Option<String>,
    /// Backup files: where it lies in the account's backup folder.
    pub path: Option<String>,
    /// GET it to download; null while it is not on the NAS.
    pub url: Option<String>,
}

#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct DerivativeView {
    pub id: String,
    /// `thumb`, `preview`, `video`, `poster`.
    pub purpose: String,
    /// `apple` or `local`.
    pub source: String,
    pub format: Option<String>,
    pub width: Option<i64>,
    pub height: Option<i64>,
    pub size: Option<i64>,
    pub content_hash: Option<String>,
    pub ready: bool,
}

/// What the file itself says (EXIF, QuickTime).
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ExifView {
    pub camera_make: Option<String>,
    pub camera_model: Option<String>,
    pub lens: Option<String>,
    pub focal_length: Option<f64>,
    #[serde(rename = "focalLength35mm")]
    pub focal_length_35mm: Option<f64>,
    pub f_number: Option<f64>,
    /// Seconds.
    pub exposure_time: Option<f64>,
    pub iso: Option<i64>,
    pub width: Option<i64>,
    pub height: Option<i64>,
    pub duration_ms: Option<i64>,
    pub video_codec: Option<String>,
    pub frame_rate: Option<f64>,
}

/// An album the item is in.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AlbumRefView {
    pub id: String,
    pub name: Option<String>,
    /// The folders it is in, outermost first.
    pub folders: Vec<String>,
    pub cover: Option<ThumbView>,
}

/// What an integration wrote about the item.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AnnotationView {
    pub id: String,
    pub namespace: String,
    #[schema(value_type = Object)]
    pub body: Value,
    pub created_at: String,
    pub updated_at: String,
    /// The name of the token that wrote it (the namespace when unknown).
    pub source: String,
}

#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct StillView {
    /// Add `&w=<one of widths>`.
    pub url: String,
    pub widths: Vec<i64>,
}

#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct VideoView {
    pub url: String,
    /// The media type (`video/mp4`).
    #[serde(rename = "type")]
    pub kind: String,
}

#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PosterView {
    pub url: String,
}

/// What a browser can show. Each URL carries the content's version (`v`),
/// so it changes when the content does and is cached for good.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct RenditionsView {
    /// Photos and Live Photos: the still (the thumbnail until the preview
    /// is made).
    pub preview: Option<StillView>,
    /// Videos: playable, Range supported.
    pub video: Option<VideoView>,
    /// Live Photos: the moving part.
    pub live_video: Option<VideoView>,
    /// Videos: a still of the first frame (the thumbnail until it is made).
    pub poster: Option<PosterView>,
}

/// One entry of the download menu.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct DownloadOption {
    /// `web`, `original`, `alternate`, `edited`, `live_video`,
    /// `edited_live_video`.
    pub variant: String,
    /// The file's name as it will be saved.
    pub name: String,
    /// Its media type.
    #[serde(rename = "type")]
    pub kind: String,
    pub size: Option<i64>,
    pub url: String,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct ArchiveLink {
    pub url: String,
    pub name: String,
}

/// Everything about one item.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AssetDetailView {
    pub summary: AssetSummaryView,
    pub added_at: Option<String>,
    /// Seconds east of UTC where it was taken.
    pub tz_offset: Option<i64>,
    pub tz_name: Option<String>,
    pub title: Option<String>,
    pub description: Option<String>,
    pub keywords: Vec<String>,
    pub location: Option<LocationView>,
    /// Where it was taken, in English: the names of its place with the
    /// country (`placeName.full.en`).
    pub place: Option<String>,
    /// Where it was taken, by name in every language: found from the
    /// location.
    pub place_name: Option<PlaceNameView>,
    /// The renditions show the edited version.
    pub edited: bool,
    /// `present`, `recently_deleted` or `gone`.
    pub icloud_state: String,
    pub left_icloud_at: Option<String>,
    pub trashed_at: Option<String>,
    pub master: Option<MasterView>,
    pub files: Vec<AssetFileView>,
    pub derivatives: Vec<DerivativeView>,
    pub exif: Option<ExifView>,
    pub albums: Vec<AlbumRefView>,
    pub annotations: Vec<AnnotationView>,
    /// The named people in it, from iCloud (the website does not
    /// recognise faces itself), in the order of their faces.
    pub people: Vec<crate::routes::people::PhotoPersonView>,
    pub renditions: RenditionsView,
    pub downloads: Vec<DownloadOption>,
    pub archive: ArchiveLink,
    /// An item of a shared album: who added it, when, and where its file
    /// is; null for the library's items.
    pub shared_album: Option<SharedAlbumItemView>,
}

/// What the viewer says about an item of a shared album.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SharedAlbumItemView {
    /// The shared album (the copy the item is in).
    pub id: String,
    pub name: Option<String>,
    /// The account shares the album (else it subscribed).
    pub owned: bool,
    pub owner_name: Option<String>,
    /// Who added it, when known.
    pub added_by: Option<String>,
    /// The account itself added it.
    pub added_by_account: bool,
    pub added_at: Option<String>,
    /// Items added with it (itself included).
    pub batch_count: i64,
    /// Its place in the album (from 1) and the album's size.
    pub index: Option<i64>,
    pub total: i64,
    /// Its file is a reduced copy (iCloud keeps no original for the older
    /// kind of shared album); else the original.
    pub reduced: bool,
    /// The album is no longer shared with the account (the website marks
    /// it as not shared now).
    pub not_shared_since: Option<String>,
    /// Other accounts of the caller's that have it too.
    pub other_account_ids: Vec<String>,
    /// Where its file is, from the account folder
    /// (`shared-albums/<album>/<file>`); null until it is written.
    pub path: Option<String>,
}

fn shared_item_view(i: &icv_catalog::SharedItemInfo) -> SharedAlbumItemView {
    SharedAlbumItemView {
        id: i.library.to_string(),
        name: i.album_name.clone(),
        owned: i.owned,
        owner_name: i.owner_name.clone(),
        added_by: i.contributor_name.clone(),
        added_by_account: i.by_account,
        added_at: rfc3339_opt(i.added_at),
        batch_count: i.batch_count,
        index: i.index,
        total: i.total,
        reduced: i.reduced,
        not_shared_since: rfc3339_opt(i.unshared_since),
        other_account_ids: i.other_accounts.iter().map(ToString::to_string).collect(),
        path: i.path.clone(),
    }
}

fn icloud_word(s: IcloudState) -> &'static str {
    match s {
        IcloudState::Present => "present",
        IcloudState::RecentlyDeleted => "recently_deleted",
        IcloudState::Gone => "gone",
    }
}

fn downloads_of(item: &MediaItem) -> Vec<DownloadOption> {
    let id = item.asset;
    let mut out = Vec::new();
    if let Some(w) = web_version(item) {
        out.push(DownloadOption {
            variant: "web".into(),
            url: format!("/api/v1/assets/{id}/web?v={}", w.etag),
            name: w.name,
            kind: w.content_type,
            size: w.size,
        });
    }
    let order = [
        "original",
        "alternate",
        "edited",
        "live_video",
        "edited_live_video",
    ];
    let mut files: Vec<DownloadOption> = item
        .files
        .iter()
        .filter(|f| f.destination.is_kept())
        .filter_map(|f| {
            let variant = match (f.kind, f.of_master) {
                (FileKind::Original, _) => "original",
                (FileKind::OriginalAlt, _) => "alternate",
                (FileKind::Full | FileKind::VideoFull, false) => "edited",
                (FileKind::LiveVideo, _) => "live_video",
                (FileKind::LiveVideoEdited, _) => "edited_live_video",
                _ => return None,
            };
            Some(DownloadOption {
                variant: variant.into(),
                name: base_name(&f.path).to_owned(),
                kind: files::media_type(f.uti.as_deref(), None).into(),
                size: f.size,
                url: format!("/api/v1/assets/{id}/files/{}?v={}", f.file, file_etag(f)),
            })
        })
        .collect();
    files.sort_by_key(|d| order.iter().position(|o| *o == d.variant).unwrap_or(9));
    out.extend(files);
    out
}

fn renditions_of(item: &MediaItem) -> RenditionsView {
    let id = item.asset;
    let video = item.media_kind == MediaKind::Video;
    let width = |r: &RenditionFile| {
        vec![
            r.rendition
                .width
                .or(r.rendition.height)
                .unwrap_or(1024)
                .max(1),
        ]
    };
    RenditionsView {
        preview: if video {
            None
        } else {
            still_of(item).map(|r| StillView {
                url: format!("/api/v1/assets/{id}/preview?v={}", r.rendition.version),
                widths: width(r),
            })
        },
        video: if video {
            item.rendition(Purpose::Video).map(|r| VideoView {
                url: format!("/api/v1/assets/{id}/video?v={}", r.rendition.version),
                kind: "video/mp4".into(),
            })
        } else {
            None
        },
        live_video: if is_live(item) {
            item.rendition(Purpose::Video).map(|r| VideoView {
                url: format!("/api/v1/assets/{id}/live-video?v={}", r.rendition.version),
                kind: "video/mp4".into(),
            })
        } else {
            None
        },
        poster: if video {
            item.rendition(Purpose::Poster)
                .or_else(|| item.rendition(Purpose::Thumb))
                .map(|r| PosterView {
                    url: format!("/api/v1/assets/{id}/poster?v={}", r.rendition.version),
                })
        } else {
            None
        },
    }
}

fn detail_view(
    view: &icv_catalog::AssetView,
    item: &MediaItem,
    users: &HashMap<icv_catalog::UserId, UserSummary>,
    shared: Option<&icv_catalog::SharedItemInfo>,
) -> AssetDetailView {
    let d = &view.detail;
    let in_trash = d.summary.area == Area::Trash;
    let summary = summary_view(
        &d.summary,
        d.trashed_at.filter(|_| in_trash),
        in_trash.then(|| view.trashed_by.and_then(|u| users.get(&u).cloned())),
        view.purge_at,
        d.left_icloud_at,
    );
    let id = d.summary.id;
    let versions: HashMap<FileId, String> =
        item.files.iter().map(|f| (f.file, file_etag(f))).collect();
    let files = d
        .files
        .iter()
        .map(|f| {
            let path = view.file_paths.get(&f.id);
            let url = path.map(|_| match versions.get(&f.id) {
                Some(v) => format!("/api/v1/assets/{id}/files/{}?v={v}", f.id),
                None => format!("/api/v1/assets/{id}/files/{}", f.id),
            });
            AssetFileView {
                id: f.id.to_string(),
                kind: f.kind.as_str().into(),
                of_master: f.of_master,
                destination: f.destination.as_str().into(),
                uti: f.uti.clone(),
                width: f.width,
                height: f.height,
                size: f.size,
                state: f.state.as_str().into(),
                checksum_ok: f.checksum_ok,
                downloaded_at: rfc3339_opt(f.downloaded_at),
                verified_at: rfc3339_opt(f.verified_at),
                removed_from_icloud: f.removed_from_icloud,
                name: path.map(|p| base_name(p).to_owned()),
                path: path.filter(|_| f.destination.is_kept()).cloned(),
                url,
            }
        })
        .collect();
    AssetDetailView {
        summary,
        added_at: rfc3339_opt(d.added_at),
        tz_offset: d.tz_offset,
        tz_name: d.tz_name.clone(),
        title: d.title.clone(),
        description: d.description.clone(),
        keywords: d.keywords.clone(),
        location: d.location.as_ref().map(|l| LocationView {
            latitude: l.latitude,
            longitude: l.longitude,
            altitude: l.altitude,
        }),
        place: d.place.as_ref().map(|p| p.full.en.clone()),
        place_name: d.place.as_ref().map(PlaceNameView::from),
        edited: d.edited,
        icloud_state: icloud_word(d.icloud_state).into(),
        left_icloud_at: rfc3339_opt(d.left_icloud_at),
        trashed_at: rfc3339_opt(d.trashed_at),
        master: d.master.as_ref().map(|m| MasterView {
            filename: m.filename.clone(),
            item_type: m.item_type.clone(),
            width: m.width,
            height: m.height,
        }),
        files,
        derivatives: d
            .derivatives
            .iter()
            .map(|x| DerivativeView {
                id: x.id.to_string(),
                purpose: x.purpose.as_str().into(),
                source: x.source.as_str().into(),
                format: x.format.clone(),
                width: x.width,
                height: x.height,
                size: x.size,
                content_hash: x.content_hash.clone(),
                ready: x.ready,
            })
            .collect(),
        exif: d.exif.as_ref().map(|e| ExifView {
            camera_make: e.camera_make.clone(),
            camera_model: e.camera_model.clone(),
            lens: e.lens.clone(),
            focal_length: e.focal_length,
            focal_length_35mm: e.focal_length_35mm,
            f_number: e.f_number,
            exposure_time: e.exposure_time,
            iso: e.iso,
            width: e.width,
            height: e.height,
            duration_ms: e.duration_ms,
            video_codec: e.video_codec.clone(),
            frame_rate: e.frame_rate,
        }),
        albums: view
            .albums
            .iter()
            .map(|a| AlbumRefView {
                id: a.id.to_string(),
                name: a.name.clone(),
                folders: a.folders.clone(),
                cover: a
                    .cover
                    .as_ref()
                    .zip(a.cover_asset)
                    .map(|(t, asset)| thumb_view(asset, t)),
            })
            .collect(),
        people: d
            .people
            .iter()
            .map(crate::routes::people::photo_person_view)
            .collect(),
        annotations: d
            .annotations
            .iter()
            .map(|n| AnnotationView {
                id: n.id.to_string(),
                namespace: n.namespace.clone(),
                body: n.body.clone(),
                created_at: rfc3339(n.created_at),
                updated_at: rfc3339(n.updated_at),
                source: n
                    .token
                    .and_then(|t| view.annotation_sources.get(&t).cloned())
                    .unwrap_or_else(|| n.namespace.clone()),
            })
            .collect(),
        renditions: renditions_of(item),
        downloads: downloads_of(item),
        archive: ArchiveLink {
            url: format!("/api/v1/assets/{id}/archive"),
            name: format!("{}.zip", stem(item)),
        },
        shared_album: shared.map(shared_item_view),
    }
}

/// Everything about one item, for the viewer. `ETag` and `If-None-Match`
/// spare unchanged answers.
#[utoipa::path(get, path = "/api/v1/assets/{id}", tag = "library",
    params(("id" = String, Path)),
    responses((status = 200, body = AssetDetailView), (status = 304, description = "Not modified"),
        (status = 404, body = Problem)),
    security(("session" = []), ("bearer" = [])))]
pub async fn get_asset(
    State(state): State<AppState>,
    caller: Caller,
    headers: HeaderMap,
    ApiPath(id): ApiPath<String>,
) -> ApiResult<Response> {
    let id = asset_id(&id)?;
    let viewer = viewer_of(&caller)?;
    let (view, item, users, shared) = state
        .db(move |c| {
            let r = c.reader()?;
            let Some(view) = r.asset_view(&viewer, id)? else {
                return Ok(None);
            };
            // Tokens without `files:read` still read the detail; the
            // renditions then come from what the detail knows.
            let item = match r.media_item(&viewer, id) {
                Ok(Some(i)) => i,
                Ok(None) => return Ok(None),
                Err(icv_catalog::Error::Forbidden(_)) => MediaItem {
                    asset: id,
                    account: view.detail.summary.account,
                    area: view.detail.summary.area,
                    local_ms: view.detail.summary.local_ms,
                    media_kind: view.detail.summary.media_kind,
                    flags: view.detail.summary.flags,
                    edited: view.detail.edited,
                    filename: view.detail.master.as_ref().and_then(|m| m.filename.clone()),
                    files: Vec::new(),
                    renditions: Vec::new(),
                },
                Err(e) => return Err(e),
            };
            let users = crate::routes::library::user_summaries(&r, view.trashed_by)?;
            let shared = r.shared_item_info(&viewer, id)?;
            Ok(Some((view, item, users, shared)))
        })
        .await?
        .ok_or_else(ApiError::not_found)?;
    let body = detail_view(&view, &item, &users, shared.as_ref());
    let text = serde_json::to_vec(&body).map_err(ApiError::internal)?;
    let etag = format!("\"{}\"", hex(&sha256(&text)[..12]));
    let mut h = HeaderMap::new();
    if let Ok(v) = HeaderValue::from_str(&etag) {
        h.insert(header::ETAG, v);
    }
    h.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("private, no-cache"),
    );
    if files::not_modified(&headers, &etag, None) {
        return Ok((StatusCode::NOT_MODIFIED, h).into_response());
    }
    h.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/json"),
    );
    Ok((StatusCode::OK, h, text).into_response())
}

/// The sizes of the kinds of archive of some items.
pub(crate) struct Estimate {
    pub web: i64,
    pub original: i64,
    pub live_videos: i64,
}

/// What each kind of archive of these items weighs.
pub(crate) fn estimate(items: &[MediaItem]) -> Estimate {
    let mut e = Estimate {
        web: 0,
        original: 0,
        live_videos: 0,
    };
    for item in items {
        for f in item.files.iter().filter(|f| f.destination.is_kept()) {
            match f.kind {
                FileKind::Original | FileKind::OriginalAlt => e.original += f.size.unwrap_or(0),
                FileKind::LiveVideo => e.live_videos += f.size.unwrap_or(0),
                _ => {}
            }
        }
        if let Some(w) = web_version(item) {
            e.web += w.size.unwrap_or(0);
        }
    }
    e
}

/// The entries of an archive of several items: the originals (a RAW with
/// its paired JPEG) or the web versions, each with or without the Live
/// Photo videos.
pub(crate) fn selection_entries(
    state: &AppState,
    items: &[MediaItem],
    web: bool,
    live_videos: bool,
) -> Vec<ArchiveEntry> {
    let mut names = Names::default();
    let mut out = Vec::new();
    for item in items {
        let time = DosTime::from_local_ms(item.local_ms);
        let mut add = |s: Sendable, names: &mut Names| {
            out.push(ArchiveEntry {
                root: root_of(state, &s.root),
                path: s.path,
                name: names.unique(&s.name),
                time,
            });
        };
        if web {
            if let Some(w) = web_version(item) {
                add(w, &mut names);
            }
        } else {
            for kind in [FileKind::Original, FileKind::OriginalAlt] {
                if let Some(f) = item
                    .files
                    .iter()
                    .find(|f| f.kind == kind && f.destination.is_kept())
                {
                    add(sendable_file(f), &mut names);
                }
            }
        }
        if live_videos && is_live(item) {
            let live = if web {
                item.rendition(Purpose::Video).map(|r| {
                    let mut s = rendition_sendable(r);
                    s.name = format!("{}.mp4", stem(item));
                    s
                })
            } else {
                None
            }
            .or_else(|| {
                item.files
                    .iter()
                    .find(|f| f.kind == FileKind::LiveVideo && f.destination.is_kept())
                    .map(sendable_file)
            });
            if let Some(s) = live {
                add(s, &mut names);
            }
        }
    }
    out
}
