//! The backup of iCloud Drive for the website: every read takes a
//! [`Viewer`] and is narrowed to the accounts whose files it sees (owner,
//! super administrator, viewer with files; tokens with `drive:read`), an
//! item outside them reading as absent. Also the files' trash (removing,
//! restoring, clearing), the account's files settings and who sees the
//! files.

use std::collections::{HashMap, HashSet, VecDeque};

use rusqlite::{Connection, OptionalExtension, params, params_from_iter};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::accounts::require_admin_or_owner;
use crate::audit::{self, Actor, AuditEntry};
use crate::db::{Reader, Writer};
use crate::drive::{
    APP_DOCUMENTS_DOC, CLOUD_DOCS_ZONE, DRIVE_ROOT_DOC, FILE_PURGED, FILE_RESTORED, FILE_TRASHED,
    FilesConfig, display_name, emit_file, item_payload,
};
use crate::error::{Error, Result};
use crate::fts::match_query;
use crate::ids::{AccountId, DriveFileId, DriveItemId, DriveZoneId, UserId};
use crate::model::{Area, DriveKind, FileState, IcloudState, TrashReason, parse_word};
use crate::scope::{Scope, Viewer};
use crate::sql::placeholders;
use crate::vault::require_owner_or_super;

/// The content of a file on the NAS.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DriveContent {
    pub file: DriveFileId,
    pub state: FileState,
    pub size: i64,
    pub sha256: Option<Vec<u8>>,
    pub checksum_ok: Option<bool>,
    /// Relative to the files folder.
    pub local_path: String,
    pub content_tag: Option<String>,
}

/// A folder or a file as the website shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DriveEntry {
    pub id: DriveItemId,
    pub account: AccountId,
    pub zone: DriveZoneId,
    pub zone_name: String,
    pub doc: String,
    pub parent_doc: Option<String>,
    pub kind: DriveKind,
    /// With its extension (an app's folder: the app's name).
    pub name: String,
    pub extension: Option<String>,
    pub app_folder: bool,
    pub size: Option<i64>,
    pub modified_ms: Option<i64>,
    pub created_ms: Option<i64>,
    pub icloud_state: IcloudState,
    pub left_icloud_at: Option<i64>,
    pub area: Area,
    pub trashed_at: Option<i64>,
    pub trashed_by: Option<UserId>,
    pub trash_reason: Option<TrashReason>,
    pub trash_root: Option<DriveItemId>,
    /// Relative to the files folder.
    pub local_path: Option<String>,
    pub selected: bool,
    pub in_tree: bool,
    pub content: Option<DriveContent>,
    /// A content wanted and not on the NAS yet: its state.
    pub wanted: Option<FileState>,
    /// Apple's preview image of the content (its checksum).
    pub thumb_checksum: Option<String>,
    /// In iCloud's Recently Deleted: when iCloud empties it from there.
    pub icloud_expires_at: Option<i64>,
}

impl DriveEntry {
    /// How far the backup of the item is.
    pub fn file_state(&self) -> Option<FileState> {
        if self.kind == DriveKind::Folder {
            return None;
        }
        if let Some(c) = &self.content {
            return Some(c.state);
        }
        if let Some(w) = self.wanted {
            return Some(w);
        }
        Some(if self.selected {
            FileState::Pending
        } else {
            FileState::Skipped
        })
    }

    /// Whether the item is the drive's own top folder.
    pub fn is_drive_root(&self) -> bool {
        self.zone_name == CLOUD_DOCS_ZONE && self.doc == DRIVE_ROOT_DOC
    }
}

/// One step of a path: an item and its name.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Crumb {
    pub id: DriveItemId,
    pub name: String,
}

/// A folder's page.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DriveFolderPage {
    pub folder: DriveEntry,
    /// From the top level to the folder's parent.
    pub path: Vec<Crumb>,
    pub items: Vec<(DriveEntry, i64)>,
    /// The offset of the next page.
    pub next: Option<usize>,
    pub total: usize,
}

/// How a folder is sorted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DriveSort {
    Name,
    Modified,
    Size,
    Kind,
}

/// An earlier content kept after a change in iCloud.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DriveVersion {
    pub file: DriveFileId,
    pub size: i64,
    pub modified_ms: Option<i64>,
    pub replaced_at: i64,
    pub purge_at: i64,
    pub local_path: String,
}

/// One item in full.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DriveDetail {
    pub entry: DriveEntry,
    pub path: Vec<Crumb>,
    pub account_name: String,
    pub files_dir: Option<String>,
    pub item_count: Option<i64>,
    pub versions: Vec<DriveVersion>,
    /// The account's trash period, for `purgeAt`.
    pub trash_days: i64,
}

/// A drive the viewer sees.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DriveLocation {
    pub account: AccountId,
    pub name: String,
    pub owner: Option<UserId>,
    pub config: FilesConfig,
    pub root: Option<DriveItemId>,
    pub files: i64,
    pub bytes: i64,
}

/// The figures of an account's files.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DriveFigures {
    pub files: i64,
    pub bytes: i64,
    pub only_in_vault: i64,
    pub only_in_vault_bytes: i64,
    pub trash: i64,
    /// Every content on the NAS (kept earlier ones too).
    pub stored_bytes: i64,
}

/// What a set of items holds (folders expanded).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DriveSelection {
    /// The chosen items found, in the order asked.
    pub chosen: Vec<DriveEntry>,
    /// Everything inside the chosen folders (not in the trash).
    pub nested: Vec<DriveEntry>,
}

/// A row of the trash, the left-iCloud list or search, with its path and
/// what it holds.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DriveRow {
    pub entry: DriveEntry,
    pub path: Vec<Crumb>,
    pub nested: i64,
    pub bytes: i64,
    pub purge_at: Option<i64>,
}

/// A page of rows.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DriveRowPage {
    pub items: Vec<DriveRow>,
    pub next: Option<usize>,
    pub total: usize,
}

const ENTRY_COLUMNS: &str = "i.id, i.account_id, i.zone_id, z.zone_name, i.doc, i.parent_doc,
     i.kind, i.name, i.extension, z.app_name, i.size, i.mtime_ms, i.birth_ms, i.icloud_state,
     i.left_icloud_at, i.area, i.trashed_at, i.trashed_by, i.trash_reason, i.trash_root,
     i.local_path, i.selected, i.in_tree, i.thumb_checksum,
     h.id, h.state, h.local_size, h.sha256, h.checksum_ok, h.local_path, h.content_tag,
     (SELECT w.state FROM drive_files w WHERE w.item_id = i.id AND w.superseded_at IS NULL
        AND w.state NOT IN ('verified', 'downloaded') ORDER BY w.id DESC LIMIT 1),
     i.icloud_expires_at";

const ENTRY_FROM: &str = "drive_items i JOIN drive_zones z ON z.id = i.zone_id
     LEFT JOIN drive_files h ON h.id = (
         SELECT f.id FROM drive_files f WHERE f.item_id = i.id AND f.superseded_at IS NULL
           AND f.state IN ('verified', 'downloaded') ORDER BY f.id DESC LIMIT 1)";

