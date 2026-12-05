//! The album site's lists (every grid: the timeline, the hidden photos,
//! smart albums, albums, shared libraries, search, the vault's trash, what
//! left iCloud), their groups, counts and facets, and the vault's trash:
//! removing, restoring, clearing.
//!
//! Every read goes through the catalog with the caller's `Viewer`, which
//! narrows it to the accounts the caller sees. An album, a library or an
//! item outside that scope answers `404 not_found`, the same as one that
//! does not exist; the hidden photos answer `403 auth.reauth_required`
//! until the password was confirmed again; API tokens never see them.

use std::collections::{HashMap, HashSet};

use axum::Json;
use axum::extract::State;
use http::StatusCode;
use icv_catalog::time::Day;
use icv_catalog::{
    AccountId, AlbumId, Area, AssetId, Cursor, LibraryId, ListGranularity, ListItem, ListOrder,
    ListQuery, MediaFlags, MediaKind, MediaTypes, Narrowing, PageAt, PersonId, SmartAlbum, User,
    UserId, Viewer,
};
use icv_engine::{EngineError, PurgeSelection};
use serde::{Deserialize, Serialize};
use utoipa::{IntoParams, ToSchema};

use crate::auth::{Caller, SignedIn};
use crate::error::{ApiError, ApiResult, Problem};
use crate::extract::{ApiJson, ApiQuery};
use crate::routes::views::{PlaceNameView, UserSummary};
use crate::state::AppState;
use crate::util::rfc3339;

/// The dominant colour of a thumbnail, until it is computed: a neutral
/// grey for every item.
pub const PLACEHOLDER_COLOR: &str = "#9a9aa0";

/// Items a list of changes may name.
const MAX_CHANGE_IDS: usize = 10_000;

/// The parameters every list takes (`docs/api/library.md`, `albums.md`).
#[derive(Debug, Default, Clone, Deserialize, IntoParams)]
#[serde(rename_all = "camelCase")]
#[into_params(parameter_in = Query)]
pub struct ListParams {
    /// Comma-separated account ids; default every account the caller sees.
    pub accounts: Option<String>,
    /// One account id (links from the account pages).
    pub account: Option<String>,
    /// `library` (default), `hidden`, `trash`.
    pub area: Option<String>,
    /// `taken` (default), `removed` (the trash's default), `left`, `added`
    /// (when items were added to a shared album; a shared album's
    /// default). An album without it lists in its own order.
    pub order: Option<String>,
    /// `photo` or `video`.
    pub kind: Option<String>,
    /// A media flag: `live`, `screenshot`, `panorama`, `slow_motion`,
    /// `time_lapse`, `burst`, `selfie`, `portrait`, `hdr`, `raw`,
    /// `cinematic`.
    pub flag: Option<String>,
    pub favorite: Option<String>,
    pub in_icloud: Option<String>,
    /// `YYYY-MM-DD`, inclusive, of the order's day.
    pub from: Option<String>,
    /// `YYYY-MM-DD`, exclusive.
    pub until: Option<String>,
    /// An album's id.
    pub album: Option<String>,
    /// A shared library's id.
    pub library: Option<String>,
    /// A shared album's id (`/shared-albums`): its items. Not with
    /// `album`, `library` or `sharedAlbums`.
    pub shared_album: Option<String>,
    /// `true`: the shared albums' items instead of the library's (one copy
    /// of each album the caller sees), as the search's part for shared
    /// albums. API tokens see none.
    pub shared_albums: Option<String>,
    /// Search words.
    pub q: Option<String>,
    /// Comma-separated: `photo`, `video`, `live`, `screenshot`.
    pub media: Option<String>,
    /// A camera model, exactly (case aside).
    pub camera: Option<String>,
    /// Text one of the place's names contains, in English or Chinese
    /// (case aside; either way of writing Tai).
    pub place: Option<String>,
    pub has_location: Option<String>,
    /// A person's id (`/people`, the suggestions, the viewer): the items
    /// showing them, from iCloud.
    pub person: Option<String>,
    /// An annotation namespace.
    pub annotation_source: Option<String>,
    /// The viewer's offset from UTC in minutes east (`-new
    /// Date().getTimezoneOffset()` in a browser), -1080 to 1080: the days
    /// of `order=removed` and `order=left` (their groups, `from` and
    /// `until`) begin at its midnight. Without it, the server's local
    /// time. Capture days are the items' own.
    pub utc_offset: Option<String>,
}

/// A list's parameters, read and checked.
#[derive(Debug, Clone)]
pub struct OwnedList {
    pub shared_album: Option<LibraryId>,
    pub shared_albums: bool,
    pub area: Area,
    pub order: ListOrder,
    pub accounts: Option<Vec<AccountId>>,
    pub library: Option<LibraryId>,
    pub album: Option<AlbumId>,
    pub kind: Option<MediaKind>,
    pub flag: Option<MediaFlags>,
    pub favorite: Option<bool>,
    pub in_icloud: Option<bool>,
    pub from: Option<Day>,
    pub until: Option<Day>,
    pub text: Option<String>,
    pub media: Option<MediaTypes>,
    pub camera: Option<String>,
    pub place: Option<String>,
    pub has_location: Option<bool>,
    pub person: Option<PersonId>,
    pub annotation_namespace: Option<String>,
    pub utc_offset_min: Option<i32>,
}

