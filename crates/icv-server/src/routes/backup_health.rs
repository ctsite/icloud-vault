//! The backup health of an account: its written files in figures, the
//! files that can no longer be retrieved from iCloud, and checking those
//! again after they were put back from a backup of the NAS.
//!
//! The figures sum up what checking the files recorded (when they were
//! written, at the end of each sync, and with `icloud-vault verify`);
//! nothing here reads the disk. Each account has two groups: its photos
//! and videos, and its shared albums. The backup of iCloud Drive is in
//! neither: its files are verified when they are downloaded and not
//! checked again.

use axum::Json;
use axum::extract::State;
use http::StatusCode;
use icv_catalog::{Account, Destination, HealthFigures, MediaKind};
use icv_engine::EngineError;
use serde::{Deserialize, Serialize};
use utoipa::{IntoParams, ToSchema};

use crate::auth::SignedIn;
use crate::error::{ApiError, ApiResult, Problem};
use crate::extract::{ApiPath, ApiQuery};
use crate::routes::accounts::{load, load_managed};
use crate::state::AppState;
use crate::util::{rfc3339, rfc3339_opt};

/// Files checked again at most per request, and about how many bytes.
const RECHECK_FILES: usize = 200;
const RECHECK_BYTES: u64 = 2 << 30;

/// One group of an account's written files in figures.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = BackupHealth)]
pub struct BackupHealthView {
    /// The conclusion, the first that applies: `lost` (some files can no
    /// longer be retrieved from iCloud), `disabled` (the account is
    /// turned off: nothing is checked), `first_sync` (no sync finished
    /// yet), `checking` (some files were not confirmed within
    /// `recheckDays`; the next syncs go on), `ok`. Files waiting for a
    /// download do not change it.
    pub state: String,
    /// A file confirmed within this many days counts as recently
    /// confirmed; a sync checks again those confirmed longer ago.
    pub recheck_days: u64,
    /// Files in the figures: `recentlyConfirmed + notRecentlyConfirmed +
    /// awaitingDownload + unrecoverable`.
    pub files: i64,
    /// Every file without a problem was confirmed at least once since
    /// then (the oldest last confirmation). Null while some file was never
    /// confirmed, or there is none.
    pub fully_confirmed_at: Option<String>,
    /// Confirmed within `recheckDays`.
    pub recently_confirmed: i64,
    /// Not confirmed within `recheckDays` (or never): the next syncs check
    /// them.
    pub not_recently_confirmed: i64,
    /// Of the files without a problem, those whose download could not be
    /// compared with iCloud's checksum (iCloud gave none of a known kind),
    /// only with its size. Later checks compare them with what was written
    /// (unchanged since), not with iCloud.
    pub size_only: i64,
    /// Missing or damaged, and iCloud still has them: the next sync
    /// downloads them again.
    pub awaiting_download: i64,
    /// Missing or damaged, and no longer in iCloud (or in a shared album
    /// no longer shared with the account): only a backup of the NAS can
    /// bring them back.
    pub unrecoverable: i64,
    /// When the newest of the problems still there was found.
    pub last_found_at: Option<String>,
    /// Always false: the figures do not cover the backup of iCloud Drive,
    /// whose files are verified when downloaded and not checked again.
    pub covers_drive_files: bool,
}

/// The view of one group's figures.
pub(crate) fn health_view(state: &AppState, a: &Account, f: &HealthFigures) -> BackupHealthView {
    let word = if f.unrecoverable > 0 {
        "lost"
    } else if !a.enabled {
        "disabled"
    } else if a.last_success_at.is_none() {
        "first_sync"
    } else if f.not_recently_confirmed() > 0 {
        "checking"
    } else {
        "ok"
    };
    BackupHealthView {
        state: word.into(),
        recheck_days: state.engine().config().recheck_after.as_secs() / 86_400,
        files: f.files(),
        fully_confirmed_at: rfc3339_opt(f.confirmed_since()),
        recently_confirmed: f.recently_confirmed,
        not_recently_confirmed: f.not_recently_confirmed(),
        size_only: f.size_only,
        awaiting_download: f.awaiting,
        unrecoverable: f.unrecoverable,
        last_found_at: rfc3339_opt(f.last_found),
        covers_drive_files: false,
    }
}

/// Files last confirmed at or after this count as recently confirmed.
pub(crate) fn recent_since(state: &AppState) -> i64 {
    let after = i64::try_from(state.engine().config().recheck_after.as_millis()).unwrap_or(0);
    state.now_ms().saturating_sub(after)
}