fn entry_from_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<DriveEntry> {
    let kind: String = r.get(6)?;
    let kind = parse_word(&kind, DriveKind::parse)?;
    let doc: String = r.get(4)?;
    let zone_name: String = r.get(3)?;
    let raw_name: String = r.get(7)?;
    let ext: Option<String> = r.get(8)?;
    let app: Option<String> = r.get(9)?;
    let app_folder = zone_name != CLOUD_DOCS_ZONE && doc == APP_DOCUMENTS_DOC;
    let name = if app_folder {
        app.unwrap_or(raw_name)
    } else if kind == DriveKind::File {
        display_name(&raw_name, ext.as_deref())
    } else {
        raw_name
    };
    let reason: Option<String> = r.get(18)?;
    let content = match r.get::<_, Option<DriveFileId>>(24)? {
        Some(file) => {
            let state: String = r.get(25)?;
            Some(DriveContent {
                file,
                state: parse_word(&state, FileState::parse)?,
                size: r.get::<_, Option<i64>>(26)?.unwrap_or(0),
                sha256: r.get(27)?,
                checksum_ok: r.get(28)?,
                local_path: r.get::<_, Option<String>>(29)?.unwrap_or_default(),
                content_tag: r.get(30)?,
            })
        }
        None => None,
    };
    let wanted: Option<String> = r.get(31)?;
    Ok(DriveEntry {
        id: r.get(0)?,
        account: r.get(1)?,
        zone: r.get(2)?,
        zone_name,
        doc,
        parent_doc: r.get(5)?,
        kind,
        name,
        extension: ext.map(|e| e.to_lowercase()),
        app_folder,
        size: r.get(10)?,
        modified_ms: r.get(11)?,
        created_ms: r.get(12)?,
        icloud_state: IcloudState::from_code(r.get(13)?),
        left_icloud_at: r.get(14)?,
        area: Area::from_code(r.get(15)?),
        trashed_at: r.get(16)?,
        trashed_by: r.get(17)?,
        trash_reason: reason
            .as_deref()
            .map(|w| parse_word(w, TrashReason::parse))
            .transpose()?,
        trash_root: r.get(19)?,
        local_path: r.get(20)?,
        selected: r.get(21)?,
        in_tree: r.get(22)?,
        thumb_checksum: r.get(23)?,
        icloud_expires_at: r.get(32)?,
        content,
        wanted: wanted
            .as_deref()
            .map(|w| parse_word(w, FileState::parse))
            .transpose()?,
    })
}

fn entry(conn: &Connection, id: DriveItemId) -> Result<Option<DriveEntry>> {
    Ok(conn
        .prepare_cached(&format!(
            "SELECT {ENTRY_COLUMNS} FROM {ENTRY_FROM} WHERE i.id = ?1"
        ))?
        .query_row([id], entry_from_row)
        .optional()?)
}

/// An item the scope sees (in the tree), or `None`.
fn visible_entry(conn: &Connection, scope: &Scope, id: DriveItemId) -> Result<Option<DriveEntry>> {
    Ok(entry(conn, id)?.filter(|e| scope.has_drive_account(e.account) && e.in_tree))
}

/// The drive's top folder of an account.
fn drive_root(conn: &Connection, account: AccountId) -> Result<Option<DriveItemId>> {
    Ok(conn
        .prepare_cached(
            "SELECT i.id FROM drive_items i JOIN drive_zones z ON z.id = i.zone_id
             WHERE i.account_id = ?1 AND z.zone_name = ?2 AND i.doc = ?3",
        )?
        .query_row(params![account, CLOUD_DOCS_ZONE, DRIVE_ROOT_DOC], |r| {
            r.get(0)
        })
        .optional()?)
}

/// The parent of an item as the drive shows it: within its zone, except
/// an app's folder, whose parent is the drive's top folder.
fn parent_of(conn: &Connection, e: &DriveEntry) -> Result<Option<DriveItemId>> {
    if e.is_drive_root() {
        return Ok(None);
    }
    if e.app_folder {
        return drive_root(conn, e.account);
    }
    let Some(p) = &e.parent_doc else {
        return Ok(None);
    };
    Ok(conn
        .prepare_cached("SELECT id FROM drive_items WHERE zone_id = ?1 AND doc = ?2")?
        .query_row(params![e.zone, p], |r| r.get(0))
        .optional()?)
}

fn account_name(conn: &Connection, account: AccountId) -> Result<String> {
    Ok(conn
        .prepare_cached("SELECT display_name FROM accounts WHERE id = ?1")?
        .query_row([account], |r| r.get(0))
        .optional()?
        .unwrap_or_default())
}

/// The folders from the drive's top level down to the item's parent; the
/// top level is named after the account.
fn crumbs(conn: &Connection, e: &DriveEntry) -> Result<Vec<Crumb>> {
    let mut out = Vec::new();
    let mut at = parent_of(conn, e)?;
    let mut guard = 0;
    while let Some(id) = at {
        guard += 1;
        if guard > 512 {
            break;
        }
        let Some(p) = entry(conn, id)? else { break };
        let name = if p.is_drive_root() {
            account_name(conn, p.account)?
        } else {
            p.name.clone()
        };
        out.push(Crumb { id, name });
        at = parent_of(conn, &p)?;
    }
    out.reverse();
    Ok(out)
}

/// The items directly in a folder (in the tree), any area.
fn children(conn: &Connection, folder: &DriveEntry) -> Result<Vec<DriveEntry>> {
    let mut out: Vec<DriveEntry> = conn
        .prepare_cached(&format!(
            "SELECT {ENTRY_COLUMNS} FROM {ENTRY_FROM}
             WHERE i.zone_id = ?1 AND i.parent_doc = ?2 AND i.in_tree = 1"
        ))?
        .query_map(params![folder.zone, folder.doc], entry_from_row)?
        .collect::<rusqlite::Result<_>>()?;
    if folder.is_drive_root() {
        let apps: Vec<DriveEntry> = conn
            .prepare_cached(&format!(
                "SELECT {ENTRY_COLUMNS} FROM {ENTRY_FROM}
                 WHERE i.account_id = ?1 AND z.zone_name <> ?2 AND i.doc = ?3 AND i.in_tree = 1"
            ))?
            .query_map(
                params![folder.account, CLOUD_DOCS_ZONE, APP_DOCUMENTS_DOC],
                entry_from_row,
            )?
            .collect::<rusqlite::Result<_>>()?;
        out.extend(apps);
    }
    Ok(out)
}

/// Everything below a folder (in the tree), any area, breadth first.
fn descendants(conn: &Connection, folder: &DriveEntry) -> Result<Vec<DriveEntry>> {
    let mut out = Vec::new();
    let mut queue = VecDeque::from([folder.clone()]);
    let mut seen = HashSet::from([folder.id]);
    while let Some(f) = queue.pop_front() {
        if f.kind != DriveKind::Folder {
            continue;
        }
        for c in children(conn, &f)? {
            if seen.insert(c.id) {
                queue.push_back(c.clone());
                out.push(c);
            }
        }
    }
    Ok(out)
}

/// Items in a folder that are not in the trash.
fn live_count(conn: &Connection, folder: &DriveEntry) -> Result<i64> {
    let mut n: i64 = conn
        .prepare_cached(
            "SELECT count(*) FROM drive_items WHERE zone_id = ?1 AND parent_doc = ?2
               AND in_tree = 1 AND area <> 2",
        )?
        .query_row(params![folder.zone, folder.doc], |r| r.get(0))?;
    if folder.is_drive_root() {
        let apps: i64 = conn
            .prepare_cached(
                "SELECT count(*) FROM drive_items i JOIN drive_zones z ON z.id = i.zone_id
                 WHERE i.account_id = ?1 AND z.zone_name <> ?2 AND i.doc = ?3 AND i.in_tree = 1
                   AND i.area <> 2",
            )?
            .query_row(
                params![folder.account, CLOUD_DOCS_ZONE, APP_DOCUMENTS_DOC],
                |r| r.get(0),
            )?;
        n += apps;
    }
    Ok(n)
}

