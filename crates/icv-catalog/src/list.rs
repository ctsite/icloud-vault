//! The album site's lists. Every grid (the timeline, the hidden photos, a
//! smart album, an album, a shared library, a search, the vault's trash,
//! what left iCloud) is one [`ListQuery`]: read a page at a time with
//! [`Reader::list_page`], in day or month groups with
//! [`Reader::list_buckets`], and counted by media type with
//! [`Reader::list_facets`].
//!
//! A list is ordered by one key, newest first: the local capture time
//! ([`ListOrder::Taken`]), when an item went to the vault's trash
//! ([`ListOrder::Removed`]) or when it left iCloud ([`ListOrder::Left`]);
//! an album may instead keep its own order ([`ListOrder::Album`]). Pages are
//! keyset ranges of an index, never OFFSET: a viewer usually sees several
//! libraries, and each page runs one limited query per library and merges
//! them, so a page costs about the same at any depth and in both
//! directions. A page around an item also says where the item is in the
//! list (a count over the same index range).
//!
//! Everything is narrowed to the viewer's scope inside the read's own
//! transaction. An album or a library the viewer does not see is
//! [`Error::NotFound`], the same as one that does not exist; accounts the
//! viewer does not see simply match nothing.

use std::collections::HashMap;

use rusqlite::types::Value as Sql;
use rusqlite::{Connection, OptionalExtension, params_from_iter};
use serde::{Deserialize, Serialize};

use crate::db::Reader;
use crate::error::{Error, Result};
use crate::fts;
use crate::ids::{AccountId, AlbumId, AssetId, LibraryId, PersonId, UserId};
use crate::model::{Area, MediaFlags, MediaKind};
use crate::places::{self, PlaceLabel};
use crate::query::{AssetSummary, Cursor, summaries};
use crate::scope::{Narrowing, Scope, Viewer};
use crate::sql::placeholders;
use crate::time::{DAY_MS, Day};

/// What a list is sorted by.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ListOrder {
    /// Local capture time, newest first.
    Taken,
    /// When the item went to the vault's trash, newest first; only items
    /// that are there.
    Removed,
    /// When the item left iCloud, newest first; only items that left.
    Left,
    /// An album's own order (iCloud's), first to last. Needs
    /// [`ListQuery::album`]; without one it is [`ListOrder::Taken`].
    Album,
    /// When the item was added (to a shared album, or to the library),
    /// newest first.
    Added,
}

/// Media types a search asks for: an item matches when it is any of them.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct MediaTypes {
    /// Anything but a video.
    pub photo: bool,
    pub video: bool,
    pub live: bool,
    pub screenshot: bool,
}

impl MediaTypes {
    fn any(self) -> bool {
        self.photo || self.video || self.live || self.screenshot
    }
}

/// Which items a list holds and how it is sorted.
#[derive(Debug, Clone)]
pub struct ListQuery<'a> {
    pub area: Area,
    pub order: ListOrder,
    /// Only these accounts (those the viewer does not see match nothing).
    pub accounts: Option<&'a [AccountId]>,
    /// Only this library (a shared library); one the viewer does not see
    /// is not found.
    pub library: Option<LibraryId>,
    /// Only the items of this shared album (the id of any copy the viewer
    /// sees); one the viewer does not see is not found.
    pub shared_album: Option<LibraryId>,
    /// Only items of shared albums (one copy of each album the viewer
    /// sees) instead of the photo libraries. Never for API tokens.
    pub shared_albums: bool,
    /// Only the items of this album; with [`ListOrder::Album`], in its
    /// order. Albums show the library area only.
    pub album: Option<AlbumId>,
    pub kind: Option<MediaKind>,
    /// Items with this flag.
    pub flag: Option<MediaFlags>,
    pub favorite: Option<bool>,
    /// `Some(false)`: only items kept only in the vault.
    pub in_icloud: Option<bool>,
    /// Days of the order's time, inclusive: the local capture day, or the
    /// day of the removal or the departure at [`ListQuery::utc_offset_min`]
    /// (the server's local day without it).
    pub from: Option<Day>,
    /// Exclusive, like `from`.
    pub until: Option<Day>,
    /// Words to find (full-text, each as the start of a word).
    pub text: Option<&'a str>,
    pub media: Option<MediaTypes>,
    /// A camera model, exactly, case aside.
    pub camera: Option<&'a str>,
    /// Text one of the names of the place contains (in English or in
    /// Chinese, either way of writing Tai), case aside.
    pub place: Option<&'a str>,
    pub has_location: Option<bool>,
    /// Only items showing this person (or anyone merged into them); a
    /// person of a library the viewer does not see matches nothing.
    pub person: Option<PersonId>,
    /// Only items annotated in this namespace.
    pub annotation_namespace: Option<&'a str>,
    /// Where the days of the removal and the departure begin: this many
    /// minutes east of UTC (the viewer's offset). `None`: the server's
    /// local time. Capture days are the items' own and ignore it.
    pub utc_offset_min: Option<i32>,
}

impl Default for ListQuery<'_> {
    fn default() -> Self {
        Self {
            area: Area::Library,
            order: ListOrder::Taken,
            accounts: None,
            library: None,
            shared_album: None,
            shared_albums: false,
            album: None,
            kind: None,
            flag: None,
            favorite: None,
            in_icloud: None,
            from: None,
            until: None,
            text: None,
            media: None,
            camera: None,
            place: None,
            has_location: None,
            person: None,
            annotation_namespace: None,
            utc_offset_min: None,
        }
    }
}

/// Where a page starts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PageAt {
    /// From the first item of the list.
    Start,
    /// The items after the cursor (older, or later in an album).
    After(Cursor),
    /// The items just before the cursor, closest last.
    Before(Cursor),
    /// A page holding the item, about half before and half after it.
    Around(AssetId),
}