impl OwnedList {
    pub fn query(&self) -> ListQuery<'_> {
        ListQuery {
            area: self.area,
            order: self.order,
            accounts: self.accounts.as_deref(),
            library: self.library,
            shared_album: self.shared_album,
            shared_albums: self.shared_albums,
            album: self.album,
            kind: self.kind,
            flag: self.flag,
            favorite: self.favorite,
            in_icloud: self.in_icloud,
            from: self.from,
            until: self.until,
            text: self.text.as_deref(),
            media: self.media,
            camera: self.camera.as_deref(),
            place: self.place.as_deref(),
            has_location: self.has_location,
            person: self.person,
            annotation_namespace: self.annotation_namespace.as_deref(),
            utc_offset_min: self.utc_offset_min,
        }
    }
}

fn invalid(field: &str) -> ApiError {
    ApiError::validation(field, "value.invalid")
}

fn non_empty(v: &Option<String>) -> Option<&str> {
    v.as_deref().map(str::trim).filter(|t| !t.is_empty())
}

fn parse_bool(field: &str, v: &Option<String>) -> ApiResult<Option<bool>> {
    match non_empty(v) {
        None => Ok(None),
        Some("true") => Ok(Some(true)),
        Some("false") => Ok(Some(false)),
        Some(_) => Err(invalid(field)),
    }
}

/// A `YYYY-MM-DD` day.
pub fn parse_day(field: &str, v: &Option<String>) -> ApiResult<Option<Day>> {
    let Some(t) = non_empty(v) else {
        return Ok(None);
    };
    let parts: Vec<&str> = t.split('-').collect();
    let [y, mo, d] = parts.as_slice() else {
        return Err(invalid(field));
    };
    let (Ok(year), Ok(month), Ok(day)) = (y.parse::<i32>(), mo.parse::<u32>(), d.parse::<u32>())
    else {
        return Err(invalid(field));
    };
    if y.len() != 4 || mo.len() != 2 || d.len() != 2 {
        return Err(invalid(field));
    }
    let n = icv_catalog::time::days_from_civil(year, month, day);
    let back = Day::from_number(n);
    if (back.year, back.month, back.day) != (year, month, day) {
        return Err(invalid(field));
    }
    Ok(Some(back))
}

/// An id from the query: one that does not parse names nothing (404).
fn parse_ref(v: &Option<String>) -> ApiResult<Option<i64>> {
    match non_empty(v) {
        None => Ok(None),
        Some(t) => t
            .parse::<i64>()
            .ok()
            .filter(|n| *n > 0)
            .map(Some)
            .ok_or_else(ApiError::not_found),
    }
}

/// The name of each media flag, as lists send them.
pub const FLAG_NAMES: &[(MediaFlags, &str)] = &[
    (MediaFlags::LIVE_PHOTO, "live"),
    (MediaFlags::SCREENSHOT, "screenshot"),
    (MediaFlags::PANORAMA, "panorama"),
    (MediaFlags::SLOW_MOTION, "slow_motion"),
    (MediaFlags::TIME_LAPSE, "time_lapse"),
    (MediaFlags::BURST, "burst"),
    (MediaFlags::SELFIE, "selfie"),
    (MediaFlags::PORTRAIT, "portrait"),
    (MediaFlags::HDR, "hdr"),
    (MediaFlags::RAW, "raw"),
    (MediaFlags::CINEMATIC, "cinematic"),
];

/// Account ids from `accounts` (comma-separated) or `account`. Ids that
/// do not parse match nothing.
pub fn parse_accounts(
    accounts: &Option<String>,
    account: &Option<String>,
) -> Option<Vec<AccountId>> {
    let text = non_empty(accounts).or(non_empty(account))?;
    Some(
        text.split(',')
            .filter_map(|t| t.trim().parse::<i64>().ok())
            .filter(|n| *n > 0)
            .map(AccountId::new)
            .collect(),
    )
}