/// Compares names the way the Finder does: case and accents aside, runs of
/// digits by their value.
pub fn natural_cmp(a: &str, b: &str) -> std::cmp::Ordering {
    use std::cmp::Ordering;
    fn key(s: &str) -> Vec<char> {
        s.chars()
            .flat_map(char::to_lowercase)
            .map(|c| match c {
                'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' => 'a',
                'ç' => 'c',
                'è' | 'é' | 'ê' | 'ë' => 'e',
                'ì' | 'í' | 'î' | 'ï' => 'i',
                'ñ' => 'n',
                'ò' | 'ó' | 'ô' | 'õ' | 'ö' => 'o',
                'ù' | 'ú' | 'û' | 'ü' => 'u',
                'ý' | 'ÿ' => 'y',
                c => c,
            })
            .filter(|c| !('\u{300}'..='\u{36f}').contains(c))
            .collect()
    }
    let (x, y) = (key(a), key(b));
    let (mut i, mut j) = (0, 0);
    while i < x.len() && j < y.len() {
        if x[i].is_ascii_digit() && y[j].is_ascii_digit() {
            let si = i;
            while i < x.len() && x[i].is_ascii_digit() {
                i += 1;
            }
            let sj = j;
            while j < y.len() && y[j].is_ascii_digit() {
                j += 1;
            }
            let nx: String = x[si..i].iter().collect::<String>();
            let ny: String = y[sj..j].iter().collect::<String>();
            let nx = nx.trim_start_matches('0');
            let ny = ny.trim_start_matches('0');
            let o = nx.len().cmp(&ny.len()).then_with(|| nx.cmp(ny));
            if o != Ordering::Equal {
                return o;
            }
        } else {
            let o = x[i].cmp(&y[j]);
            if o != Ordering::Equal {
                return o;
            }
            i += 1;
            j += 1;
        }
    }
    (x.len() - i).cmp(&(y.len() - j)).then_with(|| a.cmp(b))
}

fn sort_entries(items: &mut [(DriveEntry, i64)], sort: DriveSort, desc: bool) {
    use std::cmp::Ordering;
    items.sort_by(|(a, _), (b, _)| {
        let folders = (a.kind != DriveKind::Folder).cmp(&(b.kind != DriveKind::Folder));
        if folders != Ordering::Equal {
            return folders;
        }
        let o = match sort {
            DriveSort::Name => natural_cmp(&a.name, &b.name),
            DriveSort::Modified => a
                .modified_ms
                .cmp(&b.modified_ms)
                .then_with(|| natural_cmp(&a.name, &b.name)),
            DriveSort::Size => a
                .size
                .cmp(&b.size)
                .then_with(|| natural_cmp(&a.name, &b.name)),
            DriveSort::Kind => a
                .extension
                .cmp(&b.extension)
                .then_with(|| natural_cmp(&a.name, &b.name)),
        };
        if desc { o.reverse() } else { o }
    });
}

fn subtree_figures(conn: &Connection, e: &DriveEntry, live_only: bool) -> Result<(i64, i64)> {
    if e.kind != DriveKind::Folder {
        return Ok((0, content_bytes(e)));
    }
    let all = descendants(conn, e)?;
    let mut n = 0;
    let mut bytes = 0;
    for d in all {
        if live_only && d.area == Area::Trash {
            continue;
        }
        n += 1;
        bytes += content_bytes(&d);
    }
    Ok((n, bytes))
}

fn content_bytes(e: &DriveEntry) -> i64 {
    e.content.as_ref().map_or(0, |c| c.size)
}

fn trash_days(conn: &Connection, account: AccountId) -> Result<i64> {
    Ok(conn
        .prepare_cached("SELECT trash_days FROM accounts WHERE id = ?1")?
        .query_row([account], |r| r.get(0))
        .optional()?
        .unwrap_or(30))
}

/// The account's figures (not narrowed: the server checks who asks).
fn figures(conn: &Connection, account: AccountId) -> Result<DriveFigures> {
    let (files, bytes): (i64, i64) = conn.query_row(
        "SELECT count(*), coalesce(sum(h.local_size), 0) FROM drive_items i
         LEFT JOIN drive_files h ON h.item_id = i.id AND h.superseded_at IS NULL
              AND h.state IN ('verified', 'downloaded')
         WHERE i.account_id = ?1 AND i.kind = 'file' AND i.area <> 2 AND i.in_tree = 1",
        [account],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    let (only, only_bytes): (i64, i64) = conn.query_row(
        "SELECT count(*), coalesce(sum(h.local_size), 0) FROM drive_items i
         LEFT JOIN drive_files h ON h.item_id = i.id AND h.superseded_at IS NULL
              AND h.state IN ('verified', 'downloaded')
         WHERE i.account_id = ?1 AND i.kind = 'file' AND i.area <> 2 AND i.in_tree = 1
           AND i.icloud_state <> 0",
        [account],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    let trash: i64 = conn.query_row(
        "SELECT count(*) FROM drive_items WHERE account_id = ?1 AND area = 2 AND trash_root = id",
        [account],
        |r| r.get(0),
    )?;
    let stored: i64 = conn.query_row(
        "SELECT coalesce(sum(local_size), 0) FROM drive_files WHERE account_id = ?1
           AND local_path IS NOT NULL AND state IN ('verified', 'downloaded')",
        [account],
        |r| r.get(0),
    )?;
    Ok(DriveFigures {
        files,
        bytes,
        only_in_vault: only,
        only_in_vault_bytes: only_bytes,
        trash,
        stored_bytes: stored,
    })
}

fn files_config(conn: &Connection, account: AccountId) -> Result<Option<FilesConfig>> {
    Ok(conn
        .prepare_cached(
            "SELECT id, files_enabled, files_dir, files_options, files_state, files_synced_at,
                    files_first_sync_at, files_held_at FROM accounts WHERE id = ?1",
        )?
        .query_row([account], |r| {
            let options: Option<String> = r.get(3)?;
            Ok(FilesConfig {
                account: r.get(0)?,
                enabled: r.get(1)?,
                dir: r.get(2)?,
                options: crate::sql::parse_json(options.as_deref()),
                state: r.get(4)?,
                synced_at: r.get(5)?,
                first_sync_at: r.get(6)?,
                held_at: r.get(7)?,
            })
        })
        .optional()?)
}

/// Rows (the trash, the left-iCloud list) with their paths and contents.
fn rows_of(conn: &Connection, entries: Vec<DriveEntry>, trash: bool) -> Result<Vec<DriveRow>> {
    let mut out = Vec::with_capacity(entries.len());
    for e in entries {
        let (nested, bytes) = if trash {
            let (n, b): (i64, i64) = conn
                .prepare_cached(
                    "SELECT count(*), coalesce(sum(
                         (SELECT h.local_size FROM drive_files h WHERE h.item_id = d.id
                            AND h.superseded_at IS NULL AND h.state IN ('verified', 'downloaded')
                          ORDER BY h.id DESC LIMIT 1)), 0)
                     FROM drive_items d WHERE d.trash_root = ?1 AND d.id <> ?1",
                )?
                .query_row([e.id], |r| Ok((r.get(0)?, r.get(1)?)))?;
            (n, b + content_bytes(&e))
        } else if e.kind == DriveKind::Folder {
            let all = descendants(conn, &e)?;
            let left: Vec<&DriveEntry> = all
                .iter()
                .filter(|d| d.icloud_state != IcloudState::Present && d.area != Area::Trash)
                .collect();
            (
                i64::try_from(left.len()).unwrap_or(0),
                left.iter().map(|d| content_bytes(d)).sum(),
            )
        } else {
            (0, content_bytes(&e))
        };
        let purge_at = if trash {
            e.trashed_at
                .map(|t| t + trash_days(conn, e.account).unwrap_or(30) * 86_400_000)
        } else {
            None
        };
        out.push(DriveRow {
            path: crumbs(conn, &e)?,
            entry: e,
            nested,
            bytes,
            purge_at,
        });
    }
    Ok(out)
}