/// An item of a list, with what the trash and the review of what left
/// iCloud show.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ListItem {
    pub summary: AssetSummary,
    pub trashed_at: Option<i64>,
    /// Who removed it from the vault; `None` for the account's mirror mode
    /// (or a user since deleted).
    pub trashed_by: Option<UserId>,
    /// In the trash: when it is purged (`trashed_at` plus the account's
    /// trash period).
    pub purge_at: Option<i64>,
    pub left_icloud_at: Option<i64>,
}

/// A page of a list, in list order.
#[derive(Debug, Clone, PartialEq)]
pub struct ListPage {
    pub items: Vec<ListItem>,
    /// Continues after the page; `None` at the end of the list.
    pub next: Option<Cursor>,
    /// Continues before the page (`PageAt::Before`); `None` at the start.
    pub prev: Option<Cursor>,
    /// For a page around an item: the index of its first item in the list
    /// (0 is the first item of the list).
    pub offset: Option<i64>,
}

/// How a list is grouped.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ListGranularity {
    Day,
    Month,
    /// One group: the whole list (an album in its own order).
    None,
}

/// A group of a list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListBucket {
    /// `YYYY-MM-DD`, `YYYY-MM`, or empty for [`ListGranularity::None`].
    pub key: String,
    pub count: i64,
    /// `PageAt::After(start)` lists the group from its first item;
    /// `PageAt::Before(start)` the items just before it.
    pub start: Cursor,
    /// Day groups of the capture order: the place most of the day's items
    /// were taken at.
    pub place: Option<PlaceLabel>,
}

/// The groups of a list, first group first.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BucketList {
    pub granularity: ListGranularity,
    pub buckets: Vec<ListBucket>,
    /// The list's length: the sum of the counts.
    pub total: i64,
}

/// How many items of a list (without its media types) are of each type.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ListFacets {
    pub total: i64,
    pub photo: i64,
    pub video: i64,
    pub live: i64,
    pub screenshot: i64,
}

/// Conditions on `assets a`.
#[derive(Debug, Clone, Default)]
struct Conditions {
    sql: String,
    args: Vec<Sql>,
}

impl Conditions {
    fn push(&mut self, clause: &str, args: impl IntoIterator<Item = Sql>) {
        self.sql.push_str(" AND ");
        self.sql.push_str(clause);
        self.args.extend(args);
    }
}

/// Where a list's items come from.
#[derive(Debug, Clone)]
enum Source {
    /// Assets of these libraries, ordered by `key` (and the id), newest
    /// first: one limited query per library, merged.
    Libraries {
        libraries: Vec<LibraryId>,
        key: &'static str,
    },
    /// The members of one album, in its order.
    Album { library: LibraryId, record: String },
}

#[derive(Debug, Clone)]
struct Plan {
    source: Source,
    cond: Conditions,
}

/// The direction of a fetch: along the list's order, or against it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Dir {
    Forward,
    Backward,
}

/// A place in a list: the order's key, the tie-breaker (the asset's id, or
/// the membership's id in an album) and the asset.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Pos {
    key: i64,
    tie: i64,
    asset: i64,
}

impl Pos {
    fn cursor(self) -> Cursor {
        Cursor {
            key: self.key,
            id: self.tie,
        }
    }
}

/// Most terms a search looks for; the rest are ignored.
const MAX_TERMS: usize = 16;
/// Longest text a search or a filter looks at, in characters.
const MAX_TEXT: usize = 200;

fn clip(text: &str) -> String {
    text.chars().take(MAX_TEXT).collect()
}

/// The search text as an FTS5 query (every term quoted; see
/// [`fts::match_query`]), at most [`MAX_TERMS`] terms.
fn text_query(text: &str) -> Option<String> {
    let clipped = clip(text);
    let terms: Vec<&str> = clipped.split_whitespace().take(MAX_TERMS).collect();
    fts::match_query(&terms.join(" "))
}

