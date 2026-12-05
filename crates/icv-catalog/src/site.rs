//! Reads for the album site beyond the lists ([`crate::list`]): one item
//! with everything its viewer shows, the shared libraries, and what search
//! suggests and offers. Each takes a [`Viewer`] and reads inside its scope:
//! no name, count or label comes from an account the viewer does not see.

use std::collections::{BTreeMap, HashMap};

use rusqlite::types::Value as Sql;
use rusqlite::{Connection, OptionalExtension, params, params_from_iter};
use serde::{Deserialize, Serialize};

use crate::db::Reader;
use crate::error::Result;
use crate::fts;
use crate::ids::{AccountId, AlbumId, AssetId, DerivativeId, FileId, LibraryId, TokenId, UserId};
use crate::model::{
    Area, DerivativeSource, Destination, FileKind, LibraryKind, MediaFlags, MediaKind, Purpose,
    parse_word,
};
use crate::places::PlaceLabel;
use crate::query::{
    AlbumSummary, AssetDetail, ThumbRef, derivative_version, detail_of, thumbs_of, visible_asset,
};
use crate::scope::{Narrowing, Scope, Viewer};
use crate::sql::placeholders;
use crate::time::DAY_MS;

/// An album an item is in, with the folders around it and its cover.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AlbumPlace {
    pub id: AlbumId,
    pub name: Option<String>,
    /// The folders it is in, outermost first.
    pub folders: Vec<String>,
    /// The item that is its cover, and that item's thumbnail.
    pub cover_asset: Option<AssetId>,
    pub cover: Option<ThumbRef>,
}

/// What a browser can be given for one purpose: the best ready derivative.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rendition {
    pub purpose: Purpose,
    pub derivative: DerivativeId,
    pub source: DerivativeSource,
    /// `webp`, `jpeg`, `mp4` for those made here.
    pub format: Option<String>,
    /// The type of Apple's file it points to.
    pub uti: Option<String>,
    pub version: String,
    pub width: Option<i64>,
    pub height: Option<i64>,
    pub size: Option<i64>,
}

/// One item with everything its viewer shows.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AssetView {
    pub detail: AssetDetail,
    /// Who removed it from the vault (in the trash).
    pub trashed_by: Option<UserId>,
    /// In the trash: when it is purged.
    pub purge_at: Option<i64>,
    /// Where each written file lies, relative to its destination's root.
    pub file_paths: HashMap<FileId, String>,
    pub albums: Vec<AlbumPlace>,
    /// The names of the tokens that wrote its annotations.
    pub annotation_sources: HashMap<TokenId, String>,
    /// The best ready derivative of each purpose.
    pub renditions: Vec<Rendition>,
}

impl AssetView {
    pub fn rendition(&self, purpose: Purpose) -> Option<&Rendition> {
        self.renditions.iter().find(|r| r.purpose == purpose)
    }
}

/// An iCloud Shared Library as the album list shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SharedLibrarySummary {
    pub id: LibraryId,
    pub account: AccountId,
    /// Items of the library area.
    pub count: i64,
    /// When its newest item was added.
    pub last_added_at: Option<i64>,
    /// Its newest items, up to five.
    pub covers: Vec<(AssetId, Option<ThumbRef>)>,
}

/// A label written by an integration, with the namespace it is in.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LabelSuggestion {
    pub name: String,
    pub namespace: String,
    /// The name of the token that wrote it.
    pub source_name: Option<String>,
    pub count: i64,
}

/// What a search suggests while typing, up to five of each, those with the
/// most items first.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Suggestions {
    pub albums: Vec<AlbumSummary>,
    pub keywords: Vec<(String, i64)>,
    pub places: Vec<(PlaceLabel, i64)>,
    pub cameras: Vec<(String, i64)>,
    pub labels: Vec<LabelSuggestion>,
    /// Named people, from iCloud.
    pub people: Vec<crate::people::PersonSummary>,
}

/// An annotation namespace with items.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AnnotationSource {
    pub namespace: String,
    pub name: Option<String>,
    pub count: i64,
}

/// The values the search filters offer.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SearchOptions {
    /// Every camera model, by name.
    pub cameras: Vec<(String, i64)>,
    pub sources: Vec<AnnotationSource>,
}