/// Which files, and which page.
#[derive(Debug, Default, Deserialize, IntoParams)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[into_params(parameter_in = Query)]
pub struct UnrecoverableQuery {
    /// `photos` (default) or `shared_albums`.
    pub group: Option<String>,
    /// The `next` of the page before.
    pub cursor: Option<String>,
    /// 1–200, default 100.
    pub limit: Option<usize>,
}

/// How many files have one kind of problem.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct UnrecoverableKind {
    /// `missing` (not there), `size` (not the size it was written with)
    /// or `hash` (not the content it was written with).
    pub kind: String,
    pub count: i64,
    /// Of those, files of photos and of videos.
    pub photos: i64,
    pub videos: i64,
    pub last_found_at: Option<String>,
}

/// A file that can no longer be retrieved from iCloud.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct UnrecoverableFile {
    pub file_id: String,
    /// Its item (null when it has none any more, or it is hidden).
    pub asset_id: Option<String>,
    /// `missing`, `size` or `hash`.
    pub kind: String,
    /// When the problem was first found.
    pub found_at: String,
    /// The size it was written with.
    pub bytes: Option<i64>,
    /// `photo`, `video` or `unknown`.
    pub media_kind: String,
    /// In the hidden area, which is closed: the item's id, name, path,
    /// date and thumbnail are left out until the password is entered
    /// again.
    pub hidden: bool,
    pub file_name: Option<String>,
    pub taken_at: Option<String>,
    /// Where to put it back: relative to `folder`.
    pub path: Option<String>,
    /// Null when there is none (yet), or the item is hidden.
    pub thumbnail: Option<String>,
}

/// The files of a group of an account that can no longer be retrieved
/// from iCloud.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct UnrecoverableList {
    /// `photos` or `shared_albums`.
    pub group: String,
    /// The account folder the paths are relative to (the photos folder of
    /// an account with the older layout).
    pub folder: String,
    /// Each kind of problem, also when none.
    pub kinds: Vec<UnrecoverableKind>,
    /// The user manages the account without seeing its photos: only the
    /// kinds, no names, paths or thumbnails (`items` is empty).
    pub content_hidden: bool,
    /// The most recently found first.
    pub items: Vec<UnrecoverableFile>,
    pub next: Option<String>,
}

fn group_of(group: Option<&str>) -> ApiResult<Destination> {
    match group {
        None | Some("" | "photos") => Ok(Destination::Backup),
        Some("shared_albums") => Ok(Destination::SharedAlbums),
        Some(_) => Err(ApiError::validation("group", "value.invalid")),
    }
}

fn group_word(g: Destination) -> &'static str {
    if g == Destination::SharedAlbums {
        "shared_albums"
    } else {
        "photos"
    }
}

/// The folder a group's paths are relative to, and their prefix in it.
fn folder_of(a: &Account, g: Destination) -> (String, &'static str) {
    match a.base_dir.as_deref() {
        Some(base) => (
            base.trim_end_matches('/').to_owned(),
            if g == Destination::SharedAlbums {
                "shared-albums/"
            } else {
                "photos/"
            },
        ),
        None => (a.backup_dir.trim_end_matches('/').to_owned(), ""),
    }
}

fn media_word(k: MediaKind) -> &'static str {
    match k {
        MediaKind::Photo => "photo",
        MediaKind::Video => "video",
        MediaKind::Unknown => "unknown",
    }
}

/// The files of an account that a check found missing or damaged and that
/// can no longer be retrieved from iCloud, for its owner and viewers (as
/// far as they see them: hidden items only once the password was entered
/// again). Administrators who do not see the account's photos get the
/// figures by kind only.
#[utoipa::path(get, path = "/api/v1/accounts/{id}/backup-health/unrecoverable", tag = "accounts",
    params(("id" = String, Path), UnrecoverableQuery),
    responses((status = 200, body = UnrecoverableList), (status = 401, body = Problem),
              (status = 403, body = Problem), (status = 404, body = Problem),
              (status = 422, body = Problem)),
    security(("session" = [])))]