/// `%` and `_` (and the escape itself) taken literally in a LIKE pattern
/// with `ESCAPE '\'`.
fn like_escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    for c in text.chars() {
        if matches!(c, '%' | '_' | '\\') {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

/// The UTC milliseconds at which a day starts: at a fixed offset from UTC
/// (minutes east), or in the server's local time (SQLite's `localtime`
/// follows the process's time zone).
fn local_day_start_utc(conn: &Connection, day: Day, offset_min: Option<i32>) -> Result<i64> {
    if let Some(m) = offset_min {
        return Ok(day.start_ms() - i64::from(m) * 60_000);
    }
    let v: Option<i64> = conn
        .prepare_cached("SELECT CAST(strftime('%s', ?1, 'utc') AS INTEGER) * 1000")?
        .query_row([day.to_string()], |r| r.get(0))?;
    v.ok_or_else(|| Error::Invalid(format!("no such day {day}")))
}

/// What the viewer may read of `q`: its source and conditions. `None` when
/// the list is empty for sure (nothing in scope).
fn plan(
    conn: &Connection,
    scope: &Scope,
    q: &ListQuery<'_>,
    with_media: bool,
) -> Result<Option<Plan>> {
    scope.require_catalog()?;
    let area = if q.album.is_some() {
        Area::Library
    } else {
        q.area
    };
    scope.area_allowed(area)?;
    if let Some(l) = q.library
        && !scope.libraries.iter().any(|s| s.id == l)
    {
        return Err(Error::NotFound("library"));
    }
    if let Some(l) = q.shared_album
        && scope.shared_album(l).is_none()
    {
        return Err(Error::NotFound("shared album"));
    }
    let only: Vec<LibraryId>;
    let narrowing = Narrowing {
        accounts: q.accounts,
        libraries: match q.library {
            Some(l) => {
                only = vec![l];
                Some(&only)
            }
            None => None,
        },
        library_kind: None,
    };
    // Shared albums are their own lists: an album, or the search's part.
    let mut libraries = match (q.shared_album, q.shared_albums) {
        (Some(l), _) => vec![l],
        (None, true) => scope
            .shared_album_choice(q.accounts)
            .iter()
            .map(|s| s.library)
            .collect(),
        (None, false) => {
            let mut l = scope.libraries(&narrowing);
            // The trash holds what left shared albums too: every copy.
            if area == Area::Trash && q.library.is_none() {
                l.extend(
                    scope
                        .shared_albums
                        .iter()
                        .filter(|s| q.accounts.is_none_or(|a| a.contains(&s.account)))
                        .map(|s| s.library),
                );
            }
            l
        }
    };
    let mut cond = Conditions::default();
    cond.push("a.area = ?", [Sql::Integer(area.code())]);
    if !scope.hidden {
        cond.push("a.hidden = 0", []);
    }
    let mut album_source = None;
    if let Some(album) = q.album {
        let row: Option<(LibraryId, AccountId, String, bool, Option<i64>)> = conn
            .prepare_cached(
                "SELECT library_id, account_id, record_name, internal, kind FROM albums
                 WHERE id = ?1",
            )?
            .query_row([album], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
            })
            .optional()?;
        let Some((library, account, record, internal, kind)) = row else {
            return Err(Error::NotFound("album"));
        };
        // Folders hold albums, not items.
        if internal
            || kind == Some(3)
            || !scope.has_account(account)
            || !scope.libraries.iter().any(|l| l.id == library)
        {
            return Err(Error::NotFound("album"));
        }
        libraries.retain(|l| *l == library);
        if q.order == ListOrder::Album {
            album_source = Some((library, record));
        } else {
            cond.push(
                "EXISTS (SELECT 1 FROM album_members m WHERE m.library_id = a.library_id
                         AND m.album_record = ? AND m.asset_record = a.record_name)",
                [Sql::Text(record)],
            );
        }
    }
    if libraries.is_empty() {
        return Ok(None);
    }
    let order = match q.order {
        ListOrder::Album if album_source.is_none() => ListOrder::Taken,
        o => o,
    };
    let key = match order {
        ListOrder::Taken | ListOrder::Album => "a.sort_key",
        ListOrder::Added => "coalesce(a.added_at, a.sort_key)",
        ListOrder::Removed => {
            cond.push("a.trashed_at IS NOT NULL", []);
            "a.trashed_at"
        }
        ListOrder::Left => {
            cond.push("a.left_icloud_at IS NOT NULL", []);
            "a.left_icloud_at"
        }
    };
    // The range of days, in the order's own time.
    let bound = |day: Day| -> Result<i64> {
        match order {
            ListOrder::Taken | ListOrder::Album | ListOrder::Added => Ok(day.start_ms()),
            ListOrder::Removed | ListOrder::Left => {
                local_day_start_utc(conn, day, q.utc_offset_min)
            }
        }
    };
    if let Some(from) = q.from {
        cond.push(&format!("{key} >= ?"), [Sql::Integer(bound(from)?)]);
    }
    if let Some(until) = q.until {
        cond.push(&format!("{key} < ?"), [Sql::Integer(bound(until)?)]);
    }
    if let Some(k) = q.kind {
        cond.push("a.media_kind = ?", [Sql::Integer(k.code())]);
    }
    if let Some(f) = q.flag {
        cond.push("(a.flags & ?) <> 0", [Sql::Integer(f.0)]);
    }
    if let Some(f) = q.favorite {
        cond.push("a.favorite = ?", [Sql::Integer(i64::from(f))]);
    }
    match q.in_icloud {
        Some(true) => cond.push("a.icloud_state = 0", []),
        Some(false) => cond.push("a.icloud_state <> 0", []),
        None => {}
    }
    match q.has_location {
        Some(true) => cond.push("a.latitude IS NOT NULL", []),
        Some(false) => cond.push("a.latitude IS NULL", []),
        None => {}
    }
    if with_media && let Some(m) = q.media.filter(|m| m.any()) {
        let mut any = Vec::new();
        if m.photo {
            any.push("a.media_kind <> 2".to_owned());
        }
        if m.video {
            any.push("a.media_kind = 2".to_owned());
        }
        if m.live {
            any.push(format!("(a.flags & {}) <> 0", MediaFlags::LIVE_PHOTO.0));
        }
        if m.screenshot {
            any.push(format!("(a.flags & {}) <> 0", MediaFlags::SCREENSHOT.0));
        }
        cond.push(&format!("({})", any.join(" OR ")), []);
    }
    if let Some(text) = q.text
        && let Some(m) = text_query(text)
    {
        cond.push(
            "a.id IN (SELECT rowid FROM assets_fts WHERE assets_fts MATCH ?)",
            [Sql::Text(m)],
        );
    }
    if let Some(camera) = q.camera {
        cond.push(
            "EXISTS (SELECT 1 FROM asset_exif x WHERE x.asset_id = a.id
                     AND x.camera_model = ? COLLATE NOCASE)",
            [Sql::Text(clip(camera))],
        );
    }
    if let Some(place) = q.place.map(str::trim).filter(|p| !p.is_empty()) {
        cond.push(
            "a.place_id IN (SELECT id FROM places WHERE search LIKE ? ESCAPE '\\')",
            [Sql::Text(format!(
                "%{}%",
                like_escape(&clip(place).to_lowercase())
            ))],
        );
    }
    if let Some(person) = q.person {
        cond.push(crate::people::SHOWS_PERSON, [Sql::Integer(person.get())]);
    }
    if let Some(ns) = q.annotation_namespace {
        cond.push(
            "EXISTS (SELECT 1 FROM annotations n WHERE n.asset_id = a.id AND n.namespace = ?)",
            [Sql::Text(clip(ns))],
        );
    }
    let source = match album_source {
        Some((library, record)) => Source::Album { library, record },
        None => Source::Libraries { libraries, key },
    };
    Ok(Some(Plan { source, cond }))
}