impl ListParams {
    pub fn parse(&self) -> ApiResult<OwnedList> {
        let area = match non_empty(&self.area) {
            None | Some("library") => Area::Library,
            Some("hidden") => Area::Hidden,
            Some("trash") => Area::Trash,
            Some(_) => return Err(invalid("area")),
        };
        let album = parse_ref(&self.album)?.map(AlbumId::new);
        let shared_album = parse_ref(&self.shared_album)?.map(LibraryId::new);
        let shared_albums = parse_bool("sharedAlbums", &self.shared_albums)? == Some(true);
        if (shared_album.is_some() || shared_albums)
            && (album.is_some() || non_empty(&self.library).is_some())
        {
            return Err(invalid(if shared_album.is_some() {
                "sharedAlbum"
            } else {
                "sharedAlbums"
            }));
        }
        if shared_album.is_some() && shared_albums {
            return Err(invalid("sharedAlbums"));
        }
        let order = match non_empty(&self.order) {
            None if album.is_some() => ListOrder::Album,
            None if shared_album.is_some() && area != Area::Trash => ListOrder::Added,
            None if area == Area::Trash => ListOrder::Removed,
            None | Some("taken") => ListOrder::Taken,
            Some("removed") => ListOrder::Removed,
            Some("left") => ListOrder::Left,
            Some("added") => ListOrder::Added,
            Some(_) => return Err(invalid("order")),
        };
        let kind = match non_empty(&self.kind) {
            None => None,
            Some("photo") => Some(MediaKind::Photo),
            Some("video") => Some(MediaKind::Video),
            Some(_) => return Err(invalid("kind")),
        };
        let flag = match non_empty(&self.flag) {
            None => None,
            Some(f) => Some(
                FLAG_NAMES
                    .iter()
                    .find(|(_, n)| *n == f)
                    .map(|(b, _)| *b)
                    .ok_or_else(|| invalid("flag"))?,
            ),
        };
        let media = match non_empty(&self.media) {
            None => None,
            Some(t) => {
                let mut m = MediaTypes::default();
                for part in t.split(',').map(str::trim).filter(|p| !p.is_empty()) {
                    match part {
                        "photo" => m.photo = true,
                        "video" => m.video = true,
                        "live" => m.live = true,
                        "screenshot" => m.screenshot = true,
                        _ => return Err(invalid("media")),
                    }
                }
                Some(m)
            }
        };
        let text = |v: &Option<String>, field: &str| -> ApiResult<Option<String>> {
            match non_empty(v) {
                Some(t) if t.chars().count() > 200 => Err(invalid(field)),
                Some(t) => Ok(Some(t.to_owned())),
                None => Ok(None),
            }
        };
        Ok(OwnedList {
            shared_album,
            shared_albums,
            area,
            order,
            accounts: parse_accounts(&self.accounts, &self.account),
            library: parse_ref(&self.library)?.map(LibraryId::new),
            album,
            kind,
            flag,
            favorite: parse_bool("favorite", &self.favorite)?,
            in_icloud: parse_bool("inIcloud", &self.in_icloud)?,
            from: parse_day("from", &self.from)?,
            until: parse_day("until", &self.until)?,
            text: text(&self.q, "q")?,
            media,
            camera: text(&self.camera, "camera")?,
            place: text(&self.place, "place")?,
            has_location: parse_bool("hasLocation", &self.has_location)?,
            person: match non_empty(&self.person) {
                None => None,
                Some(p) => Some(
                    p.parse::<i64>()
                        .ok()
                        .filter(|n| *n > 0)
                        .map(PersonId::new)
                        .ok_or_else(|| invalid("person"))?,
                ),
            },
            annotation_namespace: text(&self.annotation_source, "annotationSource")?,
            utc_offset_min: match non_empty(&self.utc_offset) {
                None => None,
                Some(v) => Some(
                    v.parse::<i32>()
                        .ok()
                        .filter(|m| (-1080..=1080).contains(m))
                        .ok_or_else(|| invalid("utcOffset"))?,
                ),
            },
        })
    }
}

/// Where a page starts and how long it is.
#[derive(Debug, Default, Deserialize, IntoParams)]
#[serde(rename_all = "camelCase")]
#[into_params(parameter_in = Query)]
pub struct PageParams {
    /// Items after this cursor (older).
    pub after: Option<String>,
    /// The items just before this cursor (newer).
    pub before: Option<String>,
    /// A page around this item, with `offset`.
    pub around: Option<String>,
    /// 1 to 500 (120 by default).
    pub limit: Option<String>,
}

impl PageParams {
    fn parse(&self) -> ApiResult<(PageAt, usize)> {
        let limit = match non_empty(&self.limit) {
            None => 120,
            Some(t) => t
                .parse::<i64>()
                .map_err(|_| invalid("limit"))?
                .clamp(1, 500),
        };
        let cursor = |field: &str, v: &str| Cursor::decode(v).ok_or_else(|| invalid(field));
        let given = [&self.after, &self.before, &self.around]
            .iter()
            .filter(|v| non_empty(v).is_some())
            .count();
        if given > 1 {
            return Err(invalid("after"));
        }
        let at = if let Some(a) = non_empty(&self.after) {
            PageAt::After(cursor("after", a)?)
        } else if let Some(b) = non_empty(&self.before) {
            PageAt::Before(cursor("before", b)?)
        } else if let Some(id) = non_empty(&self.around) {
            let n = id
                .parse::<i64>()
                .ok()
                .filter(|n| *n > 0)
                .ok_or_else(ApiError::not_found)?;
            PageAt::Around(AssetId::new(n))
        } else {
            PageAt::Start
        };
        Ok((at, usize::try_from(limit).unwrap_or(120)))
    }
}

/// A thumbnail: `url` with `?w=` set to one of `widths`.
#[derive(Debug, Clone, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ThumbView {
    /// Carries the content's version in its path, so it is cached for
    /// good; it never has a query string of its own.
    pub url: String,
    pub widths: Vec<i64>,
}

/// An item as a grid shows it.
#[derive(Debug, Clone, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AssetSummaryView {
    pub id: String,
    pub account_id: String,
    /// Local capture time, `YYYY-MM-DDTHH:mm:ss`, no zone.
    pub local_time: String,
    /// `YYYY-MM-DD`.
    pub day: String,
    /// `photo` or `video`.
    pub kind: String,
    pub flags: Vec<String>,
    pub favorite: bool,
    /// `library`, `hidden` or `trash`.
    pub area: String,
    /// Still in iCloud's library; false: kept only in the vault.
    pub in_icloud: bool,
    /// As shown (orientation applied).
    pub width: i64,
    pub height: i64,
    pub duration_ms: Option<i64>,
    /// Null while no thumbnail is ready.
    pub thumb: Option<ThumbView>,
    /// The thumbnail's dominant colour (a neutral grey for now).
    pub color: String,
    /// In the trash: when it went there.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub trashed_at: Option<String>,
    /// In the trash: who removed it (null: the account's mirror mode, or
    /// a user since deleted).
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(value_type = Option<UserSummary>)]
    pub trashed_by: Option<Option<UserSummary>>,
    /// In the trash: when it is deleted from the NAS.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub purge_at: Option<String>,
    /// When it left iCloud, when it did.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub left_icloud_at: Option<String>,
}

