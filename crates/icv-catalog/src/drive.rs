//! The backup of iCloud Drive ("files"): what the sync engine records.
//!
//! The drive's CloudKit container (`com.apple.clouddocs`) has a zone per
//! app library and one for the user's own drive (`com.apple.CloudDocs`).
//! Each folder and file is one `drive_items` row keyed by its zone and
//! document id; a file's name and place come from its `documentStructure`
//! record and its bytes from its `documentContent` record, which may arrive
//! in different pages. The engine hands every page over with the zone's
//! token after it ([`Writer::apply_drive_changes`]), decides where items go
//! on disk ([`Writer::apply_drive_layout`]) and records what it downloaded
//! ([`Writer::record_drive_download`]).
//!
//! The vault keeps what it backed up: an item that leaves iCloud is marked
//! (`icloud_state`, `left_icloud_at`) and stays where it was. The files'
//! own trash, restoring and clearing, and every read for the website, are
//! in `drive_site`.

use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::db::{Reader, Writer};
use crate::error::{Error, Result};
use crate::events::{self, EventDraft};
use crate::fts::index_text;
use crate::ids::{AccountId, DriveFileId, DriveItemId, DriveZoneId, SyncRunId};
use crate::model::{Area, CkDatabase, DriveKind, FileState, IcloudState, RetryPolicy, parse_word};

/// A new file of iCloud Drive is on the NAS and checked.
pub const FILE_ADDED: &str = "file.added";
/// A file's content changed in iCloud and the new one is on the NAS.
pub const FILE_UPDATED: &str = "file.updated";
/// A file or folder was renamed or moved in iCloud (and on the NAS).
pub const FILE_MOVED: &str = "file.moved";
/// An announced file or folder left iCloud; it stays in the vault.
pub const FILE_DELETED_IN_ICLOUD: &str = "file.deleted_in_icloud";
/// A file or folder went to the files' trash.
pub const FILE_TRASHED: &str = "file.trashed";
/// A file or folder came back from the files' trash.
pub const FILE_RESTORED: &str = "file.restored";
/// A file or folder was cleared from the files' trash.
pub const FILE_PURGED: &str = "file.purged";

/// Every `file.*` event kind, in the order they are listed.
pub const FILE_KINDS: &[&str] = &[
    FILE_ADDED,
    FILE_UPDATED,
    FILE_MOVED,
    FILE_DELETED_IN_ICLOUD,
    FILE_TRASHED,
    FILE_RESTORED,
    FILE_PURGED,
];

/// Whether an event kind is about the backup of iCloud Drive.
pub fn is_file_kind(kind: &str) -> bool {
    kind.starts_with("file.")
}

/// SQL: an event row `e` that is not about files.
pub(crate) const NOT_FILE_EVENT: &str = "substr(e.kind, 1, 5) <> 'file.'";

/// The zone of the user's own drive.
pub const CLOUD_DOCS_ZONE: &str = "com.apple.CloudDocs";
/// The document id of the user's drive's top folder.
pub const DRIVE_ROOT_DOC: &str = "root";
/// The document id of an app library's visible folder.
pub const APP_DOCUMENTS_DOC: &str = "documents";

/// The document id of a zone's top folder as the drive shows it.
pub fn top_doc(zone_name: &str) -> &'static str {
    if zone_name == CLOUD_DOCS_ZONE {
        DRIVE_ROOT_DOC
    } else {
        APP_DOCUMENTS_DOC
    }
}

/// An account's files settings, as stored.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FilesConfig {
    pub account: AccountId,
    pub enabled: bool,
    /// The files folder (absolute), once set.
    pub dir: Option<String>,
    /// The engine's options (selection, exclusions, size limit).
    pub options: Value,
    /// `None`, or `unavailable` while the drive cannot be read on the web.
    pub state: Option<String>,
    pub synced_at: Option<i64>,
    pub first_sync_at: Option<i64>,
    /// Mirror mode: unusually many files wait for a decision since then.
    pub held_at: Option<i64>,
}

/// A zone of the drive's container.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DriveZone {
    pub id: DriveZoneId,
    pub account: AccountId,
    pub database: CkDatabase,
    pub zone_name: String,
    pub app_name: Option<String>,
    pub visible: bool,
    pub sync_token: Option<String>,
    pub enumeration: i64,
    pub enumerating: bool,
    pub full_sync_at: Option<i64>,
}

/// Which record of an item was deleted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeletedRecord {
    Folder,
    Structure,
    Content,
}

/// One record of a page, as the engine read it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DriveChange {
    /// A `directory` record.
    Folder {
        doc: String,
        parent: Option<String>,
        /// Set while it is in iCloud's Recently Deleted: the folder it was in.
        restore_parent: Option<String>,
        name: Option<String>,
        birth_ms: Option<i64>,
        tag: Option<String>,
        count_bytes: Option<i64>,
        count_files: Option<i64>,
    },
    /// A `documentStructure` record: a file's name, place and dates.
    Structure {
        doc: String,
        parent: Option<String>,
        /// Set while it is in iCloud's Recently Deleted: the folder it was in.
        restore_parent: Option<String>,
        name: Option<String>,
        extension: Option<String>,
        birth_ms: Option<i64>,
        mtime_ms: Option<i64>,
        opened_ms: Option<i64>,
        tag: Option<String>,
    },
    /// A `documentContent` record: a file's bytes.
    Content {
        doc: String,
        size: Option<i64>,
        mtime_ms: Option<i64>,
        checksum: Option<String>,
        thumb_checksum: Option<String>,
        thumb_size: Option<i64>,
        extension: Option<String>,
        tag: Option<String>,
    },
    Deleted {
        doc: String,
        record: DeletedRecord,
    },
}

/// A page of changes of one zone, with the token after it.
#[derive(Debug, Clone, Default)]
pub struct DriveBatch<'a> {
    pub changes: &'a [DriveChange],
    pub token: Option<&'a str>,
    /// Set during a full listing: its generation.
    pub enumeration: Option<i64>,
    /// The last page of a full listing: what it did not return left iCloud.
    pub complete: bool,
}

/// What a page did.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DriveApplyStats {
    pub added: u64,
    pub changed: u64,
    pub left_icloud: u64,
    pub returned: u64,
    /// Records of items cleared from the vault (tombstones).
    pub purged_skipped: u64,
}

impl DriveApplyStats {
    pub fn add(&mut self, o: &Self) {
        self.added += o.added;
        self.changed += o.changed;
        self.left_icloud += o.left_icloud;
        self.returned += o.returned;
        self.purged_skipped += o.purged_skipped;
    }
}