fn page<T>(mut all: Vec<T>, offset: usize, limit: usize) -> (Vec<T>, Option<usize>, usize) {
    let total = all.len();
    let limit = limit.max(1);
    let start = offset.min(total);
    let end = (start + limit).min(total);
    let items: Vec<T> = all.drain(start..end).collect();
    let next = (end < total).then_some(end);
    (items, next, total)
}

impl Reader<'_> {
    /// The drives the viewer sees, with their figures.
    pub fn drive_locations(&self, viewer: &Viewer) -> Result<Vec<DriveLocation>> {
        self.scoped(viewer, |c, scope| {
            scope.require_drive()?;
            let mut out = Vec::new();
            for &account in &scope.drive_accounts {
                let Some(config) = files_config(c, account)? else {
                    continue;
                };
                let f = figures(c, account)?;
                let root = if config.enabled || config.first_sync_at.is_some() {
                    drive_root(c, account)?
                } else {
                    None
                };
                out.push(DriveLocation {
                    account,
                    name: account_name(c, account)?,
                    owner: crate::accounts::owner_of(c, account)?,
                    config,
                    root,
                    files: f.files,
                    bytes: f.bytes,
                });
            }
            out.sort_by(|a, b| natural_cmp(&a.name, &b.name));
            Ok(out)
        })
    }

    /// A folder and a page of what is in it (not the trash). `None` when
    /// the viewer does not see it or it is not a folder.
    pub fn drive_folder(
        &self,
        viewer: &Viewer,
        folder: DriveItemId,
        sort: DriveSort,
        desc: bool,
        offset: usize,
        limit: usize,
    ) -> Result<Option<DriveFolderPage>> {
        self.scoped(viewer, |c, scope| {
            scope.require_drive()?;
            let Some(f) = visible_entry(c, scope, folder)? else {
                return Ok(None);
            };
            if f.kind != DriveKind::Folder || f.area == Area::Trash {
                return Ok(None);
            }
            let mut items: Vec<(DriveEntry, i64)> = Vec::new();
            for e in children(c, &f)? {
                if e.area == Area::Trash {
                    continue;
                }
                let n = if e.kind == DriveKind::Folder {
                    live_count(c, &e)?
                } else {
                    0
                };
                items.push((e, n));
            }
            sort_entries(&mut items, sort, desc);
            let (items, next, total) = page(items, offset, limit);
            Ok(Some(DriveFolderPage {
                path: crumbs(c, &f)?,
                folder: f,
                items,
                next,
                total,
            }))
        })
    }

    /// One item in full (also in the trash). `None` when not visible.
    pub fn drive_detail(&self, viewer: &Viewer, item: DriveItemId) -> Result<Option<DriveDetail>> {
        self.scoped(viewer, |c, scope| {
            scope.require_drive()?;
            let Some(e) = visible_entry(c, scope, item)? else {
                return Ok(None);
            };
            let item_count = if e.kind == DriveKind::Folder {
                Some(live_count(c, &e)?)
            } else {
                None
            };
            let versions = c
                .prepare_cached(
                    "SELECT id, coalesce(local_size, size, 0), mtime_ms, superseded_at, purge_after,
                            local_path
                     FROM drive_files WHERE item_id = ?1 AND superseded_at IS NOT NULL
                       AND local_path IS NOT NULL ORDER BY superseded_at DESC, id DESC",
                )?
                .query_map([e.id], |r| {
                    Ok(DriveVersion {
                        file: r.get(0)?,
                        size: r.get(1)?,
                        modified_ms: r.get(2)?,
                        replaced_at: r.get(3)?,
                        purge_at: r.get::<_, Option<i64>>(4)?.unwrap_or(0),
                        local_path: r.get(5)?,
                    })
                })?
                .collect::<rusqlite::Result<_>>()?;
            let config = files_config(c, e.account)?;
            Ok(Some(DriveDetail {
                path: crumbs(c, &e)?,
                account_name: account_name(c, e.account)?,
                files_dir: config.and_then(|c| c.dir),
                trash_days: trash_days(c, e.account)?,
                item_count,
                versions,
                entry: e,
            }))
        })
    }

    /// Items by id, `None` for those the viewer does not see.
    pub fn drive_entries(
        &self,
        viewer: &Viewer,
        ids: &[DriveItemId],
    ) -> Result<Vec<Option<DriveEntry>>> {
        self.scoped(viewer, |c, scope| {
            scope.require_drive()?;
            ids.iter().map(|&id| visible_entry(c, scope, id)).collect()
        })
    }

    /// The chosen items and everything inside the chosen folders, not in
    /// the trash. `None` when any is not visible.
    pub fn drive_selection(
        &self,
        viewer: &Viewer,
        ids: &[DriveItemId],
    ) -> Result<Option<DriveSelection>> {
        self.scoped(viewer, |c, scope| {
            scope.require_drive()?;
            let mut sel = DriveSelection::default();
            let mut seen = HashSet::new();
            for &id in ids {
                let Some(e) = visible_entry(c, scope, id)? else {
                    return Ok(None);
                };
                if !seen.insert(e.id) {
                    continue;
                }
                if e.kind == DriveKind::Folder {
                    for d in descendants(c, &e)? {
                        if d.area != Area::Trash && seen.insert(d.id) {
                            sel.nested.push(d);
                        }
                    }
                }
                sel.chosen.push(e);
            }
            Ok(Some(sel))
        })
    }

    /// The path of folders from an item up to the drive's top level.
    pub fn drive_path(&self, viewer: &Viewer, item: DriveItemId) -> Result<Option<Vec<Crumb>>> {
        self.scoped(viewer, |c, scope| {
            scope.require_drive()?;
            match visible_entry(c, scope, item)? {
                Some(e) => Ok(Some(crumbs(c, &e)?)),
                None => Ok(None),
            }
        })
    }

    /// The files' trash of the drives the viewer sees (narrowed to
    /// `accounts`): what was removed, the most recent first.
    pub fn drive_trash(
        &self,
        viewer: &Viewer,
        accounts: Option<&[AccountId]>,
        offset: usize,
        limit: usize,
    ) -> Result<DriveRowPage> {
        self.scoped(viewer, |c, scope| {
            scope.require_drive()?;
            let accts = scope.drive_accounts(accounts);
            if accts.is_empty() {
                return Ok(DriveRowPage {
                    items: Vec::new(),
                    next: None,
                    total: 0,
                });
            }
            let sql = format!(
                "SELECT {ENTRY_COLUMNS} FROM {ENTRY_FROM}
                 WHERE i.account_id IN ({}) AND i.area = 2 AND i.trash_root = i.id AND i.in_tree = 1
                 ORDER BY i.trashed_at DESC, i.id DESC",
                placeholders(accts.len())
            );
            let all: Vec<DriveEntry> = c
                .prepare(&sql)?
                .query_map(params_from_iter(accts.iter()), entry_from_row)?
                .collect::<rusqlite::Result<_>>()?;
            let (items, next, total) = page(all, offset, limit);
            Ok(DriveRowPage {
                items: rows_of(c, items, true)?,
                next,
                total,
            })
        })
    }

    /// What left iCloud since `since` and is still in the vault, one row
    /// per topmost item (a folder that left with its content is one row),
    /// the most recent first.
    pub fn drive_left_icloud(
        &self,
        viewer: &Viewer,
        accounts: Option<&[AccountId]>,
        since: i64,
        offset: usize,
        limit: usize,
    ) -> Result<DriveRowPage> {
        self.scoped(viewer, |c, scope| {
            scope.require_drive()?;
            let all = left_entries(c, scope, accounts, since)?;
            let (items, next, total) = page(all, offset, limit);
            Ok(DriveRowPage {
                items: rows_of(c, items, false)?,
                next,
                total,
            })
        })
    }

    /// Files and folders whose name, or the names of the folders above
    /// them, match `q` (each word the start of a word), not in the trash,
    /// the most recently modified first.
    pub fn drive_search(
        &self,
        viewer: &Viewer,
        q: &str,
        accounts: Option<&[AccountId]>,
        offset: usize,
        limit: usize,
    ) -> Result<DriveRowPage> {
        self.scoped(viewer, |c, scope| {
            scope.require_drive()?;
            let accts = scope.drive_accounts(accounts);
            let Some(m) = match_query(q) else {
                return Ok(DriveRowPage {
                    items: Vec::new(),
                    next: None,
                    total: 0,
                });
            };
            if accts.is_empty() {
                return Ok(DriveRowPage {
                    items: Vec::new(),
                    next: None,
                    total: 0,
                });
            }
            let sql = format!(
                "SELECT {ENTRY_COLUMNS} FROM {ENTRY_FROM}
                 WHERE i.id IN (SELECT rowid FROM drive_fts WHERE drive_fts MATCH ?)
                   AND i.account_id IN ({}) AND i.area <> 2 AND i.in_tree = 1
                   AND NOT (z.zone_name = '{CLOUD_DOCS_ZONE}' AND i.doc = '{DRIVE_ROOT_DOC}')
                 ORDER BY coalesce(i.mtime_ms, i.birth_ms, 0) DESC, i.id DESC",
                placeholders(accts.len())
            );
            let mut args: Vec<rusqlite::types::Value> = vec![m.into()];
            args.extend(accts.iter().map(|a| rusqlite::types::Value::from(a.get())));
            let all: Vec<DriveEntry> = c
                .prepare(&sql)?
                .query_map(params_from_iter(args), entry_from_row)?
                .collect::<rusqlite::Result<_>>()?;
            let (items, next, total) = page(all, offset, limit);
            let mut rows = Vec::with_capacity(items.len());
            for e in items {
                rows.push(DriveRow {
                    path: crumbs(c, &e)?,
                    bytes: content_bytes(&e),
                    nested: 0,
                    purge_at: None,
                    entry: e,
                });
            }
            Ok(DriveRowPage {
                items: rows,
                next,
                total,
            })
        })
    }

    /// The figures of the trash and of what left iCloud (30 days) over the
    /// drives the viewer sees.
    pub fn drive_list_counts(&self, viewer: &Viewer, since: i64) -> Result<(usize, usize)> {
        self.scoped(viewer, |c, scope| {
            scope.require_drive()?;
            let left = left_entries(c, scope, None, since)?.len();
            let mut trash = 0usize;
            for &a in &scope.drive_accounts {
                trash += usize::try_from(figures(c, a)?.trash).unwrap_or(0);
            }
            Ok((left, trash))
        })
    }

    /// An account's figures. Not narrowed: for the server, which checks.
    pub fn drive_figures(&self, account: AccountId) -> Result<DriveFigures> {
        self.snapshot(|c| figures(c, account))
    }

    /// The figures over the accounts whose files the viewer sees and that
    /// it owns (for the vault summary).
    pub fn drive_vault_summary(
        &self,
        viewer: &Viewer,
        owned: &[AccountId],
    ) -> Result<DriveFigures> {
        self.scoped(viewer, |c, scope| {
            scope.require_drive()?;
            let mut t = DriveFigures::default();
            for &a in owned {
                if !scope.has_drive_account(a) {
                    continue;
                }
                let f = figures(c, a)?;
                t.files += f.files;
                t.bytes += f.bytes;
                t.only_in_vault += f.only_in_vault;
                t.only_in_vault_bytes += f.only_in_vault_bytes;
                t.trash += f.trash;
                t.stored_bytes += f.stored_bytes;
            }
            Ok(t)
        })
    }

    /// Who sees the files of an account (user ids of viewers with files).
    pub fn file_viewers(&self, account: AccountId) -> Result<Vec<UserId>> {
        self.snapshot(|c| {
            Ok(c.prepare_cached(
                "SELECT user_id FROM account_access WHERE account_id = ?1 AND role = 'viewer'
                   AND files = 1 ORDER BY user_id",
            )?
            .query_map([account], |r| r.get(0))?
            .collect::<rusqlite::Result<_>>()?)
        })
    }

    /// The path of an earlier content of a visible file.
    pub fn drive_version(
        &self,
        viewer: &Viewer,
        item: DriveItemId,
        file: DriveFileId,
    ) -> Result<Option<(DriveEntry, DriveVersion)>> {
        self.scoped(viewer, |c, scope| {
            scope.require_drive()?;
            let Some(e) = visible_entry(c, scope, item)? else {
                return Ok(None);
            };
            let v = c
                .prepare_cached(
                    "SELECT id, coalesce(local_size, size, 0), mtime_ms, superseded_at, purge_after,
                            local_path
                     FROM drive_files WHERE id = ?1 AND item_id = ?2 AND superseded_at IS NOT NULL
                       AND local_path IS NOT NULL",
                )?
                .query_row(params![file, item], |r| {
                    Ok(DriveVersion {
                        file: r.get(0)?,
                        size: r.get(1)?,
                        modified_ms: r.get(2)?,
                        replaced_at: r.get(3)?,
                        purge_at: r.get::<_, Option<i64>>(4)?.unwrap_or(0),
                        local_path: r.get(5)?,
                    })
                })
                .optional()?;
            Ok(v.map(|v| (e, v)))
        })
    }
}