/// `YYYY-MM-DDTHH:mm:ss` of a local time in milliseconds.
pub fn local_time(local_ms: i64) -> String {
    let t = rfc3339(local_ms);
    t.get(..19).unwrap_or(&t).to_owned()
}

fn area_word(a: Area) -> &'static str {
    match a {
        Area::Library => "library",
        Area::Hidden => "hidden",
        Area::Trash => "trash",
    }
}

/// The URL of an item's thumbnail.
pub fn thumb_view(asset: AssetId, t: &icv_catalog::ThumbRef) -> ThumbView {
    ThumbView {
        url: format!("/api/v1/assets/{asset}/thumb/{}", t.version),
        widths: vec![t.width.or(t.height).unwrap_or(480).max(1)],
    }
}

/// The view of a summary and its trash details.
pub fn summary_view(
    s: &icv_catalog::AssetSummary,
    trashed_at: Option<i64>,
    trashed_by: Option<Option<UserSummary>>,
    purge_at: Option<i64>,
    left_icloud_at: Option<i64>,
) -> AssetSummaryView {
    let thumb = s.thumb.as_ref().map(|t| thumb_view(s.id, t));
    // Unknown sizes are laid out as 4:3 (the camera's usual shape) until
    // the image is there. The thumbnail is drawn as shown, so where its
    // shape (portrait or landscape) disagrees with the recorded size, the
    // recorded size is turned.
    let thumb_size = s.thumb.as_ref().and_then(|t| match (t.width, t.height) {
        (Some(w), Some(h)) if w > 0 && h > 0 => Some((w, h)),
        _ => None,
    });
    let (width, height) = match (s.width, s.height) {
        (Some(w), Some(h)) if w > 0 && h > 0 => match thumb_size {
            Some((tw, th)) if tw != th && (tw > th) != (w > h) => (h, w),
            _ => (w, h),
        },
        _ => thumb_size.unwrap_or((4032, 3024)),
    };
    AssetSummaryView {
        id: s.id.to_string(),
        account_id: s.account.to_string(),
        local_time: local_time(s.local_ms),
        day: s.day.to_string(),
        kind: if s.media_kind == MediaKind::Video {
            "video"
        } else {
            "photo"
        }
        .into(),
        flags: FLAG_NAMES
            .iter()
            .filter(|(b, _)| s.flags.contains(*b))
            .map(|(_, n)| (*n).to_owned())
            .collect(),
        favorite: s.favorite,
        area: area_word(s.area).into(),
        in_icloud: s.icloud_state == icv_catalog::IcloudState::Present,
        width,
        height,
        duration_ms: s.duration_ms,
        thumb,
        color: PLACEHOLDER_COLOR.into(),
        trashed_at: trashed_at.map(rfc3339),
        trashed_by,
        purge_at: purge_at.map(rfc3339),
        left_icloud_at: left_icloud_at.map(rfc3339),
    }
}

/// The users behind some ids, as others see them.
pub fn user_summaries(
    r: &icv_catalog::Reader<'_>,
    ids: impl IntoIterator<Item = UserId>,
) -> icv_catalog::Result<HashMap<UserId, UserSummary>> {
    let mut out = HashMap::new();
    for id in ids.into_iter().collect::<HashSet<_>>() {
        if let Some(u) = r.user(id)? {
            out.insert(id, UserSummary::from(&u));
        }
    }
    Ok(out)
}

fn item_views(
    r: &icv_catalog::Reader<'_>,
    items: &[ListItem],
) -> icv_catalog::Result<Vec<AssetSummaryView>> {
    let users = user_summaries(r, items.iter().filter_map(|i| i.trashed_by))?;
    Ok(items
        .iter()
        .map(|i| {
            let in_trash = i.summary.area == Area::Trash;
            summary_view(
                &i.summary,
                i.trashed_at,
                in_trash.then(|| i.trashed_by.and_then(|u| users.get(&u).cloned())),
                i.purge_at,
                i.left_icloud_at,
            )
        })
        .collect())
}

/// A page of a list.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AssetPage {
    pub items: Vec<AssetSummaryView>,
    /// `after` for the next (older) page; null at the end.
    pub next: Option<String>,
    /// `before` for the previous (newer) page; null at the start.
    pub prev: Option<String>,
    /// `around` pages: the list index of the first item (0 is the newest).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub offset: Option<i64>,
}

/// The caller's viewer, for reads of photos.
pub fn viewer_of(caller: &Caller) -> ApiResult<Viewer> {
    caller
        .viewer()
        .cloned()
        .ok_or_else(ApiError::unauthenticated)
}

/// A page of a list: from the start, `after` or `before` a cursor, or
/// `around` an item (with its position).
#[utoipa::path(get, path = "/api/v1/library/assets", tag = "library", params(ListParams, PageParams),
    responses((status = 200, body = AssetPage), (status = 403, body = Problem), (status = 404, body = Problem),
        (status = 422, body = Problem)),
    security(("session" = []), ("bearer" = [])))]