/// An item as the engine lays the tree out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DriveTreeRow {
    pub id: DriveItemId,
    pub zone: DriveZoneId,
    pub zone_name: String,
    pub app_name: Option<String>,
    pub doc: String,
    pub parent_doc: Option<String>,
    pub kind: DriveKind,
    pub name: String,
    pub extension: Option<String>,
    pub size: Option<i64>,
    pub local_path: Option<String>,
    pub area: Area,
    pub icloud_state: IcloudState,
    pub in_tree: bool,
    pub selected: bool,
    pub announced: bool,
    pub first_seen_at: i64,
    pub checksum: Option<String>,
    pub content_tag: Option<String>,
    /// When iCloud says it was created.
    pub birth_ms: Option<i64>,
    /// The zone's hidden `.Trash` folder (never shown).
    pub trash_dir: bool,
    /// `icloud_state` comes from a folder above.
    pub icloud_inherited: bool,
    pub left_icloud_at: Option<i64>,
}

impl DriveTreeRow {
    /// The name as the Files app shows it (with its extension).
    pub fn display_name(&self) -> String {
        display_name(&self.name, self.extension.as_deref())
    }
}

/// Where the engine put an item.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DriveLayout {
    pub item: DriveItemId,
    pub local_path: Option<String>,
    pub in_tree: bool,
    pub selected: bool,
    /// The names of the folders above it, for search.
    pub search_path: String,
    /// It was renamed or moved itself (not only a folder above it): the
    /// path before, for `file.moved`.
    pub moved_from: Option<String>,
    /// A state in iCloud taken from (or no longer taken from) a folder
    /// above: the state, whether it is inherited, and since when.
    pub icloud: Option<(IcloudState, bool, Option<i64>)>,
}

/// A file to download.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DriveDownloadTask {
    pub item: DriveItemId,
    pub zone: DriveZoneId,
    pub zone_name: String,
    pub database: CkDatabase,
    pub doc: String,
    pub name: String,
    pub content_tag: Option<String>,
    pub size: Option<i64>,
    pub checksum: Option<String>,
    pub mtime_ms: Option<i64>,
    /// Where it goes, relative to the files folder.
    pub local_path: String,
    /// The content on the NAS now (an earlier one), if any.
    pub current: Option<(DriveFileId, String)>,
    /// A partial download of this content to resume: its path (relative to
    /// the files folder) and the bytes recorded.
    pub partial: Option<(String, i64)>,
    pub attempts: i64,
    /// The checksum of Apple's preview image of the content, if any.
    pub thumb_checksum: Option<String>,
}

/// A finished download.
#[derive(Debug, Clone)]
pub struct DriveDownloaded<'a> {
    pub item: DriveItemId,
    pub content_tag: Option<&'a str>,
    pub size: i64,
    pub checksum: Option<&'a str>,
    pub mtime_ms: Option<i64>,
    pub local_path: &'a str,
    pub sha256: &'a [u8],
    pub checksum_ok: Option<bool>,
    /// Where the content before went (kept for `keep_days`).
    pub previous_path: Option<&'a str>,
    pub keep_days: i64,
}

pub(crate) fn display_name(name: &str, extension: Option<&str>) -> String {
    match extension.filter(|e| !e.is_empty()) {
        Some(e) => format!("{name}.{e}"),
        None => name.to_owned(),
    }
}

pub(crate) fn state_word(s: IcloudState) -> &'static str {
    match s {
        IcloudState::Present => "present",
        IcloudState::RecentlyDeleted => "recently_deleted",
        IcloudState::Gone => "gone",
    }
}

fn zone_from_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<DriveZone> {
    let db: String = r.get(2)?;
    Ok(DriveZone {
        id: r.get(0)?,
        account: r.get(1)?,
        database: parse_word(&db, CkDatabase::parse)?,
        zone_name: r.get(3)?,
        app_name: r.get(4)?,
        visible: r.get(5)?,
        sync_token: r.get(6)?,
        enumeration: r.get(7)?,
        enumerating: r.get(8)?,
        full_sync_at: r.get(9)?,
    })
}

const ZONE_COLUMNS: &str = "id, account_id, ck_database, zone_name, app_name, visible, sync_token,
     enumeration, enumerating, full_sync_at";

/// What events say about an item (the server words the public form).
pub(crate) fn item_payload(conn: &Connection, item: DriveItemId) -> Result<Value> {
    let row = conn
        .prepare_cached(
            "SELECT i.account_id, i.kind, i.name, i.extension, i.size, i.mtime_ms, i.local_path,
                    i.icloud_state, i.area, z.app_name, i.doc,
                    (SELECT lower(hex(f.sha256)) FROM drive_files f WHERE f.item_id = i.id
                       AND f.superseded_at IS NULL AND f.state IN ('verified', 'downloaded')
                     ORDER BY f.id DESC LIMIT 1)
             FROM drive_items i JOIN drive_zones z ON z.id = i.zone_id WHERE i.id = ?1",
        )?
        .query_row([item], |r| {
            Ok((
                r.get::<_, AccountId>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, Option<String>>(3)?,
                r.get::<_, Option<i64>>(4)?,
                r.get::<_, Option<i64>>(5)?,
                r.get::<_, Option<String>>(6)?,
                r.get::<_, i64>(7)?,
                r.get::<_, i64>(8)?,
                r.get::<_, Option<String>>(9)?,
                r.get::<_, String>(10)?,
                r.get::<_, Option<String>>(11)?,
            ))
        })
        .optional()?
        .ok_or(Error::NotFound("drive item"))?;
    let name = if row.10 == APP_DOCUMENTS_DOC {
        row.9.clone().unwrap_or_else(|| row.2.clone())
    } else {
        display_name(&row.2, row.3.as_deref())
    };
    Ok(json!({
        "item": item,
        "account": row.0,
        "kind": row.1,
        "name": name,
        "path": row.6,
        "size": row.4,
        "modified_ms": row.5,
        "sha256": row.11,
        "icloud_state": state_word(IcloudState::from_code(row.7)),
        "area": crate::ingest::area_word(Area::from_code(row.8)),
    }))
}

/// Writes a `file.*` event about an item.
pub(crate) fn emit_file(
    conn: &Connection,
    kind: &str,
    account: AccountId,
    item: DriveItemId,
    extra: Value,
    run: Option<SyncRunId>,
    now: i64,
) -> Result<()> {
    let mut payload = json!({ "file": item_payload(conn, item)? });
    if let (Value::Object(map), Value::Object(more)) = (&mut payload, extra) {
        map.extend(more);
    }
    events::emit(
        conn,
        &EventDraft {
            kind,
            account: Some(account),
            asset: None,
            run,
            hidden: false,
            payload,
        },
        now,
    )?;
    Ok(())
}

/// The row of `(zone, doc)`: id, icloud state, announced.
fn find_item(
    conn: &Connection,
    zone: DriveZoneId,
    doc: &str,
) -> Result<Option<(DriveItemId, IcloudState, bool, String)>> {
    Ok(conn
        .prepare_cached(
            "SELECT id, icloud_state, announced, kind FROM drive_items WHERE zone_id = ?1 AND doc = ?2",
        )?
        .query_row(params![zone, doc], |r| {
            Ok((
                r.get(0)?,
                IcloudState::from_code(r.get(1)?),
                r.get(2)?,
                r.get(3)?,
            ))
        })
        .optional()?)
}