fn left_entries(
    c: &Connection,
    scope: &Scope,
    accounts: Option<&[AccountId]>,
    since: i64,
) -> Result<Vec<DriveEntry>> {
    let accts = scope.drive_accounts(accounts);
    if accts.is_empty() {
        return Ok(Vec::new());
    }
    let sql = format!(
        "SELECT {ENTRY_COLUMNS} FROM {ENTRY_FROM}
         WHERE i.account_id IN ({}) AND i.icloud_state <> 0 AND i.area <> 2 AND i.in_tree = 1
           AND i.left_icloud_at >= ?
         ORDER BY i.left_icloud_at DESC, i.id DESC",
        placeholders(accts.len())
    );
    let mut args: Vec<i64> = accts.iter().map(|a| a.get()).collect();
    args.push(since);
    let all: Vec<DriveEntry> = c
        .prepare(&sql)?
        .query_map(params_from_iter(args), entry_from_row)?
        .collect::<rusqlite::Result<_>>()?;
    // Topmost only: the parent is still in iCloud (or there is none).
    let mut out = Vec::with_capacity(all.len());
    for e in all {
        let parent_left = match parent_of(c, &e)? {
            Some(p) => entry(c, p)?
                .is_some_and(|p| p.icloud_state != IcloudState::Present && p.area != Area::Trash),
            None => false,
        };
        if !parent_left {
            out.push(e);
        }
    }
    Ok(out)
}