/// How many of each kind of suggestion.
const SUGGESTIONS: usize = 5;
/// Longest suggestion text looked at.
const MAX_QUERY: usize = 200;

/// The words of a text as the search index splits them: letters and
/// digits, each Chinese or Japanese character on its own, in lower case.
fn tokens(text: &str) -> Vec<String> {
    fts::index_text(&text.to_lowercase())
        .split(|c: char| !c.is_alphanumeric())
        .filter(|t| !t.is_empty())
        .map(str::to_owned)
        .collect()
}

/// The terms of what was typed, each as its tokens.
fn terms(query: &str) -> Vec<Vec<String>> {
    let clipped: String = query.chars().take(MAX_QUERY).collect();
    clipped
        .split_whitespace()
        .take(16)
        .map(tokens)
        .filter(|t| !t.is_empty())
        .collect()
}

/// Whether every term matches the start of a word of `text` (a term of
/// several tokens, as a phrase whose last token is a prefix).
fn matches_terms(terms: &[Vec<String>], text: &str) -> bool {
    let words = tokens(text);
    terms.iter().all(|term| {
        let n = term.len();
        words
            .windows(n)
            .any(|w| w[..n - 1] == term[..n - 1] && w[n - 1].starts_with(term[n - 1].as_str()))
    })
}

/// The `n` with the most items, then by name.
fn top(map: BTreeMap<String, i64>, n: usize) -> Vec<(String, i64)> {
    let mut v: Vec<(String, i64)> = map.into_iter().collect();
    v.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    v.truncate(n);
    v
}

fn library_args(libraries: &[LibraryId]) -> Vec<Sql> {
    libraries.iter().map(|l| Sql::Integer(l.get())).collect()
}

/// The folders around an album, outermost first (the hidden root folders
/// left out).
fn folders_of(
    conn: &Connection,
    library: LibraryId,
    mut parent: Option<String>,
) -> Result<Vec<String>> {
    let mut out = Vec::new();
    // Bounded, in case of a loop in what iCloud sent.
    for _ in 0..32 {
        let Some(record) = parent else { break };
        let row: Option<(Option<String>, Option<String>, bool)> = conn
            .prepare_cached(
                "SELECT name, parent_record, internal FROM albums
                 WHERE library_id = ?1 AND record_name = ?2",
            )?
            .query_row(params![library, record], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?))
            })
            .optional()?;
        let Some((name, next, internal)) = row else {
            break;
        };
        if internal {
            break;
        }
        out.push(name.unwrap_or_default());
        parent = next;
    }
    out.reverse();
    Ok(out)
}