/// Inserts a row for an item first seen now; returns its id.
fn insert_item(
    conn: &Connection,
    account: AccountId,
    zone: DriveZoneId,
    doc: &str,
    kind: DriveKind,
    now: i64,
) -> Result<DriveItemId> {
    conn.prepare_cached(
        "INSERT INTO drive_items (account_id, zone_id, doc, kind, first_seen_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?5)",
    )?
    .execute(params![account, zone, doc, kind, now])?;
    Ok(DriveItemId::new(conn.last_insert_rowid()))
}

/// Marks an item as no longer in iCloud's drive (in its Recently Deleted,
/// or gone): it stays in the vault. Writes `file.deleted_in_icloud` for an
/// announced item that was in iCloud. Returns whether it changed.
fn leave_icloud(
    conn: &Connection,
    item: DriveItemId,
    state: IcloudState,
    now: i64,
) -> Result<bool> {
    let n = conn
        .prepare_cached(
            "UPDATE drive_items SET icloud_state = ?2, icloud_inherited = 0,
                 left_icloud_at = CASE WHEN icloud_state = 0 OR icloud_inherited = 1
                                       THEN ?3 ELSE left_icloud_at END,
                 updated_at = ?3
             WHERE id = ?1 AND (icloud_state <> ?2 OR icloud_inherited = 1)",
        )?
        .execute(params![item, state.code(), now])?;
    Ok(n > 0)
}

/// Writes `file.deleted_in_icloud` for an announced item.
fn announce_left(
    conn: &Connection,
    account: AccountId,
    item: DriveItemId,
    run: Option<SyncRunId>,
    now: i64,
) -> Result<()> {
    let announced: bool = conn
        .prepare_cached("SELECT announced FROM drive_items WHERE id = ?1")?
        .query_row([item], |r| r.get(0))?;
    if announced {
        emit_file(
            conn,
            FILE_DELETED_IN_ICLOUD,
            account,
            item,
            json!({}),
            run,
            now,
        )?;
    }
    Ok(())
}

/// Whether `doc` is the zone's hidden `.Trash` folder.
fn is_trash_dir(conn: &Connection, zone: DriveZoneId, doc: &str) -> Result<bool> {
    Ok(conn
        .prepare_cached("SELECT trash_dir FROM drive_items WHERE zone_id = ?1 AND doc = ?2")?
        .query_row(params![zone, doc], |r| r.get::<_, bool>(0))
        .optional()?
        .unwrap_or(false))
}