/// The key expression of an album's order.
const ALBUM_KEY: &str = "coalesce(m.position, 0)";

impl Plan {
    /// Up to `limit` places from `from` (exclusive) in direction `dir`, in
    /// that direction's order.
    fn fetch(
        &self,
        conn: &Connection,
        from: Option<Cursor>,
        dir: Dir,
        limit: i64,
    ) -> Result<Vec<Pos>> {
        match &self.source {
            Source::Libraries { libraries, key } => {
                // Newest first along the list.
                let (cmp, ord) = match dir {
                    Dir::Forward => ("<", "DESC"),
                    Dir::Backward => (">", "ASC"),
                };
                let cursor = if from.is_some() {
                    format!(" AND ({key}, a.id) {cmp} (?, ?)")
                } else {
                    String::new()
                };
                let arm = format!(
                    "SELECT * FROM (SELECT {key} AS k, a.id AS i FROM assets a
                                    WHERE a.library_id = ?{}{cursor}
                                    ORDER BY {key} {ord}, a.id {ord} LIMIT ?)",
                    self.cond.sql
                );
                let sql = format!(
                    "SELECT k, i FROM ({}) ORDER BY k {ord}, i {ord} LIMIT ?",
                    vec![arm; libraries.len()].join(" UNION ALL ")
                );
                let mut args = Vec::new();
                for l in libraries {
                    args.push(Sql::Integer(l.get()));
                    args.extend(self.cond.args.iter().cloned());
                    if let Some(c) = from {
                        args.push(Sql::Integer(c.key));
                        args.push(Sql::Integer(c.id));
                    }
                    args.push(Sql::Integer(limit));
                }
                args.push(Sql::Integer(limit));
                let mut stmt = conn.prepare_cached(&sql)?;
                Ok(stmt
                    .query_map(params_from_iter(args), |r| {
                        let key: i64 = r.get(0)?;
                        let id: i64 = r.get(1)?;
                        Ok(Pos {
                            key,
                            tie: id,
                            asset: id,
                        })
                    })?
                    .collect::<rusqlite::Result<_>>()?)
            }
            Source::Album { library, record } => {
                // First to last along the list.
                let (cmp, ord) = match dir {
                    Dir::Forward => (">", "ASC"),
                    Dir::Backward => ("<", "DESC"),
                };
                let cursor = if from.is_some() {
                    format!(" AND ({ALBUM_KEY}, m.id) {cmp} (?, ?)")
                } else {
                    String::new()
                };
                let sql = format!(
                    "SELECT {ALBUM_KEY}, m.id, a.id FROM album_members m
                     JOIN assets a ON a.library_id = m.library_id AND a.record_name = m.asset_record
                     WHERE m.library_id = ? AND m.album_record = ?{}{cursor}
                     ORDER BY {ALBUM_KEY} {ord}, m.id {ord} LIMIT ?",
                    self.cond.sql
                );
                let mut args = vec![Sql::Integer(library.get()), Sql::Text(record.clone())];
                args.extend(self.cond.args.iter().cloned());
                if let Some(c) = from {
                    args.push(Sql::Integer(c.key));
                    args.push(Sql::Integer(c.id));
                }
                args.push(Sql::Integer(limit));
                let mut stmt = conn.prepare_cached(&sql)?;
                Ok(stmt
                    .query_map(params_from_iter(args), |r| {
                        Ok(Pos {
                            key: r.get(0)?,
                            tie: r.get(1)?,
                            asset: r.get(2)?,
                        })
                    })?
                    .collect::<rusqlite::Result<_>>()?)
            }
        }
    }

    /// Whether anything lies beyond `from` in direction `dir`.
    fn any(&self, conn: &Connection, from: Cursor, dir: Dir) -> Result<bool> {
        Ok(!self.fetch(conn, Some(from), dir, 1)?.is_empty())
    }

    /// The item's place in the list, if the list holds it.
    fn position(&self, conn: &Connection, asset: AssetId) -> Result<Option<Pos>> {
        match &self.source {
            Source::Libraries { libraries, key } => {
                let sql = format!(
                    "SELECT {key}, a.id FROM assets a WHERE a.id = ? AND a.library_id IN ({}){}",
                    placeholders(libraries.len()),
                    self.cond.sql
                );
                let mut args = vec![Sql::Integer(asset.get())];
                args.extend(libraries.iter().map(|l| Sql::Integer(l.get())));
                args.extend(self.cond.args.iter().cloned());
                Ok(conn
                    .prepare_cached(&sql)?
                    .query_row(params_from_iter(args), |r| {
                        let key: i64 = r.get(0)?;
                        let id: i64 = r.get(1)?;
                        Ok(Pos {
                            key,
                            tie: id,
                            asset: id,
                        })
                    })
                    .optional()?)
            }
            Source::Album { library, record } => {
                let sql = format!(
                    "SELECT {ALBUM_KEY}, m.id, a.id FROM album_members m
                     JOIN assets a ON a.library_id = m.library_id AND a.record_name = m.asset_record
                     WHERE m.library_id = ? AND m.album_record = ? AND a.id = ?{}
                     ORDER BY {ALBUM_KEY}, m.id LIMIT 1",
                    self.cond.sql
                );
                let mut args = vec![
                    Sql::Integer(library.get()),
                    Sql::Text(record.clone()),
                    Sql::Integer(asset.get()),
                ];
                args.extend(self.cond.args.iter().cloned());
                Ok(conn
                    .prepare_cached(&sql)?
                    .query_row(params_from_iter(args), |r| {
                        Ok(Pos {
                            key: r.get(0)?,
                            tie: r.get(1)?,
                            asset: r.get(2)?,
                        })
                    })
                    .optional()?)
            }
        }
    }

    /// How many items come before `pos` in the list.
    fn count_before(&self, conn: &Connection, pos: Pos) -> Result<i64> {
        match &self.source {
            Source::Libraries { libraries, key } => {
                let mut total = 0;
                let sql = format!(
                    "SELECT count(*) FROM assets a WHERE a.library_id = ?{}
                     AND ({key}, a.id) > (?, ?)",
                    self.cond.sql
                );
                let mut stmt = conn.prepare_cached(&sql)?;
                for l in libraries {
                    let mut args = vec![Sql::Integer(l.get())];
                    args.extend(self.cond.args.iter().cloned());
                    args.push(Sql::Integer(pos.key));
                    args.push(Sql::Integer(pos.tie));
                    let n: i64 = stmt.query_row(params_from_iter(args), |r| r.get(0))?;
                    total += n;
                }
                Ok(total)
            }
            Source::Album { library, record } => {
                let sql = format!(
                    "SELECT count(*) FROM album_members m
                     JOIN assets a ON a.library_id = m.library_id AND a.record_name = m.asset_record
                     WHERE m.library_id = ? AND m.album_record = ?{}
                       AND ({ALBUM_KEY}, m.id) < (?, ?)",
                    self.cond.sql
                );
                let mut args = vec![Sql::Integer(library.get()), Sql::Text(record.clone())];
                args.extend(self.cond.args.iter().cloned());
                args.push(Sql::Integer(pos.key));
                args.push(Sql::Integer(pos.tie));
                Ok(conn
                    .prepare_cached(&sql)?
                    .query_row(params_from_iter(args), |r| r.get(0))?)
            }
        }
    }

    /// The FROM clause and its arguments for an aggregate over the list.
    fn aggregate_source(&self) -> (String, Vec<Sql>) {
        match &self.source {
            Source::Libraries { libraries, .. } => {
                let mut args: Vec<Sql> = libraries.iter().map(|l| Sql::Integer(l.get())).collect();
                args.extend(self.cond.args.iter().cloned());
                (
                    format!(
                        "FROM assets a WHERE a.library_id IN ({}){}",
                        placeholders(libraries.len()),
                        self.cond.sql
                    ),
                    args,
                )
            }
            Source::Album { library, record } => {
                let mut args = vec![Sql::Integer(library.get()), Sql::Text(record.clone())];
                args.extend(self.cond.args.iter().cloned());
                (
                    format!(
                        "FROM album_members m
                         JOIN assets a ON a.library_id = m.library_id AND a.record_name = m.asset_record
                         WHERE m.library_id = ? AND m.album_record = ?{}",
                        self.cond.sql
                    ),
                    args,
                )
            }
        }
    }

    fn count(&self, conn: &Connection) -> Result<i64> {
        let (from, args) = self.aggregate_source();
        Ok(conn
            .prepare_cached(&format!("SELECT count(*) {from}"))?
            .query_row(params_from_iter(args), |r| r.get(0))?)
    }
}