pub async fn list_assets(
    State(state): State<AppState>,
    caller: Caller,
    ApiQuery(list): ApiQuery<ListParams>,
    ApiQuery(page): ApiQuery<PageParams>,
) -> ApiResult<Json<AssetPage>> {
    let viewer = viewer_of(&caller)?;
    let list = list.parse()?;
    let (at, limit) = page.parse()?;
    let page = state
        .db(move |c| {
            let r = c.reader()?;
            let p = r.list_page(&viewer, &list.query(), at, limit)?;
            Ok((item_views(&r, &p.items)?, p.next, p.prev, p.offset))
        })
        .await?;
    Ok(Json(AssetPage {
        items: page.0,
        next: page.1.map(|c| c.encode()),
        prev: page.2.map(|c| c.encode()),
        offset: page.3,
    }))
}

/// The groups of a list's parameters.
#[derive(Debug, Default, Deserialize, IntoParams)]
#[serde(rename_all = "camelCase")]
#[into_params(parameter_in = Query)]
pub struct BucketParams {
    /// `day`, `month` (default) or `none`.
    pub granularity: Option<String>,
}

/// A group of a list.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct BucketView {
    /// `YYYY-MM-DD`, `YYYY-MM`, or empty for `none`.
    pub key: String,
    pub count: i64,
    /// `after=<start>` lists the group from its first item; `before=<start>`
    /// lists the items just before it.
    pub start: String,
    /// Day groups of the capture order: where most of the day's items were
    /// taken, in English (`placeName.short.en`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub place: Option<String>,
    /// The same place in every language.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub place_name: Option<PlaceNameView>,
}

#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct BucketList {
    /// `day`, `month` or `none`.
    pub granularity: String,
    /// Newest first.
    pub buckets: Vec<BucketView>,
    pub total: i64,
}

/// The days or months of a list with their counts (for the scrubber and
/// the list's height), or one group (an album in its own order).
#[utoipa::path(get, path = "/api/v1/library/buckets", tag = "library", params(ListParams, BucketParams),
    responses((status = 200, body = BucketList), (status = 403, body = Problem), (status = 404, body = Problem),
        (status = 422, body = Problem)),
    security(("session" = []), ("bearer" = [])))]
pub async fn list_buckets(
    State(state): State<AppState>,
    caller: Caller,
    ApiQuery(list): ApiQuery<ListParams>,
    ApiQuery(b): ApiQuery<BucketParams>,
) -> ApiResult<Json<BucketList>> {
    let viewer = viewer_of(&caller)?;
    let list = list.parse()?;
    let granularity = match non_empty(&b.granularity) {
        Some("day") => ListGranularity::Day,
        Some("none") => ListGranularity::None,
        None | Some("month") => ListGranularity::Month,
        Some(_) => return Err(invalid("granularity")),
    };
    let day_places = granularity == ListGranularity::Day;
    let out = state
        .db(move |c| {
            c.reader()?
                .list_buckets(&viewer, &list.query(), granularity)
        })
        .await?;
    Ok(Json(BucketList {
        granularity: match out.granularity {
            ListGranularity::Day => "day",
            ListGranularity::Month => "month",
            ListGranularity::None => "none",
        }
        .into(),
        total: out.total,
        buckets: out
            .buckets
            .into_iter()
            .map(|b| {
                let place = b.place.filter(|_| day_places);
                BucketView {
                    key: b.key,
                    count: b.count,
                    start: b.start.encode(),
                    place: place.as_ref().map(|p| p.short.en.clone()),
                    place_name: place.as_ref().map(PlaceNameView::from),
                }
            })
            .collect(),
    }))
}

/// How many items each area and smart album holds.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct LibraryCounts {
    pub library: i64,
    /// Null unless the hidden photos are open.
    pub hidden: Option<i64>,
    /// The vault's trash.
    pub trash: i64,
    /// Library and (when open) hidden items kept only in the vault.
    pub vault_only: i64,
    /// Each smart album's size, by its name (`favorites`, `videos`,
    /// `live_photos`, …).
    #[schema(value_type = Object)]
    pub smart: HashMap<String, i64>,
}

/// Accounts to narrow to.
#[derive(Debug, Default, Deserialize, IntoParams)]
#[serde(rename_all = "camelCase")]
#[into_params(parameter_in = Query)]
pub struct AccountsParams {
    /// Comma-separated account ids.
    pub accounts: Option<String>,
    /// One account id.
    pub account: Option<String>,
}

pub fn smart_name(s: SmartAlbum) -> &'static str {
    match s {
        SmartAlbum::Favorites => "favorites",
        SmartAlbum::Videos => "videos",
        SmartAlbum::LivePhotos => "live_photos",
        SmartAlbum::Selfies => "selfies",
        SmartAlbum::Portraits => "portraits",
        SmartAlbum::Screenshots => "screenshots",
        SmartAlbum::Panoramas => "panoramas",
        SmartAlbum::SlowMotion => "slow_motion",
        SmartAlbum::TimeLapse => "time_lapse",
        SmartAlbum::Bursts => "bursts",
        SmartAlbum::Raw => "raw",
    }
}

/// The sizes of the areas and smart albums the caller sees.
#[utoipa::path(get, path = "/api/v1/library/counts", tag = "library", params(AccountsParams),
    responses((status = 200, body = LibraryCounts), (status = 401, body = Problem)),
    security(("session" = []), ("bearer" = [])))]
