//! Reads of photos for the website and the integration API. Every function
//! here takes a [`Viewer`] and narrows its SQL to the viewer's libraries;
//! an object outside the scope reads as absent.
//!
//! Lists are ordered newest first by local capture time and paged with a
//! keyset [`Cursor`], never with OFFSET. A viewer usually sees several
//! libraries (accounts, shared libraries); each list runs one indexed,
//! limited query per library and merges them, so a page costs about the
//! same at any depth.

use std::collections::HashMap;
use std::fmt;

use rusqlite::types::Value as Sql;
use rusqlite::{Connection, OptionalExtension, params, params_from_iter};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::accounts::SHARED_ALBUMS_SUBFOLDER;
use crate::db::Reader;
use crate::error::Result;
use crate::files::Exif;
use crate::fts;
use crate::ids::{AccountId, AlbumId, AssetId, DerivativeId, FileId, LibraryId, PersonId};
use crate::ingest::Location;
use crate::model::{
    Area, DerivativeSource, Destination, FileKind, FileState, IcloudState, MediaFlags, MediaKind,
    Purpose, SmartAlbum, parse_word,
};
use crate::places::PlaceLabel;
use crate::scope::{Narrowing, Scope, Viewer};
use crate::sql::{parse_json, parse_strings, placeholders};
use crate::time::{DAY_MS, Day, Month};
use crate::tokens::{ANNOTATION_COLUMNS, Annotation, annotation_from_row};

/// A position in a list: the sort key and the id of the last item seen.
/// Opaque to clients; [`Cursor::encode`] and [`Cursor::decode`] carry it
/// through URLs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Cursor {
    pub(crate) key: i64,
    pub(crate) id: i64,
}

impl Cursor {
    pub fn encode(&self) -> String {
        format!("{}.{}", self.key, self.id)
    }

    pub fn decode(text: &str) -> Option<Self> {
        let (key, id) = text.split_once('.')?;
        Some(Self {
            key: key.parse().ok()?,
            id: id.parse().ok()?,
        })
    }

    /// The cursor just before the newest item taken before `local_ms`
    /// (exclusive): jumping to a date.
    pub fn before_local_time(local_ms: i64) -> Self {
        Self {
            key: local_ms,
            id: i64::MIN,
        }
    }
}

impl fmt::Display for Cursor {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.encode())
    }
}

/// One page of a list.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Page<T> {
    pub items: Vec<T>,
    /// Where the next page starts; `None` at the end.
    #[serde(skip)]
    pub next: Option<Cursor>,
}

/// Which assets to list.
#[derive(Debug, Clone, Default)]
pub struct AssetFilter<'a> {
    /// `None` means [`Area::Library`]. Smart albums are always the library
    /// area.
    pub area: Option<Area>,
    pub narrowing: Narrowing<'a>,
    pub smart: Option<SmartAlbum>,
    pub media_kind: Option<MediaKind>,
    pub favorite: Option<bool>,
    /// Local capture time, inclusive.
    pub from: Option<i64>,
    /// Local capture time, exclusive.
    pub until: Option<i64>,
    pub has_location: Option<bool>,
    /// `Some(false)`: only photos that live only in the vault (no longer in
    /// iCloud's library); `Some(true)`: only those still in it.
    pub in_icloud: Option<bool>,
}

/// A search: text plus filters.
#[derive(Debug, Clone, Default)]
pub struct SearchQuery<'a> {
    /// Words to find in titles, descriptions, keywords, file names, album
    /// names, places and annotations. Every word must match (as a prefix).
    pub text: Option<&'a str>,
    pub filter: AssetFilter<'a>,
    pub album: Option<AlbumId>,
    /// Camera model, case-insensitive (from the file's metadata).
    pub camera: Option<&'a str>,
    /// Only assets with an annotation in this namespace.
    pub annotation_namespace: Option<&'a str>,
}

/// A grid thumbnail's identity, for a cacheable URL.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ThumbRef {
    pub derivative: DerivativeId,
    pub content_hash: Option<String>,
    /// Changes whenever the thumbnail's content does: the content hash of
    /// one made here, else the start of the SHA-256 of Apple's rendition.
    pub version: String,
    pub width: Option<i64>,
    pub height: Option<i64>,
}

/// An asset as a grid shows it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AssetSummary {
    pub id: AssetId,
    pub account: AccountId,
    pub library: LibraryId,
    /// Local capture time in ms (the sort key).
    pub local_ms: i64,
    pub day: Day,
    pub taken_at: Option<i64>,
    pub media_kind: MediaKind,
    pub flags: MediaFlags,
    pub favorite: bool,
    pub hidden: bool,
    pub area: Area,
    /// Where it is in iCloud; "only in the vault" when not present.
    pub icloud_state: IcloudState,
    pub width: Option<i64>,
    pub height: Option<i64>,
    pub duration_ms: Option<i64>,
    pub thumb: Option<ThumbRef>,
}

/// Group size for a virtual-scrolling timeline.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Granularity {
    Day,
    Month,
}

/// A day or a month of the timeline.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BucketKey {
    Day(Day),
    Month(Month),
}

/// One group of the timeline: its size and where its first item starts.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Bucket {
    pub key: BucketKey,
    pub count: i64,
    /// Pass as `after` to list the group from its newest item.
    #[serde(skip)]
    pub start: Cursor,
}

/// An album or folder as the album list shows it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AlbumSummary {
    pub id: AlbumId,
    pub account: AccountId,
    pub library: LibraryId,
    pub name: Option<String>,
    pub is_folder: bool,
    /// The folder it is in; `None` at the top.
    pub parent: Option<AlbumId>,
    pub position: Option<i64>,
    /// Photos and videos in it that the viewer sees (library area).
    pub count: i64,
    /// iCloud's key photo when it is in the library area, else the first
    /// item.
    pub cover: Option<AssetId>,
    /// The cover's thumbnail, when it has one.
    pub cover_thumb: Option<ThumbRef>,
    /// The local capture times of its first and last items by date.
    pub first_ms: Option<i64>,
    pub last_ms: Option<i64>,
    /// Deleted in iCloud (kept while it holds photos only the vault has).
    pub gone_from_icloud: bool,
}

/// The original file's record.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MasterInfo {
    pub filename: Option<String>,
    pub item_type: Option<String>,
    pub width: Option<i64>,
    pub height: Option<i64>,
    pub original_orientation: Option<i64>,
    pub state: IcloudState,
}

/// A file of an asset, without where it lies.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FileSummary {
    pub id: FileId,
    pub kind: FileKind,
    /// Owned by the master (original, renditions) rather than the asset
    /// (edited versions).
    pub of_master: bool,
    pub destination: Destination,
    pub uti: Option<String>,
    pub width: Option<i64>,
    pub height: Option<i64>,
    pub size: Option<i64>,
    pub state: FileState,
    pub checksum_ok: Option<bool>,
    pub downloaded_at: Option<i64>,
    pub verified_at: Option<i64>,
    pub removed_from_icloud: bool,
}

/// A derivative, without where it lies.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DerivativeSummary {
    pub id: DerivativeId,
    pub purpose: Purpose,
    pub source: DerivativeSource,
    pub format: Option<String>,
    pub width: Option<i64>,
    pub height: Option<i64>,
    pub size: Option<i64>,
    pub content_hash: Option<String>,
    pub ready: bool,
}

/// An album an asset is in.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AlbumRef {
    pub id: AlbumId,
    pub name: Option<String>,
}