/// The items of these ids, in this order, with their trash details.
fn items(conn: &Connection, ids: &[i64]) -> Result<Vec<ListItem>> {
    let summaries = summaries(conn, ids)?;
    let mut extra: HashMap<i64, (Option<i64>, Option<UserId>, Option<i64>, i64)> =
        HashMap::with_capacity(ids.len());
    for chunk in ids.chunks(500) {
        let sql = format!(
            "SELECT a.id, a.trashed_at, a.trashed_by, a.left_icloud_at, acc.trash_days
             FROM assets a JOIN accounts acc ON acc.id = a.account_id
             WHERE a.id IN ({})",
            placeholders(chunk.len())
        );
        let mut stmt = conn.prepare_cached(&sql)?;
        let rows = stmt.query_map(params_from_iter(chunk.iter()), |r| {
            Ok((
                r.get::<_, i64>(0)?,
                (r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?),
            ))
        })?;
        for row in rows {
            let (id, e) = row?;
            extra.insert(id, e);
        }
    }
    Ok(summaries
        .into_iter()
        .map(|summary| {
            let (trashed_at, trashed_by, left_icloud_at, trash_days) = extra
                .get(&summary.id.get())
                .copied()
                .unwrap_or((None, None, None, 30));
            let in_trash = summary.area == Area::Trash;
            ListItem {
                trashed_at: trashed_at.filter(|_| in_trash),
                trashed_by: trashed_by.filter(|_| in_trash),
                purge_at: trashed_at
                    .filter(|_| in_trash)
                    .map(|t| t.saturating_add(trash_days.max(0).saturating_mul(DAY_MS))),
                left_icloud_at,
                summary,
            }
        })
        .collect())
}

fn page_of(conn: &Connection, positions: &[Pos]) -> Result<Vec<ListItem>> {
    let ids: Vec<i64> = positions.iter().map(|p| p.asset).collect();
    items(conn, &ids)
}

fn empty_page() -> ListPage {
    ListPage {
        items: Vec::new(),
        next: None,
        prev: None,
        offset: None,
    }
}