pub async fn library_counts(
    State(state): State<AppState>,
    caller: Caller,
    ApiQuery(p): ApiQuery<AccountsParams>,
) -> ApiResult<Json<LibraryCounts>> {
    let viewer = viewer_of(&caller)?;
    let accounts = parse_accounts(&p.accounts, &p.account);
    let c = state
        .db(move |c| {
            c.reader()?.counts(
                &viewer,
                &Narrowing {
                    accounts: accounts.as_deref(),
                    ..Narrowing::default()
                },
            )
        })
        .await?;
    Ok(Json(LibraryCounts {
        library: c.library,
        hidden: c.hidden,
        trash: c.trash,
        vault_only: c.vault_only,
        smart: c
            .smart
            .iter()
            .map(|(s, n)| (smart_name(*s).to_owned(), *n))
            .collect(),
    }))
}

/// How many of each media type a list holds.
#[derive(Debug, Serialize, ToSchema)]
pub struct MediaCounts {
    pub photo: i64,
    pub video: i64,
    pub live: i64,
    pub screenshot: i64,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct ListFacets {
    /// The list without its `media` parameter.
    pub total: i64,
    pub media: MediaCounts,
}

/// The counts beside the media type filter: the list without its `media`
/// parameter, by type.
#[utoipa::path(get, path = "/api/v1/library/facets", tag = "library", params(ListParams),
    responses((status = 200, body = ListFacets), (status = 403, body = Problem), (status = 404, body = Problem),
        (status = 422, body = Problem)),
    security(("session" = []), ("bearer" = [])))]
pub async fn list_facets(
    State(state): State<AppState>,
    caller: Caller,
    ApiQuery(list): ApiQuery<ListParams>,
) -> ApiResult<Json<ListFacets>> {
    let viewer = viewer_of(&caller)?;
    let list = list.parse()?;
    let f = state
        .db(move |c| c.reader()?.list_facets(&viewer, &list.query()))
        .await?;
    Ok(Json(ListFacets {
        total: f.total,
        media: MediaCounts {
            photo: f.photo,
            video: f.video,
            live: f.live,
            screenshot: f.screenshot,
        },
    }))
}

// ---------------------------------------------------------------------------
// The vault's trash

/// Items to change.
#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct IdList {
    /// 1 to 10,000 item ids.
    pub ids: Vec<String>,
}

fn parse_ids(ids: &[String], max: usize) -> ApiResult<Vec<AssetId>> {
    if ids.is_empty() || ids.len() > max {
        return Err(invalid("ids"));
    }
    let mut out = Vec::with_capacity(ids.len());
    let mut seen = HashSet::new();
    for t in ids {
        // An id that does not parse names nothing.
        let n = t
            .trim()
            .parse::<i64>()
            .ok()
            .filter(|n| *n > 0)
            .ok_or_else(ApiError::not_found)?;
        if seen.insert(n) {
            out.push(AssetId::new(n));
        }
    }
    Ok(out)
}

/// Whether the user may change the vault of an account: its owner only,
/// whatever their role.
fn may_change(
    r: &icv_catalog::Reader<'_>,
    user: &User,
    account: AccountId,
) -> icv_catalog::Result<bool> {
    Ok(r.account_grants(account)?
        .iter()
        .any(|g| g.user == user.id && g.role == icv_catalog::AccessRole::Owner))
}

/// The items the user names, grouped by account: `404` when any is not
/// visible, `403` (with `forbidden`) when any account may not be changed
/// by the user.
async fn checked_items(
    state: &AppState,
    viewer: &Viewer,
    user: &User,
    ids: Vec<AssetId>,
    forbidden: &'static str,
) -> ApiResult<Vec<(AccountId, Vec<icv_catalog::VaultItem>)>> {
    let v = viewer.clone();
    let u = user.clone();
    let (items, allowed) = state
        .db(move |c| {
            let r = c.reader()?;
            let items = r.vault_items(&v, &ids)?;
            let mut allowed = HashMap::new();
            for i in items.iter().flatten() {
                if let std::collections::hash_map::Entry::Vacant(e) = allowed.entry(i.account) {
                    e.insert(may_change(&r, &u, i.account)?);
                }
            }
            Ok((items, allowed))
        })
        .await?;
    if items.iter().any(Option::is_none) {
        return Err(ApiError::not_found());
    }
    if allowed.values().any(|ok| !ok) {
        return Err(ApiError::new(StatusCode::FORBIDDEN, forbidden));
    }
    let mut by_account: Vec<(AccountId, Vec<icv_catalog::VaultItem>)> = Vec::new();
    for i in items.into_iter().flatten() {
        match by_account.iter_mut().find(|(a, _)| *a == i.account) {
            Some((_, v)) => v.push(i),
            None => by_account.push((i.account, vec![i])),
        }
    }
    Ok(by_account)
}

fn engine_error(e: EngineError) -> ApiError {
    match e {
        EngineError::Busy => ApiError::new(StatusCode::CONFLICT, "sync.already_running"),
        EngineError::Catalog(c) => c.into(),
        other => ApiError::internal(other),
    }
}

/// What went to the trash.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct RemoveResult {
    pub removed: i64,
    /// Of those, how many were kept only in the vault.
    pub vault_only: i64,
}