/// Everything about one asset.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AssetDetail {
    pub summary: AssetSummary,
    pub record_name: String,
    pub added_at: Option<i64>,
    pub tz_offset: Option<i64>,
    pub tz_name: Option<String>,
    pub title: Option<String>,
    pub description: Option<String>,
    pub keywords: Vec<String>,
    pub location: Option<Location>,
    /// Where it was taken, by name (found from the location).
    pub place: Option<PlaceLabel>,
    pub orientation: Option<i64>,
    pub burst_id: Option<String>,
    pub subtype: Option<i64>,
    pub subtype_v2: Option<i64>,
    pub hdr_type: Option<i64>,
    pub edited: bool,
    pub adjustment: Value,
    pub contributors: Vec<String>,
    pub icloud_state: IcloudState,
    /// When it left iCloud's library (`None` while it is there).
    pub left_icloud_at: Option<i64>,
    /// When it went to the vault's trash (`None` when it is not there).
    pub trashed_at: Option<i64>,
    pub first_seen_at: i64,
    pub updated_at: i64,
    pub master: Option<MasterInfo>,
    pub files: Vec<FileSummary>,
    pub derivatives: Vec<DerivativeSummary>,
    pub exif: Option<Exif>,
    pub albums: Vec<AlbumRef>,
    pub annotations: Vec<Annotation>,
    /// The named people in it, from iCloud.
    pub people: Vec<crate::people::PersonInPhoto>,
}

/// The raw iCloud records of an asset.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RawAsset {
    pub asset: Option<Value>,
    pub master: Option<Value>,
}

/// Where a file lies, for the server to stream it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileLocation {
    pub file: FileId,
    pub kind: FileKind,
    pub destination: Destination,
    /// The account's backup folder for backup files; empty for the cache
    /// (the server knows the cache root).
    pub root: String,
    pub relative_path: String,
    pub size: Option<i64>,
    pub sha256: Option<Vec<u8>>,
    pub uti: Option<String>,
    /// From the original's record, for a download name.
    pub filename: Option<String>,
}

/// Where a derivative lies (under the cache root, or as an Apple
/// rendition's file).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DerivativeLocation {
    pub derivative: DerivativeId,
    pub purpose: Purpose,
    pub source: DerivativeSource,
    pub format: Option<String>,
    pub content_hash: Option<String>,
    /// Changes whenever the content does (see [`ThumbRef::version`]).
    pub version: String,
    pub width: Option<i64>,
    pub height: Option<i64>,
    /// For a local derivative.
    pub cache_path: Option<String>,
    /// For an Apple rendition.
    pub file: Option<FileLocation>,
}

/// A person record.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Person {
    pub id: PersonId,
    pub account: AccountId,
    pub library: LibraryId,
    pub display_name: Option<String>,
    pub full_name: Option<String>,
    pub person_type: Option<i64>,
    pub verified_type: Option<i64>,
}

/// How many assets each area and smart album holds for a viewer.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Counts {
    pub library: i64,
    /// `None` when the viewer may not see hidden photos.
    pub hidden: Option<i64>,
    /// The vault's trash.
    pub trash: i64,
    /// Photos (library and hidden, as far as the viewer sees them) that
    /// live only in the vault.
    pub vault_only: i64,
    pub smart: Vec<(SmartAlbum, i64)>,
}

/// What a scoped read found about one asset.
#[derive(Debug, Clone, Copy)]
pub(crate) struct VisibleAsset {
    pub account: AccountId,
    pub library: LibraryId,
    pub hidden: bool,
}

/// The asset, if the scope may see it (any area; hidden ones only with
/// the hidden area unlocked).
pub(crate) fn visible_asset(
    conn: &Connection,
    scope: &Scope,
    asset: AssetId,
) -> Result<Option<VisibleAsset>> {
    let row: Option<(AccountId, LibraryId, bool)> = conn
        .prepare_cached("SELECT account_id, library_id, hidden FROM assets WHERE id = ?1")?
        .query_row([asset], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .optional()?;
    Ok(row.and_then(|(account, library, hidden)| {
        (scope.has_account(account) && scope.has_library(library) && (!hidden || scope.hidden))
            .then_some(VisibleAsset {
                account,
                library,
                hidden,
            })
    }))
}

/// Conditions on `assets a` beyond the library and the cursor.
struct Conditions {
    sql: String,
    args: Vec<Sql>,
}

impl Conditions {
    fn new() -> Self {
        Self {
            sql: String::new(),
            args: Vec::new(),
        }
    }

    fn push(&mut self, clause: &str, args: impl IntoIterator<Item = Sql>) {
        self.sql.push_str(" AND ");
        self.sql.push_str(clause);
        self.args.extend(args);
    }
}

fn effective_area(filter: &AssetFilter<'_>) -> Area {
    if filter.smart.is_some() {
        Area::Library
    } else {
        filter.area.unwrap_or(Area::Library)
    }
}

fn conditions(scope: &Scope, filter: &AssetFilter<'_>) -> Conditions {
    let mut c = Conditions::new();
    c.push("a.area = ?", [Sql::Integer(effective_area(filter).code())]);
    if !scope.hidden {
        c.push("a.hidden = 0", []);
    }
    match filter.smart {
        Some(SmartAlbum::Favorites) => c.push("a.favorite = 1", []),
        Some(SmartAlbum::Videos) => c.push("a.media_kind = 2", []),
        Some(s) => {
            let bit = s.flag().map_or(0, |f| f.0);
            c.push("(a.flags & ?) <> 0", [Sql::Integer(bit)]);
        }
        None => {}
    }
    if let Some(k) = filter.media_kind {
        c.push("a.media_kind = ?", [Sql::Integer(k.code())]);
    }
    if let Some(f) = filter.favorite {
        c.push("a.favorite = ?", [Sql::Integer(i64::from(f))]);
    }
    if let Some(from) = filter.from {
        c.push("a.sort_key >= ?", [Sql::Integer(from)]);
    }
    if let Some(until) = filter.until {
        c.push("a.sort_key < ?", [Sql::Integer(until)]);
    }
    match filter.has_location {
        Some(true) => c.push("a.latitude IS NOT NULL", []),
        Some(false) => c.push("a.latitude IS NULL", []),
        None => {}
    }
    match filter.in_icloud {
        Some(true) => c.push("a.icloud_state = 0", []),
        Some(false) => c.push("a.icloud_state <> 0", []),
        None => {}
    }
    c
}

/// Adds the search-only conditions. Returns false when the search can
/// match nothing (an album outside the scope).
fn search_conditions(
    conn: &Connection,
    scope: &Scope,
    q: &SearchQuery<'_>,
    c: &mut Conditions,
    libraries: &mut Vec<LibraryId>,
) -> Result<bool> {
    if let Some(text) = q.text
        && let Some(m) = fts::match_query(text)
    {
        c.push(
            "a.id IN (SELECT rowid FROM assets_fts WHERE assets_fts MATCH ?)",
            [Sql::Text(m)],
        );
    }
    if let Some(album) = q.album {
        let row: Option<(LibraryId, AccountId, String)> = conn
            .prepare_cached(
                "SELECT library_id, account_id, record_name FROM albums
                 WHERE id = ?1 AND internal = 0",
            )?
            .query_row([album], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .optional()?;
        let Some((library, account, record)) = row else {
            return Ok(false);
        };
        if !scope.has_account(account) || !libraries.contains(&library) {
            return Ok(false);
        }
        libraries.retain(|l| *l == library);
        c.push(
            "EXISTS (SELECT 1 FROM album_members m WHERE m.library_id = a.library_id
                     AND m.album_record = ? AND m.asset_record = a.record_name)",
            [Sql::Text(record)],
        );
    }
    if let Some(camera) = q.camera {
        c.push(
            "EXISTS (SELECT 1 FROM asset_exif x WHERE x.asset_id = a.id
                     AND x.camera_model = ? COLLATE NOCASE)",
            [Sql::Text(camera.to_owned())],
        );
    }
    if let Some(ns) = q.annotation_namespace {
        c.push(
            "EXISTS (SELECT 1 FROM annotations n WHERE n.asset_id = a.id AND n.namespace = ?)",
            [Sql::Text(ns.to_owned())],
        );
    }
    Ok(true)
}