/// Brings back cleared folders above a new or changed item (from their
/// tombstones), so it has a place: what iCloud adds to a folder the vault
/// cleared is backed up again.
fn revive_ancestors(
    conn: &Connection,
    account: AccountId,
    zone: DriveZoneId,
    mut parent: Option<String>,
    now: i64,
) -> Result<()> {
    let mut guard = 0;
    while let Some(p) = parent {
        guard += 1;
        if guard > 256 {
            break;
        }
        let row: Option<(Option<String>, Option<String>, Option<String>)> = conn
            .prepare_cached(
                "SELECT kind, name, parent_doc FROM drive_purged WHERE zone_id = ?1 AND doc = ?2",
            )?
            .query_row(params![zone, p], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .optional()?;
        let Some((Some(kind), name, grand)) = row else {
            break;
        };
        if kind != "folder" {
            break;
        }
        conn.prepare_cached("DELETE FROM drive_purged WHERE zone_id = ?1 AND doc = ?2")?
            .execute(params![zone, p])?;
        if find_item(conn, zone, &p)?.is_none() {
            let id = insert_item(conn, account, zone, &p, DriveKind::Folder, now)?;
            conn.prepare_cached(
                "UPDATE drive_items SET name = coalesce(?2, ''), parent_doc = ?3 WHERE id = ?1",
            )?
            .execute(params![id, name, grand])?;
        }
        parent = grand;
    }
    Ok(())
}

impl Writer<'_> {
    /// Records a zone of the drive (and its top folder) and returns it.
    /// `app_name` names an app library's folder; `visible` says whether the
    /// folder service shows it in the drive's top level now.
    pub fn upsert_drive_zone(
        &mut self,
        account: AccountId,
        database: CkDatabase,
        zone_name: &str,
        app_name: Option<&str>,
        visible: bool,
        now: i64,
    ) -> Result<DriveZoneId> {
        let tx = self.tx()?;
        let id: DriveZoneId = tx.query_row(
            "INSERT INTO drive_zones (account_id, ck_database, zone_name, app_name, visible,
                                      created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?6)
             ON CONFLICT (account_id, ck_database, zone_name) DO UPDATE SET
                 app_name = coalesce(excluded.app_name, app_name),
                 visible = excluded.visible, updated_at = excluded.updated_at
             RETURNING id",
            params![account, database, zone_name, app_name, visible, now],
            |r| r.get(0),
        )?;
        let top = top_doc(zone_name);
        let exists = find_item(&tx, id, top)?;
        let item = match exists {
            Some((i, ..)) => i,
            None => insert_item(&tx, account, id, top, DriveKind::Folder, now)?,
        };
        if let Some(app) = app_name {
            tx.execute(
                "UPDATE drive_items SET name = ?2 WHERE id = ?1 AND name = ''",
                params![item, app],
            )?;
        }
        tx.commit()?;
        Ok(id)
    }

    /// Starts a full listing of a zone: a new generation, the token
    /// dropped. Returns the generation.
    pub fn begin_drive_listing(&mut self, zone: DriveZoneId, now: i64) -> Result<i64> {
        Ok(self.conn().query_row(
            "UPDATE drive_zones SET enumeration = enumeration + 1, enumerating = 1,
                 sync_token = NULL, sync_token_at = NULL, updated_at = ?2
             WHERE id = ?1 RETURNING enumeration",
            params![zone, now],
            |r| r.get(0),
        )?)
    }

    /// Drops a zone's token (it was refused); the next run lists it in full.
    pub fn reset_drive_zone_token(&mut self, zone: DriveZoneId, now: i64) -> Result<()> {
        self.conn().execute(
            "UPDATE drive_zones SET sync_token = NULL, sync_token_at = NULL, updated_at = ?2
             WHERE id = ?1",
            params![zone, now],
        )?;
        Ok(())
    }

    /// The container's `changes/database` token of an account.
    pub fn set_drive_database_token(
        &mut self,
        account: AccountId,
        database: CkDatabase,
        token: Option<&str>,
        now: i64,
    ) -> Result<()> {
        self.conn().execute(
            "INSERT INTO drive_database_tokens (account_id, ck_database, token, updated_at)
             VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT (account_id, ck_database) DO UPDATE SET token = excluded.token,
                 updated_at = excluded.updated_at",
            params![account, database, token, now],
        )?;
        Ok(())
    }

    /// Takes in a page of a zone's changes and the token after it, in one
    /// transaction. A full listing's last page marks what it did not return
    /// as no longer in iCloud (the zone's top folder aside).
    ///
    /// Recently Deleted (seen on a real account): an item moved there keeps
    /// its records; its structure points to the zone's hidden `.Trash`
    /// folder and names the folder it came from (`restoreParent`). Such an
    /// item stays where it was here, marked as in iCloud's Recently
    /// Deleted; put back, its structure points to a real folder again. An
    /// item first seen there is not taken in.
    pub fn apply_drive_changes(
        &mut self,
        zone: DriveZoneId,
        batch: &DriveBatch<'_>,
        run: Option<SyncRunId>,
        now: i64,
    ) -> Result<DriveApplyStats> {
        let tx = self.tx()?;
        let (account, zone_name): (AccountId, String) = tx
            .query_row(
                "SELECT account_id, zone_name FROM drive_zones WHERE id = ?1",
                [zone],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?
            .ok_or(Error::NotFound("drive zone"))?;
        let top = top_doc(&zone_name);
        let mut stats = DriveApplyStats::default();
        let seen = batch.enumeration.unwrap_or(0);
        for change in batch.changes {
            let doc = match change {
                DriveChange::Folder { doc, .. }
                | DriveChange::Structure { doc, .. }
                | DriveChange::Content { doc, .. }
                | DriveChange::Deleted { doc, .. } => doc.as_str(),
            };
            let purged: Option<i64> = tx
                .prepare_cached("SELECT 1 FROM drive_purged WHERE zone_id = ?1 AND doc = ?2")?
                .query_row(params![zone, doc], |r| r.get(0))
                .optional()?;
            if purged.is_some() {
                stats.purged_skipped += 1;
                continue;
            }
            let existing = find_item(&tx, zone, doc)?;
            // In iCloud's Recently Deleted: where it was, if iCloud says.
            let trashed = match change {
                DriveChange::Folder {
                    parent,
                    restore_parent,
                    ..
                }
                | DriveChange::Structure {
                    parent,
                    restore_parent,
                    ..
                } => {
                    if restore_parent.is_some() {
                        Some(restore_parent.clone())
                    } else if let Some(p) = parent
                        && is_trash_dir(&tx, zone, p)?
                    {
                        Some(None)
                    } else {
                        None
                    }
                }
                _ => None,
            };
            match change {
                DriveChange::Deleted { record, .. } => {
                    // A content record alone going says nothing of the item.
                    if *record == DeletedRecord::Content {
                        continue;
                    }
                    if let Some((item, state, ..)) = existing
                        && doc != top
                        && leave_icloud(&tx, item, IcloudState::Gone, now)?
                    {
                        if state == IcloudState::Present {
                            announce_left(&tx, account, item, run, now)?;
                        }
                        stats.left_icloud += 1;
                    }
                }
                DriveChange::Folder { .. } | DriveChange::Structure { .. } if trashed.is_some() => {
                    let Some((item, state, ..)) = existing else {
                        // First seen in Recently Deleted: not taken in.
                        continue;
                    };
                    let restore = trashed.flatten();
                    let (name, ext, birth, mtime, tag) = match change {
                        DriveChange::Folder {
                            name,
                            birth_ms,
                            tag,
                            ..
                        } => (name.clone(), None, *birth_ms, None, tag.clone()),
                        DriveChange::Structure {
                            name,
                            extension,
                            birth_ms,
                            mtime_ms,
                            tag,
                            ..
                        } => (
                            name.clone(),
                            extension.clone(),
                            *birth_ms,
                            *mtime_ms,
                            tag.clone(),
                        ),
                        _ => unreachable!("folders and structures only"),
                    };
                    tx.prepare_cached(
                        "UPDATE drive_items SET parent_doc = coalesce(?2, parent_doc),
                             name = CASE WHEN ?3 IS NULL THEN name ELSE ?3 END,
                             extension = CASE WHEN ?3 IS NULL OR kind = 'folder' THEN extension
                                              ELSE ?4 END,
                             birth_ms = coalesce(?5, birth_ms), mtime_ms = coalesce(?6, mtime_ms),
                             structure_tag = ?7, seen_enumeration = max(seen_enumeration, ?8),
                             updated_at = ?9
                         WHERE id = ?1",
                    )?
                    .execute(params![
                        item, restore, name, ext, birth, mtime, tag, seen, now
                    ])?;
                    if leave_icloud(&tx, item, IcloudState::RecentlyDeleted, now)? {
                        if state == IcloudState::Present {
                            announce_left(&tx, account, item, run, now)?;
                        }
                        stats.left_icloud += 1;
                    } else {
                        stats.changed += 1;
                    }
                }
                DriveChange::Folder {
                    parent,
                    name,
                    birth_ms,
                    tag,
                    count_bytes,
                    count_files,
                    ..
                } => {
                    revive_ancestors(&tx, account, zone, parent.clone(), now)?;
                    let (item, fresh) = match existing {
                        Some((i, state, ..)) => {
                            if state != IcloudState::Present {
                                stats.returned += 1;
                            }
                            (i, false)
                        }
                        None => (
                            insert_item(&tx, account, zone, doc, DriveKind::Folder, now)?,
                            true,
                        ),
                    };
                    // The zone's hidden `.Trash` folder (seen on a real
                    // account) is kept, never shown.
                    let trash_dir =
                        name.as_deref() == Some(".Trash") && parent.as_deref() == Some(top);
                    tx.prepare_cached(
                        "UPDATE drive_items SET kind = 'folder', parent_doc = ?2,
                             name = CASE WHEN ?3 IS NULL THEN name ELSE ?3 END,
                             birth_ms = coalesce(?4, birth_ms), structure_tag = ?5,
                             count_bytes = ?6, count_files = ?7, icloud_state = 0,
                             icloud_inherited = 0, left_icloud_at = NULL, icloud_expires_at = NULL,
                             mirror_keep = 0, trash_dir = ?10,
                             seen_enumeration = max(seen_enumeration, ?8), updated_at = ?9
                         WHERE id = ?1",
                    )?
                    .execute(params![
                        item,
                        parent,
                        name,
                        birth_ms,
                        tag,
                        count_bytes,
                        count_files,
                        seen,
                        now,
                        trash_dir
                    ])?;
                    if fresh {
                        stats.added += 1;
                    } else {
                        stats.changed += 1;
                    }
                }
                DriveChange::Structure {
                    parent,
                    name,
                    extension,
                    birth_ms,
                    mtime_ms,
                    opened_ms,
                    tag,
                    ..
                } => {
                    revive_ancestors(&tx, account, zone, parent.clone(), now)?;
                    let (item, fresh) = match existing {
                        Some((i, state, ..)) => {
                            if state != IcloudState::Present {
                                stats.returned += 1;
                            }
                            (i, false)
                        }
                        None => (
                            insert_item(&tx, account, zone, doc, DriveKind::File, now)?,
                            true,
                        ),
                    };
                    tx.prepare_cached(
                        "UPDATE drive_items SET kind = 'file', parent_doc = ?2,
                             name = CASE WHEN ?3 IS NULL THEN name ELSE ?3 END,
                             extension = CASE WHEN ?3 IS NULL THEN extension ELSE ?4 END,
                             birth_ms = coalesce(?5, birth_ms), mtime_ms = coalesce(?6, mtime_ms),
                             opened_ms = coalesce(?7, opened_ms), structure_tag = ?8,
                             icloud_state = 0, icloud_inherited = 0, left_icloud_at = NULL,
                             icloud_expires_at = NULL, mirror_keep = 0,
                             seen_enumeration = max(seen_enumeration, ?9), updated_at = ?10
                         WHERE id = ?1",
                    )?
                    .execute(params![
                        item, parent, name, extension, birth_ms, mtime_ms, opened_ms, tag, seen,
                        now
                    ])?;
                    if fresh {
                        stats.added += 1;
                    } else {
                        stats.changed += 1;
                    }
                }
                DriveChange::Content {
                    size,
                    mtime_ms,
                    checksum,
                    thumb_checksum,
                    thumb_size,
                    extension,
                    tag,
                    ..
                } => {
                    let item = match existing {
                        Some((i, _, _, kind)) if kind == "file" => i,
                        Some(_) => continue,
                        None => insert_item(&tx, account, zone, doc, DriveKind::File, now)?,
                    };
                    tx.prepare_cached(
                        "UPDATE drive_items SET size = ?2, mtime_ms = coalesce(mtime_ms, ?3),
                             checksum = ?4, thumb_checksum = ?5, thumb_size = ?6,
                             extension = coalesce(extension, ?7), content_tag = ?8,
                             seen_enumeration = max(seen_enumeration, ?9), updated_at = ?10
                         WHERE id = ?1",
                    )?
                    .execute(params![
                        item,
                        size,
                        mtime_ms,
                        checksum,
                        thumb_checksum,
                        thumb_size,
                        extension,
                        tag,
                        seen,
                        now
                    ])?;
                }
            }
        }
        if let Some(token) = batch.token {
            tx.execute(
                "UPDATE drive_zones SET sync_token = ?2, sync_token_at = ?3, updated_at = ?3
                 WHERE id = ?1",
                params![zone, token, now],
            )?;
        }
        if batch.complete
            && let Some(generation) = batch.enumeration
        {
            let missing: Vec<DriveItemId> = tx
                .prepare_cached(
                    "SELECT id FROM drive_items WHERE zone_id = ?1 AND seen_enumeration < ?2
                       AND (icloud_state <> 2 OR icloud_inherited = 1) AND doc <> ?3",
                )?
                .query_map(params![zone, generation, top], |r| r.get(0))?
                .collect::<rusqlite::Result<_>>()?;
            for item in missing {
                let was: i64 = tx.query_row(
                    "SELECT CASE WHEN icloud_inherited = 1 THEN 1 ELSE icloud_state END
                     FROM drive_items WHERE id = ?1",
                    [item],
                    |r| r.get(0),
                )?;
                if leave_icloud(&tx, item, IcloudState::Gone, now)? {
                    if was == 0 {
                        announce_left(&tx, account, item, run, now)?;
                    }
                    stats.left_icloud += 1;
                }
            }
            tx.execute(
                "UPDATE drive_zones SET enumerating = 0, full_sync_at = ?2, updated_at = ?2
                 WHERE id = ?1",
                params![zone, now],
            )?;
        }
        tx.commit()?;
        Ok(stats)
    }

    /// When iCloud empties items from its Recently Deleted, as its folder
    /// service lists them: (zone, document id, time). Items not listed have
    /// none.
    pub fn set_drive_icloud_expiry(
        &mut self,
        account: AccountId,
        items: &[(DriveZoneId, String, Option<i64>)],
        now: i64,
    ) -> Result<()> {
        let tx = self.tx()?;
        tx.execute(
            "UPDATE drive_items SET icloud_expires_at = NULL
             WHERE account_id = ?1 AND icloud_expires_at IS NOT NULL",
            [account],
        )?;
        for (zone, doc, at) in items {
            tx.prepare_cached(
                "UPDATE drive_items SET icloud_expires_at = ?3, updated_at = ?4
                 WHERE zone_id = ?1 AND doc = ?2 AND account_id = ?5",
            )?
            .execute(params![zone, doc, at, now, account])?;
        }
        tx.commit()?;
        Ok(())
    }

    /// Lets a new item take over the downloaded content of an item that
    /// left iCloud in this run with the same name, size and checksum: the
    /// same file, moved to a place that gave it another id (another app's
    /// folder). The old row goes; its contents, place and announcement move
    /// to the new one, so the engine renames instead of downloading again.
    /// Returns the pairs (old, new). Inferred, see the engine.
    pub fn adopt_moved_drive_items(
        &mut self,
        account: AccountId,
        since: i64,
        now: i64,
    ) -> Result<Vec<(DriveItemId, DriveItemId)>> {
        let tx = self.tx()?;
        let candidates: Vec<(DriveItemId, String, Option<String>, i64, String)> = tx
            .prepare_cached(
                "SELECT n.id, n.name, n.extension, n.size, n.checksum FROM drive_items n
                 WHERE n.account_id = ?1 AND n.kind = 'file' AND n.first_seen_at >= ?2
                   AND n.icloud_state = 0 AND n.area = 0 AND n.checksum IS NOT NULL
                   AND n.size IS NOT NULL AND n.size > 0
                   AND NOT EXISTS (SELECT 1 FROM drive_files f WHERE f.item_id = n.id)",
            )?
            .query_map(params![account, since], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
            })?
            .collect::<rusqlite::Result<_>>()?;
        let mut pairs = Vec::new();
        for (new, name, ext, size, checksum) in candidates {
            let olds: Vec<DriveItemId> = tx
                .prepare_cached(
                    "SELECT o.id FROM drive_items o
                     WHERE o.account_id = ?1 AND o.kind = 'file' AND o.icloud_state <> 0
                       AND o.left_icloud_at >= ?2 AND o.area = 0 AND o.id <> ?3
                       AND o.name = ?4 AND o.extension IS ?5 AND o.size = ?6 AND o.checksum = ?7
                       AND EXISTS (SELECT 1 FROM drive_files f WHERE f.item_id = o.id
                                   AND f.superseded_at IS NULL AND f.state = 'verified')",
                )?
                .query_map(
                    params![account, since, new, name, ext, size, checksum],
                    |r| r.get(0),
                )?
                .collect::<rusqlite::Result<_>>()?;
            let [old] = olds.as_slice() else { continue };
            let old = *old;
            tx.execute(
                "UPDATE drive_files SET item_id = ?2,
                     content_tag = CASE WHEN superseded_at IS NULL
                                        THEN (SELECT content_tag FROM drive_items WHERE id = ?2)
                                        ELSE content_tag END
                 WHERE item_id = ?1",
                params![old, new],
            )?;
            tx.execute(
                "UPDATE drive_items SET local_path = (SELECT local_path FROM drive_items WHERE id = ?1),
                     announced = (SELECT announced FROM drive_items WHERE id = ?1), updated_at = ?3
                 WHERE id = ?2",
                params![old, new, now],
            )?;
            tx.execute("DELETE FROM drive_items WHERE id = ?1", [old])?;
            pairs.push((old, new));
        }
        tx.commit()?;
        Ok(pairs)
    }

    /// Records where the engine put items (or that they are outside what
    /// is shown or backed up), keeps the search index and writes
    /// `file.moved` for announced items that moved themselves. Folders count
    /// as announced once placed.
    pub fn apply_drive_layout(
        &mut self,
        account: AccountId,
        changes: &[DriveLayout],
        run: Option<SyncRunId>,
        now: i64,
    ) -> Result<()> {
        let tx = self.tx()?;
        for c in changes {
            let row: Option<(
                String,
                Option<String>,
                Option<String>,
                bool,
                String,
                Option<String>,
            )> = tx
                .prepare_cached(
                    "UPDATE drive_items SET local_path = ?3, in_tree = ?4, selected = ?5,
                         announced = CASE WHEN kind = 'folder' AND ?3 IS NOT NULL THEN 1
                                          ELSE announced END,
                         updated_at = ?6
                     WHERE id = ?1 AND account_id = ?2
                     RETURNING kind, local_path, extension, announced, name, doc",
                )?
                .query_row(
                    params![c.item, account, c.local_path, c.in_tree, c.selected, now],
                    |r| {
                        Ok((
                            r.get(0)?,
                            r.get(1)?,
                            r.get(2)?,
                            r.get(3)?,
                            r.get(4)?,
                            r.get(5)?,
                        ))
                    },
                )
                .optional()?;
            let Some((_, _, ext, announced, name, _)) = row else {
                continue;
            };
            // A state in iCloud from a folder above (or no longer).
            if let Some((state, inherited, left)) = c.icloud {
                tx.prepare_cached(
                    "UPDATE drive_items SET icloud_state = ?2, icloud_inherited = ?3,
                         left_icloud_at = ?4 WHERE id = ?1",
                )?
                .execute(params![c.item, state.code(), inherited, left])?;
            }
            // The content on the NAS moved with it.
            if let Some(p) = &c.local_path {
                tx.prepare_cached(
                    "UPDATE drive_files SET local_path = ?2 WHERE item_id = ?1
                       AND superseded_at IS NULL AND state IN ('verified', 'downloaded')",
                )?
                .execute(params![c.item, p])?;
            }
            tx.prepare_cached("DELETE FROM drive_fts WHERE rowid = ?1")?
                .execute([c.item])?;
            if c.in_tree {
                tx.prepare_cached("INSERT INTO drive_fts (rowid, name, path) VALUES (?1, ?2, ?3)")?
                    .execute(params![
                        c.item,
                        index_text(&display_name(&name, ext.as_deref())),
                        index_text(&c.search_path)
                    ])?;
            }
            if announced && let Some(from) = &c.moved_from {
                emit_file(
                    &tx,
                    FILE_MOVED,
                    account,
                    c.item,
                    json!({ "previous_path": from }),
                    run,
                    now,
                )?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    /// Records a downloaded content (or an empty file made here): it
    /// becomes the item's content on the NAS, the one before is kept until
    /// `keep_days` from now. Writes `file.added` the first time, then
    /// `file.updated`.
    pub fn record_drive_download(
        &mut self,
        account: AccountId,
        d: &DriveDownloaded<'_>,
        run: Option<SyncRunId>,
        now: i64,
    ) -> Result<()> {
        let tx = self.tx()?;
        let item_account: Option<(AccountId, bool)> = tx
            .query_row(
                "SELECT account_id, announced FROM drive_items WHERE id = ?1",
                [d.item],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        let Some((owner, announced)) = item_account else {
            return Err(Error::NotFound("drive item"));
        };
        if owner != account {
            return Err(Error::NotFound("drive item"));
        }
        let previous: Option<(DriveFileId, Option<Vec<u8>>)> = tx
            .query_row(
                "SELECT id, sha256 FROM drive_files WHERE item_id = ?1 AND superseded_at IS NULL
                   AND state IN ('verified', 'downloaded') ORDER BY id DESC LIMIT 1",
                [d.item],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        if let Some((prev, _)) = &previous {
            match d.previous_path {
                Some(p) => {
                    tx.execute(
                        "UPDATE drive_files SET superseded_at = ?2, purge_after = ?3, local_path = ?4
                         WHERE id = ?1",
                        params![
                            prev,
                            now,
                            now.saturating_add(d.keep_days.max(0).saturating_mul(86_400_000)),
                            p
                        ],
                    )?;
                }
                None => {
                    tx.execute("DELETE FROM drive_files WHERE id = ?1", [prev])?;
                }
            }
        }
        // Whatever was wanted (pending, failed) is this download now.
        tx.execute(
            "DELETE FROM drive_files WHERE item_id = ?1 AND superseded_at IS NULL
               AND state NOT IN ('verified', 'downloaded')",
            [d.item],
        )?;
        let state = if d.checksum_ok == Some(true) || d.size == 0 {
            FileState::Verified
        } else {
            FileState::Downloaded
        };
        tx.execute(
            "INSERT INTO drive_files (item_id, account_id, content_tag, size, checksum, mtime_ms,
                 state, local_path, local_size, sha256, checksum_ok, downloaded_at, verified_at,
                 created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?4, ?9, ?10, ?11,
                     CASE WHEN ?7 = 'verified' THEN ?11 END, ?11)",
            params![
                d.item,
                account,
                d.content_tag,
                d.size,
                d.checksum,
                d.mtime_ms,
                state,
                d.local_path,
                d.sha256,
                d.checksum_ok,
                now
            ],
        )?;
        tx.execute(
            "UPDATE drive_items SET announced = 1, local_path = ?2, updated_at = ?3 WHERE id = ?1",
            params![d.item, d.local_path, now],
        )?;
        if announced {
            let prev_sha = previous
                .and_then(|(_, s)| s)
                .map(|b| b.iter().map(|x| format!("{x:02x}")).collect::<String>());
            emit_file(
                &tx,
                FILE_UPDATED,
                account,
                d.item,
                json!({ "previous_sha256": prev_sha }),
                run,
                now,
            )?;
        } else {
            emit_file(&tx, FILE_ADDED, account, d.item, json!({}), run, now)?;
        }
        tx.commit()?;
        Ok(())
    }

    /// Records a download that did not finish: the content is wanted
    /// (`pending`, with the next try after the backoff) or given up
    /// (`failed`, after the retry policy's attempts or when not
    /// retryable). A partial file to resume is kept with it.
    #[allow(clippy::too_many_arguments)]
    pub fn record_drive_failure(
        &mut self,
        task: &DriveDownloadTask,
        error: &str,
        retryable: bool,
        partial: Option<(&str, i64)>,
        policy: &RetryPolicy,
        now: i64,
    ) -> Result<FileState> {
        let tx = self.tx()?;
        let account: AccountId = tx.query_row(
            "SELECT account_id FROM drive_items WHERE id = ?1",
            [task.item],
            |r| r.get(0),
        )?;
        let wanted: Option<(DriveFileId, i64, Option<String>)> = tx
            .query_row(
                "SELECT id, attempts, content_tag FROM drive_files WHERE item_id = ?1
                   AND superseded_at IS NULL AND state NOT IN ('verified', 'downloaded')
                 ORDER BY id DESC LIMIT 1",
                [task.item],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()?;
        let attempts = match &wanted {
            Some((_, a, tag)) if *tag == task.content_tag => a + 1,
            _ => 1,
        };
        let state = if !retryable || attempts >= policy.max_attempts {
            FileState::Failed
        } else {
            FileState::Pending
        };
        let next = (state == FileState::Pending).then(|| now + policy.delay(attempts));
        let error: String = error.chars().take(1000).collect();
        match wanted {
            Some((id, _, _)) => {
                tx.execute(
                    "UPDATE drive_files SET content_tag = ?2, size = ?3, checksum = ?4, state = ?5,
                         attempts = ?6, next_attempt_at = ?7, last_error = ?8,
                         partial_path = ?9, partial_bytes = ?10
                     WHERE id = ?1",
                    params![
                        id,
                        task.content_tag,
                        task.size,
                        task.checksum,
                        state,
                        attempts,
                        next,
                        error,
                        partial.map(|p| p.0),
                        partial.map(|p| p.1)
                    ],
                )?;
            }
            None => {
                tx.execute(
                    "INSERT INTO drive_files (item_id, account_id, content_tag, size, checksum,
                         state, attempts, next_attempt_at, last_error, partial_path, partial_bytes,
                         created_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
                    params![
                        task.item,
                        account,
                        task.content_tag,
                        task.size,
                        task.checksum,
                        state,
                        attempts,
                        next,
                        error,
                        partial.map(|p| p.0),
                        partial.map(|p| p.1),
                        now
                    ],
                )?;
            }
        }
        tx.commit()?;
        Ok(state)
    }

    /// A content on the NAS whose file iCloud now names with another tag
    /// but the same size and checksum (the same bytes, for example an item
    /// put back from Recently Deleted) is taken as the current one: nothing
    /// to download. Returns how many.
    pub fn keep_same_drive_contents(&mut self, account: AccountId) -> Result<usize> {
        Ok(self.conn().execute(
            "UPDATE drive_files SET content_tag = (SELECT i.content_tag FROM drive_items i
                                                   WHERE i.id = drive_files.item_id)
             WHERE account_id = ?1 AND superseded_at IS NULL
               AND state IN ('verified', 'downloaded') AND checksum IS NOT NULL
               AND EXISTS (SELECT 1 FROM drive_items i WHERE i.id = drive_files.item_id
                           AND i.content_tag IS NOT drive_files.content_tag
                           AND i.checksum = drive_files.checksum AND i.size = drive_files.size)",
            [account],
        )?)
    }

    /// Files given up on (`failed`) or waiting out their backoff are wanted
    /// now, for a manual retry. Returns how many.
    pub fn retry_failed_drive_files(&mut self, account: AccountId) -> Result<usize> {
        Ok(self.conn().execute(
            "UPDATE drive_files SET state = 'pending', attempts = 0, next_attempt_at = NULL
             WHERE account_id = ?1 AND superseded_at IS NULL
               AND (state = 'failed' OR (state = 'pending' AND next_attempt_at IS NOT NULL))",
            [account],
        )?)
    }

    /// Earlier contents past their keeping time: (file, path).
    pub fn drive_versions_due(
        &mut self,
        account: AccountId,
        now: i64,
    ) -> Result<Vec<(DriveFileId, Option<String>)>> {
        Ok(self
            .conn()
            .prepare_cached(
                "SELECT id, local_path FROM drive_files WHERE account_id = ?1
                   AND superseded_at IS NOT NULL AND purge_after <= ?2",
            )?
            .query_map(params![account, now], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<rusqlite::Result<_>>()?)
    }

    /// Forgets contents whose files are gone.
    pub fn drop_drive_files(&mut self, files: &[DriveFileId]) -> Result<()> {
        let tx = self.tx()?;
        for f in files {
            tx.prepare_cached("DELETE FROM drive_files WHERE id = ?1")?
                .execute([f])?;
        }
        tx.commit()?;
        Ok(())
    }

    /// A failure of the backup of files, named by the file (shown only to
    /// those who see the account's files).
    #[allow(clippy::too_many_arguments)]
    pub fn record_sync_failure_named(
        &mut self,
        run: Option<SyncRunId>,
        account: AccountId,
        stage: &str,
        name: &str,
        error: &str,
        retryable: bool,
        now: i64,
    ) -> Result<()> {
        let error: String = error.chars().take(1000).collect();
        // One open failure per file: the latest.
        self.conn().execute(
            "UPDATE sync_failures SET resolved_at = ?4
             WHERE account_id = ?1 AND stage = ?2 AND record_name = ?3 AND resolved_at IS NULL
               AND file_id IS NULL",
            params![account, stage, name, now],
        )?;
        self.conn().execute(
            "INSERT INTO sync_failures (run_id, account_id, record_name, stage, error, retryable,
                                        created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![run, account, name, stage, error, retryable, now],
        )?;
        Ok(())
    }

    /// Marks the failures of a named file as resolved (it downloaded).
    pub fn resolve_sync_failures_named(
        &mut self,
        account: AccountId,
        stage: &str,
        name: &str,
        now: i64,
    ) -> Result<()> {
        self.conn().execute(
            "UPDATE sync_failures SET resolved_at = ?4
             WHERE account_id = ?1 AND stage = ?2 AND record_name = ?3 AND resolved_at IS NULL",
            params![account, stage, name, now],
        )?;
        Ok(())
    }

    /// The account's files settings as the engine leaves them after a run:
    /// whether the drive could be read (`unavailable` for Advanced Data
    /// Protection), when it was read, and when the first complete listing
    /// was taken in.
    pub fn record_files_synced(
        &mut self,
        account: AccountId,
        state: Option<&str>,
        first_complete: bool,
        now: i64,
    ) -> Result<()> {
        self.conn().execute(
            "UPDATE accounts SET files_state = ?2,
                 files_synced_at = CASE WHEN ?2 IS NULL THEN ?4 ELSE files_synced_at END,
                 files_first_sync_at = CASE WHEN ?3 AND files_first_sync_at IS NULL THEN ?4
                                            ELSE files_first_sync_at END
             WHERE id = ?1",
            params![account, state, first_complete, now],
        )?;
        Ok(())
    }
}

impl Reader<'_> {
    /// An account's files settings.
    pub fn files_config(&self, account: AccountId) -> Result<Option<FilesConfig>> {
        self.snapshot(|c| {
            Ok(c.prepare_cached(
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
        })
    }

    /// The zones of an account's drive.
    pub fn drive_zones(&self, account: AccountId) -> Result<Vec<DriveZone>> {
        self.snapshot(|c| {
            Ok(c.prepare_cached(&format!(
                "SELECT {ZONE_COLUMNS} FROM drive_zones WHERE account_id = ?1 ORDER BY id"
            ))?
            .query_map([account], zone_from_row)?
            .collect::<rusqlite::Result<_>>()?)
        })
    }

    /// The container's `changes/database` token of an account.
    pub fn drive_database_token(
        &self,
        account: AccountId,
        database: CkDatabase,
    ) -> Result<Option<String>> {
        self.snapshot(|c| {
            Ok(c.prepare_cached(
                "SELECT token FROM drive_database_tokens WHERE account_id = ?1 AND ck_database = ?2",
            )?
            .query_row(params![account, database], |r| r.get(0))
            .optional()?
            .flatten())
        })
    }

    /// Every item of an account's drive, for the engine's layout.
    pub fn drive_tree(&self, account: AccountId) -> Result<Vec<DriveTreeRow>> {
        self.snapshot(|c| {
            let mut stmt = c.prepare_cached(
                "SELECT i.id, i.zone_id, z.zone_name, z.app_name, i.doc, i.parent_doc, i.kind,
                        i.name, i.extension, i.size, i.local_path, i.area, i.icloud_state,
                        i.in_tree, i.selected, i.announced, i.first_seen_at, i.checksum,
                        i.content_tag, i.birth_ms, i.trash_dir, i.icloud_inherited,
                        i.left_icloud_at
                 FROM drive_items i JOIN drive_zones z ON z.id = i.zone_id
                 WHERE i.account_id = ?1 ORDER BY i.first_seen_at, i.id",
            )?;
            Ok(stmt
                .query_map([account], |r| {
                    let kind: String = r.get(6)?;
                    Ok(DriveTreeRow {
                        id: r.get(0)?,
                        zone: r.get(1)?,
                        zone_name: r.get(2)?,
                        app_name: r.get(3)?,
                        doc: r.get(4)?,
                        parent_doc: r.get(5)?,
                        kind: parse_word(&kind, DriveKind::parse)?,
                        name: r.get(7)?,
                        extension: r.get(8)?,
                        size: r.get(9)?,
                        local_path: r.get(10)?,
                        area: Area::from_code(r.get(11)?),
                        icloud_state: IcloudState::from_code(r.get(12)?),
                        in_tree: r.get(13)?,
                        selected: r.get(14)?,
                        announced: r.get(15)?,
                        first_seen_at: r.get(16)?,
                        checksum: r.get(17)?,
                        content_tag: r.get(18)?,
                        birth_ms: r.get(19)?,
                        trash_dir: r.get(20)?,
                        icloud_inherited: r.get(21)?,
                        left_icloud_at: r.get(22)?,
                    })
                })?
                .collect::<rusqlite::Result<_>>()?)
        })
    }

    /// The files of an account to download now: in the tree, chosen, in the
    /// vault and in iCloud, whose content on the NAS is missing or older,
    /// and not waiting for a retry or given up.
    pub fn drive_download_queue(
        &self,
        account: AccountId,
        now: i64,
        limit: usize,
    ) -> Result<Vec<DriveDownloadTask>> {
        self.snapshot(|c| {
            let mut stmt = c.prepare_cached(
                "SELECT i.id, i.zone_id, z.zone_name, z.ck_database, i.doc, i.name, i.extension,
                        i.content_tag, i.size, i.checksum, i.mtime_ms, i.local_path,
                        h.id, h.local_path, w.partial_path, w.partial_bytes, w.attempts,
                        w.content_tag, i.thumb_checksum
                 FROM drive_items i
                 JOIN drive_zones z ON z.id = i.zone_id
                 LEFT JOIN drive_files h ON h.id = (
                     SELECT f.id FROM drive_files f WHERE f.item_id = i.id
                       AND f.superseded_at IS NULL AND f.state IN ('verified', 'downloaded')
                     ORDER BY f.id DESC LIMIT 1)
                 LEFT JOIN drive_files w ON w.id = (
                     SELECT f.id FROM drive_files f WHERE f.item_id = i.id
                       AND f.superseded_at IS NULL AND f.state NOT IN ('verified', 'downloaded')
                     ORDER BY f.id DESC LIMIT 1)
                 WHERE i.account_id = ?1 AND i.kind = 'file' AND i.in_tree = 1 AND i.selected = 1
                   AND i.area = 0 AND i.icloud_state = 0 AND i.local_path IS NOT NULL
                   AND i.size IS NOT NULL
                   AND (h.id IS NULL OR h.content_tag IS NOT i.content_tag)
                   AND (w.id IS NULL OR w.content_tag IS NOT i.content_tag
                        OR (w.state = 'pending' AND coalesce(w.next_attempt_at, 0) <= ?2))
                 ORDER BY i.id LIMIT ?3",
            )?;
            Ok(stmt
                .query_map(
                    params![
                        account,
                        now,
                        i64::try_from(limit.max(1)).unwrap_or(i64::MAX)
                    ],
                    |r| {
                        let db: String = r.get(3)?;
                        let tag: Option<String> = r.get(7)?;
                        let wtag: Option<String> = r.get(17)?;
                        let partial = match (
                            r.get::<_, Option<String>>(14)?,
                            r.get::<_, Option<i64>>(15)?,
                        ) {
                            (Some(p), Some(b)) if wtag == tag => Some((p, b)),
                            _ => None,
                        };
                        let current = match (
                            r.get::<_, Option<DriveFileId>>(12)?,
                            r.get::<_, Option<String>>(13)?,
                        ) {
                            (Some(id), Some(p)) => Some((id, p)),
                            _ => None,
                        };
                        let name: String = r.get(5)?;
                        let ext: Option<String> = r.get(6)?;
                        Ok(DriveDownloadTask {
                            item: r.get(0)?,
                            zone: r.get(1)?,
                            zone_name: r.get(2)?,
                            database: parse_word(&db, CkDatabase::parse)?,
                            doc: r.get(4)?,
                            name: display_name(&name, ext.as_deref()),
                            content_tag: tag.clone(),
                            size: r.get(8)?,
                            checksum: r.get(9)?,
                            mtime_ms: r.get(10)?,
                            local_path: r.get(11)?,
                            current,
                            partial,
                            attempts: if wtag == tag {
                                r.get::<_, Option<i64>>(16)?.unwrap_or(0)
                            } else {
                                0
                            },
                            thumb_checksum: r.get(18)?,
                        })
                    },
                )?
                .collect::<rusqlite::Result<_>>()?)
        })
    }

    /// Paths of an account's files folder the catalog knows (items and kept
    /// contents), for sweeping what a killed run left.
    pub fn drive_known_paths(&self, account: AccountId) -> Result<Vec<String>> {
        self.snapshot(|c| {
            let mut out: Vec<String> = c
                .prepare_cached(
                    "SELECT local_path FROM drive_items WHERE account_id = ?1 AND local_path IS NOT NULL
                     UNION SELECT local_path FROM drive_files WHERE account_id = ?1
                       AND local_path IS NOT NULL
                     UNION SELECT partial_path FROM drive_files WHERE account_id = ?1
                       AND partial_path IS NOT NULL",
                )?
                .query_map([account], |r| r.get(0))?
                .collect::<rusqlite::Result<_>>()?;
            out.sort();
            Ok(out)
        })
    }
}