/// The page of `plan` at `at`. `limit` is at least 1.
fn read_page(conn: &Connection, plan: &Plan, at: PageAt, limit: usize) -> Result<ListPage> {
    let limit = i64::try_from(limit.max(1)).unwrap_or(1);
    let take = usize::try_from(limit).unwrap_or(1);
    match at {
        PageAt::Start | PageAt::After(_) => {
            let from = match at {
                PageAt::After(c) => Some(c),
                _ => None,
            };
            let mut rows = plan.fetch(conn, from, Dir::Forward, limit + 1)?;
            let more = rows.len() > take;
            rows.truncate(take);
            let next = if more {
                rows.last().map(|p| p.cursor())
            } else {
                None
            };
            let prev = match (from, rows.first()) {
                (None, _) => None,
                (Some(_), Some(first)) => plan
                    .any(conn, first.cursor(), Dir::Backward)?
                    .then(|| first.cursor()),
                (Some(c), None) => plan.any(conn, c, Dir::Backward)?.then_some(c),
            };
            Ok(ListPage {
                items: page_of(conn, &rows)?,
                next,
                prev,
                offset: None,
            })
        }
        PageAt::Before(c) => {
            let mut rows = plan.fetch(conn, Some(c), Dir::Backward, limit + 1)?;
            let more = rows.len() > take;
            rows.truncate(take);
            rows.reverse();
            let prev = if more {
                rows.first().map(|p| p.cursor())
            } else {
                None
            };
            let next = match rows.last() {
                Some(last) => plan
                    .any(conn, last.cursor(), Dir::Forward)?
                    .then(|| last.cursor()),
                None => plan.any(conn, c, Dir::Forward)?.then_some(c),
            };
            Ok(ListPage {
                items: page_of(conn, &rows)?,
                next,
                prev,
                offset: None,
            })
        }
        PageAt::Around(asset) => {
            let Some(pos) = plan.position(conn, asset)? else {
                return Err(Error::NotFound("item in the list"));
            };
            let half = (limit - 1) / 2;
            let after = limit - 1 - half;
            let mut before = plan.fetch(conn, Some(pos.cursor()), Dir::Backward, half + 1)?;
            let more_before = before.len() > usize::try_from(half).unwrap_or(0);
            before.truncate(usize::try_from(half).unwrap_or(0));
            before.reverse();
            let mut later = plan.fetch(conn, Some(pos.cursor()), Dir::Forward, after + 1)?;
            let more_after = later.len() > usize::try_from(after).unwrap_or(0);
            later.truncate(usize::try_from(after).unwrap_or(0));
            let offset = plan.count_before(conn, pos)? - i64::try_from(before.len()).unwrap_or(0);
            let mut rows = before;
            rows.push(pos);
            rows.extend(later);
            let prev = if more_before {
                rows.first().map(|p| p.cursor())
            } else {
                None
            };
            let next = if more_after {
                rows.last().map(|p| p.cursor())
            } else {
                None
            };
            Ok(ListPage {
                items: page_of(conn, &rows)?,
                next,
                prev,
                offset: Some(offset.max(0)),
            })
        }
    }
}

/// `floor(sort_key / day)` in SQL, also for times before 1970.
const DAY_NUMBER: &str =
    "(a.sort_key - ((a.sort_key % 86400000) + 86400000) % 86400000) / 86400000";

/// A day group: its key, count, the start of the following day (in the
/// order's own time) and the start of the following month.
struct DayRow {
    key: String,
    count: i64,
    day_end: i64,
    month_end: i64,
}

fn read_buckets(
    conn: &Connection,
    plan: &Plan,
    order: ListOrder,
    granularity: ListGranularity,
    utc_offset_min: Option<i32>,
) -> Result<BucketList> {
    let album = matches!(plan.source, Source::Album { .. });
    if album || granularity == ListGranularity::None {
        let total = plan.count(conn)?;
        // The cursor before the first item of the list.
        let start = if album {
            Cursor {
                key: i64::MIN,
                id: i64::MIN,
            }
        } else {
            Cursor {
                key: i64::MAX,
                id: i64::MAX,
            }
        };
        return Ok(BucketList {
            granularity: ListGranularity::None,
            buckets: if total > 0 {
                vec![ListBucket {
                    key: String::new(),
                    count: total,
                    start,
                    place: None,
                }]
            } else {
                Vec::new()
            },
            total,
        });
    }
    let (from, args) = plan.aggregate_source();
    let days: Vec<DayRow> = match order {
        ListOrder::Taken | ListOrder::Album | ListOrder::Added => {
            let day = if order == ListOrder::Added {
                DAY_NUMBER.replace("a.sort_key", "coalesce(a.added_at, a.sort_key)")
            } else {
                DAY_NUMBER.to_owned()
            };
            let mut stmt = conn.prepare_cached(&format!(
                "SELECT {day} AS d, count(*) {from} GROUP BY d ORDER BY d DESC"
            ))?;
            stmt.query_map(params_from_iter(args.iter()), |r| {
                let n: i64 = r.get(0)?;
                let day = Day::from_number(n);
                Ok(DayRow {
                    key: day.to_string(),
                    count: r.get(1)?,
                    day_end: day.end_ms(),
                    month_end: day.month().end_ms(),
                })
            })?
            .collect::<rusqlite::Result<_>>()?
        }
        ListOrder::Removed | ListOrder::Left if utc_offset_min.is_some() => {
            let key = match order {
                ListOrder::Removed => "a.trashed_at",
                _ => "a.left_icloud_at",
            };
            // Days at a fixed offset: plain arithmetic on the moment.
            let off = i64::from(utc_offset_min.unwrap_or(0)) * 60_000;
            let mut stmt = conn.prepare_cached(&format!(
                "SELECT (({key} + ?) - ((({key} + ?) % 86400000) + 86400000) % 86400000)
                        / 86400000 AS d, count(*) {from} GROUP BY d ORDER BY d DESC"
            ))?;
            let mut all: Vec<Sql> = vec![Sql::Integer(off), Sql::Integer(off)];
            all.extend(args.iter().cloned());
            stmt.query_map(params_from_iter(all.iter()), |r| {
                let day = Day::from_number(r.get(0)?);
                Ok(DayRow {
                    key: day.to_string(),
                    count: r.get(1)?,
                    day_end: day.end_ms() - off,
                    month_end: day.month().end_ms() - off,
                })
            })?
            .collect::<rusqlite::Result<_>>()?
        }
        ListOrder::Removed | ListOrder::Left => {
            let key = match order {
                ListOrder::Removed => "a.trashed_at",
                _ => "a.left_icloud_at",
            };
            let mut stmt = conn.prepare_cached(&format!(
                "SELECT d, n,
                        CAST(strftime('%s', d, '+1 day', 'utc') AS INTEGER) * 1000,
                        CAST(strftime('%s', d, 'start of month', '+1 month', 'utc') AS INTEGER) * 1000
                 FROM (SELECT date({key} / 1000, 'unixepoch', 'localtime') AS d, count(*) AS n
                       {from} GROUP BY d)
                 ORDER BY d DESC"
            ))?;
            stmt.query_map(params_from_iter(args.iter()), |r| {
                Ok(DayRow {
                    key: r.get(0)?,
                    count: r.get(1)?,
                    day_end: r.get(2)?,
                    month_end: r.get(3)?,
                })
            })?
            .collect::<rusqlite::Result<_>>()?
        }
    };
    let total = days.iter().map(|d| d.count).sum();
    let at = |end: i64| Cursor {
        key: end,
        id: i64::MIN,
    };
    let buckets = match granularity {
        ListGranularity::Day => {
            let places = if matches!(order, ListOrder::Taken) {
                day_places(conn, plan)?
            } else {
                HashMap::new()
            };
            days.into_iter()
                .map(|d| ListBucket {
                    place: places.get(&d.key).cloned(),
                    key: d.key,
                    count: d.count,
                    start: at(d.day_end),
                })
                .collect()
        }
        _ => {
            let mut out: Vec<ListBucket> = Vec::new();
            for d in days {
                let month = d.key.get(..7).unwrap_or("").to_owned();
                match out.last_mut() {
                    Some(b) if b.key == month => b.count += d.count,
                    _ => out.push(ListBucket {
                        key: month,
                        count: d.count,
                        start: at(d.month_end),
                        place: None,
                    }),
                }
            }
            out
        }
    };
    Ok(BucketList {
        granularity,
        buckets,
        total,
    })
}