/// The SQL and arguments of one page: one limited query per library,
/// merged.
fn page_query(
    libraries: &[LibraryId],
    cond: &Conditions,
    after: Option<Cursor>,
    limit: i64,
) -> (String, Vec<Sql>) {
    let cursor = if after.is_some() {
        " AND (a.sort_key, a.id) < (?, ?)"
    } else {
        ""
    };
    let arm = format!(
        "SELECT * FROM (SELECT a.sort_key AS k, a.id AS i FROM assets a
                        WHERE a.library_id = ?{}{cursor}
                        ORDER BY a.sort_key DESC, a.id DESC LIMIT ?)",
        cond.sql
    );
    let sql = format!(
        "SELECT k, i FROM ({}) ORDER BY k DESC, i DESC LIMIT ?",
        vec![arm; libraries.len()].join(" UNION ALL ")
    );
    let mut args = Vec::new();
    for l in libraries {
        args.push(Sql::Integer(l.get()));
        args.extend(cond.args.iter().cloned());
        if let Some(c) = after {
            args.push(Sql::Integer(c.key));
            args.push(Sql::Integer(c.id));
        }
        args.push(Sql::Integer(limit));
    }
    args.push(Sql::Integer(limit));
    (sql, args)
}

/// The ids of one page.
fn page_ids(
    conn: &Connection,
    libraries: &[LibraryId],
    cond: &Conditions,
    after: Option<Cursor>,
    limit: i64,
) -> Result<Vec<(i64, i64)>> {
    if libraries.is_empty() {
        return Ok(Vec::new());
    }
    let (sql, args) = page_query(libraries, cond, after, limit);
    let mut stmt = conn.prepare_cached(&sql)?;
    Ok(stmt
        .query_map(params_from_iter(args), |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?)
}

/// The columns of an [`AssetSummary`]. A derivative made here wins over
/// Apple's rendition for the same purpose: one is made here only when
/// Apple's does not fit (it stands in meanwhile).
pub(crate) const SUMMARY_COLUMNS: &str = "a.id, a.account_id, a.library_id, a.sort_key, a.taken_at,
     a.media_kind, a.flags, a.favorite, a.hidden, a.area, a.width, a.height, a.duration_ms,
     (SELECT d.id FROM derivatives d WHERE d.asset_id = a.id AND d.purpose = 'thumb'
        AND d.state = 'ready' ORDER BY d.source = 'local' DESC LIMIT 1),
     NULL,
     a.icloud_state, a.orientation";

/// How many columns [`SUMMARY_COLUMNS`] has.
pub(crate) const SUMMARY_LEN: usize = 17;

/// Width and height as shown: EXIF orientations 5 to 8 turn the picture
/// by a quarter.
pub(crate) fn shown_size(
    width: Option<i64>,
    height: Option<i64>,
    orientation: Option<i64>,
) -> (Option<i64>, Option<i64>) {
    if matches!(orientation, Some(5..=8)) {
        (height, width)
    } else {
        (width, height)
    }
}

/// Reads a row of [`SUMMARY_COLUMNS`]. The thumbnail carries only its id;
/// [`fill_thumbs`] completes it.
pub(crate) fn summary_from_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<AssetSummary> {
    let local_ms: i64 = r.get(3)?;
    let thumb: Option<DerivativeId> = r.get(13)?;
    let (width, height) = shown_size(r.get(10)?, r.get(11)?, r.get(16)?);
    Ok(AssetSummary {
        id: r.get(0)?,
        account: r.get(1)?,
        library: r.get(2)?,
        local_ms,
        day: Day::of_local_ms(local_ms),
        taken_at: r.get(4)?,
        media_kind: MediaKind::from_code(r.get(5)?),
        flags: MediaFlags(r.get(6)?),
        favorite: r.get(7)?,
        hidden: r.get(8)?,
        area: Area::from_code(r.get(9)?),
        icloud_state: IcloudState::from_code(r.get(15)?),
        width,
        height,
        duration_ms: r.get(12)?,
        thumb: thumb.map(|derivative| ThumbRef {
            derivative,
            content_hash: None,
            version: String::new(),
            width: None,
            height: None,
        }),
    })
}

/// The version string of a derivative: its content hash, else the start
/// of the SHA-256 of the Apple file it points to, else its id and size.
pub(crate) fn derivative_version(
    id: DerivativeId,
    content_hash: Option<&str>,
    file_sha256: Option<&[u8]>,
    size: Option<i64>,
) -> String {
    match (content_hash, file_sha256) {
        (Some(h), _) if !h.is_empty() => h.chars().take(16).collect(),
        (_, Some(sha)) if !sha.is_empty() => {
            sha.iter().take(8).map(|b| format!("{b:02x}")).collect()
        }
        _ => format!("d{}s{}", id.get(), size.unwrap_or(0)),
    }
}

/// Completes the thumbnails of summaries read with [`summary_from_row`]:
/// their content hash, version and size.
pub(crate) fn fill_thumbs(conn: &Connection, items: &mut [AssetSummary]) -> Result<()> {
    let ids: Vec<i64> = items
        .iter()
        .filter_map(|s| s.thumb.as_ref().map(|t| t.derivative.get()))
        .collect();
    if ids.is_empty() {
        return Ok(());
    }
    let mut found: HashMap<i64, ThumbRef> = HashMap::with_capacity(ids.len());
    for chunk in ids.chunks(500) {
        let sql = format!(
            "SELECT d.id, d.content_hash, f.sha256, coalesce(d.width, f.width),
                    coalesce(d.height, f.height), coalesce(d.size, f.local_size)
             FROM derivatives d LEFT JOIN asset_files f ON f.id = d.file_id
             WHERE d.id IN ({})",
            placeholders(chunk.len())
        );
        let mut stmt = conn.prepare_cached(&sql)?;
        let rows = stmt.query_map(params_from_iter(chunk.iter()), |r| {
            let id: DerivativeId = r.get(0)?;
            let hash: Option<String> = r.get(1)?;
            let sha: Option<Vec<u8>> = r.get(2)?;
            let size: Option<i64> = r.get(5)?;
            Ok(ThumbRef {
                derivative: id,
                version: derivative_version(id, hash.as_deref(), sha.as_deref(), size),
                content_hash: hash,
                width: r.get(3)?,
                height: r.get(4)?,
            })
        })?;
        for row in rows {
            let t = row?;
            found.insert(t.derivative.get(), t);
        }
    }
    for s in items.iter_mut() {
        if let Some(t) = &s.thumb {
            s.thumb = found.get(&t.derivative.get()).cloned();
        }
    }
    Ok(())
}

/// Summaries of the given ids, in the given order.
pub(crate) fn summaries(conn: &Connection, ids: &[i64]) -> Result<Vec<AssetSummary>> {
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    let sql = format!(
        "SELECT {SUMMARY_COLUMNS} FROM assets a WHERE a.id IN ({})",
        placeholders(ids.len())
    );
    let mut stmt = conn.prepare_cached(&sql)?;
    let mut rows: Vec<AssetSummary> = stmt
        .query_map(params_from_iter(ids.iter()), summary_from_row)?
        .collect::<rusqlite::Result<_>>()?;
    let order: HashMap<i64, usize> = ids.iter().enumerate().map(|(n, i)| (*i, n)).collect();
    rows.sort_by_key(|s| order.get(&s.id.get()).copied().unwrap_or(usize::MAX));
    fill_thumbs(conn, &mut rows)?;
    Ok(rows)
}

fn list(
    conn: &Connection,
    scope: &Scope,
    q: &SearchQuery<'_>,
    after: Option<Cursor>,
    limit: usize,
) -> Result<Page<AssetSummary>> {
    scope.require_catalog()?;
    scope.area_allowed(effective_area(&q.filter))?;
    let mut libraries = scope.libraries(&q.filter.narrowing);
    let mut cond = conditions(scope, &q.filter);
    if !search_conditions(conn, scope, q, &mut cond, &mut libraries)? {
        return Ok(Page {
            items: Vec::new(),
            next: None,
        });
    }
    let limit = crate::audit::limit(limit);
    let ids = page_ids(conn, &libraries, &cond, after, limit + 1)?;
    let more = ids.len() > usize::try_from(limit).unwrap_or(usize::MAX);
    let ids: Vec<(i64, i64)> = ids
        .into_iter()
        .take(usize::try_from(limit).unwrap_or(0))
        .collect();
    let next = if more {
        ids.last().map(|(k, i)| Cursor { key: *k, id: *i })
    } else {
        None
    };
    let only: Vec<i64> = ids.iter().map(|(_, i)| *i).collect();
    Ok(Page {
        items: summaries(conn, &only)?,
        next,
    })
}

/// `floor(sort_key / day)` in SQL, also for times before 1970.
const DAY_NUMBER: &str =
    "(a.sort_key - ((a.sort_key % 86400000) + 86400000) % 86400000) / 86400000";

fn file_summary_from_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<FileSummary> {
    let kind: String = r.get(1)?;
    let dest: String = r.get(3)?;
    let state: String = r.get(8)?;
    Ok(FileSummary {
        id: r.get(0)?,
        kind: parse_word(&kind, FileKind::parse)?,
        of_master: r.get(2)?,
        destination: parse_word(&dest, Destination::parse)?,
        uti: r.get(4)?,
        width: r.get(5)?,
        height: r.get(6)?,
        size: r.get(7)?,
        state: parse_word(&state, FileState::parse)?,
        checksum_ok: r.get(9)?,
        downloaded_at: r.get(10)?,
        verified_at: r.get(11)?,
        removed_from_icloud: r.get::<_, Option<i64>>(12)?.is_some(),
    })
}

/// The master row id of an asset, if known.
fn master_of(conn: &Connection, asset: AssetId) -> Result<Option<i64>> {
    Ok(conn
        .prepare_cached(
            "SELECT m.id FROM assets a JOIN masters m
               ON m.library_id = a.library_id AND m.record_name = a.master_record
             WHERE a.id = ?1",
        )?
        .query_row([asset], |r| r.get(0))
        .optional()?)
}

fn file_location(
    conn: &Connection,
    asset: AssetId,
    master: Option<i64>,
    file: FileId,
) -> Result<Option<FileLocation>> {
    let row = conn
        .prepare_cached(&format!(
            "SELECT f.id, f.kind, f.destination,
                    CASE f.destination WHEN 'shared_albums'
                         THEN rtrim(acc.base_dir, '/') || '/{SHARED_ALBUMS_SUBFOLDER}'
                         ELSE acc.backup_dir END,
                    f.local_path, f.local_size, f.sha256, f.uti, f.state
             FROM asset_files f JOIN accounts acc ON acc.id = f.account_id
             WHERE f.id = ?1 AND (f.asset_id = ?2 OR f.master_id = ?3)"
        ))?
        .query_row(params![file, asset, master], |r| {
            let kind: String = r.get(1)?;
            let dest: String = r.get(2)?;
            let state: String = r.get(8)?;
            Ok((
                FileId::new(r.get(0)?),
                parse_word(&kind, FileKind::parse)?,
                parse_word(&dest, Destination::parse)?,
                r.get::<_, Option<String>>(3)?,
                r.get::<_, Option<String>>(4)?,
                r.get::<_, Option<i64>>(5)?,
                r.get::<_, Option<Vec<u8>>>(6)?,
                r.get::<_, Option<String>>(7)?,
                state,
            ))
        })
        .optional()?;
    let Some((id, kind, destination, backup_dir, path, size, sha256, uti, state)) = row else {
        return Ok(None);
    };
    let Some(relative_path) = path else {
        return Ok(None);
    };
    // A shared album's file while the account has no account folder (the
    // older layout) cannot be found.
    let Some(backup_dir) = backup_dir else {
        return Ok(None);
    };
    if !matches!(state.as_str(), "downloaded" | "verified") {
        return Ok(None);
    }
    let filename: Option<String> = match master {
        Some(m) => conn
            .prepare_cached("SELECT filename FROM masters WHERE id = ?1")?
            .query_row([m], |r| r.get(0))
            .optional()?
            .flatten(),
        None => None,
    };
    Ok(Some(FileLocation {
        file: id,
        kind,
        destination,
        root: if destination.is_kept() {
            backup_dir
        } else {
            String::new()
        },
        relative_path,
        size,
        sha256,
        uti,
        filename,
    }))
}

impl Reader<'_> {
    /// The timeline (or an area, or a smart album), newest first.
    pub fn timeline(
        &self,
        viewer: &Viewer,
        filter: &AssetFilter<'_>,
        after: Option<Cursor>,
        limit: usize,
    ) -> Result<Page<AssetSummary>> {
        self.scoped(viewer, |c, scope| {
            list(
                c,
                scope,
                &SearchQuery {
                    filter: filter.clone(),
                    ..SearchQuery::default()
                },
                after,
                limit,
            )
        })
    }

    /// Search: text and filters, newest first.
    pub fn search(
        &self,
        viewer: &Viewer,
        query: &SearchQuery<'_>,
        after: Option<Cursor>,
        limit: usize,
    ) -> Result<Page<AssetSummary>> {
        self.scoped(viewer, |c, scope| list(c, scope, query, after, limit))
    }

    /// The days or months of the timeline with their sizes, newest first,
    /// for a virtual-scrolling grid and its date scrubber. The counts add
    /// up to the length of [`Reader::timeline`] with the same filter.
    pub fn timeline_buckets(
        &self,
        viewer: &Viewer,
        filter: &AssetFilter<'_>,
        granularity: Granularity,
    ) -> Result<Vec<Bucket>> {
        self.scoped(viewer, |c, scope| {
            scope.require_catalog()?;
            scope.area_allowed(effective_area(filter))?;
            let libraries = scope.libraries(&filter.narrowing);
            if libraries.is_empty() {
                return Ok(Vec::new());
            }
            let cond = conditions(scope, filter);
            let sql = format!(
                "SELECT {DAY_NUMBER} AS d, count(*) FROM assets a
                 WHERE a.library_id IN ({}){} GROUP BY d ORDER BY d DESC",
                placeholders(libraries.len()),
                cond.sql
            );
            let mut args: Vec<Sql> = libraries.iter().map(|l| Sql::Integer(l.get())).collect();
            args.extend(cond.args.iter().cloned());
            let mut stmt = c.prepare_cached(&sql)?;
            let days: Vec<(i64, i64)> = stmt
                .query_map(params_from_iter(args), |r| Ok((r.get(0)?, r.get(1)?)))?
                .collect::<rusqlite::Result<_>>()?;
            let mut out: Vec<Bucket> = Vec::new();
            for (number, count) in days {
                let day = Day::from_number(number);
                match granularity {
                    Granularity::Day => out.push(Bucket {
                        key: BucketKey::Day(day),
                        count,
                        start: Cursor::before_local_time((number + 1) * DAY_MS),
                    }),
                    Granularity::Month => {
                        let month = day.month();
                        match out.last_mut() {
                            Some(b) if b.key == BucketKey::Month(month) => b.count += count,
                            _ => out.push(Bucket {
                                key: BucketKey::Month(month),
                                count,
                                start: Cursor::before_local_time(month.end_ms()),
                            }),
                        }
                    }
                }
            }
            Ok(out)
        })
    }

    /// Sizes of the areas and smart albums the viewer sees.
    pub fn counts(&self, viewer: &Viewer, narrowing: &Narrowing<'_>) -> Result<Counts> {
        self.scoped(viewer, |c, scope| {
            scope.require_catalog()?;
            let libraries = scope.libraries(narrowing);
            let mut out = Counts::default();
            if libraries.is_empty() {
                if scope.hidden {
                    out.hidden = Some(0);
                }
                out.smart = SmartAlbum::ALL.iter().map(|s| (*s, 0)).collect();
                return Ok(out);
            }
            let ph = placeholders(libraries.len());
            let ids: Vec<i64> = libraries.iter().map(|l| l.get()).collect();
            let hidden = if scope.hidden {
                ""
            } else {
                " AND a.hidden = 0"
            };
            let mut stmt = c.prepare_cached(&format!(
                "SELECT a.area, count(*) FROM assets a WHERE a.library_id IN ({ph}){hidden}
                 GROUP BY a.area"
            ))?;
            let rows = stmt.query_map(params_from_iter(ids.iter()), |r| {
                Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?))
            })?;
            for row in rows {
                let (area, n) = row?;
                match Area::from_code(area) {
                    Area::Library => out.library = n,
                    Area::Hidden => out.hidden = Some(n),
                    Area::Trash => out.trash = n,
                }
            }
            out.vault_only = c
                .prepare_cached(&format!(
                    "SELECT count(*) FROM assets a WHERE a.library_id IN ({ph}){hidden}
                     AND a.area <> 2 AND a.icloud_state <> 0"
                ))?
                .query_row(params_from_iter(ids.iter()), |r| r.get(0))?;
            if scope.hidden {
                out.hidden.get_or_insert(0);
            } else {
                out.hidden = None;
            }
            let mut stmt = c.prepare_cached(&format!(
                "SELECT sum(a.favorite), sum(a.media_kind = 2),
                        sum((a.flags & ?) <> 0), sum((a.flags & ?) <> 0), sum((a.flags & ?) <> 0),
                        sum((a.flags & ?) <> 0), sum((a.flags & ?) <> 0), sum((a.flags & ?) <> 0),
                        sum((a.flags & ?) <> 0), sum((a.flags & ?) <> 0), sum((a.flags & ?) <> 0)
                 FROM assets a WHERE a.area = 0 AND a.library_id IN ({ph})"
            ))?;
            let flagged: Vec<SmartAlbum> = SmartAlbum::ALL
                .iter()
                .copied()
                .filter(|s| s.flag().is_some())
                .collect();
            let mut args: Vec<i64> = flagged
                .iter()
                .map(|s| s.flag().map_or(0, |f| f.0))
                .collect();
            args.extend(ids.iter());
            let values: Vec<Option<i64>> = stmt.query_row(params_from_iter(args), |r| {
                (0..11).map(|i| r.get(i)).collect()
            })?;
            out.smart
                .push((SmartAlbum::Favorites, values[0].unwrap_or(0)));
            out.smart.push((SmartAlbum::Videos, values[1].unwrap_or(0)));
            for (i, s) in flagged.iter().enumerate() {
                out.smart.push((*s, values[i + 2].unwrap_or(0)));
            }
            Ok(out)
        })
    }

    /// Everything about one asset, or `None` when it does not exist or the
    /// viewer may not see it.
    pub fn asset(&self, viewer: &Viewer, asset: AssetId) -> Result<Option<AssetDetail>> {
        self.scoped(viewer, |c, scope| {
            scope.require_catalog()?;
            let Some(_) = visible_asset(c, scope, asset)? else {
                return Ok(None);
            };
            Ok(Some(detail_of(c, asset)?))
        })
    }

    /// The raw iCloud records of an asset and its master.
    pub fn asset_records(&self, viewer: &Viewer, asset: AssetId) -> Result<Option<RawAsset>> {
        self.scoped(viewer, |c, scope| {
            scope.require_catalog()?;
            let Some(v) = visible_asset(c, scope, asset)? else {
                return Ok(None);
            };
            let (record, master): (String, Option<String>) = c
                .prepare_cached("SELECT record_name, master_record FROM assets WHERE id = ?1")?
                .query_row([asset], |r| Ok((r.get(0)?, r.get(1)?)))?;
            let raw = |name: &str| -> Result<Option<Value>> {
                let text: Option<String> = c
                    .prepare_cached(
                        "SELECT record FROM raw_records WHERE library_id = ?1 AND record_name = ?2",
                    )?
                    .query_row(params![v.library, name], |r| r.get(0))
                    .optional()?;
                Ok(text.map(|t| parse_json(Some(&t))))
            };
            Ok(Some(RawAsset {
                asset: raw(&record)?,
                master: match master {
                    Some(m) => raw(&m)?,
                    None => None,
                },
            }))
        })
    }

    /// Where a written file of an asset lies, for streaming it. `None`
    /// when the asset is not visible, the file is not the asset's (or its
    /// master's), or it is not written. Tokens need `files:read`.
    pub fn asset_file(
        &self,
        viewer: &Viewer,
        asset: AssetId,
        file: FileId,
    ) -> Result<Option<FileLocation>> {
        self.scoped(viewer, |c, scope| {
            scope.require_files()?;
            if visible_asset(c, scope, asset)?.is_none() {
                return Ok(None);
            }
            let master = master_of(c, asset)?;
            file_location(c, asset, master, file)
        })
    }

    /// The written file of a kind (for example the original), preferring
    /// the asset's own (edited) version where both exist.
    pub fn asset_file_of_kind(
        &self,
        viewer: &Viewer,
        asset: AssetId,
        kind: FileKind,
    ) -> Result<Option<FileLocation>> {
        self.scoped(viewer, |c, scope| {
            scope.require_files()?;
            if visible_asset(c, scope, asset)?.is_none() {
                return Ok(None);
            }
            let master = master_of(c, asset)?;
            let id: Option<FileId> = c
                .prepare_cached(
                    "SELECT id FROM asset_files WHERE (asset_id = ?1 OR master_id = ?2)
                       AND kind = ?3 AND state IN ('downloaded', 'verified')
                     ORDER BY asset_id IS NULL LIMIT 1",
                )?
                .query_row(params![asset, master, kind], |r| r.get(0))
                .optional()?;
            match id {
                Some(id) => file_location(c, asset, master, id),
                None => Ok(None),
            }
        })
    }

    /// The best ready derivative of an asset for a purpose: one made here
    /// first (it is made only where Apple's rendition does not fit, which
    /// then stands in until it is ready), else Apple's. Tokens need
    /// `files:read`.
    pub fn derivative(
        &self,
        viewer: &Viewer,
        asset: AssetId,
        purpose: Purpose,
    ) -> Result<Option<DerivativeLocation>> {
        self.scoped(viewer, |c, scope| {
            scope.require_files()?;
            if visible_asset(c, scope, asset)?.is_none() {
                return Ok(None);
            }
            let row: Option<(
                DerivativeId,
                String,
                Option<String>,
                Option<String>,
                Option<String>,
                Option<FileId>,
                Option<i64>,
                Option<i64>,
                Option<i64>,
            )> = c
                .prepare_cached(
                    "SELECT id, source, format, content_hash, path, file_id, width, height, size
                     FROM derivatives
                     WHERE asset_id = ?1 AND purpose = ?2 AND state = 'ready'
                     ORDER BY source = 'local' DESC LIMIT 1",
                )?
                .query_row(params![asset, purpose], |r| {
                    Ok((
                        r.get(0)?,
                        r.get(1)?,
                        r.get(2)?,
                        r.get(3)?,
                        r.get(4)?,
                        r.get(5)?,
                        r.get(6)?,
                        r.get(7)?,
                        r.get(8)?,
                    ))
                })
                .optional()?;
            let Some((id, source, format, content_hash, path, file, width, height, size)) = row
            else {
                return Ok(None);
            };
            let file = match file {
                Some(f) => match file_location(c, asset, master_of(c, asset)?, f)? {
                    Some(loc) => Some(loc),
                    // An Apple rendition whose file is not (or no longer)
                    // written, or belongs elsewhere: nothing to serve.
                    None => return Ok(None),
                },
                None => None,
            };
            if file.is_none() && path.is_none() {
                return Ok(None);
            }
            let version = derivative_version(
                id,
                content_hash.as_deref(),
                file.as_ref().and_then(|f| f.sha256.as_deref()),
                size,
            );
            Ok(Some(DerivativeLocation {
                derivative: id,
                purpose,
                source: DerivativeSource::parse(&source)?,
                format,
                content_hash,
                version,
                width,
                height,
                cache_path: path,
                file,
            }))
        })
    }

    /// Albums and folders of the viewer's libraries, in iCloud's order.
    /// The tree comes from `parent`; the hidden root folders are left out.
    pub fn albums(&self, viewer: &Viewer, narrowing: &Narrowing<'_>) -> Result<Vec<AlbumSummary>> {
        self.scoped(viewer, |c, scope| {
            scope.require_catalog()?;
            let libraries = scope.libraries(narrowing);
            if libraries.is_empty() {
                return Ok(Vec::new());
            }
            albums_in(c, &libraries, None)
        })
    }

    /// One album, if visible.
    pub fn album(&self, viewer: &Viewer, album: AlbumId) -> Result<Option<AlbumSummary>> {
        self.scoped(viewer, |c, scope| {
            scope.require_catalog()?;
            let library: Option<LibraryId> = c
                .prepare_cached("SELECT library_id FROM albums WHERE id = ?1")?
                .query_row([album], |r| r.get(0))
                .optional()?;
            let Some(library) = library else {
                return Ok(None);
            };
            if !scope.libraries.iter().any(|l| l.id == library) {
                return Ok(None);
            }
            Ok(albums_in(c, &[library], Some(album))?.into_iter().next())
        })
    }

    /// The photos and videos of an album, in the album's order. Only the
    /// library area: hidden and deleted items are not shown in albums.
    pub fn album_assets(
        &self,
        viewer: &Viewer,
        album: AlbumId,
        after: Option<Cursor>,
        limit: usize,
    ) -> Result<Option<Page<AssetSummary>>> {
        self.scoped(viewer, |c, scope| {
            scope.require_catalog()?;
            // An album deleted in iCloud still lists the photos the vault
            // kept of it (it goes once they are purged), so its iCloud
            // state does not matter here.
            let row: Option<(LibraryId, AccountId, String, bool)> = c
                .prepare_cached(
                    "SELECT library_id, account_id, record_name, internal FROM albums WHERE id = ?1",
                )?
                .query_row([album], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
                .optional()?;
            let Some((library, account, record, internal)) = row else {
                return Ok(None);
            };
            if internal
                || !scope.has_account(account)
                || !scope.libraries.iter().any(|l| l.id == library)
            {
                return Ok(None);
            }
            let limit = crate::audit::limit(limit);
            let mut stmt = c.prepare_cached(
                "SELECT coalesce(m.position, 0), m.id, a.id FROM album_members m
                 JOIN assets a ON a.library_id = m.library_id AND a.record_name = m.asset_record
                 WHERE m.library_id = ?1 AND m.album_record = ?2 AND a.area = 0
                   AND (coalesce(m.position, 0), m.id) > (?3, ?4)
                 ORDER BY coalesce(m.position, 0), m.id LIMIT ?5",
            )?;
            let start = after.unwrap_or(Cursor {
                key: i64::MIN,
                id: i64::MIN,
            });
            let rows: Vec<(i64, i64, i64)> = stmt
                .query_map(
                    params![library, record, start.key, start.id, limit + 1],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
                )?
                .collect::<rusqlite::Result<_>>()?;
            let take = usize::try_from(limit).unwrap_or(0);
            let next = (rows.len() > take).then(|| {
                let (k, i, _) = rows[take - 1];
                Cursor { key: k, id: i }
            });
            let ids: Vec<i64> = rows.iter().take(take).map(|r| r.2).collect();
            Ok(Some(Page {
                items: summaries(c, &ids)?,
                next,
            }))
        })
    }

    /// People records of the viewer's libraries. Which photos show whom is
    /// not known yet.
    pub fn people(&self, viewer: &Viewer, narrowing: &Narrowing<'_>) -> Result<Vec<Person>> {
        self.scoped(viewer, |c, scope| {
            scope.require_catalog()?;
            let libraries = scope.libraries(narrowing);
            if libraries.is_empty() {
                return Ok(Vec::new());
            }
            let mut stmt = c.prepare_cached(&format!(
                "SELECT id, account_id, library_id, display_name, full_name, person_type,
                        verified_type
                 FROM people WHERE library_id IN ({})
                 ORDER BY manual_sort_order, id",
                placeholders(libraries.len())
            ))?;
            Ok(stmt
                .query_map(params_from_iter(libraries.iter()), |r| {
                    Ok(Person {
                        id: r.get(0)?,
                        account: r.get(1)?,
                        library: r.get(2)?,
                        display_name: r.get(3)?,
                        full_name: r.get(4)?,
                        person_type: r.get(5)?,
                        verified_type: r.get(6)?,
                    })
                })?
                .collect::<rusqlite::Result<_>>()?)
        })
    }
}