fn view_of(conn: &Connection, asset: AssetId) -> Result<AssetView> {
    let detail = detail_of(conn, asset)?;
    let (trashed_by, trash_days): (Option<UserId>, i64) = conn
        .prepare_cached(
            "SELECT a.trashed_by, acc.trash_days FROM assets a
             JOIN accounts acc ON acc.id = a.account_id WHERE a.id = ?1",
        )?
        .query_row([asset], |r| Ok((r.get(0)?, r.get(1)?)))?;
    let in_trash = detail.summary.area == Area::Trash;
    let purge_at = detail
        .trashed_at
        .filter(|_| in_trash)
        .map(|t| t.saturating_add(trash_days.max(0).saturating_mul(DAY_MS)));
    let mut file_paths = HashMap::new();
    for f in &detail.files {
        let path: Option<String> = conn
            .prepare_cached(
                "SELECT local_path FROM asset_files WHERE id = ?1
                 AND state IN ('downloaded', 'verified')",
            )?
            .query_row([f.id], |r| r.get(0))
            .optional()?
            .flatten();
        if let Some(p) = path {
            file_paths.insert(f.id, p);
        }
    }
    let library = detail.summary.library;
    let mut albums = Vec::new();
    for a in &detail.albums {
        let (parent, cover): (Option<String>, Option<AssetId>) = conn
            .prepare_cached(
                "SELECT al.parent_record,
                        coalesce(
                          (SELECT x.id FROM album_members m
                           JOIN assets x ON x.library_id = m.library_id AND x.record_name = m.asset_record
                           WHERE m.library_id = al.library_id AND m.album_record = al.record_name
                             AND m.is_key = 1 AND x.area = 0 LIMIT 1),
                          (SELECT x.id FROM album_members m
                           JOIN assets x ON x.library_id = m.library_id AND x.record_name = m.asset_record
                           WHERE m.library_id = al.library_id AND m.album_record = al.record_name
                             AND x.area = 0
                           ORDER BY coalesce(m.position, 0), m.id LIMIT 1))
                 FROM albums al WHERE al.id = ?1",
            )?
            .query_row([a.id], |r| Ok((r.get(0)?, r.get(1)?)))?;
        let thumb = match cover {
            Some(c) => thumbs_of(conn, &[c])?.remove(&c),
            None => None,
        };
        albums.push(AlbumPlace {
            id: a.id,
            name: a.name.clone(),
            folders: folders_of(conn, library, parent)?,
            cover_asset: cover,
            cover: thumb,
        });
    }
    let mut annotation_sources = HashMap::new();
    for n in &detail.annotations {
        if let Some(t) = n.token {
            let name: Option<String> = conn
                .prepare_cached("SELECT name FROM api_tokens WHERE id = ?1")?
                .query_row([t], |r| r.get(0))
                .optional()?;
            if let Some(name) = name {
                annotation_sources.insert(t, name);
            }
        }
    }
    let mut renditions = Vec::new();
    for purpose in Purpose::ALL {
        let row = conn
            .prepare_cached(
                "SELECT d.id, d.source, d.format, f.uti, d.content_hash, f.sha256,
                        coalesce(d.width, f.width), coalesce(d.height, f.height),
                        coalesce(d.size, f.local_size), d.path, f.state
                 FROM derivatives d LEFT JOIN asset_files f ON f.id = d.file_id
                 WHERE d.asset_id = ?1 AND d.purpose = ?2 AND d.state = 'ready'
                 ORDER BY d.source = 'local' DESC",
            )?
            .query_map(params![asset, purpose], |r| {
                let source: String = r.get(1)?;
                let hash: Option<String> = r.get(4)?;
                let sha: Option<Vec<u8>> = r.get(5)?;
                let id: DerivativeId = r.get(0)?;
                let size: Option<i64> = r.get(8)?;
                let path: Option<String> = r.get(9)?;
                let file_state: Option<String> = r.get(10)?;
                Ok((
                    Rendition {
                        purpose: *purpose,
                        derivative: id,
                        source: parse_word(&source, DerivativeSource::parse)?,
                        format: r.get(2)?,
                        uti: r.get(3)?,
                        version: derivative_version(id, hash.as_deref(), sha.as_deref(), size),
                        width: r.get(6)?,
                        height: r.get(7)?,
                        size,
                    },
                    path.is_some()
                        || matches!(file_state.as_deref(), Some("downloaded" | "verified")),
                ))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        // The first one whose file is there.
        if let Some((r, _)) = row.into_iter().find(|(_, there)| *there) {
            renditions.push(r);
        }
    }
    Ok(AssetView {
        detail,
        trashed_by: trashed_by.filter(|_| in_trash),
        purge_at,
        file_paths,
        albums,
        annotation_sources,
        renditions,
    })
}

fn shared_libraries_in(
    conn: &Connection,
    scope: &Scope,
    narrowing: &Narrowing<'_>,
) -> Result<Vec<SharedLibrarySummary>> {
    let shared = Narrowing {
        library_kind: Some(LibraryKind::Shared),
        ..narrowing.clone()
    };
    let mut out = Vec::new();
    for id in scope.libraries(&shared) {
        let Some(account) = scope
            .libraries
            .iter()
            .find(|l| l.id == id)
            .map(|l| l.account)
        else {
            continue;
        };
        let (count, last): (i64, Option<i64>) = conn
            .prepare_cached(
                "SELECT count(*), max(a.added_at) FROM assets a
                 WHERE a.library_id = ?1 AND a.area = 0",
            )?
            .query_row([id], |r| Ok((r.get(0)?, r.get(1)?)))?;
        let newest: Vec<AssetId> = conn
            .prepare_cached(
                "SELECT a.id FROM assets a WHERE a.library_id = ?1 AND a.area = 0
                 ORDER BY a.sort_key DESC, a.id DESC LIMIT 5",
            )?
            .query_map([id], |r| r.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        let thumbs = thumbs_of(conn, &newest)?;
        out.push(SharedLibrarySummary {
            id,
            account,
            count,
            last_added_at: last,
            covers: newest
                .into_iter()
                .map(|a| (a, thumbs.get(&a).cloned()))
                .collect(),
        });
    }
    Ok(out)
}

/// The ids of the library-area items of `libraries` that the search
/// index finds for `query` (a superset of what any one column holds), as a
/// condition on `a`.
fn found_by_index(query: &str) -> Option<String> {
    let clipped: String = query.chars().take(MAX_QUERY).collect();
    let terms: Vec<&str> = clipped.split_whitespace().take(16).collect();
    fts::match_query(&terms.join(" "))
}

fn suggestions_in(
    conn: &Connection,
    scope: &Scope,
    narrowing: &Narrowing<'_>,
    query: &str,
) -> Result<Suggestions> {
    let mut out = Suggestions::default();
    let terms = terms(query);
    let libraries = scope.libraries(narrowing);
    if terms.is_empty() || libraries.is_empty() {
        return Ok(out);
    }
    let ph = placeholders(libraries.len());
    // Albums: by name, then their counts.
    let names: Vec<(AlbumId, LibraryId, Option<String>)> = conn
        .prepare_cached(&format!(
            "SELECT id, library_id, name FROM albums
             WHERE library_id IN ({ph}) AND internal = 0 AND coalesce(kind, 0) <> 3
               AND name IS NOT NULL"
        ))?
        .query_map(params_from_iter(library_args(&libraries)), |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?))
        })?
        .collect::<rusqlite::Result<_>>()?;
    let mut albums = Vec::new();
    for (id, library, name) in names {
        if name.as_deref().is_some_and(|n| matches_terms(&terms, n))
            && let Some(a) = crate::query::album_in(conn, library, id)?
            && a.count > 0
        {
            albums.push(a);
        }
    }
    albums.sort_by(|a, b| b.count.cmp(&a.count).then_with(|| a.name.cmp(&b.name)));
    albums.truncate(SUGGESTIONS);
    out.albums = albums;
    if let Some(m) = found_by_index(query) {
        let mut args = library_args(&libraries);
        args.push(Sql::Text(m.clone()));
        let found = format!(
            "FROM assets a WHERE a.library_id IN ({ph}) AND a.area = 0
               AND a.id IN (SELECT rowid FROM assets_fts WHERE assets_fts MATCH ?)"
        );
        // Keywords and places of the items the index finds.
        let mut keywords: BTreeMap<String, i64> = BTreeMap::new();
        let mut place_counts: BTreeMap<i64, i64> = BTreeMap::new();
        let mut stmt = conn.prepare_cached(&format!(
            "SELECT a.keywords, a.place_id {found}
               AND (a.keywords IS NOT NULL OR a.place_id IS NOT NULL)"
        ))?;
        let rows = stmt.query_map(params_from_iter(args.iter()), |r| {
            Ok((r.get::<_, Option<String>>(0)?, r.get::<_, Option<i64>>(1)?))
        })?;
        for row in rows {
            let (kw, place) = row?;
            let mut seen = Vec::new();
            for k in crate::sql::parse_strings(kw.as_deref()) {
                if !seen.contains(&k) && matches_terms(&terms, &k) {
                    *keywords.entry(k.clone()).or_default() += 1;
                    seen.push(k);
                }
            }
            if let Some(p) = place {
                *place_counts.entry(p).or_default() += 1;
            }
        }
        out.keywords = top(keywords, SUGGESTIONS);
        // The places whose names (any of their forms) the words start.
        let mut places: Vec<(PlaceLabel, i64)> = Vec::new();
        let mut search = conn.prepare_cached("SELECT search FROM places WHERE id = ?1")?;
        let ids: Vec<i64> = place_counts.keys().copied().collect();
        let labels = crate::places::labels(conn, &ids)?;
        for (id, n) in place_counts {
            let text: Option<String> = search.query_row([id], |r| r.get(0)).optional()?;
            if let (Some(text), Some(label)) = (text, labels.get(&id))
                && matches_terms(&terms, &text)
            {
                places.push((label.clone(), n));
            }
        }
        places.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.short.en.cmp(&b.0.short.en)));
        places.truncate(SUGGESTIONS);
        out.places = places;
        // Labels of the annotations of those items.
        let mut labels: BTreeMap<(String, String), (i64, Option<String>)> = BTreeMap::new();
        let mut stmt = conn.prepare_cached(&format!(
            "SELECT ns, label, n, (SELECT t.name FROM api_tokens t WHERE t.id = tok)
             FROM (SELECT n.namespace AS ns, j.value AS label, count(DISTINCT n.asset_id) AS n,
                          max(n.token_id) AS tok
                   FROM annotations n, json_each(n.body, '$.labels') j
                   WHERE n.asset_id IN (SELECT a.id {found}) AND j.type = 'text'
                   GROUP BY n.namespace, j.value)"
        ))?;
        let rows = stmt.query_map(params_from_iter(args.iter()), |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, i64>(2)?,
                r.get::<_, Option<String>>(3)?,
            ))
        })?;
        for row in rows {
            let (ns, label, n, name) = row?;
            if matches_terms(&terms, &label) {
                labels.insert((ns, label), (n, name));
            }
        }
        let mut labels: Vec<LabelSuggestion> = labels
            .into_iter()
            .map(
                |((namespace, name), (count, source_name))| LabelSuggestion {
                    name,
                    namespace,
                    source_name,
                    count,
                },
            )
            .collect();
        labels.sort_by(|a, b| b.count.cmp(&a.count).then_with(|| a.name.cmp(&b.name)));
        labels.truncate(SUGGESTIONS);
        out.labels = labels;
    }
    // People by any form of their names (not in the index: a person, not an item).
    let mut people = crate::people::people_of(conn, &libraries, &|n| matches_terms(&terms, n))?;
    people.truncate(SUGGESTIONS);
    out.people = people;
    // Cameras are not in the index: every model of the visible items.
    let cameras = cameras_in(conn, &libraries)?
        .into_iter()
        .filter(|(m, _)| matches_terms(&terms, m))
        .collect::<BTreeMap<_, _>>();
    out.cameras = top(cameras, SUGGESTIONS);
    Ok(out)
}