/// For each capture day of the list, the place most of its items were
/// taken at (of two as many, the one whose English label comes first).
fn day_places(conn: &Connection, plan: &Plan) -> Result<HashMap<String, PlaceLabel>> {
    let (from, args) = plan.aggregate_source();
    let mut stmt = conn.prepare_cached(&format!(
        "SELECT {DAY_NUMBER} AS d, a.place_id, count(*) {from} AND a.place_id IS NOT NULL
         GROUP BY d, a.place_id"
    ))?;
    let rows: Vec<(i64, i64, i64)> = stmt
        .query_map(params_from_iter(args.iter()), |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?))
        })?
        .collect::<rusqlite::Result<_>>()?;
    let mut ids: Vec<i64> = rows.iter().map(|r| r.1).collect();
    ids.sort_unstable();
    ids.dedup();
    let labels = places::labels(conn, &ids)?;
    let mut best: HashMap<i64, (i64, &PlaceLabel)> = HashMap::new();
    for (day, place, n) in &rows {
        let Some(label) = labels.get(place) else {
            continue;
        };
        match best.get(day) {
            Some((m, l)) if *m > *n || (*m == *n && l.short.en <= label.short.en) => {}
            _ => {
                best.insert(*day, (*n, label));
            }
        }
    }
    Ok(best
        .into_iter()
        .map(|(d, (_, l))| (Day::from_number(d).to_string(), l.clone()))
        .collect())
}

fn read_facets(conn: &Connection, plan: &Plan) -> Result<ListFacets> {
    let (from, args) = plan.aggregate_source();
    let sql = format!(
        "SELECT count(*), sum(a.media_kind <> 2), sum(a.media_kind = 2),
                sum((a.flags & {}) <> 0), sum((a.flags & {}) <> 0) {from}",
        MediaFlags::LIVE_PHOTO.0,
        MediaFlags::SCREENSHOT.0
    );
    Ok(conn
        .prepare_cached(&sql)?
        .query_row(params_from_iter(args), |r| {
            Ok(ListFacets {
                total: r.get(0)?,
                photo: r.get::<_, Option<i64>>(1)?.unwrap_or(0),
                video: r.get::<_, Option<i64>>(2)?.unwrap_or(0),
                live: r.get::<_, Option<i64>>(3)?.unwrap_or(0),
                screenshot: r.get::<_, Option<i64>>(4)?.unwrap_or(0),
            })
        })?)
}

/// The order a list really has: an album's own order needs an album.
fn effective_order(q: &ListQuery<'_>) -> ListOrder {
    match q.order {
        ListOrder::Album if q.album.is_none() => ListOrder::Taken,
        o => o,
    }
}