/// The account's settings for the backup of files, as changed.
#[derive(Debug, Clone, Default)]
pub struct FilesUpdate<'a> {
    pub enabled: bool,
    /// The files folder; may be given only while none is set (or the same).
    pub dir: Option<&'a str>,
    /// The engine's options; `None` leaves them.
    pub options: Option<&'a Value>,
}

/// What a change of the files settings did.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct FilesChanged {
    pub turned_on: bool,
    pub turned_off: bool,
}

/// Every item of a subtree (the item first), for moving it between areas.
fn subtree_ids(conn: &Connection, e: &DriveEntry) -> Result<Vec<DriveEntry>> {
    let mut all = vec![e.clone()];
    if e.kind == DriveKind::Folder {
        all.extend(descendants(conn, e)?);
    }
    Ok(all)
}

impl Writer<'_> {
    /// Turns the backup of an account's files on or off, sets its folder
    /// (once) and options. Administrators or the owner; audited
    /// (`files.enable`, `files.disable`, `files.update`).
    pub fn set_files_settings(
        &mut self,
        actor: &Actor,
        account: AccountId,
        update: &FilesUpdate<'_>,
        now: i64,
    ) -> Result<FilesChanged> {
        let tx = self.tx()?;
        require_admin_or_owner(&tx, actor, account)?;
        let config = files_config(&tx, account)?.ok_or(Error::NotFound("account"))?;
        if let Some(dir) = update.dir {
            match &config.dir {
                Some(d) if d != dir => {
                    return Err(Error::Conflict("the files folder is set already".into()));
                }
                Some(_) => {}
                None => {
                    crate::accounts::check_backup_dir(&tx, dir, None)?;
                    tx.execute(
                        "UPDATE accounts SET files_dir = ?2 WHERE id = ?1",
                        params![account, dir],
                    )
                    .map_err(|e| crate::error::conflict_on_unique(e, "files folder"))?;
                }
            }
        }
        if update.enabled && config.dir.is_none() && update.dir.is_none() {
            return Err(Error::Invalid("a files folder is required".into()));
        }
        if let Some(o) = update.options {
            tx.execute(
                "UPDATE accounts SET files_options = ?2 WHERE id = ?1",
                params![account, o.to_string()],
            )?;
        }
        tx.execute(
            "UPDATE accounts SET files_enabled = ?2, updated_at = ?3 WHERE id = ?1",
            params![account, update.enabled, now],
        )?;
        let changed = FilesChanged {
            turned_on: update.enabled && !config.enabled,
            turned_off: !update.enabled && config.enabled,
        };
        let action = if changed.turned_on {
            "files.enable"
        } else if changed.turned_off {
            "files.disable"
        } else {
            "files.update"
        };
        audit::record(
            &tx,
            actor,
            &AuditEntry::new(action)
                .target("account", account.get())
                .account(account)
                .detail(json!({
                    "folder": update.dir.or(config.dir.as_deref()),
                    "options": update.options,
                })),
            now,
        )?;
        tx.commit()?;
        Ok(changed)
    }

    /// Lets a viewer see the account's files too, or not. Administrators or
    /// the owner (an administrator for themself is `access.self_grant`);
    /// audited. The user must be a viewer.
    pub fn set_viewer_files(
        &mut self,
        actor: &Actor,
        account: AccountId,
        user: UserId,
        files: bool,
        now: i64,
    ) -> Result<bool> {
        let tx = self.tx()?;
        require_admin_or_owner(&tx, actor, account)?;
        let row: Option<(String, bool)> = tx
            .query_row(
                "SELECT role, files FROM account_access WHERE account_id = ?1 AND user_id = ?2",
                params![account, user],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        let Some((role, before)) = row else {
            return Err(Error::NotFound("viewer"));
        };
        if role == "owner" || before == files {
            return Ok(false);
        }
        tx.execute(
            "UPDATE account_access SET files = ?3 WHERE account_id = ?1 AND user_id = ?2",
            params![account, user, files],
        )?;
        let action = if actor.user == Some(user) && files {
            "access.self_grant"
        } else if files {
            "access.files_grant"
        } else {
            "access.files_revoke"
        };
        audit::record(
            &tx,
            actor,
            &AuditEntry::new(action)
                .target("user", user.get())
                .account(account)
                .detail(json!({ "role": "viewer", "files": files })),
            now,
        )?;
        tx.commit()?;
        Ok(true)
    }

    /// Moves items of an account (and everything in the folders among
    /// them) to the files' trash: each chosen one is a row of the trash.
    /// The owner or the super administrator (the service for mirror mode);
    /// audited, with events. Items already there, or of another account,
    /// are skipped. Returns how many chosen items moved.
    pub fn trash_drive_items(
        &mut self,
        actor: &Actor,
        account: AccountId,
        items: &[DriveItemId],
        reason: TrashReason,
        now: i64,
    ) -> Result<usize> {
        let tx = self.tx()?;
        require_owner_or_super(&tx, actor, account)?;
        let mut moved = Vec::new();
        for &id in items {
            let Some(e) = entry(&tx, id)? else { continue };
            if e.account != account || e.area == Area::Trash {
                continue;
            }
            for d in subtree_ids(&tx, &e)? {
                if d.area == Area::Trash && d.id != e.id {
                    continue;
                }
                tx.prepare_cached(
                    "UPDATE drive_items SET area = 2, trashed_at = ?2, trashed_by = ?3,
                         trash_reason = ?4, trash_root = ?5, updated_at = ?2
                     WHERE id = ?1",
                )?
                .execute(params![d.id, now, actor.user, reason, e.id])?;
            }
            emit_file(
                &tx,
                FILE_TRASHED,
                account,
                e.id,
                json!({ "reason": reason }),
                None,
                now,
            )?;
            moved.push(e.id);
        }
        if !moved.is_empty() && reason == TrashReason::Removed {
            let sample: Vec<DriveItemId> = moved.iter().take(100).copied().collect();
            audit::record(
                &tx,
                actor,
                &AuditEntry::new("files.trash")
                    .target("account", account.get())
                    .account(account)
                    .detail(json!({ "count": moved.len(), "reason": reason, "items": sample })),
                now,
            )?;
        }
        tx.commit()?;
        Ok(moved.len())
    }

    /// Brings rows of the files' trash back where they were, a folder with
    /// everything it took along. A folder above that is in the trash comes
    /// back too (itself; what else it holds stays, each a row of its own).
    /// The owner or the super administrator; audited, with events.
    pub fn restore_drive_items(
        &mut self,
        actor: &Actor,
        account: AccountId,
        roots: &[DriveItemId],
        now: i64,
    ) -> Result<usize> {
        let tx = self.tx()?;
        require_owner_or_super(&tx, actor, account)?;
        let mut restored = Vec::new();
        for &root in roots {
            let Some(e) = entry(&tx, root)? else { continue };
            if e.account != account || e.area != Area::Trash || e.trash_root != Some(e.id) {
                continue;
            }
            tx.execute(
                "UPDATE drive_items SET area = 0, trashed_at = NULL, trashed_by = NULL,
                     trash_reason = NULL, trash_root = NULL,
                     mirror_keep = CASE WHEN icloud_state <> 0 THEN 1 ELSE 0 END, updated_at = ?2
                 WHERE trash_root = ?1",
                params![root, now],
            )?;
            // Folders above in the trash come back too.
            let mut at = parent_of(&tx, &e)?;
            while let Some(pid) = at {
                let Some(p) = entry(&tx, pid)? else { break };
                if p.area == Area::Trash {
                    let old_root = p.trash_root;
                    tx.execute(
                        "UPDATE drive_items SET area = 0, trashed_at = NULL, trashed_by = NULL,
                             trash_reason = NULL, trash_root = NULL, updated_at = ?2 WHERE id = ?1",
                        params![p.id, now],
                    )?;
                    // What else that row took along becomes rows of its own.
                    if old_root == Some(p.id) {
                        for c in children(&tx, &p)? {
                            if c.area == Area::Trash && c.trash_root == Some(p.id) {
                                for d in subtree_ids(&tx, &c)? {
                                    if d.trash_root == Some(p.id) {
                                        tx.execute(
                                            "UPDATE drive_items SET trash_root = ?2 WHERE id = ?1",
                                            params![d.id, c.id],
                                        )?;
                                    }
                                }
                            }
                        }
                    }
                }
                at = parent_of(&tx, &p)?;
            }
            emit_file(&tx, FILE_RESTORED, account, e.id, json!({}), None, now)?;
            restored.push(e.id);
        }
        if !restored.is_empty() {
            let sample: Vec<DriveItemId> = restored.iter().take(100).copied().collect();
            audit::record(
                &tx,
                actor,
                &AuditEntry::new("files.restore")
                    .target("account", account.get())
                    .account(account)
                    .detail(json!({ "count": restored.len(), "items": sample })),
                now,
            )?;
        }
        tx.commit()?;
        Ok(restored.len())
    }

    /// Rows of the files' trash of an account removed before `before` (all
    /// when `None`): what a purge takes.
    pub fn drive_trash_due(
        &mut self,
        account: AccountId,
        before: Option<i64>,
    ) -> Result<Vec<DriveItemId>> {
        Ok(self
            .conn()
            .prepare_cached(
                "SELECT id FROM drive_items WHERE account_id = ?1 AND area = 2 AND trash_root = id
                   AND (?2 IS NULL OR trashed_at <= ?2) ORDER BY id",
            )?
            .query_map(params![account, before], |r| r.get(0))?
            .collect::<rusqlite::Result<_>>()?)
    }

    /// Mirror mode: the topmost items that left iCloud before
    /// `left_before` (and after mirror mode was turned on), not in the
    /// trash and not kept.
    pub fn drive_mirror_due(
        &mut self,
        account: AccountId,
        left_before: i64,
    ) -> Result<Vec<DriveItemId>> {
        let c = self.conn();
        let due: Vec<DriveEntry> = c
            .prepare_cached(&format!(
                "SELECT {ENTRY_COLUMNS} FROM {ENTRY_FROM}
                 WHERE i.account_id = ?1 AND i.icloud_state <> 0 AND i.area <> 2
                   AND i.mirror_keep = 0 AND i.left_icloud_at <= ?2
                   AND i.left_icloud_at >= (SELECT coalesce(mirror_since, 0) FROM accounts
                                            WHERE id = ?1)
                 ORDER BY i.id"
            ))?
            .query_map(params![account, left_before], entry_from_row)?
            .collect::<rusqlite::Result<_>>()?;
        let ids: HashSet<DriveItemId> = due.iter().map(|e| e.id).collect();
        let mut out = Vec::new();
        for e in &due {
            let parent_due = match parent_of(c, e)? {
                Some(p) => ids.contains(&p),
                None => false,
            };
            if !parent_due {
                out.push(e.id);
            }
        }
        Ok(out)
    }

    /// What clearing rows of the trash removes from disk: the contents on
    /// the NAS (current and kept ones) and the folders, relative to the
    /// files folder, deepest first.
    pub fn drive_purge_plan(
        &mut self,
        account: AccountId,
        roots: &[DriveItemId],
    ) -> Result<(Vec<String>, Vec<String>)> {
        let c = self.conn();
        let mut files = Vec::new();
        let mut folders = Vec::new();
        for &root in roots {
            let Some(e) = entry(c, root)? else { continue };
            if e.account != account || e.area != Area::Trash || e.trash_root != Some(e.id) {
                continue;
            }
            let members: Vec<(DriveItemId, String, Option<String>)> = c
                .prepare_cached(
                    "SELECT id, kind, local_path FROM drive_items WHERE trash_root = ?1",
                )?
                .query_map([root], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
                .collect::<rusqlite::Result<_>>()?;
            for (id, kind, path) in members {
                let paths: Vec<Option<String>> = c
                    .prepare_cached("SELECT local_path FROM drive_files WHERE item_id = ?1")?
                    .query_map([id], |r| r.get(0))?
                    .collect::<rusqlite::Result<_>>()?;
                files.extend(paths.into_iter().flatten());
                if kind == "folder"
                    && let Some(p) = path
                {
                    folders.push(p);
                }
            }
        }
        folders.sort_by_key(|p| std::cmp::Reverse(p.matches('/').count()));
        Ok((files, folders))
    }

    /// Removes the rows of cleared trash rows (their files already gone),
    /// leaves tombstones so later listings do not bring them back, writes
    /// `file.purged` per row and one audit entry. Returns how many rows.
    pub fn purge_drive_items(
        &mut self,
        actor: &Actor,
        account: AccountId,
        roots: &[DriveItemId],
        reason: &str,
        now: i64,
    ) -> Result<usize> {
        let tx = self.tx()?;
        require_owner_or_super(&tx, actor, account)?;
        let mut purged = Vec::new();
        for &root in roots {
            let Some(e) = entry(&tx, root)? else { continue };
            if e.account != account || e.area != Area::Trash || e.trash_root != Some(e.id) {
                continue;
            }
            let mut payload = json!({ "file": item_payload(&tx, root)? });
            payload["reason"] = json!(reason);
            crate::events::emit(
                &tx,
                &crate::events::EventDraft {
                    kind: FILE_PURGED,
                    account: Some(account),
                    asset: None,
                    run: None,
                    hidden: false,
                    payload,
                },
                now,
            )?;
            let members: Vec<(
                DriveItemId,
                DriveZoneId,
                String,
                String,
                String,
                Option<String>,
            )> = tx
                .prepare_cached(
                    "SELECT id, zone_id, doc, kind, name, parent_doc FROM drive_items
                     WHERE trash_root = ?1",
                )?
                .query_map([root], |r| {
                    Ok((
                        r.get(0)?,
                        r.get(1)?,
                        r.get(2)?,
                        r.get(3)?,
                        r.get(4)?,
                        r.get(5)?,
                    ))
                })?
                .collect::<rusqlite::Result<_>>()?;
            for (id, zone, doc, kind, name, parent) in members {
                // Only what was cleared stays out: a folder keeps its name
                // and place, to come back when iCloud adds something to it.
                tx.prepare_cached(
                    "INSERT OR REPLACE INTO drive_purged (zone_id, doc, purged_at, kind, name,
                                                         parent_doc)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                )?
                .execute(params![zone, doc, now, kind, name, parent])?;
                tx.prepare_cached("DELETE FROM drive_items WHERE id = ?1")?
                    .execute([id])?;
            }
            purged.push(root);
        }
        if !purged.is_empty() {
            let days = trash_days(&tx, account)?;
            let sample: Vec<DriveItemId> = purged.iter().take(100).copied().collect();
            audit::record(
                &tx,
                actor,
                &AuditEntry::new("files.purge")
                    .target("account", account.get())
                    .account(account)
                    .detail(json!({
                        "count": purged.len(),
                        "reason": reason,
                        "days": days,
                        "items": sample,
                    })),
                now,
            )?;
        }
        tx.commit()?;
        Ok(purged.len())
    }
}