/// Every camera model of the library-area items of `libraries`, with its
/// items (models that differ only in case are one).
fn cameras_in(conn: &Connection, libraries: &[LibraryId]) -> Result<Vec<(String, i64)>> {
    if libraries.is_empty() {
        return Ok(Vec::new());
    }
    let mut stmt = conn.prepare_cached(&format!(
        "SELECT min(x.camera_model), count(*) FROM asset_exif x
         JOIN assets a ON a.id = x.asset_id
         WHERE a.library_id IN ({}) AND a.area = 0 AND x.camera_model IS NOT NULL
           AND x.camera_model <> ''
         GROUP BY x.camera_model COLLATE NOCASE",
        placeholders(libraries.len())
    ))?;
    Ok(stmt
        .query_map(params_from_iter(library_args(libraries)), |r| {
            Ok((r.get(0)?, r.get(1)?))
        })?
        .collect::<rusqlite::Result<_>>()?)
}

fn options_in(
    conn: &Connection,
    scope: &Scope,
    narrowing: &Narrowing<'_>,
) -> Result<SearchOptions> {
    let libraries = scope.libraries(narrowing);
    if libraries.is_empty() {
        return Ok(SearchOptions::default());
    }
    let mut cameras = cameras_in(conn, &libraries)?;
    cameras.sort_by_key(|c| c.0.to_lowercase());
    let mut stmt = conn.prepare_cached(&format!(
        "SELECT ns, n, (SELECT t.name FROM api_tokens t WHERE t.id = tok)
         FROM (SELECT n.namespace AS ns, count(DISTINCT n.asset_id) AS n, max(n.token_id) AS tok
               FROM annotations n JOIN assets a ON a.id = n.asset_id
               WHERE a.library_id IN ({}) AND a.area = 0
               GROUP BY n.namespace)
         ORDER BY ns",
        placeholders(libraries.len())
    ))?;
    let sources = stmt
        .query_map(params_from_iter(library_args(&libraries)), |r| {
            Ok(AnnotationSource {
                namespace: r.get(0)?,
                count: r.get(1)?,
                name: r.get(2)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?;
    Ok(SearchOptions { cameras, sources })
}

/// A written file of an item: what serving or archiving it needs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MediaFileRef {
    pub file: FileId,
    pub kind: FileKind,
    /// Owned by the master (original, Apple's renditions) rather than the
    /// asset (edited versions).
    pub of_master: bool,
    pub destination: Destination,
    /// The account's backup folder for backup files; empty for the cache.
    pub root: String,
    /// Relative to the root.
    pub path: String,
    pub size: Option<i64>,
    pub uti: Option<String>,
    pub sha256: Option<Vec<u8>>,
}

/// A rendition and where its file lies.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RenditionFile {
    pub rendition: Rendition,
    /// The account's backup folder, or empty for the cache.
    pub root: String,
    pub path: String,
}

/// An item's files for serving and downloading.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MediaItem {
    pub asset: AssetId,
    pub account: AccountId,
    pub area: Area,
    pub local_ms: i64,
    pub media_kind: MediaKind,
    pub flags: MediaFlags,
    pub edited: bool,
    /// The original's file name as imported.
    pub filename: Option<String>,
    /// Written files (backup and cache).
    pub files: Vec<MediaFileRef>,
    /// The best rendition of each purpose whose file is there.
    pub renditions: Vec<RenditionFile>,
}

impl MediaItem {
    pub fn rendition(&self, purpose: Purpose) -> Option<&RenditionFile> {
        self.renditions
            .iter()
            .find(|r| r.rendition.purpose == purpose)
    }

    pub fn file(&self, file: FileId) -> Option<&MediaFileRef> {
        self.files.iter().find(|f| f.file == file)
    }

    /// The written file of a kind, the item's own (edited) first.
    pub fn file_of_kind(&self, kind: FileKind) -> Option<&MediaFileRef> {
        let mut found = self.files.iter().filter(|f| f.kind == kind);
        let first = found.next()?;
        Some(
            std::iter::once(first)
                .chain(found)
                .find(|f| !f.of_master)
                .unwrap_or(first),
        )
    }
}

/// What changing an item in the vault needs to know about it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct VaultItem {
    pub asset: AssetId,
    pub account: AccountId,
    pub area: Area,
    pub in_icloud: bool,
}