/// Everything about one asset the caller already found visible.
pub(crate) fn detail_of(c: &Connection, asset: AssetId) -> Result<AssetDetail> {
    let mut summary = c
        .prepare_cached(&format!(
            "SELECT {SUMMARY_COLUMNS} FROM assets a WHERE a.id = ?1"
        ))?
        .query_row([asset], summary_from_row)?;
    fill_thumbs(c, std::slice::from_mut(&mut summary))?;
    let (mut detail, place_id) = c
        .prepare_cached(
            "SELECT record_name, added_at, tz_offset, tz_name, title, description, keywords,
                    latitude, longitude, altitude, place_id, orientation, burst_id, subtype,
                    subtype_v2, hdr_type, edited, adjustment, contributors, icloud_state,
                    left_icloud_at, trashed_at, first_seen_at, updated_at
             FROM assets WHERE id = ?1",
        )?
        .query_row([asset], |r| {
            let keywords: Option<String> = r.get(6)?;
            let lat: Option<f64> = r.get(7)?;
            let lon: Option<f64> = r.get(8)?;
            let adjustment: Option<String> = r.get(17)?;
            let contributors: Option<String> = r.get(18)?;
            let place_id: Option<i64> = r.get(10)?;
            let detail = AssetDetail {
                summary: summary.clone(),
                record_name: r.get(0)?,
                added_at: r.get(1)?,
                tz_offset: r.get(2)?,
                tz_name: r.get(3)?,
                title: r.get(4)?,
                description: r.get(5)?,
                keywords: parse_strings(keywords.as_deref()),
                location: match (lat, lon) {
                    (Some(latitude), Some(longitude)) => Some(Location {
                        latitude,
                        longitude,
                        altitude: r.get(9)?,
                    }),
                    _ => None,
                },
                place: None,
                orientation: r.get(11)?,
                burst_id: r.get(12)?,
                subtype: r.get(13)?,
                subtype_v2: r.get(14)?,
                hdr_type: r.get(15)?,
                edited: r.get(16)?,
                adjustment: parse_json(adjustment.as_deref()),
                contributors: parse_strings(contributors.as_deref()),
                icloud_state: IcloudState::from_code(r.get(19)?),
                left_icloud_at: r.get(20)?,
                trashed_at: r.get(21)?,
                first_seen_at: r.get(22)?,
                updated_at: r.get(23)?,
                master: None,
                files: Vec::new(),
                derivatives: Vec::new(),
                exif: None,
                albums: Vec::new(),
                annotations: Vec::new(),
                people: Vec::new(),
            };
            Ok((detail, place_id))
        })?;
    if let Some(id) = place_id {
        detail.place = crate::places::labels(c, &[id])?.remove(&id);
    }
    detail.people = crate::people::people_in(c, asset)?;
    let master = master_of(c, asset)?;
    if let Some(m) = master {
        detail.master = Some(
            c.prepare_cached(
                "SELECT filename, item_type, width, height, original_orientation, icloud_state
                 FROM masters WHERE id = ?1",
            )?
            .query_row([m], |r| {
                Ok(MasterInfo {
                    filename: r.get(0)?,
                    item_type: r.get(1)?,
                    width: r.get(2)?,
                    height: r.get(3)?,
                    original_orientation: r.get(4)?,
                    state: IcloudState::from_code(r.get(5)?),
                })
            })?,
        );
    }
    detail.files = c
        .prepare_cached(
            "SELECT id, kind, master_id IS NOT NULL, destination, uti, width, height,
                    coalesce(local_size, remote_size), state, checksum_ok, downloaded_at,
                    verified_at, remote_removed_at
             FROM asset_files WHERE asset_id = ?1 OR master_id = ?2
             ORDER BY master_id IS NULL, kind",
        )?
        .query_map(params![asset, master], file_summary_from_row)?
        .collect::<rusqlite::Result<_>>()?;
    detail.derivatives = c
        .prepare_cached(
            "SELECT id, purpose, source, format, width, height, size, content_hash, state
             FROM derivatives WHERE asset_id = ?1 ORDER BY purpose, source",
        )?
        .query_map([asset], |r| {
            let purpose: String = r.get(1)?;
            let source: String = r.get(2)?;
            let state: String = r.get(8)?;
            Ok(DerivativeSummary {
                id: r.get(0)?,
                purpose: parse_word(&purpose, Purpose::parse)?,
                source: parse_word(&source, DerivativeSource::parse)?,
                format: r.get(3)?,
                width: r.get(4)?,
                height: r.get(5)?,
                size: r.get(6)?,
                content_hash: r.get(7)?,
                ready: state == "ready",
            })
        })?
        .collect::<rusqlite::Result<_>>()?;
    detail.exif = c
        .prepare_cached(
            "SELECT file_id, camera_make, camera_model, lens, focal_length,
                    focal_length_35mm, f_number, exposure_time, iso, taken_at, tz_offset,
                    latitude, longitude, altitude, width, height, duration_ms,
                    video_codec, frame_rate, extra
             FROM asset_exif WHERE asset_id = ?1",
        )?
        .query_row([asset], |r| {
            let extra: Option<String> = r.get(19)?;
            Ok(Exif {
                file: r.get(0)?,
                camera_make: r.get(1)?,
                camera_model: r.get(2)?,
                lens: r.get(3)?,
                focal_length: r.get(4)?,
                focal_length_35mm: r.get(5)?,
                f_number: r.get(6)?,
                exposure_time: r.get(7)?,
                iso: r.get(8)?,
                taken_at: r.get(9)?,
                tz_offset: r.get(10)?,
                latitude: r.get(11)?,
                longitude: r.get(12)?,
                altitude: r.get(13)?,
                width: r.get(14)?,
                height: r.get(15)?,
                duration_ms: r.get(16)?,
                video_codec: r.get(17)?,
                frame_rate: r.get(18)?,
                extra: extra.map(|e| parse_json(Some(&e))),
            })
        })
        .optional()?;
    detail.albums = c
        .prepare_cached(
            "SELECT al.id, al.name FROM assets a
             JOIN album_members m ON m.library_id = a.library_id
                                 AND m.asset_record = a.record_name
             JOIN albums al ON al.library_id = m.library_id
                           AND al.record_name = m.album_record
             WHERE a.id = ?1 AND a.area = 0 AND al.internal = 0
             ORDER BY al.name",
        )?
        .query_map([asset], |r| {
            Ok(AlbumRef {
                id: r.get(0)?,
                name: r.get(1)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?;
    detail.annotations = c
        .prepare_cached(&format!(
            "SELECT {ANNOTATION_COLUMNS} FROM annotations WHERE asset_id = ?1 ORDER BY namespace"
        ))?
        .query_map([asset], annotation_from_row)?
        .collect::<rusqlite::Result<_>>()?;
    Ok(detail)
}

fn albums_in(
    conn: &Connection,
    libraries: &[LibraryId],
    only: Option<AlbumId>,
) -> Result<Vec<AlbumSummary>> {
    let ph = placeholders(libraries.len());
    let mut args: Vec<Sql> = libraries.iter().map(|l| Sql::Integer(l.get())).collect();
    let only_sql = if let Some(a) = only {
        args.push(Sql::Integer(a.get()));
        " AND al.id = ?"
    } else {
        ""
    };
    let mut stmt = conn.prepare_cached(&format!(
        "SELECT al.id, al.account_id, al.library_id, al.name, al.kind, p.id, al.position,
                al.record_name, al.icloud_state
         FROM albums al
         LEFT JOIN albums p ON p.library_id = al.library_id AND p.record_name = al.parent_record
                           AND p.internal = 0
         WHERE al.library_id IN ({ph}) AND al.internal = 0{only_sql}
         ORDER BY al.library_id, coalesce(al.position, 0), al.id"
    ))?;
    let mut albums: Vec<(AlbumSummary, String)> = stmt
        .query_map(params_from_iter(args), |r| {
            let kind: Option<i64> = r.get(4)?;
            Ok((
                AlbumSummary {
                    id: r.get(0)?,
                    account: r.get(1)?,
                    library: r.get(2)?,
                    name: r.get(3)?,
                    is_folder: kind == Some(3),
                    parent: r.get(5)?,
                    position: r.get(6)?,
                    count: 0,
                    cover: None,
                    cover_thumb: None,
                    first_ms: None,
                    last_ms: None,
                    gone_from_icloud: r.get::<_, i64>(8)? != 0,
                },
                r.get(7)?,
            ))
        })?
        .collect::<rusqlite::Result<_>>()?;
    if albums.is_empty() {
        return Ok(Vec::new());
    }
    // Counts, the first member by position, and the cover iCloud chose.
    let mut stats = conn.prepare_cached(&format!(
        "SELECT m.library_id, m.album_record, count(*), a.id, min(coalesce(m.position, 0))
         FROM album_members m
         JOIN assets a ON a.library_id = m.library_id AND a.record_name = m.asset_record
         WHERE m.library_id IN ({ph}) AND a.area = 0
         GROUP BY m.library_id, m.album_record"
    ))?;
    let rows: HashMap<(LibraryId, String), (i64, AssetId)> = stats
        .query_map(params_from_iter(libraries.iter()), |r| {
            Ok(((r.get(0)?, r.get(1)?), (r.get(2)?, r.get(3)?)))
        })?
        .collect::<rusqlite::Result<_>>()?;
    let mut span = conn.prepare_cached(&format!(
        "SELECT m.library_id, m.album_record, min(a.sort_key), max(a.sort_key)
         FROM album_members m
         JOIN assets a ON a.library_id = m.library_id AND a.record_name = m.asset_record
         WHERE m.library_id IN ({ph}) AND a.area = 0
         GROUP BY m.library_id, m.album_record"
    ))?;
    let spans: HashMap<(LibraryId, String), (i64, i64)> = span
        .query_map(params_from_iter(libraries.iter()), |r| {
            Ok(((r.get(0)?, r.get(1)?), (r.get(2)?, r.get(3)?)))
        })?
        .collect::<rusqlite::Result<_>>()?;
    let mut keys = conn.prepare_cached(&format!(
        "SELECT m.library_id, m.album_record, a.id FROM album_members m
         JOIN assets a ON a.library_id = m.library_id AND a.record_name = m.asset_record
         WHERE m.library_id IN ({ph}) AND m.is_key = 1 AND a.area = 0"
    ))?;
    let key_rows: HashMap<(LibraryId, String), AssetId> = keys
        .query_map(params_from_iter(libraries.iter()), |r| {
            Ok(((r.get(0)?, r.get(1)?), r.get(2)?))
        })?
        .collect::<rusqlite::Result<_>>()?;
    for (album, record) in &mut albums {
        let k = (album.library, std::mem::take(record));
        if let Some((n, first)) = rows.get(&k) {
            album.count = *n;
            album.cover = Some(*first);
        }
        if let Some(key) = key_rows.get(&k) {
            album.cover = Some(*key);
        }
        if let Some((first, last)) = spans.get(&k) {
            album.first_ms = Some(*first);
            album.last_ms = Some(*last);
        }
    }
    let covers: Vec<AssetId> = albums.iter().filter_map(|(a, _)| a.cover).collect();
    let thumbs = thumbs_of(conn, &covers)?;
    Ok(albums
        .into_iter()
        .map(|(mut a, _)| {
            a.cover_thumb = a.cover.and_then(|c| thumbs.get(&c).cloned());
            a
        })
        .collect())
}

/// One album of a library (none for an internal folder).
pub(crate) fn album_in(
    conn: &Connection,
    library: LibraryId,
    album: AlbumId,
) -> Result<Option<AlbumSummary>> {
    Ok(albums_in(conn, &[library], Some(album))?.into_iter().next())
}

/// The thumbnails of some assets, where they have one.
pub(crate) fn thumbs_of(
    conn: &Connection,
    assets: &[AssetId],
) -> Result<HashMap<AssetId, ThumbRef>> {
    let mut out = HashMap::new();
    for chunk in assets.chunks(500) {
        let ids: Vec<i64> = chunk.iter().map(|a| a.get()).collect();
        for s in summaries(conn, &ids)? {
            if let Some(t) = s.thumb {
                out.insert(s.id, t);
            }
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Catalog, Error};

    /// Every arm of a page reads the timeline index in order and stops at
    /// its limit: no arm sorts.
    #[test]
    fn each_library_arm_walks_the_index() {
        let catalog = Catalog::open_in_memory().unwrap();
        let w = catalog.writer().unwrap();
        let conn = w.conn();
        conn.execute_batch(
            "INSERT INTO accounts (id, display_name, apple_id, backup_dir, layout_template,
                                   created_at, updated_at)
             VALUES (1, 'a', 'a@example.invalid', '/p/a', 'x', 0, 0);
             INSERT INTO libraries (id, account_id, ck_database, zone_name, kind, created_at,
                                    updated_at)
             VALUES (1, 1, 'private', 'PrimarySync', 'primary', 0, 0),
                    (2, 1, 'private', 'SharedSync-1', 'shared', 0, 0);",
        )
        .unwrap();
        let scope = Scope {
            accounts: vec![AccountId::new(1)],
            libraries: Vec::new(),
            shared_albums: Vec::new(),
            hidden: false,
            catalog_read: true,
            files_read: true,
            annotations_write: false,
            namespace: None,
            drive_accounts: Vec::new(),
            drive_read: true,
        };
        let libraries = [LibraryId::new(1), LibraryId::new(2)];
        let filters = [
            AssetFilter::default(),
            AssetFilter {
                smart: Some(SmartAlbum::Panoramas),
                ..AssetFilter::default()
            },
            AssetFilter {
                area: Some(Area::Trash),
                favorite: Some(true),
                media_kind: Some(MediaKind::Video),
                from: Some(0),
                until: Some(1),
                ..AssetFilter::default()
            },
        ];
        for filter in &filters {
            for after in [None, Some(Cursor::before_local_time(5))] {
                let cond = conditions(&scope, filter);
                let (sql, args) = page_query(&libraries, &cond, after, 100);
                let mut stmt = conn.prepare(&format!("EXPLAIN QUERY PLAN {sql}")).unwrap();
                let plan: Vec<(i64, i64, String)> = stmt
                    .query_map(params_from_iter(args), |r| {
                        Ok((r.get(0)?, r.get(1)?, r.get(3)?))
                    })
                    .unwrap()
                    .collect::<rusqlite::Result<_>>()
                    .unwrap();
                let searches: Vec<&String> = plan
                    .iter()
                    .map(|p| &p.2)
                    .filter(|l| l.contains("SEARCH a "))
                    .collect();
                assert_eq!(searches.len(), 2, "{plan:#?}");
                for s in &searches {
                    assert!(
                        s.contains("USING COVERING INDEX assets_timeline"),
                        "{plan:#?}"
                    );
                    if after.is_some() {
                        assert!(s.contains("sort_key<"), "{plan:#?}");
                    }
                }
                // No arm sorts: a sort may only order the arms' limited
                // output for the merge, never sit inside an arm.
                let parent = |id: i64| plan.iter().find(|p| p.0 == id).map(|p| p.1);
                let detail = |id: i64| plan.iter().find(|p| p.0 == id).map(|p| p.2.as_str());
                for (id, _, line) in &plan {
                    if !line.contains("TEMP B-TREE") {
                        continue;
                    }
                    let mut up = parent(*id);
                    while let Some(p) = up.filter(|p| *p != 0) {
                        let d = detail(p).unwrap_or("");
                        assert!(!d.starts_with("CO-ROUTINE"), "{plan:#?}");
                        up = parent(p);
                    }
                }
            }
        }
        drop(w);
        let _ = Error::Unauthenticated;
    }
}