/// A map from item ids to their entries, for callers that group.
pub fn by_account(entries: Vec<DriveEntry>) -> HashMap<AccountId, Vec<DriveEntry>> {
    let mut out: HashMap<AccountId, Vec<DriveEntry>> = HashMap::new();
    for e in entries {
        out.entry(e.account).or_default().push(e);
    }
    out
}

/// Figures of a subtree (items below a folder not in the trash, and their
/// bytes), for the removal preview.
pub fn subtree_live_figures(r: &Reader<'_>, e: &DriveEntry) -> Result<(i64, i64)> {
    r.snapshot(|c| subtree_figures(c, e, true))
}

/// The notification of a hold of files in mirror mode (its event is
/// `account.deletions_held`, with `what: "files"`).
pub const FILES_DELETIONS_HELD: &str = "files.deletions_held";

impl Reader<'_> {
    /// Mirror mode for files: how many files are due to go to the trash
    /// (they left iCloud before `left_before`, after mirror mode was turned
    /// on, and were not kept), against the files in the vault.
    pub fn drive_mirror_summary(
        &self,
        account: AccountId,
        left_before: i64,
    ) -> Result<crate::vault::MirrorSummary> {
        self.snapshot(|c| {
            let due: i64 = c.query_row(
                "SELECT count(*) FROM drive_items WHERE account_id = ?1 AND kind = 'file'
                   AND icloud_state <> 0 AND area <> 2 AND mirror_keep = 0 AND in_tree = 1
                   AND left_icloud_at <= ?2
                   AND left_icloud_at >= (SELECT coalesce(mirror_since, 0) FROM accounts
                                          WHERE id = ?1)",
                params![account, left_before],
                |r| r.get(0),
            )?;
            let library_items: i64 = c.query_row(
                "SELECT count(*) FROM drive_items WHERE account_id = ?1 AND kind = 'file'
                   AND area <> 2 AND in_tree = 1",
                [account],
                |r| r.get(0),
            )?;
            let held_at: Option<i64> = c
                .query_row(
                    "SELECT files_held_at FROM accounts WHERE id = ?1",
                    [account],
                    |r| r.get(0),
                )
                .optional()?
                .ok_or(Error::NotFound("account"))?;
            Ok(crate::vault::MirrorSummary {
                due,
                library_items,
                held_at,
            })
        })
    }
}