pub async fn unrecoverable_files(
    State(state): State<AppState>,
    SignedIn(s): SignedIn,
    ApiPath(id): ApiPath<String>,
    ApiQuery(q): ApiQuery<UnrecoverableQuery>,
) -> ApiResult<Json<UnrecoverableList>> {
    let group = group_of(q.group.as_deref())?;
    let limit = q.limit.unwrap_or(100);
    if !(1..=200).contains(&limit) {
        return Err(ApiError::validation("limit", "value.invalid"));
    }
    let offset: usize = match q.cursor.as_deref() {
        None | Some("") => 0,
        Some(c) => c
            .parse()
            .map_err(|_| ApiError::validation("cursor", "value.invalid"))?,
    };
    let l = load(&state, &s, &id).await?;
    let account = l.account.id;
    let sees = l.standing.sees_photos();
    let viewer = s.viewer.clone().ok_or_else(ApiError::unauthenticated)?;
    let (counts, page) = state
        .db(move |c| {
            let r = c.reader()?;
            let counts = r.unrecoverable_counts(account, group)?;
            let page = if sees {
                r.unrecoverable_files(&viewer, account, group, offset, limit)?
            } else {
                None
            };
            Ok((counts, page))
        })
        .await?;
    let (folder, prefix) = folder_of(&l.account, group);
    let (items, next) = match page {
        Some(p) => (
            p.items
                .into_iter()
                .map(|f| UnrecoverableFile {
                    file_id: f.file.to_string(),
                    asset_id: f.asset.map(|a| a.to_string()),
                    kind: f.problem.as_str().into(),
                    found_at: rfc3339(f.found_at),
                    bytes: f.size,
                    media_kind: media_word(f.media_kind).into(),
                    hidden: f.hidden,
                    file_name: f.filename,
                    taken_at: rfc3339_opt(f.taken_at),
                    path: f.local_path.map(|p| format!("{prefix}{p}")),
                    thumbnail: f
                        .asset
                        .zip(f.thumb.as_ref())
                        .map(|(a, t)| crate::routes::library::thumb_view(a, t).url),
                })
                .collect(),
            p.next.map(|n| n.to_string()),
        ),
        None => (Vec::new(), None),
    };
    Ok(Json(UnrecoverableList {
        group: group_word(group).into(),
        folder,
        kinds: counts
            .iter()
            .map(|k| UnrecoverableKind {
                kind: k.problem.as_str().into(),
                count: k.count,
                photos: k.photos,
                videos: k.videos,
                last_found_at: rfc3339_opt(k.last_found),
            })
            .collect(),
        content_hidden: !sees,
        items,
        next,
    }))
}

/// What checking the files again found.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct RecheckResult {
    /// Files read this time.
    pub checked: u64,
    /// There and as written: they leave the list.
    pub confirmed: u64,
    /// Still missing or damaged, or there as written but older than the
    /// version iCloud last had (which the vault never got): they stay on
    /// the list.
    pub still_unrecoverable: u64,
    /// Missing or damaged, but iCloud has them again: the next sync
    /// downloads them.
    pub requeued: u64,
    /// Could not be read (no clear answer): left as they were.
    pub unreadable: u64,
    /// Changed while they were read: left as the change made them.
    pub changed: u64,
    /// Files of the list not checked this time (over the limit of one
    /// request): ask again.
    pub remaining: u64,
}

/// Checks again, now, the account's files that can no longer be retrieved
/// from iCloud (both groups), after they were put back from a backup of
/// the NAS: one that is there and as it was written is confirmed and
/// leaves the list, unless iCloud had a newer version of it since it was
/// written (the vault never got that one). Up to 200 files (about 2 GiB)
/// per request, the longest known first; `remaining` says how many are
/// left. Its owner and administrators. Refused while a sync or other work
/// on the account runs (`409 sync.already_running`) or its folders are
/// moving (`409 account.folder_moving`).
#[utoipa::path(post, path = "/api/v1/accounts/{id}/backup-health/recheck", tag = "accounts",
    params(("id" = String, Path)),
    responses((status = 200, body = RecheckResult), (status = 401, body = Problem),
              (status = 403, body = Problem), (status = 404, body = Problem),
              (status = 409, body = Problem)),
    security(("session" = []), ("csrf" = [])))]
pub async fn recheck_unrecoverable(
    State(state): State<AppState>,
    SignedIn(s): SignedIn,
    ApiPath(id): ApiPath<String>,
) -> ApiResult<Json<RecheckResult>> {
    let l = load_managed(&state, &s, &id).await?;
    let account = l.account.id;
    let r = state
        .engine()
        .recheck_unrecoverable(account, RECHECK_FILES, RECHECK_BYTES)
        .await
        .map_err(|e| match e {
            EngineError::Busy => ApiError::new(StatusCode::CONFLICT, "sync.already_running"),
            EngineError::FolderMoving => {
                ApiError::new(StatusCode::CONFLICT, "account.folder_moving")
            }
            EngineError::Catalog(c) => c.into(),
            other => ApiError::internal(other),
        })?;
    state.account_updated(account);
    let v = &r.report;
    Ok(Json(RecheckResult {
        checked: v.checked,
        confirmed: v.ok,
        // Every file checked here is no longer in iCloud: an older copy
        // of one stays lost.
        still_unrecoverable: v.unrecoverable + v.outdated,
        requeued: v.requeued,
        unreadable: v.unreadable,
        changed: v.changed,
        remaining: u64::try_from(r.remaining).unwrap_or(u64::MAX),
    }))
}