fn media_item_of(conn: &Connection, asset: AssetId) -> Result<Option<MediaItem>> {
    type Row = (
        AccountId,
        LibraryId,
        i64,
        i64,
        i64,
        i64,
        bool,
        Option<String>,
        String,
        Option<String>,
    );
    let row: Option<Row> = conn
        .prepare_cached(
            "SELECT a.account_id, a.library_id, a.area, a.sort_key, a.media_kind, a.flags, a.edited,
                    a.master_record, acc.backup_dir, acc.base_dir
             FROM assets a JOIN accounts acc ON acc.id = a.account_id WHERE a.id = ?1",
        )?
        .query_row([asset], |r| {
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
                r.get(9)?,
            ))
        })
        .optional()?;
    let Some((account, library, area, local_ms, kind, flags, edited, master, backup_dir, base_dir)) =
        row
    else {
        return Ok(None);
    };
    let (master_id, filename): (Option<i64>, Option<String>) = match &master {
        Some(m) => conn
            .prepare_cached(
                "SELECT id, filename FROM masters WHERE library_id = ?1 AND record_name = ?2",
            )?
            .query_row(params![library, m], |r| Ok((Some(r.get(0)?), r.get(1)?)))
            .optional()?
            .unwrap_or((None, None)),
        None => (None, None),
    };
    let shared_dir = crate::accounts::shared_albums_dir_of(base_dir.as_deref());
    // `None` for a shared album's file while the account has no account
    // folder (the older layout): it cannot be found then.
    let root_of = |dest: Destination| -> Option<String> {
        match dest {
            Destination::Backup => Some(backup_dir.clone()),
            Destination::SharedAlbums => shared_dir.clone(),
            Destination::Cache => Some(String::new()),
        }
    };
    let files: Vec<MediaFileRef> = conn
        .prepare_cached(
            "SELECT id, kind, master_id IS NOT NULL, destination, local_path,
                    coalesce(local_size, remote_size), uti, sha256
             FROM asset_files
             WHERE (asset_id = ?1 OR master_id = ?2) AND local_path IS NOT NULL
               AND state IN ('downloaded', 'verified')
             ORDER BY master_id IS NULL, kind, id",
        )?
        .query_map(params![asset, master_id], |r| {
            let kind: String = r.get(1)?;
            let dest: String = r.get(3)?;
            Ok((
                r.get::<_, FileId>(0)?,
                parse_word(&kind, FileKind::parse)?,
                r.get::<_, bool>(2)?,
                parse_word(&dest, Destination::parse)?,
                r.get::<_, String>(4)?,
                r.get::<_, Option<i64>>(5)?,
                r.get::<_, Option<String>>(6)?,
                r.get::<_, Option<Vec<u8>>>(7)?,
            ))
        })?
        .filter_map(|row| match row {
            Ok((file, kind, of_master, destination, path, size, uti, sha256)) => {
                root_of(destination).map(|root| {
                    Ok(MediaFileRef {
                        file,
                        kind,
                        of_master,
                        destination,
                        root,
                        path,
                        size,
                        uti,
                        sha256,
                    })
                })
            }
            Err(e) => Some(Err(e)),
        })
        .collect::<rusqlite::Result<_>>()?;
    let mut renditions = Vec::new();
    for purpose in Purpose::ALL {
        let rows = conn
            .prepare_cached(
                "SELECT d.id, d.source, d.format, d.content_hash, d.width, d.height, d.size,
                        d.path, d.file_id
                 FROM derivatives d
                 WHERE d.asset_id = ?1 AND d.purpose = ?2 AND d.state = 'ready'
                 ORDER BY d.source = 'local' DESC",
            )?
            .query_map(params![asset, purpose], |r| {
                let source: String = r.get(1)?;
                Ok((
                    r.get::<_, DerivativeId>(0)?,
                    parse_word(&source, DerivativeSource::parse)?,
                    r.get::<_, Option<String>>(2)?,
                    r.get::<_, Option<String>>(3)?,
                    r.get::<_, Option<i64>>(4)?,
                    r.get::<_, Option<i64>>(5)?,
                    r.get::<_, Option<i64>>(6)?,
                    r.get::<_, Option<String>>(7)?,
                    r.get::<_, Option<FileId>>(8)?,
                ))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        for (id, source, format, hash, width, height, size, path, file) in rows {
            let (root, path, uti, sha, fw, fh, fsize) = match (path, file) {
                (Some(p), _) => (String::new(), p, None, None, None, None, None),
                (None, Some(f)) => match files.iter().find(|x| x.file == f) {
                    Some(x) => (
                        x.root.clone(),
                        x.path.clone(),
                        x.uti.clone(),
                        x.sha256.clone(),
                        None,
                        None,
                        x.size,
                    ),
                    // Apple's file is not (or no longer) there.
                    None => continue,
                },
                (None, None) => continue,
            };
            let (fw, fh) = match file {
                Some(f) if fw.is_none() => conn
                    .prepare_cached("SELECT width, height FROM asset_files WHERE id = ?1")?
                    .query_row([f], |r| Ok((r.get(0)?, r.get(1)?)))
                    .optional()?
                    .unwrap_or((None, None)),
                _ => (fw, fh),
            };
            let size = size.or(fsize);
            renditions.push(RenditionFile {
                rendition: Rendition {
                    purpose: *purpose,
                    derivative: id,
                    source,
                    version: derivative_version(id, hash.as_deref(), sha.as_deref(), size),
                    format,
                    uti,
                    width: width.or(fw),
                    height: height.or(fh),
                    size,
                },
                root,
                path,
            });
            break;
        }
    }
    Ok(Some(MediaItem {
        asset,
        account,
        area: Area::from_code(area),
        local_ms,
        media_kind: MediaKind::from_code(kind),
        flags: MediaFlags(flags),
        edited,
        filename,
        files,
        renditions,
    }))
}

impl Reader<'_> {
    /// One item with everything its viewer shows, or `None` when it does
    /// not exist or the viewer may not see it (hidden ones only with the
    /// hidden area open).
    pub fn asset_view(&self, viewer: &Viewer, asset: AssetId) -> Result<Option<AssetView>> {
        self.scoped(viewer, |c, scope| {
            scope.require_catalog()?;
            if visible_asset(c, scope, asset)?.is_none() {
                return Ok(None);
            }
            Ok(Some(view_of(c, asset)?))
        })
    }

    /// The files of items for serving and downloading, in the order
    /// asked; items the viewer may not see are left out. Tokens need
    /// `files:read`.
    pub fn media_items(&self, viewer: &Viewer, assets: &[AssetId]) -> Result<Vec<MediaItem>> {
        self.scoped(viewer, |c, scope| {
            scope.require_files()?;
            let mut out = Vec::with_capacity(assets.len());
            for &a in assets {
                if visible_asset(c, scope, a)?.is_none() {
                    continue;
                }
                if let Some(item) = media_item_of(c, a)? {
                    out.push(item);
                }
            }
            Ok(out)
        })
    }

    /// One item's files, if the viewer may see it.
    pub fn media_item(&self, viewer: &Viewer, asset: AssetId) -> Result<Option<MediaItem>> {
        Ok(self.media_items(viewer, &[asset])?.pop())
    }

    /// For changing items in the vault: each item the viewer sees (`None`
    /// for one it does not, or that does not exist), in the order asked.
    pub fn vault_items(
        &self,
        viewer: &Viewer,
        assets: &[AssetId],
    ) -> Result<Vec<Option<VaultItem>>> {
        self.scoped(viewer, |c, scope| {
            scope.require_catalog()?;
            let mut out = Vec::with_capacity(assets.len());
            for &a in assets {
                let item = match visible_asset(c, scope, a)? {
                    Some(v) => {
                        let (area, state): (i64, i64) = c
                            .prepare_cached("SELECT area, icloud_state FROM assets WHERE id = ?1")?
                            .query_row([a], |r| Ok((r.get(0)?, r.get(1)?)))?;
                        Some(VaultItem {
                            asset: a,
                            account: v.account,
                            area: Area::from_code(area),
                            in_icloud: state == 0,
                        })
                    }
                    None => None,
                };
                out.push(item);
            }
            Ok(out)
        })
    }

    /// The viewer's iCloud Shared Libraries.    /// The viewer's iCloud Shared Libraries.
    pub fn shared_libraries(
        &self,
        viewer: &Viewer,
        narrowing: &Narrowing<'_>,
    ) -> Result<Vec<SharedLibrarySummary>> {
        self.scoped(viewer, |c, scope| {
            scope.require_catalog()?;
            shared_libraries_in(c, scope, narrowing)
        })
    }

    /// What a search suggests for what was typed: albums, keywords,
    /// places, people, camera models and annotation labels where every word
    /// starts a word of theirs, up to five of each, those with the most items
    /// of the library area first.
    pub fn suggestions(
        &self,
        viewer: &Viewer,
        narrowing: &Narrowing<'_>,
        query: &str,
    ) -> Result<Suggestions> {
        self.scoped(viewer, |c, scope| {
            scope.require_catalog()?;
            suggestions_in(c, scope, narrowing, query)
        })
    }

    /// The values the search filters offer: camera models and annotation
    /// sources of the library area.
    pub fn search_options(
        &self,
        viewer: &Viewer,
        narrowing: &Narrowing<'_>,
    ) -> Result<SearchOptions> {
        self.scoped(viewer, |c, scope| {
            scope.require_catalog()?;
            options_in(c, scope, narrowing)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn terms_match_the_start_of_words() {
        let t = terms("har wal");
        assert!(matches_terms(&t, "Harbour walk"));
        assert!(!matches_terms(&t, "Harbour"));
        assert!(!matches_terms(&terms("arbour"), "Harbour walk"));
        // Unspaced scripts: any run of characters.
        assert!(matches_terms(
            &terms("\u{5317}\u{5e02}"),
            "\u{53f0}\u{5317}\u{5e02}"
        ));
        assert!(matches_terms(&terms("canon eos"), "Canon EOS R5"));
        assert!(terms("  ").is_empty());
    }
}