/// Removes items from the vault: they go to its trash for the account's
/// trash period. iCloud is not touched. The account's owner and the super
/// administrator; a request naming any item the user may not change is
/// refused as a whole.
#[utoipa::path(post, path = "/api/v1/library/remove", tag = "library", request_body = IdList,
    responses((status = 200, body = RemoveResult), (status = 403, body = Problem), (status = 404, body = Problem),
        (status = 422, body = Problem)),
    security(("session" = []), ("csrf" = [])))]
pub async fn remove_items(
    State(state): State<AppState>,
    SignedIn(s): SignedIn,
    ApiJson(req): ApiJson<IdList>,
) -> ApiResult<Json<RemoveResult>> {
    let viewer = s.viewer.clone().ok_or_else(ApiError::unauthenticated)?;
    let ids = parse_ids(&req.ids, MAX_CHANGE_IDS)?;
    let groups = checked_items(&state, &viewer, &s.user, ids, "library.remove_forbidden").await?;
    let actor = s.actor();
    let mut removed = 0i64;
    let mut vault_only = 0i64;
    for (account, items) in groups {
        let fresh: Vec<&icv_catalog::VaultItem> =
            items.iter().filter(|i| i.area != Area::Trash).collect();
        let ids: Vec<AssetId> = fresh.iter().map(|i| i.asset).collect();
        if ids.is_empty() {
            continue;
        }
        let only = i64::try_from(fresh.iter().filter(|i| !i.in_icloud).count()).unwrap_or(0);
        let n = state
            .engine()
            .trash(&actor, account, ids)
            .await
            .map_err(engine_error)?;
        removed += i64::try_from(n).unwrap_or(0);
        vault_only += only.min(i64::try_from(n).unwrap_or(0));
    }
    Ok(Json(RemoveResult {
        removed,
        vault_only,
    }))
}

/// How many came back from the trash.
#[derive(Debug, Serialize, ToSchema)]
pub struct RestoreResult {
    pub restored: i64,
}

/// Brings items back from the vault's trash to where they were. Items not
/// in the trash are left as they are.
#[utoipa::path(post, path = "/api/v1/library/restore", tag = "library", request_body = IdList,
    responses((status = 200, body = RestoreResult), (status = 403, body = Problem), (status = 404, body = Problem),
        (status = 422, body = Problem)),
    security(("session" = []), ("csrf" = [])))]
pub async fn restore_items(
    State(state): State<AppState>,
    SignedIn(s): SignedIn,
    ApiJson(req): ApiJson<IdList>,
) -> ApiResult<Json<RestoreResult>> {
    let viewer = s.viewer.clone().ok_or_else(ApiError::unauthenticated)?;
    let ids = parse_ids(&req.ids, MAX_CHANGE_IDS)?;
    let groups = checked_items(&state, &viewer, &s.user, ids, "library.trash_forbidden").await?;
    let actor = s.actor();
    let mut restored = 0i64;
    for (account, items) in groups {
        let ids: Vec<AssetId> = items
            .iter()
            .filter(|i| i.area == Area::Trash)
            .map(|i| i.asset)
            .collect();
        if ids.is_empty() {
            continue;
        }
        let n = state
            .engine()
            .restore(&actor, account, ids)
            .await
            .map_err(engine_error)?;
        restored += i64::try_from(n).unwrap_or(0);
    }
    Ok(Json(RestoreResult { restored }))
}

/// How many were deleted from the NAS.
#[derive(Debug, Serialize, ToSchema)]
pub struct PurgeResult {
    pub purged: i64,
}

/// Deletes items in the vault's trash from the NAS now. Items not in the
/// trash are skipped: this never deletes a photo straight from the
/// library. An account that is syncing answers `409
/// sync.already_running`.
#[utoipa::path(post, path = "/api/v1/library/purge", tag = "library", request_body = IdList,
    responses((status = 200, body = PurgeResult), (status = 403, body = Problem), (status = 404, body = Problem),
        (status = 409, body = Problem), (status = 422, body = Problem)),
    security(("session" = []), ("csrf" = [])))]
pub async fn purge_items(
    State(state): State<AppState>,
    SignedIn(s): SignedIn,
    ApiJson(req): ApiJson<IdList>,
) -> ApiResult<Json<PurgeResult>> {
    let viewer = s.viewer.clone().ok_or_else(ApiError::unauthenticated)?;
    let ids = parse_ids(&req.ids, MAX_CHANGE_IDS)?;
    let groups = checked_items(&state, &viewer, &s.user, ids, "library.trash_forbidden").await?;
    // Every account first: a syncing one refuses before anything goes.
    for (account, _) in &groups {
        if state.engine().is_running(*account) {
            return Err(ApiError::new(StatusCode::CONFLICT, "sync.already_running"));
        }
    }
    let actor = s.actor();
    let mut purged = 0i64;
    for (account, items) in groups {
        let ids: Vec<AssetId> = items
            .iter()
            .filter(|i| i.area == Area::Trash)
            .map(|i| i.asset)
            .collect();
        if ids.is_empty() {
            continue;
        }
        let r = state
            .engine()
            .purge(&actor, account, PurgeSelection::Assets(ids))
            .await
            .map_err(engine_error)?;
        purged += i64::try_from(r.purged).unwrap_or(0);
    }
    Ok(Json(PurgeResult { purged }))
}

/// Which trash to empty.
#[derive(Debug, Default, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct EmptyTrash {
    /// Only these accounts' trash; without it, every account the user may
    /// clear (those they own).
    pub accounts: Option<Vec<String>>,
}