impl Reader<'_> {
    /// A page of a list. `limit` is clamped to 1..=500. A page around an
    /// item the list does not hold is [`Error::NotFound`].
    pub fn list_page(
        &self,
        viewer: &Viewer,
        query: &ListQuery<'_>,
        at: PageAt,
        limit: usize,
    ) -> Result<ListPage> {
        self.scoped(viewer, |c, scope| {
            let Some(plan) = plan(c, scope, query, true)? else {
                return match at {
                    PageAt::Around(_) => Err(Error::NotFound("item in the list")),
                    _ => Ok(empty_page()),
                };
            };
            read_page(c, &plan, at, limit.clamp(1, 500))
        })
    }

    /// The groups of a list: days or months of the order's time (the local
    /// capture day; for removals and departures the day at the query's
    /// offset from UTC, or the server's local day without one), newest
    /// first, or one group. An album in its own order is always one
    /// group. The counts add up to the list's length.
    pub fn list_buckets(
        &self,
        viewer: &Viewer,
        query: &ListQuery<'_>,
        granularity: ListGranularity,
    ) -> Result<BucketList> {
        self.scoped(viewer, |c, scope| {
            let Some(plan) = plan(c, scope, query, true)? else {
                return Ok(BucketList {
                    granularity: if query.album.is_some() && query.order == ListOrder::Album {
                        ListGranularity::None
                    } else {
                        granularity
                    },
                    buckets: Vec::new(),
                    total: 0,
                });
            };
            read_buckets(
                c,
                &plan,
                effective_order(query),
                granularity,
                query.utc_offset_min,
            )
        })
    }

    /// How many items of a list, without its media types, are of each
    /// type (the counts beside the media type filter).
    pub fn list_facets(&self, viewer: &Viewer, query: &ListQuery<'_>) -> Result<ListFacets> {
        self.scoped(viewer, |c, scope| {
            let Some(plan) = plan(c, scope, query, false)? else {
                return Ok(ListFacets::default());
            };
            read_facets(c, &plan)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Catalog;

    fn scope() -> Scope {
        Scope {
            accounts: vec![AccountId::new(1)],
            libraries: vec![
                crate::scope::ScopeLibrary {
                    id: LibraryId::new(1),
                    account: AccountId::new(1),
                    kind: crate::model::LibraryKind::Primary,
                },
                crate::scope::ScopeLibrary {
                    id: LibraryId::new(2),
                    account: AccountId::new(1),
                    kind: crate::model::LibraryKind::Shared,
                },
            ],
            shared_albums: Vec::new(),
            hidden: false,
            catalog_read: true,
            files_read: true,
            annotations_write: false,
            namespace: None,
            drive_accounts: Vec::new(),
            drive_read: true,
        }
    }

    /// Every arm of a page, in each order and direction, reads its index in
    /// order and stops at its limit: no arm sorts.
    #[test]
    fn each_arm_walks_an_index_in_both_directions() {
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
        let s = scope();
        let cases: Vec<(ListQuery<'_>, &str)> = vec![
            (ListQuery::default(), "assets_timeline"),
            (
                ListQuery {
                    area: Area::Trash,
                    order: ListOrder::Removed,
                    ..ListQuery::default()
                },
                "assets_removed_order",
            ),
            (
                ListQuery {
                    order: ListOrder::Left,
                    in_icloud: Some(false),
                    ..ListQuery::default()
                },
                "assets_left_order",
            ),
            (
                ListQuery {
                    kind: Some(MediaKind::Video),
                    favorite: Some(true),
                    flag: Some(MediaFlags::PANORAMA),
                    ..ListQuery::default()
                },
                "assets_timeline",
            ),
        ];
        for (q, index) in &cases {
            let p = plan(conn, &s, q, true).unwrap().unwrap();
            let Source::Libraries { libraries, key } = &p.source else {
                panic!("a list of libraries");
            };
            for dir in [Dir::Forward, Dir::Backward] {
                for cursor in [false, true] {
                    let (cmp, ord) = match dir {
                        Dir::Forward => ("<", "DESC"),
                        Dir::Backward => (">", "ASC"),
                    };
                    let cur = if cursor {
                        format!(" AND ({key}, a.id) {cmp} (?, ?)")
                    } else {
                        String::new()
                    };
                    let arm = format!(
                        "SELECT * FROM (SELECT {key} AS k, a.id AS i FROM assets a
                         WHERE a.library_id = ?{}{cur} ORDER BY {key} {ord}, a.id {ord} LIMIT ?)",
                        p.cond.sql
                    );
                    let sql = format!(
                        "EXPLAIN QUERY PLAN SELECT k, i FROM ({}) ORDER BY k {ord}, i {ord} LIMIT ?",
                        vec![arm; libraries.len()].join(" UNION ALL ")
                    );
                    let mut args = Vec::new();
                    for l in libraries {
                        args.push(Sql::Integer(l.get()));
                        args.extend(p.cond.args.iter().cloned());
                        if cursor {
                            args.push(Sql::Integer(5));
                            args.push(Sql::Integer(5));
                        }
                        args.push(Sql::Integer(10));
                    }
                    args.push(Sql::Integer(10));
                    let mut stmt = conn.prepare(&sql).unwrap();
                    let lines: Vec<(i64, i64, String)> = stmt
                        .query_map(params_from_iter(args), |r| {
                            Ok((r.get(0)?, r.get(1)?, r.get(3)?))
                        })
                        .unwrap()
                        .collect::<rusqlite::Result<_>>()
                        .unwrap();
                    let searches: Vec<&String> = lines
                        .iter()
                        .map(|l| &l.2)
                        .filter(|l| l.contains("SEARCH a "))
                        .collect();
                    assert_eq!(searches.len(), 2, "{q:?} {dir:?}: {lines:#?}");
                    for s in &searches {
                        assert!(s.contains(index), "{q:?} {dir:?}: {lines:#?}");
                    }
                    let parent = |id: i64| lines.iter().find(|p| p.0 == id).map(|p| p.1);
                    let detail = |id: i64| lines.iter().find(|p| p.0 == id).map(|p| p.2.as_str());
                    for (id, _, line) in &lines {
                        if !line.contains("TEMP B-TREE") {
                            continue;
                        }
                        let mut up = parent(*id);
                        while let Some(p) = up.filter(|p| *p != 0) {
                            let d = detail(p).unwrap_or("");
                            assert!(!d.starts_with("CO-ROUTINE"), "{q:?} {dir:?}: {lines:#?}");
                            up = parent(p);
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn like_patterns_take_wildcards_literally() {
        assert_eq!(like_escape("50%_off\\"), "50\\%\\_off\\\\");
        assert_eq!(
            text_query(&"a ".repeat(100)).unwrap().matches('"').count(),
            2 * MAX_TERMS
        );
    }
}