impl Writer<'_> {
    /// Mirror mode for files: the account waits for someone to confirm the
    /// files due to go to the trash. Writes `account.deletions_held` (with
    /// `what: "files"`) and notifies the owner and the administrators.
    /// `false` when it was waiting already.
    pub fn hold_drive_deletions(
        &mut self,
        account: AccountId,
        summary: &crate::vault::MirrorSummary,
        run: Option<crate::ids::SyncRunId>,
        now: i64,
    ) -> Result<bool> {
        let tx = self.tx()?;
        let n = tx.execute(
            "UPDATE accounts SET files_held_at = ?2, updated_at = ?2
             WHERE id = ?1 AND files_held_at IS NULL",
            params![account, now],
        )?;
        if n == 0 {
            return Ok(false);
        }
        let payload = json!({
            "account": account,
            "due": summary.due,
            "library_items": summary.library_items,
            "what": "files",
        });
        crate::events::emit(
            &tx,
            &crate::events::EventDraft {
                kind: crate::vault::ACCOUNT_DELETIONS_HELD,
                account: Some(account),
                asset: None,
                run,
                hidden: false,
                payload: payload.clone(),
            },
            now,
        )?;
        crate::notifications::notify_account(
            &tx,
            account,
            FILES_DELETIONS_HELD,
            "warning",
            &payload,
            now,
        )?;
        tx.commit()?;
        Ok(true)
    }

    /// Ends a hold of files with nothing left to wait for.
    pub fn clear_empty_drive_hold(&mut self, account: AccountId, now: i64) -> Result<bool> {
        let n = self.conn().execute(
            "UPDATE accounts SET files_held_at = NULL, updated_at = ?2
             WHERE id = ?1 AND files_held_at IS NOT NULL",
            params![account, now],
        )?;
        Ok(n > 0)
    }

    /// Ends a hold of files: with `keep` the files stay for good (until
    /// they are back in iCloud and leave it again), otherwise they may go
    /// (the engine moves them). Administrators or the owner; audited.
    pub fn resolve_held_drive_deletions(
        &mut self,
        actor: &Actor,
        account: AccountId,
        keep: bool,
        now: i64,
    ) -> Result<usize> {
        let tx = self.tx()?;
        require_admin_or_owner(&tx, actor, account)?;
        let kept = if keep {
            tx.execute(
                "UPDATE drive_items SET mirror_keep = 1, updated_at = ?2
                 WHERE account_id = ?1 AND icloud_state <> 0 AND area <> 2 AND mirror_keep = 0",
                params![account, now],
            )?
        } else {
            0
        };
        tx.execute(
            "UPDATE accounts SET files_held_at = NULL, updated_at = ?2 WHERE id = ?1",
            params![account, now],
        )?;
        audit::record(
            &tx,
            actor,
            &AuditEntry::new(if keep {
                "deletions.dismiss"
            } else {
                "deletions.confirm"
            })
            .target("account", account.get())
            .account(account)
            .detail(json!({ "kept": kept, "what": "files" })),
            now,
        )?;
        tx.commit()?;
        Ok(kept)
    }
}

#[cfg(test)]
mod tests {
    use super::natural_cmp;
    use std::cmp::Ordering;

    #[test]
    fn names_sort_like_the_finder() {
        assert_eq!(natural_cmp("file2", "file10"), Ordering::Less);
        assert_eq!(natural_cmp("File", "file"), Ordering::Less);
        assert_eq!(natural_cmp("cafe 2", "Café 10"), Ordering::Less);
        assert_ne!(natural_cmp("cafe", "Café"), Ordering::Equal);
        assert_eq!(natural_cmp("b", "a"), Ordering::Greater);
        assert_eq!(natural_cmp("a01", "a1"), Ordering::Less);
    }
}