/// Empties the vault's trash: deletes its items (those the user sees) from
/// the NAS.
#[utoipa::path(post, path = "/api/v1/library/empty-trash", tag = "library", request_body = EmptyTrash,
    responses((status = 200, body = PurgeResult), (status = 403, body = Problem), (status = 404, body = Problem),
        (status = 409, body = Problem), (status = 422, body = Problem)),
    security(("session" = []), ("csrf" = [])))]
pub async fn empty_trash(
    State(state): State<AppState>,
    SignedIn(s): SignedIn,
    crate::extract::OptionalJson(req): crate::extract::OptionalJson<EmptyTrash>,
) -> ApiResult<Json<PurgeResult>> {
    let viewer = s.viewer.clone().ok_or_else(ApiError::unauthenticated)?;
    let named: Option<Vec<AccountId>> = match req.and_then(|r| r.accounts) {
        Some(list) if list.is_empty() => return Err(invalid("accounts")),
        Some(list) => Some(
            list.iter()
                .map(|t| {
                    t.trim()
                        .parse::<i64>()
                        .ok()
                        .filter(|n| *n > 0)
                        .map(AccountId::new)
                        .ok_or_else(ApiError::not_found)
                })
                .collect::<ApiResult<_>>()?,
        ),
        None => None,
    };
    let v = viewer.clone();
    let u = s.user.clone();
    let accounts: Vec<AccountId> = state
        .db(move |c| {
            let r = c.reader()?;
            let visible = r.visible_accounts(&v)?;
            let mut out = Vec::new();
            match named {
                Some(list) => {
                    for a in list {
                        if !visible.contains(&a) {
                            return Err(icv_catalog::Error::NotFound("account"));
                        }
                        if !may_change(&r, &u, a)? {
                            return Err(icv_catalog::Error::Forbidden("trash"));
                        }
                        if !out.contains(&a) {
                            out.push(a);
                        }
                    }
                }
                None => {
                    for a in visible {
                        if may_change(&r, &u, a)? {
                            out.push(a);
                        }
                    }
                }
            }
            Ok(out)
        })
        .await
        .map_err(|e| {
            if e.status == StatusCode::FORBIDDEN && e.code == "auth.forbidden" {
                ApiError::new(StatusCode::FORBIDDEN, "library.trash_forbidden")
            } else {
                e
            }
        })?;
    for a in &accounts {
        if state.engine().is_running(*a) {
            return Err(ApiError::new(StatusCode::CONFLICT, "sync.already_running"));
        }
    }
    let actor = s.actor();
    let mut purged = 0i64;
    for account in accounts {
        // What the user sees of the account's trash (hidden items only with
        // the hidden photos open), a page at a time.
        loop {
            let v = viewer.clone();
            let ids: Vec<AssetId> = state
                .db(move |c| {
                    let one = [account];
                    let q = ListQuery {
                        area: Area::Trash,
                        order: ListOrder::Removed,
                        accounts: Some(&one),
                        ..ListQuery::default()
                    };
                    Ok(c.reader()?
                        .list_page(&v, &q, PageAt::Start, 500)?
                        .items
                        .into_iter()
                        .map(|i| i.summary.id)
                        .collect())
                })
                .await?;
            if ids.is_empty() {
                break;
            }
            let r = state
                .engine()
                .purge(&actor, account, PurgeSelection::Assets(ids))
                .await
                .map_err(engine_error)?;
            purged += i64::try_from(r.purged).unwrap_or(0);
            if r.purged == 0 {
                break;
            }
        }
    }
    Ok(Json(PurgeResult { purged }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn days_and_local_times() {
        assert_eq!(
            parse_day("from", &Some("2024-02-29".into()))
                .unwrap()
                .unwrap()
                .to_string(),
            "2024-02-29"
        );
        for bad in ["2023-02-29", "2024-2-1", "x", "2024-13-01", "2024-01-01T00"] {
            assert!(parse_day("from", &Some(bad.into())).is_err(), "{bad}");
        }
        assert_eq!(local_time(1_700_000_000_000), "2023-11-14T22:13:20");
    }

    #[test]
    fn lists_read_their_parameters() {
        let p = ListParams {
            area: Some("trash".into()),
            ..ListParams::default()
        };
        assert_eq!(p.parse().unwrap().order, ListOrder::Removed);
        let p = ListParams {
            album: Some("7".into()),
            ..ListParams::default()
        };
        assert_eq!(p.parse().unwrap().order, ListOrder::Album);
        let p = ListParams {
            album: Some("7".into()),
            order: Some("taken".into()),
            ..ListParams::default()
        };
        assert_eq!(p.parse().unwrap().order, ListOrder::Taken);
        for (bad, field) in [
            (
                ListParams {
                    area: Some("everything".into()),
                    ..ListParams::default()
                },
                "area",
            ),
            (
                ListParams {
                    order: Some("random".into()),
                    ..ListParams::default()
                },
                "order",
            ),
            (
                ListParams {
                    media: Some("photo,gif".into()),
                    ..ListParams::default()
                },
                "media",
            ),
        ] {
            let e = bad.parse().unwrap_err();
            assert_eq!(e.code, "validation.failed");
            assert!(e.fields.contains_key(field));
        }
        let e = ListParams {
            album: Some("x".into()),
            ..ListParams::default()
        }
        .parse()
        .unwrap_err();
        assert_eq!(e.code, "not_found");
    }
}
