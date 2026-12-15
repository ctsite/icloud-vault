//! Files of assets: what iCloud has, what was downloaded, and the website's
//! derivatives.
//!
//! Download bookkeeping is built for a pipeline that can crash at any
//! point. A downloader claims files with a lease; while writing it may
//! checkpoint a partial file so a restart resumes with a Range request;
//! success records the local path, size, SHA-256 and whether iCloud's
//! checksum matched; failure schedules a retry with backoff, and after the
//! last one the file waits for a manual retry. After a restart,
//! [`Writer::recover_after_restart`](crate::Writer::recover_after_restart)
//! puts claimed files back in the queue, keeping their partial data.
//!
//! An asset is announced (`asset.added`) when every wanted backup file of
//! it and of its master is written: in the same transaction as the last
//! one.

use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::db::Writer;
use crate::error::{Error, Result};
use crate::events;
use crate::ids::{AccountId, AssetId, DerivativeId, FileId, LibraryId, SyncRunId};
use crate::ingest::{ApplyStats, Ctx, RemoteFile};
use crate::model::{
    Area, CheckProblem, CkDatabase, DerivativeSource, DerivativeState, Destination, FileKind,
    FileState, LibraryKind, MediaKind, Purpose, RetryPolicy, parse_word,
};
use crate::time::Day;

/// A shared album's files (its renditions too) are downloaded only while
/// the account syncs its shared albums and has its account folder, the
/// album has a folder and is shared with the account now; the older
/// kind's, only while the links of its last listing work (they cannot be
/// looked up one by one). `?2` is the time now.
const SHARED_READY: &str = "(f.library_id NOT IN (SELECT id FROM libraries
                               WHERE kind IN ('shared_collection', 'shared_stream'))
     OR EXISTS (SELECT 1 FROM accounts acc JOIN shared_albums s ON s.library_id = f.library_id
                     JOIN libraries sl ON sl.id = s.library_id
                WHERE acc.id = f.account_id AND acc.shared_albums = 1
                  AND acc.base_dir IS NOT NULL AND s.folder IS NOT NULL
                  AND s.unshared_at IS NULL
                  AND (sl.kind <> 'shared_stream' OR s.urls_until > ?2)))";

#[derive(Debug, Clone, Copy)]
pub(crate) enum Owner {
    Asset(i64),
    Master(i64),
}

impl Owner {
    fn column(self) -> &'static str {
        match self {
            Self::Asset(_) => "asset_id",
            Self::Master(_) => "master_id",
        }
    }

    fn id(self) -> i64 {
        match self {
            Self::Asset(id) | Self::Master(id) => id,
        }
    }
}

/// Brings an owner's file rows in line with what iCloud now lists.
///
/// A file whose remote identity (fingerprint, checksum or size) changed is
/// queued again; its old local path stays recorded so the engine can
/// replace it. A file that is no longer listed keeps its row: if it was
/// never downloaded it becomes `removed`, otherwise it only gets
/// `remote_removed_at`.
pub(crate) fn sync_files(
    conn: &Connection,
    ctx: &Ctx<'_>,
    owner: Owner,
    files: &[RemoteFile],
) -> Result<()> {
    let col = owner.column();
    let existing: Vec<(
        i64,
        String,
        Option<String>,
        Option<String>,
        Option<i64>,
        String,
        Option<String>,
    )> = conn
        .prepare_cached(&format!(
            "SELECT id, kind, fingerprint, checksum, remote_size, state, local_path
             FROM asset_files WHERE {col} = ?1"
        ))?
        .query_map([owner.id()], |r| {
            Ok((
                r.get(0)?,
                r.get(1)?,
                r.get(2)?,
                r.get(3)?,
                r.get(4)?,
                r.get(5)?,
                r.get(6)?,
            ))
        })?
        .collect::<rusqlite::Result<_>>()?;
    for f in files {
        let wanted_state = if f.wanted {
            FileState::Pending
        } else {
            FileState::Skipped
        };
        match existing.iter().find(|e| e.1 == f.kind.as_str()) {
            None => {
                conn.prepare_cached(&format!(
                    "INSERT INTO asset_files (account_id, library_id, {col}, kind, destination, uti,
                         width, height, remote_size, fingerprint, checksum, state, created_at,
                         updated_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?13)"
                ))?
                .execute(params![
                    ctx.account,
                    ctx.library,
                    owner.id(),
                    f.kind,
                    f.destination,
                    f.uti,
                    f.width,
                    f.height,
                    f.size,
                    f.fingerprint,
                    f.checksum,
                    wanted_state,
                    ctx.now
                ])?;
            }
            Some((id, _, fingerprint, checksum, size, state, _)) => {
                let differs = |new: &Option<String>, old: &Option<String>| {
                    new.is_some() && old.is_some() && new != old
                };
                let remote_changed = differs(&f.fingerprint, fingerprint)
                    || differs(&f.checksum, checksum)
                    || (f.size.is_some() && size.is_some() && f.size != *size);
                let state = FileState::parse(state)?;
                let new_state = if remote_changed {
                    wanted_state
                } else {
                    match (state, f.wanted) {
                        (FileState::Skipped | FileState::Removed, true) => FileState::Pending,
                        (FileState::Pending | FileState::Failed | FileState::Removed, false) => {
                            FileState::Skipped
                        }
                        (s, _) => s,
                    }
                };
                conn.prepare_cached(
                    "UPDATE asset_files SET destination = ?2, uti = ?3, width = ?4, height = ?5,
                         remote_size = ?6, fingerprint = coalesce(?7, fingerprint),
                         checksum = coalesce(?8, checksum), state = ?9, remote_removed_at = NULL,
                         attempts = CASE WHEN ?10 THEN 0 ELSE attempts END,
                         next_attempt_at = CASE WHEN ?10 THEN NULL ELSE next_attempt_at END,
                         partial_path = CASE WHEN ?10 THEN NULL ELSE partial_path END,
                         partial_bytes = CASE WHEN ?10 THEN NULL ELSE partial_bytes END,
                         checksum_ok = CASE WHEN ?10 THEN NULL ELSE checksum_ok END,
                         remote_changed_at = CASE WHEN ?10 THEN ?11 ELSE remote_changed_at END,
                         updated_at = ?11
                     WHERE id = ?1",
                )?
                .execute(params![
                    id,
                    f.destination,
                    f.uti,
                    f.width,
                    f.height,
                    f.size,
                    f.fingerprint,
                    f.checksum,
                    new_state,
                    remote_changed,
                    ctx.now
                ])?;
            }
        }
    }
    for (id, kind, _, _, _, state, local) in &existing {
        if files.iter().any(|f| f.kind.as_str() == kind) {
            continue;
        }
        let downloaded = local.is_some() && matches!(state.as_str(), "downloaded" | "verified");
        conn.prepare_cached(
            "UPDATE asset_files SET remote_removed_at = coalesce(remote_removed_at, ?2),
                 state = CASE WHEN ?3 THEN state ELSE 'removed' END,
                 lease_until = NULL, updated_at = ?2
             WHERE id = ?1",
        )?
        .execute(params![id, ctx.now, downloaded])?;
    }
    Ok(())
}

/// Files of an owner that can no longer be downloaded (the record is gone).
pub(crate) fn drop_pending(conn: &Connection, owner: Owner, now: i64) -> Result<()> {
    conn.prepare_cached(&format!(
        "UPDATE asset_files SET state = 'removed', lease_until = NULL,
             remote_removed_at = coalesce(remote_removed_at, ?2), updated_at = ?2
         WHERE {} = ?1 AND state IN ('pending', 'downloading', 'failed')",
        owner.column()
    ))?
    .execute(params![owner.id(), now])?;
    Ok(())
}

/// The summary carried by asset events.
pub(crate) fn asset_summary(conn: &Connection, asset: AssetId) -> Result<Value> {
    let row = conn
        .prepare_cached(
            "SELECT a.account_id, a.library_id, a.record_name, a.media_kind, a.flags, a.taken_at,
                    a.tz_offset, a.sort_key, a.favorite, a.hidden, a.title, m.filename, m.id,
                    a.icloud_state
             FROM assets a
             LEFT JOIN masters m ON m.library_id = a.library_id AND m.record_name = a.master_record
             WHERE a.id = ?1",
        )?
        .query_row([asset], |r| {
            Ok((
                r.get::<_, AccountId>(0)?,
                r.get::<_, LibraryId>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, i64>(3)?,
                r.get::<_, i64>(4)?,
                r.get::<_, Option<i64>>(5)?,
                r.get::<_, Option<i64>>(6)?,
                r.get::<_, i64>(7)?,
                r.get::<_, bool>(8)?,
                r.get::<_, bool>(9)?,
                r.get::<_, Option<String>>(10)?,
                r.get::<_, Option<String>>(11)?,
                r.get::<_, Option<i64>>(12)?,
                r.get::<_, i64>(13)?,
            ))
        })
        .optional()?
        .ok_or(Error::NotFound("asset"))?;
    let files: Vec<Value> = conn
        .prepare_cached(
            "SELECT kind, local_path, local_size, hex(sha256), state FROM asset_files
             WHERE (asset_id = ?1 OR master_id = ?2) AND destination = 'backup'
               AND local_path IS NOT NULL ORDER BY kind",
        )?
        .query_map(params![asset, row.12], |r| {
            Ok(json!({
                "kind": r.get::<_, String>(0)?,
                "path": r.get::<_, String>(1)?,
                "size": r.get::<_, Option<i64>>(2)?,
                "sha256": r.get::<_, Option<String>>(3)?.map(|h| h.to_lowercase()),
                "state": r.get::<_, String>(4)?,
            }))
        })?
        .collect::<rusqlite::Result<_>>()?;
    let media = match MediaKind::from_code(row.3) {
        MediaKind::Photo => "photo",
        MediaKind::Video => "video",
        MediaKind::Unknown => "unknown",
    };
    Ok(json!({
        "asset": asset,
        "account": row.0,
        "library": row.1,
        "record_name": row.2,
        "media_kind": media,
        "flags": row.4,
        "taken_at": row.5,
        "tz_offset": row.6,
        "local_date": Day::of_local_ms(row.7).to_string(),
        "favorite": row.8,
        "hidden": row.9,
        "title": row.10,
        "filename": row.11,
        "icloud_state": match crate::model::IcloudState::from_code(row.13) {
            crate::model::IcloudState::Present => "present",
            crate::model::IcloudState::RecentlyDeleted => "recently_deleted",
            crate::model::IcloudState::Gone => "gone",
        },
        "files": files,
    }))
}

/// Sends `asset.added` if the asset is in the library (or hidden), not
/// announced yet, its master is known, and none of its wanted backup files
/// is still missing.
pub(crate) fn announce_if_complete(
    conn: &Connection,
    ctx: &mut Ctx<'_>,
    asset: AssetId,
) -> Result<bool> {
    let row: Option<(i64, bool, Option<i64>, Option<String>, LibraryId)> = conn
        .prepare_cached(
            "SELECT area, hidden, announced_at, master_record, library_id FROM assets WHERE id = ?1",
        )?
        .query_row([asset], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)))
        .optional()?;
    let Some((area, hidden, announced, master_record, library)) = row else {
        return Ok(false);
    };
    let area = Area::from_code(area);
    if announced.is_some() || !matches!(area, Area::Library | Area::Hidden) {
        return Ok(false);
    }
    let master: Option<i64> = match &master_record {
        None => None,
        Some(name) => {
            let id: Option<i64> = conn
                .prepare_cached(
                    "SELECT id FROM masters WHERE library_id = ?1 AND record_name = ?2",
                )?
                .query_row(params![library, name], |r| r.get(0))
                .optional()?;
            if id.is_none() {
                return Ok(false);
            }
            id
        }
    };
    let missing: i64 = conn
        .prepare_cached(
            "SELECT count(*) FROM asset_files
             WHERE (asset_id = ?1 OR master_id = ?2) AND destination = 'backup'
               AND remote_removed_at IS NULL
               AND state NOT IN ('downloaded', 'verified', 'skipped', 'removed')",
        )?
        .query_row(params![asset, master], |r| r.get(0))?;
    if missing > 0 {
        return Ok(false);
    }
    conn.prepare_cached("UPDATE assets SET announced_at = ?2 WHERE id = ?1")?
        .execute(params![asset, ctx.now])?;
    crate::ingest::emit_asset_event(conn, ctx, events::ASSET_ADDED, asset, area, hidden)?;
    Ok(true)
}

/// A file to download, with what the engine needs to find a fresh URL
/// (the owner's record) and to place it (the asset's date and file name).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DownloadTask {
    pub file: FileId,
    pub account: AccountId,
    pub library: LibraryId,
    pub database: CkDatabase,
    pub zone_name: String,
    /// `CPLAsset` or `CPLMaster`.
    pub record_type: &'static str,
    pub record_name: String,
    pub kind: FileKind,
    pub destination: Destination,
    pub uti: Option<String>,
    pub expected_size: Option<i64>,
    pub fingerprint: Option<String>,
    pub checksum: Option<String>,
    /// 1 for the first try.
    pub attempt: i64,
    /// A partial file left by an earlier try, and its length.
    pub partial: Option<(String, i64)>,
    /// Where an earlier version of this file was written.
    pub previous_path: Option<String>,
    /// An asset of the file (for masters, the first one), for the layout.
    pub asset: Option<AssetId>,
    /// That asset's record name.
    pub asset_record: Option<String>,
    pub local_ms: Option<i64>,
    pub filename: Option<String>,
    /// That asset's kind.
    pub media_kind: MediaKind,
    /// That asset is a Live Photo.
    pub live: bool,
    /// The name of an album that asset is in (the first by name), for
    /// layouts that sort by album.
    pub album: Option<String>,
    /// What the file's library is (a shared album's files are placed in
    /// its folder, without the account's layout and filters).
    pub library_kind: LibraryKind,
    /// For a shared album: its folder in the shared-albums folder.
    pub shared_folder: Option<String>,
}

/// One file of an asset, for planning its media work.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MediaFile {
    pub file: FileId,
    pub kind: FileKind,
    /// On the asset (an edited version) rather than its master.
    pub on_asset: bool,
    pub destination: Destination,
    pub uti: Option<String>,
    pub width: Option<i64>,
    pub height: Option<i64>,
    pub size: Option<i64>,
    pub state: FileState,
    /// Relative to the destination root, once written.
    pub local_path: Option<String>,
}

/// What the media planning needs to know about an asset.
#[derive(Debug, Clone, PartialEq)]
pub struct MediaInputs {
    pub asset: AssetId,
    pub account: AccountId,
    pub media_kind: MediaKind,
    pub flags: crate::model::MediaFlags,
    pub edited: bool,
    pub filename: Option<String>,
    pub area: Area,
    pub has_exif: bool,
    pub files: Vec<MediaFile>,
}

/// A written file, for checking it again or moving it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalFile {
    pub file: FileId,
    pub account: AccountId,
    pub destination: Destination,
    pub kind: FileKind,
    /// Relative to the destination root.
    pub local_path: String,
    pub size: Option<i64>,
    pub sha256: Option<Vec<u8>>,
    pub checksum: Option<String>,
    pub state: FileState,
    /// For layouts: as in [`DownloadTask`].
    pub asset: Option<AssetId>,
    pub asset_record: Option<String>,
    /// The record the file belongs to (its master's, or its asset's).
    pub owner_record: Option<String>,
    /// Owned by a master (an original or Apple's rendition) rather than
    /// an asset (an edited version).
    pub of_master: bool,
    pub local_ms: Option<i64>,
    pub filename: Option<String>,
    pub uti: Option<String>,
    pub media_kind: MediaKind,
    pub live: bool,
    pub album: Option<String>,
}

/// A written file to check again: what checking it needs, and what tells
/// whether it changed while it was checked (see [`Writer::record_check`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckFile {
    pub file: FileId,
    pub account: AccountId,
    pub destination: Destination,
    /// Relative to the destination root.
    pub local_path: String,
    pub size: Option<i64>,
    pub sha256: Option<Vec<u8>>,
    pub state: FileState,
    /// When it was last written.
    pub downloaded_at: Option<i64>,
    /// What an earlier check found wrong with it, until it is confirmed
    /// again or written anew.
    pub problem: Option<CheckProblem>,
    /// iCloud's version of the file changed since this copy was written
    /// (see [`outdated`]): the copy is older than iCloud's, so finding it
    /// as written confirms nothing.
    pub outdated: bool,
}

/// What became of the verdict of a check (see [`Writer::record_check`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CheckRecorded {
    /// The file matched: it is confirmed now.
    Confirmed,
    /// The file did not match: it is queued for download again.
    Queued,
    /// The file did not match and its item is no longer in iCloud (or its
    /// shared album is no longer shared with the account): it cannot be
    /// downloaded again, so it keeps its state, with the problem noted.
    Unrecoverable,
    /// Nothing was recorded: the file changed since it was read (written
    /// again, moved, removed, its state changed, iCloud has a new version),
    /// or it matched but cannot be confirmed: not written and without a
    /// problem, skipped while its item is in iCloud, or a copy older than
    /// iCloud's version.
    Changed,
}

/// A finished download.
#[derive(Debug, Clone)]
pub struct Downloaded<'a> {
    /// Relative to the destination root.
    pub local_path: &'a str,
    pub size: i64,
    pub sha256: &'a [u8],
    /// Whether iCloud's checksum matched; `None` when it could not be
    /// checked.
    pub checksum_ok: Option<bool>,
    /// Size, file signature and (where known) checksum were checked.
    pub verified: bool,
}

/// Counts of a download queue.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DownloadCounts {
    pub pending: i64,
    pub downloading: i64,
    pub downloaded: i64,
    pub verified: i64,
    pub failed: i64,
    pub skipped: i64,
    pub removed: i64,
    /// Bytes of the files still to download (as far as known).
    pub pending_bytes: i64,
    pub done_bytes: i64,
}

/// A derivative to record.
#[derive(Debug, Clone)]
pub struct DerivativeInput<'a> {
    pub purpose: Purpose,
    pub source: DerivativeSource,
    /// For an Apple rendition: its file.
    pub file: Option<FileId>,
    /// Under the cache root.
    pub path: Option<&'a str>,
    pub format: Option<&'a str>,
    pub width: Option<i64>,
    pub height: Option<i64>,
    pub size: Option<i64>,
    pub content_hash: Option<&'a str>,
    pub state: DerivativeState,
    pub error: Option<&'a str>,
}

/// Metadata read from a file.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Exif {
    pub file: Option<FileId>,
    pub camera_make: Option<String>,
    pub camera_model: Option<String>,
    pub lens: Option<String>,
    pub focal_length: Option<f64>,
    pub focal_length_35mm: Option<f64>,
    pub f_number: Option<f64>,
    pub exposure_time: Option<f64>,
    pub iso: Option<i64>,
    pub taken_at: Option<i64>,
    pub tz_offset: Option<i64>,
    pub latitude: Option<f64>,
    pub longitude: Option<f64>,
    pub altitude: Option<f64>,
    pub width: Option<i64>,
    pub height: Option<i64>,
    pub duration_ms: Option<i64>,
    pub video_codec: Option<String>,
    pub frame_rate: Option<f64>,
    /// Everything else, as JSON.
    pub extra: Option<Value>,
}

fn file_ctx<'s>(
    conn: &Connection,
    file: FileId,
    run: Option<SyncRunId>,
    now: i64,
    stats: &'s mut ApplyStats,
) -> Result<(Ctx<'s>, Owner)> {
    let (account, library, asset, master): (AccountId, LibraryId, Option<i64>, Option<i64>) = conn
        .prepare_cached(
            "SELECT account_id, library_id, asset_id, master_id FROM asset_files WHERE id = ?1",
        )?
        .query_row([file], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
        .optional()?
        .ok_or(Error::NotFound("file"))?;
    let owner = match (asset, master) {
        (Some(a), _) => Owner::Asset(a),
        (None, Some(m)) => Owner::Master(m),
        (None, None) => return Err(Error::NotFound("file")),
    };
    Ok((
        Ctx {
            library,
            account,
            run,
            extract_version: 0,
            enumeration: None,
            now,
            stats,
            fts: Default::default(),
            announce: Default::default(),
            retake: Default::default(),
            people: Default::default(),
        },
        owner,
    ))
}

/// What planning makes of a file's state: written, still coming, or
/// neither.
fn state_class(state: FileState) -> u8 {
    match state {
        FileState::Downloaded | FileState::Verified => 0,
        FileState::Pending | FileState::Downloading => 1,
        FileState::Failed | FileState::Skipped | FileState::Removed => 2,
    }
}

/// The assets a file belongs to, by the file's id.
fn file_assets(conn: &Connection, file: FileId) -> Result<Vec<AssetId>> {
    let row: Option<(Option<i64>, Option<i64>, LibraryId)> = conn
        .prepare_cached("SELECT asset_id, master_id, library_id FROM asset_files WHERE id = ?1")?
        .query_row([file], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .optional()?;
    match row {
        Some((Some(a), _, library)) => owner_assets(conn, Owner::Asset(a), library),
        Some((None, Some(m), library)) => owner_assets(conn, Owner::Master(m), library),
        _ => Ok(Vec::new()),
    }
}

/// The assets a file belongs to.
fn owner_assets(conn: &Connection, owner: Owner, library: LibraryId) -> Result<Vec<AssetId>> {
    match owner {
        Owner::Asset(a) => Ok(vec![AssetId::new(a)]),
        Owner::Master(m) => Ok(conn
            .prepare_cached(
                "SELECT a.id FROM assets a
                 JOIN masters m ON m.library_id = a.library_id AND m.record_name = a.master_record
                 WHERE m.id = ?1 AND a.library_id = ?2 ORDER BY a.id",
            )?
            .query_map(params![m, library], |r| r.get(0))?
            .collect::<rusqlite::Result<_>>()?),
    }
}

/// What a layout needs to know about an asset.
struct LayoutInfo {
    record: Option<String>,
    local_ms: Option<i64>,
    media_kind: MediaKind,
    live: bool,
    album: Option<String>,
}

/// What a layout needs to know about an asset: its record name, local
/// capture time, kind and first album.
fn layout_info(conn: &Connection, asset: AssetId) -> Result<LayoutInfo> {
    let row: Option<(String, i64, i64, i64, i64)> = conn
        .prepare_cached(
            "SELECT record_name, sort_key, media_kind, library_id, flags FROM assets WHERE id = ?1",
        )?
        .query_row([asset], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
        })
        .optional()?;
    let Some((record, local, kind, library, flags)) = row else {
        return Ok(LayoutInfo {
            record: None,
            local_ms: None,
            media_kind: MediaKind::Unknown,
            live: false,
            album: None,
        });
    };
    let album: Option<String> = conn
        .prepare_cached(
            "SELECT b.name FROM album_members m
             JOIN albums b ON b.library_id = m.library_id AND b.record_name = m.album_record
             WHERE m.library_id = ?1 AND m.asset_record = ?2 AND b.name IS NOT NULL
               AND b.internal = 0
             ORDER BY b.name, b.id LIMIT 1",
        )?
        .query_row(params![library, record], |r| r.get(0))
        .optional()?;
    Ok(LayoutInfo {
        record: Some(record),
        local_ms: Some(local),
        media_kind: MediaKind::from_code(kind),
        live: crate::model::MediaFlags(flags).contains(crate::model::MediaFlags::LIVE_PHOTO),
        album,
    })
}

/// The columns [`local_file_from_row`] reads, with the joins they need.
const LOCAL_FILE_COLUMNS: &str =
    "SELECT f.id, f.account_id, f.destination, f.kind, f.local_path, f.local_size,
            f.sha256, f.checksum, f.state, f.uti,
            coalesce(f.asset_id, (SELECT min(x.id) FROM assets x
                                  WHERE x.library_id = f.library_id
                                    AND x.master_record = m.record_name)),
            coalesce(m.filename, am.filename),
            coalesce(a.record_name, m.record_name), f.master_id IS NOT NULL
     FROM asset_files f
     LEFT JOIN masters m ON m.id = f.master_id
     LEFT JOIN assets a ON a.id = f.asset_id
     LEFT JOIN masters am ON am.library_id = a.library_id
                         AND am.record_name = a.master_record";

fn local_file_from_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<LocalFile> {
    let dest: String = r.get(2)?;
    let kind: String = r.get(3)?;
    let state: String = r.get(8)?;
    Ok(LocalFile {
        file: r.get(0)?,
        account: r.get(1)?,
        destination: parse_word(&dest, Destination::parse)?,
        kind: parse_word(&kind, FileKind::parse)?,
        local_path: r.get(4)?,
        size: r.get(5)?,
        sha256: r.get(6)?,
        checksum: r.get(7)?,
        state: parse_word(&state, FileState::parse)?,
        uti: r.get(9)?,
        asset: r.get(10)?,
        asset_record: None,
        owner_record: r.get(12)?,
        of_master: r.get(13)?,
        local_ms: None,
        filename: r.get(11)?,
        media_kind: MediaKind::Unknown,
        live: false,
        album: None,
    })
}

/// Completes rows of [`local_file_from_row`] with their asset's layout
/// facts.
fn with_layout_info(conn: &Connection, mut rows: Vec<LocalFile>) -> Result<Vec<LocalFile>> {
    for f in &mut rows {
        if let Some(asset) = f.asset {
            let info = layout_info(conn, asset)?;
            f.asset_record = info.record;
            f.local_ms = info.local_ms;
            f.media_kind = info.media_kind;
            f.live = info.live;
            f.album = info.album;
        }
    }
    Ok(rows)
}

/// The columns [`check_file_from_row`] reads, of the file row `t`.
pub(crate) fn check_file_columns(t: &str) -> String {
    format!(
        "{t}.id, {t}.account_id, {t}.destination, {t}.local_path, {t}.local_size, {t}.sha256,
         {t}.state, {t}.downloaded_at, {t}.check_problem, {}",
        outdated(t)
    )
}

/// Whether the copy on the disk of the file row `t` is older than iCloud's
/// version of the file: a sync saw that version change since the copy was
/// written. The copy waits to be replaced by the newer version, or, once
/// that is no longer in iCloud, is all the vault has of a file it lost; a
/// check that finds it as written does not confirm it.
pub(crate) fn outdated(t: &str) -> String {
    format!(
        "({t}.remote_changed_at IS NOT NULL
          AND ({t}.downloaded_at IS NULL OR {t}.remote_changed_at >= {t}.downloaded_at))"
    )
}

pub(crate) fn check_file_from_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<CheckFile> {
    let dest: String = r.get(2)?;
    let state: String = r.get(6)?;
    Ok(CheckFile {
        file: r.get(0)?,
        account: r.get(1)?,
        destination: parse_word(&dest, Destination::parse)?,
        local_path: r.get(3)?,
        size: r.get(4)?,
        sha256: r.get(5)?,
        state: parse_word(&state, FileState::parse)?,
        downloaded_at: r.get(7)?,
        problem: r.get(8)?,
        outdated: r.get(9)?,
    })
}

/// The row of a [`CheckFile`] as it was read: `?1` its id, `?2` to `?6`
/// what [`same_file_params`] gives.
const SAME_FILE: &str = "id = ?1 AND local_path IS ?2 AND local_size IS ?3 AND sha256 IS ?4
     AND state = ?5 AND downloaded_at IS ?6";

fn same_file_params(f: &CheckFile) -> [&dyn rusqlite::ToSql; 6] {
    [
        &f.file,
        &f.local_path,
        &f.size,
        &f.sha256,
        &f.state,
        &f.downloaded_at,
    ]
}

/// Records that a written file no longer matches: queued for download
/// again when its item is still in iCloud (`in_icloud`), otherwise left in
/// its state with the error noted. Either way it is no longer confirmed,
/// and the problem is kept (found when it was first found, until the file
/// is confirmed or written again).
fn record_mismatch(
    conn: &Connection,
    file: FileId,
    in_icloud: bool,
    problem: CheckProblem,
    now: i64,
) -> Result<usize> {
    let error = problem.error();
    Ok(if in_icloud {
        conn.prepare_cached(
            "UPDATE asset_files SET state = 'pending', attempts = 0, next_attempt_at = NULL,
                 last_error = ?3, verified_at = NULL, check_problem = ?4,
                 check_failed_at = coalesce(check_failed_at, ?2), updated_at = ?2
             WHERE id = ?1",
        )?
        .execute(params![file, now, error, problem])?
    } else {
        conn.prepare_cached(
            "UPDATE asset_files SET last_error = ?3, verified_at = NULL, check_problem = ?4,
                 check_failed_at = coalesce(check_failed_at, ?2), updated_at = ?2
             WHERE id = ?1",
        )?
        .execute(params![
            file,
            now,
            format!("{error}; no longer in iCloud"),
            problem
        ])?
    })
}

/// Whether the item of a file can still be downloaded from iCloud:
/// the file and its item are still in iCloud (Recently Deleted counts). A
/// shared album no longer shared with the account has its items marked
/// gone, so they are not.
/// `t` names the file's row (`asset_files` or its alias).
pub(crate) fn in_icloud(t: &str) -> String {
    format!(
        "({t}.remote_removed_at IS NULL
            AND coalesce((SELECT icloud_state FROM assets WHERE id = {t}.asset_id),
                         (SELECT icloud_state FROM masters WHERE id = {t}.master_id),
                         0) < 2)"
    )
}

/// [`in_icloud`] of the file that `condition` (on `asset_files`) picks.
fn in_icloud_query(condition: &str) -> String {
    format!(
        "SELECT {} FROM asset_files WHERE {condition}",
        in_icloud("asset_files")
    )
}

impl Writer<'_> {
    /// Claims up to `limit` files of an account that are due, for
    /// `lease_ms`. Website renditions come first, so the album fills
    /// quickly; then the backup files, oldest rows first.
    pub fn claim_downloads(
        &mut self,
        account: AccountId,
        limit: usize,
        lease_ms: i64,
        now: i64,
    ) -> Result<Vec<DownloadTask>> {
        self.claim_downloads_dated(account, limit, lease_ms, now, false)
    }

    /// [`Writer::claim_downloads`]; with `hold_undated`, the backup files
    /// of a master no asset uses yet are left for later: where they go
    /// depends on the asset's date, and a listing under way may still
    /// bring it.
    pub fn claim_downloads_dated(
        &mut self,
        account: AccountId,
        limit: usize,
        lease_ms: i64,
        now: i64,
        hold_undated: bool,
    ) -> Result<Vec<DownloadTask>> {
        let tx = self.tx()?;
        let ids: Vec<FileId> = if hold_undated {
            // The renditions first, then (only when they run out) the
            // backup files whose place is known.
            let mut ids: Vec<FileId> = tx
                .prepare_cached(&format!(
                    "SELECT f.id FROM asset_files f
                     WHERE f.account_id = ?1 AND f.destination = 'cache'
                       AND ((f.state = 'pending' AND coalesce(f.next_attempt_at, 0) <= ?2)
                         OR (f.state = 'downloading' AND f.lease_until <= ?2))
                       AND {SHARED_READY}
                     ORDER BY f.id LIMIT ?3"
                ))?
                .query_map(params![account, now, crate::audit::limit(limit)], |r| {
                    r.get(0)
                })?
                .collect::<rusqlite::Result<_>>()?;
            if ids.len() < limit {
                let rest = limit - ids.len();
                let more: Vec<FileId> = tx
                    .prepare_cached(&format!(
                        "SELECT f.id FROM asset_files f
                         WHERE f.account_id = ?1 AND f.destination IN ('backup', 'shared_albums')
                           AND ((f.state = 'pending' AND coalesce(f.next_attempt_at, 0) <= ?2)
                             OR (f.state = 'downloading' AND f.lease_until <= ?2))
                           AND {SHARED_READY}
                           AND (f.asset_id IS NOT NULL
                                OR EXISTS (SELECT 1 FROM masters m
                                           JOIN assets x ON x.library_id = m.library_id
                                                        AND x.master_record = m.record_name
                                           WHERE m.id = f.master_id))
                         ORDER BY f.id LIMIT ?3"
                    ))?
                    .query_map(params![account, now, crate::audit::limit(rest)], |r| {
                        r.get(0)
                    })?
                    .collect::<rusqlite::Result<_>>()?;
                ids.extend(more);
            }
            ids
        } else {
            tx.prepare_cached(&format!(
                "SELECT f.id FROM asset_files f
                 WHERE f.account_id = ?1
                   AND ((f.state = 'pending' AND coalesce(f.next_attempt_at, 0) <= ?2)
                     OR (f.state = 'downloading' AND f.lease_until <= ?2))
                   AND {SHARED_READY}
                 ORDER BY f.destination = 'cache' DESC, f.id LIMIT ?3"
            ))?
            .query_map(params![account, now, crate::audit::limit(limit)], |r| {
                r.get(0)
            })?
            .collect::<rusqlite::Result<_>>()?
        };
        let mut tasks = Vec::with_capacity(ids.len());
        for id in ids {
            tx.prepare_cached(
                "UPDATE asset_files SET state = 'downloading', lease_until = ?2, updated_at = ?3
                 WHERE id = ?1",
            )?
            .execute(params![id, now + lease_ms, now])?;
            let task = tx
                .prepare_cached(
                    "SELECT f.id, f.account_id, f.library_id, l.ck_database, l.zone_name,
                            f.asset_id, f.master_id, f.kind, f.destination, f.uti, f.remote_size,
                            f.fingerprint, f.checksum, f.attempts, f.partial_path, f.partial_bytes,
                            f.local_path,
                            coalesce(a.record_name, m.record_name),
                            coalesce(a.id, (SELECT min(x.id) FROM assets x
                                            WHERE x.library_id = f.library_id
                                              AND x.master_record = m.record_name)),
                            coalesce(m.filename, am.filename), l.kind,
                            (SELECT s.folder FROM shared_albums s WHERE s.library_id = l.id)
                     FROM asset_files f
                     JOIN libraries l ON l.id = f.library_id
                     LEFT JOIN assets a ON a.id = f.asset_id
                     LEFT JOIN masters m ON m.id = f.master_id
                     LEFT JOIN masters am ON am.library_id = a.library_id
                                         AND am.record_name = a.master_record
                     WHERE f.id = ?1",
                )?
                .query_row([id], |r| {
                    let db: String = r.get(3)?;
                    let kind: String = r.get(7)?;
                    let dest: String = r.get(8)?;
                    let partial_path: Option<String> = r.get(14)?;
                    let partial_bytes: Option<i64> = r.get(15)?;
                    let is_asset = r.get::<_, Option<i64>>(5)?.is_some();
                    Ok(DownloadTask {
                        file: r.get(0)?,
                        account: r.get(1)?,
                        library: r.get(2)?,
                        database: parse_word(&db, CkDatabase::parse)?,
                        zone_name: r.get(4)?,
                        record_type: if is_asset { "CPLAsset" } else { "CPLMaster" },
                        kind: parse_word(&kind, FileKind::parse)?,
                        destination: parse_word(&dest, Destination::parse)?,
                        uti: r.get(9)?,
                        expected_size: r.get(10)?,
                        fingerprint: r.get(11)?,
                        checksum: r.get(12)?,
                        attempt: r.get::<_, i64>(13)? + 1,
                        partial: partial_path.zip(partial_bytes),
                        previous_path: r.get(16)?,
                        record_name: r.get(17)?,
                        asset: r.get(18)?,
                        asset_record: None,
                        local_ms: None,
                        filename: r.get(19)?,
                        media_kind: MediaKind::Unknown,
                        live: false,
                        album: None,
                        library_kind: parse_word(&r.get::<_, String>(20)?, LibraryKind::parse)?,
                        shared_folder: r.get(21)?,
                    })
                })?;
            tasks.push(task);
        }
        for t in &mut tasks {
            if let Some(asset) = t.asset {
                let info = layout_info(&tx, asset)?;
                t.asset_record = info.record;
                t.local_ms = info.local_ms;
                t.media_kind = info.media_kind;
                t.live = info.live;
                t.album = info.album;
            }
        }
        tx.commit()?;
        Ok(tasks)
    }

    /// Remembers how much of a file is written, so a restart can resume.
    pub fn checkpoint_download(
        &mut self,
        file: FileId,
        partial_path: &str,
        bytes: i64,
        lease_until: i64,
        now: i64,
    ) -> Result<()> {
        let tx = self.tx()?;
        tx.prepare_cached(
            "UPDATE asset_files SET partial_path = ?2, partial_bytes = ?3, lease_until = ?4,
                 updated_at = ?5 WHERE id = ?1",
        )?
        .execute(params![file, partial_path, bytes, lease_until, now])?;
        tx.commit()?;
        Ok(())
    }

    /// Records a written file. If that completes an asset, `asset.added` is
    /// written in the same transaction; the announced assets are returned.
    pub fn complete_download(
        &mut self,
        file: FileId,
        done: &Downloaded<'_>,
        run: Option<SyncRunId>,
        now: i64,
    ) -> Result<Vec<AssetId>> {
        let tx = self.tx()?;
        let mut stats = ApplyStats::default();
        let (mut ctx, owner) = file_ctx(&tx, file, run, now, &mut stats)?;
        let state = if done.verified {
            FileState::Verified
        } else {
            FileState::Downloaded
        };
        tx.prepare_cached(
            "UPDATE asset_files SET state = ?2, local_path = ?3, local_size = ?4, sha256 = ?5,
                 checksum_ok = ?6, downloaded_at = ?7,
                 verified_at = CASE WHEN ?2 = 'verified' THEN ?7 END,
                 partial_path = NULL, partial_bytes = NULL, lease_until = NULL,
                 next_attempt_at = NULL, last_error = NULL, check_problem = NULL,
                 check_failed_at = NULL, updated_at = ?7
             WHERE id = ?1",
        )?
        .execute(params![
            file,
            state,
            done.local_path,
            done.size,
            done.sha256,
            done.checksum_ok,
            now
        ])?;
        tx.prepare_cached(
            "UPDATE sync_failures SET resolved_at = ?2 WHERE file_id = ?1 AND resolved_at IS NULL",
        )?
        .execute(params![file, now])?;
        let mut announced = Vec::new();
        for asset in owner_assets(&tx, owner, ctx.library)? {
            // A new file: its media work is due again.
            tx.prepare_cached("UPDATE assets SET media_planned_at = NULL WHERE id = ?1")?
                .execute([asset])?;
            if announce_if_complete(&tx, &mut ctx, asset)? {
                announced.push(asset);
            }
        }
        tx.commit()?;
        Ok(announced)
    }

    /// Records a failed try. A retryable failure is tried again after the
    /// policy's backoff until it runs out; then (or at once, when not
    /// retryable) the file is `failed` until [`Writer::retry_failed_downloads`].
    /// Returns the file's new state.
    pub fn fail_download(
        &mut self,
        file: FileId,
        error: &str,
        retryable: bool,
        retry: &RetryPolicy,
        run: Option<SyncRunId>,
        now: i64,
    ) -> Result<FileState> {
        let tx = self.tx()?;
        let (account, attempts, record): (AccountId, i64, Option<String>) = tx
            .prepare_cached(
                "SELECT f.account_id, f.attempts + 1, coalesce(a.record_name, m.record_name)
                 FROM asset_files f LEFT JOIN assets a ON a.id = f.asset_id
                 LEFT JOIN masters m ON m.id = f.master_id WHERE f.id = ?1",
            )?
            .query_row([file], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .optional()?
            .ok_or(Error::NotFound("file"))?;
        let (state, next) = if retryable && attempts < retry.max_attempts {
            (FileState::Pending, Some(now + retry.delay(attempts)))
        } else {
            (FileState::Failed, None)
        };
        let error: String = error.chars().take(1000).collect();
        tx.prepare_cached(
            "UPDATE asset_files SET state = ?2, attempts = ?3, next_attempt_at = ?4,
                 last_error = ?5, lease_until = NULL, updated_at = ?6 WHERE id = ?1",
        )?
        .execute(params![file, state, attempts, next, error, now])?;
        tx.prepare_cached(
            "INSERT INTO sync_failures (run_id, account_id, file_id, record_name, stage, error,
                                        retryable, created_at)
             VALUES (?1, ?2, ?3, ?4, 'download', ?5, ?6, ?7)",
        )?
        .execute(params![run, account, file, record, error, retryable, now])?;
        tx.commit()?;
        Ok(state)
    }

    /// Queues an account's failed files again (all, or the given ones).
    pub fn retry_failed_downloads(
        &mut self,
        account: AccountId,
        files: Option<&[FileId]>,
        now: i64,
    ) -> Result<usize> {
        let tx = self.tx()?;
        let n = match files {
            None => tx.execute(
                "UPDATE asset_files SET state = 'pending', attempts = 0, next_attempt_at = NULL,
                     updated_at = ?2 WHERE account_id = ?1 AND state = 'failed'",
                params![account, now],
            )?,
            Some(ids) => {
                let mut n = 0;
                for id in ids {
                    n += tx.execute(
                        "UPDATE asset_files SET state = 'pending', attempts = 0,
                             next_attempt_at = NULL, updated_at = ?3
                         WHERE account_id = ?1 AND id = ?2 AND state = 'failed'",
                        params![account, id, now],
                    )?;
                }
                n
            }
        };
        tx.commit()?;
        Ok(n)
    }

    /// Gives a claimed file back without counting a failed try: the
    /// download was stopped (cancelled, throttled, its URL expired, the
    /// session needs checking). A partial file stays recorded. It is due
    /// again at `due_at` (now when `None`).
    pub fn release_download(&mut self, file: FileId, due_at: Option<i64>, now: i64) -> Result<()> {
        let tx = self.tx()?;
        tx.prepare_cached(
            "UPDATE asset_files SET state = 'pending', lease_until = NULL, next_attempt_at = ?2,
                 updated_at = ?3 WHERE id = ?1 AND state = 'downloading'",
        )?
        .execute(params![file, due_at, now])?;
        tx.commit()?;
        Ok(())
    }

    /// Whether another file row of the account already uses `path` under
    /// the same root. Compared without regard to ASCII case, as the
    /// folders are often shared to case-insensitive clients.
    pub fn path_in_use(
        &mut self,
        account: AccountId,
        destination: Destination,
        path: &str,
        except: FileId,
    ) -> Result<bool> {
        Ok(self
            .conn()
            .prepare_cached(
                "SELECT 1 FROM asset_files WHERE account_id = ?1 AND destination = ?2
                 AND local_path = ?3 COLLATE NOCASE AND id <> ?4 LIMIT 1",
            )?
            .query_row(params![account, destination, path, except], |_| Ok(()))
            .optional()?
            .is_some())
    }

    /// Written files of an account (or of all accounts), in id order after
    /// `after`, for moving them.
    pub fn local_files(
        &mut self,
        account: Option<AccountId>,
        destination: Option<Destination>,
        after: Option<FileId>,
        limit: usize,
    ) -> Result<Vec<LocalFile>> {
        let conn = self.conn();
        let rows: Vec<LocalFile> = conn
            .prepare_cached(&format!(
                "{LOCAL_FILE_COLUMNS}
                     WHERE f.local_path IS NOT NULL AND (?1 IS NULL OR f.account_id = ?1)
                       AND (?2 IS NULL OR f.destination = ?2) AND f.id > ?3
                     ORDER BY f.id LIMIT ?4"
            ))?
            .query_map(
                params![
                    account,
                    destination,
                    after.map_or(0, FileId::get),
                    crate::audit::limit(limit)
                ],
                local_file_from_row,
            )?
            .collect::<rusqlite::Result<_>>()?;
        with_layout_info(conn, rows)
    }

    /// The backup files of masters of an account whose path contains one
    /// of `marks` (see the engine's layouts: where files without a date
    /// went), in id order after `after`.
    pub fn local_master_files_marked(
        &mut self,
        account: AccountId,
        marks: &[String],
        after: Option<FileId>,
        limit: usize,
    ) -> Result<Vec<LocalFile>> {
        let conn = self.conn();
        let (first, second) = (marks.first(), marks.get(1));
        if first.is_none() {
            return Ok(Vec::new());
        }
        let rows: Vec<LocalFile> = conn
            .prepare_cached(&format!(
                "{LOCAL_FILE_COLUMNS}
                 WHERE f.local_path IS NOT NULL AND f.account_id = ?1
                   AND f.destination = 'backup' AND f.master_id IS NOT NULL AND f.id > ?2
                   AND (instr(f.local_path, ?3) > 0
                        OR (?4 IS NOT NULL AND instr(f.local_path, ?4) > 0))
                 ORDER BY f.id LIMIT ?5"
            ))?
            .query_map(
                params![
                    account,
                    after.map_or(0, FileId::get),
                    first,
                    second,
                    crate::audit::limit(limit)
                ],
                local_file_from_row,
            )?
            .collect::<rusqlite::Result<_>>()?;
        with_layout_info(conn, rows)
    }

    /// Assets of an account whose media work is due (never planned, or a
    /// file of theirs was written since), in id order after `after`.
    pub fn assets_due_for_media(
        &mut self,
        account: AccountId,
        after: Option<AssetId>,
        limit: usize,
    ) -> Result<Vec<AssetId>> {
        Ok(self
            .conn()
            .prepare_cached(
                "SELECT id FROM assets WHERE account_id = ?1 AND media_planned_at IS NULL
                 AND id > ?2 ORDER BY id LIMIT ?3",
            )?
            .query_map(
                params![
                    account,
                    after.map_or(0, AssetId::get),
                    crate::audit::limit(limit)
                ],
                |r| r.get(0),
            )?
            .collect::<rusqlite::Result<_>>()?)
    }

    /// [`Writer::assets_due_for_media`], only those with a file written
    /// (planning beside a sync: what has nothing written yet gets nothing
    /// from it, and a file that lands makes its item due anyway).
    pub fn assets_with_files_due_for_media(
        &mut self,
        account: AccountId,
        after: Option<AssetId>,
        limit: usize,
    ) -> Result<Vec<AssetId>> {
        Ok(self
            .conn()
            .prepare_cached(
                "SELECT a.id FROM assets a WHERE a.account_id = ?1 AND a.media_planned_at IS NULL
                 AND a.id > ?2
                 AND (EXISTS (SELECT 1 FROM asset_files f
                              WHERE f.asset_id = a.id AND f.state IN ('downloaded', 'verified'))
                      OR EXISTS (SELECT 1 FROM masters m
                                 JOIN asset_files f ON f.master_id = m.id
                                 WHERE m.library_id = a.library_id
                                   AND m.record_name = a.master_record
                                   AND f.state IN ('downloaded', 'verified')))
                 ORDER BY a.id LIMIT ?3",
            )?
            .query_map(
                params![
                    account,
                    after.map_or(0, AssetId::get),
                    crate::audit::limit(limit)
                ],
                |r| r.get(0),
            )?
            .collect::<rusqlite::Result<_>>()?)
    }

    /// An asset's kind and files, for planning its media work.
    pub fn media_inputs(&mut self, asset: AssetId) -> Result<Option<MediaInputs>> {
        let conn = self.conn();
        let row: Option<(AccountId, i64, i64, bool, i64, Option<String>, Option<i64>, bool)> = conn
            .prepare_cached(
                "SELECT a.account_id, a.media_kind, a.flags, a.edited, a.area, m.filename, m.id,
                        EXISTS (SELECT 1 FROM asset_exif e WHERE e.asset_id = a.id)
                 FROM assets a
                 LEFT JOIN masters m ON m.library_id = a.library_id AND m.record_name = a.master_record
                 WHERE a.id = ?1",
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
                ))
            })
            .optional()?;
        let Some((account, kind, flags, edited, area, filename, master, has_exif)) = row else {
            return Ok(None);
        };
        let files = conn
            .prepare_cached(
                "SELECT id, kind, asset_id IS NOT NULL, destination, uti, width, height,
                        coalesce(local_size, remote_size), state, local_path
                 FROM asset_files WHERE asset_id = ?1 OR master_id = ?2 ORDER BY id",
            )?
            .query_map(params![asset, master], |r| {
                let kind: String = r.get(1)?;
                let dest: String = r.get(3)?;
                let state: String = r.get(8)?;
                Ok(MediaFile {
                    file: r.get(0)?,
                    kind: parse_word(&kind, FileKind::parse)?,
                    on_asset: r.get(2)?,
                    destination: parse_word(&dest, Destination::parse)?,
                    uti: r.get(4)?,
                    width: r.get(5)?,
                    height: r.get(6)?,
                    size: r.get(7)?,
                    state: parse_word(&state, FileState::parse)?,
                    local_path: r.get(9)?,
                })
            })?
            .collect::<rusqlite::Result<_>>()?;
        Ok(Some(MediaInputs {
            asset,
            account,
            media_kind: MediaKind::from_code(kind),
            flags: crate::model::MediaFlags(flags),
            edited,
            filename,
            area: Area::from_code(area),
            has_exif,
            files,
        }))
    }

    /// Records that an asset's media work was planned.
    pub fn mark_media_planned(&mut self, asset: AssetId, now: i64) -> Result<()> {
        let tx = self.tx()?;
        tx.prepare_cached("UPDATE assets SET media_planned_at = ?2 WHERE id = ?1")?
            .execute(params![asset, now])?;
        tx.commit()?;
        Ok(())
    }

    /// Records that an asset's media work was planned from `read`, its
    /// files as [`Writer::media_inputs`] gave them: unless one of them was
    /// written since, stopped coming (failed, skipped, removed) or came
    /// anew (planning ran beside a sync), in which case it stays due and
    /// is planned again. Returns whether it was marked.
    pub fn mark_media_planned_as_read(
        &mut self,
        asset: AssetId,
        read: &[MediaFile],
        now: i64,
    ) -> Result<bool> {
        let tx = self.tx()?;
        let mut current: Vec<(FileId, u8)> = tx
            .prepare_cached(
                "SELECT f.id, f.state FROM asset_files f
                 WHERE f.asset_id = ?1
                    OR f.master_id = (SELECT m.id FROM assets a
                                      JOIN masters m ON m.library_id = a.library_id
                                                    AND m.record_name = a.master_record
                                      WHERE a.id = ?1)",
            )?
            .query_map([asset], |r| {
                let state: String = r.get(1)?;
                Ok((
                    r.get(0)?,
                    state_class(parse_word(&state, FileState::parse)?),
                ))
            })?
            .collect::<rusqlite::Result<_>>()?;
        let mut seen: Vec<(FileId, u8)> = read
            .iter()
            .map(|f| (f.file, state_class(f.state)))
            .collect();
        current.sort_unstable();
        seen.sort_unstable();
        if current != seen {
            return Ok(false);
        }
        let n = tx
            .prepare_cached("UPDATE assets SET media_planned_at = ?2 WHERE id = ?1")?
            .execute(params![asset, now])?;
        tx.commit()?;
        Ok(n > 0)
    }

    /// The path of an asset's derivative for a purpose and source.
    pub fn derivative_path(
        &mut self,
        asset: AssetId,
        purpose: Purpose,
        source: DerivativeSource,
    ) -> Result<Option<String>> {
        Ok(self
            .conn()
            .prepare_cached(
                "SELECT path FROM derivatives WHERE asset_id = ?1 AND purpose = ?2 AND source = ?3",
            )?
            .query_row(params![asset, purpose, source], |r| r.get(0))
            .optional()?
            .flatten())
    }

    /// Forgets a derivative of an asset (one made here that a rendition of
    /// Apple's now replaces). Returns its path under the cache root, if it
    /// had one, for the caller to delete.
    pub fn remove_derivative(
        &mut self,
        asset: AssetId,
        purpose: Purpose,
        source: DerivativeSource,
    ) -> Result<Option<String>> {
        Ok(self
            .conn()
            .prepare_cached(
                "DELETE FROM derivatives WHERE asset_id = ?1 AND purpose = ?2 AND source = ?3
                 RETURNING path",
            )?
            .query_row(params![asset, purpose, source], |r| r.get(0))
            .optional()?
            .flatten())
    }

    /// Leaves a claimed file undownloaded because the account's filter
    /// excludes its item; a later change of the filter queues it again
    /// ([`Writer::set_kind_wanted`]).
    pub fn skip_download(&mut self, file: FileId, now: i64) -> Result<()> {
        let tx = self.tx()?;
        tx.prepare_cached(
            "UPDATE asset_files SET state = 'skipped', lease_until = NULL, updated_at = ?2
             WHERE id = ?1 AND state IN ('pending', 'downloading')",
        )?
        .execute(params![file, now])?;
        tx.commit()?;
        Ok(())
    }

    /// The partial file recorded for a file of `account` that is still
    /// waiting to be downloaded, if any.
    pub fn partial_of(&mut self, account: AccountId, file: FileId) -> Result<Option<String>> {
        Ok(self
            .conn()
            .prepare_cached(
                "SELECT partial_path FROM asset_files WHERE id = ?1 AND account_id = ?2
                 AND state IN ('pending', 'downloading') AND partial_path IS NOT NULL",
            )?
            .query_row(params![file, account], |r| r.get(0))
            .optional()?)
    }

    /// The account a file belongs to, if the file exists.
    pub fn file_account(&mut self, file: FileId) -> Result<Option<AccountId>> {
        Ok(self
            .conn()
            .prepare_cached("SELECT account_id FROM asset_files WHERE id = ?1")?
            .query_row([file], |r| r.get(0))
            .optional()?)
    }

    /// The local capture time of the `n`-th most recent item of an account
    /// in the library (the start of a "most recent N" filter); `None` when
    /// it has fewer.
    pub fn recent_cutoff(&mut self, account: AccountId, n: u64) -> Result<Option<i64>> {
        let offset = i64::try_from(n.saturating_sub(1)).unwrap_or(i64::MAX);
        Ok(self
            .conn()
            .prepare_cached(concat!(
                "SELECT a.sort_key FROM assets a WHERE a.account_id = ?1 AND a.area IN (0, 1)
                   AND ",
                crate::model::in_photo_library!(),
                " ORDER BY a.sort_key DESC LIMIT 1 OFFSET ?2"
            ))?
            .query_row(params![account, offset], |r| r.get(0))
            .optional()?)
    }

    /// The names of the albums an asset is in (user albums, not deleted).
    pub fn asset_album_names(&mut self, asset: AssetId) -> Result<Vec<String>> {
        Ok(self
            .conn()
            .prepare_cached(
                "SELECT DISTINCT b.name FROM assets a
                 JOIN album_members m ON m.library_id = a.library_id AND m.asset_record = a.record_name
                 JOIN albums b ON b.library_id = m.library_id AND b.record_name = m.album_record
                 WHERE a.id = ?1 AND b.name IS NOT NULL AND b.internal = 0
                 ORDER BY b.name",
            )?
            .query_map([asset], |r| r.get(0))?
            .collect::<rusqlite::Result<_>>()?)
    }

    /// Records that a written file was moved (re-arranged) to `new_path`.
    pub fn move_local_file(&mut self, file: FileId, new_path: &str, now: i64) -> Result<()> {
        let tx = self.tx()?;
        let n = tx.execute(
            "UPDATE asset_files SET local_path = ?2, updated_at = ?3
             WHERE id = ?1 AND local_path IS NOT NULL",
            params![file, new_path, now],
        )?;
        if n == 0 {
            return Err(Error::NotFound("file"));
        }
        tx.commit()?;
        Ok(())
    }

    /// Gets a file's items ready for it to move: their queued media jobs
    /// (which name the file by its path) are dropped. Returns `false`, and
    /// changes nothing, while a media job of theirs runs: the file waits
    /// for another time.
    pub fn prepare_file_move(&mut self, file: FileId) -> Result<bool> {
        let tx = self.tx()?;
        let assets = file_assets(&tx, file)?;
        for a in &assets {
            let running: Option<i64> = tx
                .prepare_cached(
                    "SELECT 1 FROM jobs WHERE asset_id = ?1 AND kind LIKE 'media.%'
                       AND state = 'running' LIMIT 1",
                )?
                .query_row([a], |r| r.get(0))
                .optional()?;
            if running.is_some() {
                return Ok(false);
            }
        }
        for a in &assets {
            tx.prepare_cached(
                "DELETE FROM jobs WHERE asset_id = ?1 AND kind LIKE 'media.%' AND state = 'queued'",
            )?
            .execute([a])?;
        }
        tx.commit()?;
        Ok(true)
    }

    /// Records that a file moved within its folder (see
    /// [`Writer::prepare_file_move`]); its items' media work is planned
    /// again, with the new path.
    pub fn relocate_file(&mut self, file: FileId, new_path: &str, now: i64) -> Result<()> {
        let tx = self.tx()?;
        let n = tx.execute(
            "UPDATE asset_files SET local_path = ?2, updated_at = ?3
             WHERE id = ?1 AND local_path IS NOT NULL",
            params![file, new_path, now],
        )?;
        if n == 0 {
            return Err(Error::NotFound("file"));
        }
        for a in file_assets(&tx, file)? {
            tx.prepare_cached("UPDATE assets SET media_planned_at = NULL WHERE id = ?1")?
                .execute([a])?;
        }
        tx.commit()?;
        Ok(())
    }

    /// The account's options changed: want (or stop wanting) every file of
    /// a kind. Files already written are not touched; files of items iCloud
    /// has deleted for good are not wanted again.
    pub fn set_kind_wanted(
        &mut self,
        account: AccountId,
        kind: FileKind,
        wanted: bool,
        now: i64,
    ) -> Result<usize> {
        let tx = self.tx()?;
        let n = if wanted {
            // Not for items gone from iCloud (nothing to download) or in
            // the vault's trash; Apple's larger still and smaller video only
            // where the medium ones are missing, as a sync decides.
            tx.execute(
                "UPDATE asset_files SET state = 'pending', updated_at = ?3
                 WHERE account_id = ?1 AND kind = ?2 AND state = 'skipped'
                   AND remote_removed_at IS NULL
                   AND coalesce((SELECT icloud_state FROM assets WHERE id = asset_files.asset_id),
                                (SELECT icloud_state FROM masters WHERE id = asset_files.master_id),
                                0) < 2
                   AND NOT EXISTS (SELECT 1 FROM assets a
                                   WHERE a.id = asset_files.asset_id AND a.area = 2)
                   AND NOT (asset_files.master_id IS NOT NULL
                            AND EXISTS (SELECT 1 FROM masters m JOIN assets a
                                          ON a.library_id = m.library_id
                                         AND a.master_record = m.record_name
                                        WHERE m.id = asset_files.master_id)
                            AND NOT EXISTS (SELECT 1 FROM masters m JOIN assets a
                                              ON a.library_id = m.library_id
                                             AND a.master_record = m.record_name
                                            WHERE m.id = asset_files.master_id AND a.area <> 2))
                   AND (?2 NOT IN ('large', 'video_small') OR NOT EXISTS (
                        SELECT 1 FROM asset_files o
                        WHERE o.kind = CASE ?2 WHEN 'large' THEN 'medium' ELSE 'video_medium' END
                          AND (o.asset_id = asset_files.asset_id
                               OR o.master_id = asset_files.master_id)))",
                params![account, kind, now],
            )?
        } else {
            tx.execute(
                "UPDATE asset_files SET state = 'skipped', lease_until = NULL, updated_at = ?3
                 WHERE account_id = ?1 AND kind = ?2 AND state IN ('pending', 'failed')",
                params![account, kind, now],
            )?
        };
        tx.commit()?;
        Ok(n)
    }

    /// Records a later check of a written file (a scrub): `problem` is
    /// what it found wrong, `None` when the file matched. A file that no
    /// longer matches is queued for download again when iCloud still has
    /// it; one of an item no longer in iCloud cannot be, so it keeps its
    /// state with the problem noted. Returns whether it was queued again.
    pub fn record_verification(
        &mut self,
        file: FileId,
        problem: Option<CheckProblem>,
        now: i64,
    ) -> Result<bool> {
        let tx = self.tx()?;
        let (n, queued) = match problem {
            None => {
                let n = tx.execute(
                    "UPDATE asset_files SET state = 'verified', verified_at = ?2, last_error = NULL,
                         check_problem = NULL, check_failed_at = NULL, updated_at = ?2
                     WHERE id = ?1 AND state IN ('downloaded', 'verified')",
                    params![file, now],
                )?;
                (n, false)
            }
            Some(problem) => {
                let in_icloud: Option<bool> = tx
                    .prepare_cached(&in_icloud_query("id = ?1"))?
                    .query_row([file], |r| r.get(0))
                    .optional()?;
                match in_icloud {
                    None => (0, false),
                    Some(in_icloud) => (
                        record_mismatch(&tx, file, in_icloud, problem, now)?,
                        in_icloud,
                    ),
                }
            }
        };
        if n == 0 {
            return Err(Error::NotFound("file"));
        }
        tx.commit()?;
        Ok(queued)
    }

    /// Records the verdict of a check of a written file, read as `f`
    /// before the check, unless the file changed since: written again,
    /// moved, removed, or in another state. Then the verdict is about a
    /// file that is no longer there, and nothing is recorded. `problem` is
    /// what the check found wrong, `None` when the file matched.
    ///
    /// Otherwise the rules of [`Writer::record_verification`] apply: a
    /// match confirms a written file (downloaded or verified) now; a
    /// mismatch queues the file for download again when its item is still
    /// in iCloud, or notes the problem when it is not. A match also
    /// confirms a file with a problem from an earlier check that is no
    /// longer counted as written (queued again, failed, or its item left
    /// iCloud before it came again, which leaves it removed, or skipped
    /// when the item is deleted there): it was put back as it was, so it is
    /// written and confirmed again, and no longer downloaded. One skipped
    /// while its item is in iCloud is left to the account's filters. Nor
    /// when iCloud's version of the file changed since the copy was written
    /// ([`CheckFile::outdated`]): the newer version is what is downloaded
    /// (or lost), and the older copy does not stand in for it; nothing is
    /// recorded.
    pub fn record_check(
        &mut self,
        f: &CheckFile,
        problem: Option<CheckProblem>,
        now: i64,
    ) -> Result<CheckRecorded> {
        let tx = self.tx()?;
        let same = same_file_params(f);
        let outcome = match problem {
            None => {
                let mut args: Vec<&dyn rusqlite::ToSql> = same.to_vec();
                args.push(&now);
                let n = tx
                    .prepare_cached(&format!(
                        "UPDATE asset_files SET state = 'verified', verified_at = ?7,
                             last_error = NULL, check_problem = NULL, check_failed_at = NULL,
                             attempts = CASE WHEN state IN ('downloaded', 'verified')
                                             THEN attempts ELSE 0 END,
                             next_attempt_at = NULL, lease_until = NULL, partial_path = NULL,
                             partial_bytes = NULL, updated_at = ?7
                         WHERE {SAME_FILE}
                           AND (state IN ('downloaded', 'verified')
                                OR (check_problem IS NOT NULL
                                    AND (state IN ('pending', 'failed', 'removed')
                                         OR (state = 'skipped' AND NOT {}))
                                    AND NOT {}))",
                        in_icloud("asset_files"),
                        outdated("asset_files")
                    ))?
                    .execute(args.as_slice())?;
                if n == 0 {
                    CheckRecorded::Changed
                } else {
                    if !matches!(f.state, FileState::Downloaded | FileState::Verified) {
                        // A file that was queued again leaves the failures
                        // it collected on the way.
                        tx.prepare_cached(
                            "UPDATE sync_failures SET resolved_at = ?2
                             WHERE file_id = ?1 AND resolved_at IS NULL",
                        )?
                        .execute(params![f.file, now])?;
                    }
                    CheckRecorded::Confirmed
                }
            }
            Some(problem) => {
                let in_icloud: Option<bool> = tx
                    .prepare_cached(&in_icloud_query(SAME_FILE))?
                    .query_row(same.as_slice(), |r| r.get(0))
                    .optional()?;
                match in_icloud {
                    None => CheckRecorded::Changed,
                    Some(in_icloud) => {
                        record_mismatch(&tx, f.file, in_icloud, problem, now)?;
                        if in_icloud {
                            CheckRecorded::Queued
                        } else {
                            CheckRecorded::Unrecoverable
                        }
                    }
                }
            }
        };
        tx.commit()?;
        Ok(outcome)
    }

    /// Plans the media work of items again whose renditions were asked for
    /// and are missing, when nothing was ever tried for them (no job of
    /// theirs in any state): an item whose work failed or waits for a tool
    /// is left as it is. Returns how many are due again.
    pub fn replan_media_if_untried(&mut self, assets: &[AssetId], now: i64) -> Result<usize> {
        let tx = self.tx()?;
        let mut n = 0;
        for a in assets {
            n += tx
                .prepare_cached(
                    "UPDATE assets SET media_planned_at = NULL, updated_at = ?2
                     WHERE id = ?1 AND media_planned_at IS NOT NULL
                       AND NOT EXISTS (SELECT 1 FROM jobs WHERE asset_id = ?1)",
                )?
                .execute(params![a, now])?;
        }
        tx.commit()?;
        Ok(n)
    }

    /// Records (or replaces) a derivative of an asset.
    pub fn put_derivative(
        &mut self,
        asset: AssetId,
        d: &DerivativeInput<'_>,
        now: i64,
    ) -> Result<DerivativeId> {
        let tx = self.tx()?;
        let id: DerivativeId = tx
            .query_row(
                "INSERT INTO derivatives (asset_id, account_id, purpose, source, file_id, path,
                     format, width, height, size, content_hash, state, error, created_at,
                     updated_at)
                 SELECT ?1, account_id, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?13
                 FROM assets WHERE id = ?1
                 ON CONFLICT (asset_id, purpose, source) DO UPDATE SET file_id = excluded.file_id,
                     path = excluded.path, format = excluded.format, width = excluded.width,
                     height = excluded.height, size = excluded.size,
                     content_hash = excluded.content_hash, state = excluded.state,
                     error = excluded.error, updated_at = excluded.updated_at
                 RETURNING id",
                params![
                    asset,
                    d.purpose,
                    d.source,
                    d.file,
                    d.path,
                    d.format,
                    d.width,
                    d.height,
                    d.size,
                    d.content_hash,
                    d.state,
                    d.error,
                    now
                ],
                |r| r.get(0),
            )
            .optional()?
            .ok_or(Error::NotFound("asset"))?;
        tx.commit()?;
        Ok(id)
    }

    /// Assets of an account without a ready derivative for `purpose`, for
    /// the media queue. Oldest rows first.
    pub fn assets_missing_derivative(
        &mut self,
        account: AccountId,
        purpose: Purpose,
        after: Option<AssetId>,
        limit: usize,
    ) -> Result<Vec<AssetId>> {
        let conn = self.conn();
        let mut stmt = conn.prepare_cached(
            "SELECT a.id FROM assets a
             WHERE a.account_id = ?1 AND a.id > ?2
               AND NOT EXISTS (SELECT 1 FROM derivatives d WHERE d.asset_id = a.id
                               AND d.purpose = ?3 AND d.state = 'ready')
             ORDER BY a.id LIMIT ?4",
        )?;
        Ok(stmt
            .query_map(
                params![
                    account,
                    after.map_or(0, AssetId::get),
                    purpose,
                    crate::audit::limit(limit)
                ],
                |r| r.get(0),
            )?
            .collect::<rusqlite::Result<_>>()?)
    }

    /// Records what was read from an asset's file.
    pub fn put_exif(&mut self, asset: AssetId, e: &Exif, now: i64) -> Result<()> {
        let places = self.places.clone();
        let tx = self.tx()?;
        tx.execute(
            "INSERT INTO asset_exif (asset_id, file_id, camera_make, camera_model, lens,
                 focal_length, focal_length_35mm, f_number, exposure_time, iso, taken_at,
                 tz_offset, latitude, longitude, altitude, width, height, duration_ms,
                 video_codec, frame_rate, extra, extracted_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16,
                     ?17, ?18, ?19, ?20, ?21, ?22)
             ON CONFLICT (asset_id) DO UPDATE SET file_id = excluded.file_id,
                 camera_make = excluded.camera_make, camera_model = excluded.camera_model,
                 lens = excluded.lens, focal_length = excluded.focal_length,
                 focal_length_35mm = excluded.focal_length_35mm, f_number = excluded.f_number,
                 exposure_time = excluded.exposure_time, iso = excluded.iso,
                 taken_at = excluded.taken_at, tz_offset = excluded.tz_offset,
                 latitude = excluded.latitude, longitude = excluded.longitude,
                 altitude = excluded.altitude, width = excluded.width, height = excluded.height,
                 duration_ms = excluded.duration_ms, video_codec = excluded.video_codec,
                 frame_rate = excluded.frame_rate, extra = excluded.extra,
                 extracted_at = excluded.extracted_at",
            params![
                asset,
                e.file,
                e.camera_make,
                e.camera_model,
                e.lens,
                e.focal_length,
                e.focal_length_35mm,
                e.f_number,
                e.exposure_time,
                e.iso,
                e.taken_at,
                e.tz_offset,
                e.latitude,
                e.longitude,
                e.altitude,
                e.width,
                e.height,
                e.duration_ms,
                e.video_codec,
                e.frame_rate,
                e.extra.as_ref().map(Value::to_string),
                now
            ],
        )
        .map_err(|e| match e {
            rusqlite::Error::SqliteFailure(f, _)
                if f.code == rusqlite::ErrorCode::ConstraintViolation =>
            {
                Error::NotFound("asset")
            }
            other => Error::Sqlite(other),
        })?;
        // A shared album's item without a capture time, time zone or place
        // in its record (the older kind) takes them from its file.
        let shared: bool = tx.query_row(
            "SELECT EXISTS (SELECT 1 FROM assets a JOIN libraries l ON l.id = a.library_id
                            WHERE a.id = ?1 AND l.kind IN ('shared_collection', 'shared_stream'))",
            [asset],
            |r| r.get(0),
        )?;
        if shared {
            if let Some(t) = e.taken_at {
                tx.execute(
                    "UPDATE assets SET taken_at = ?2, tz_offset = coalesce(?3, tz_offset),
                         sort_key = ?2 + coalesce(?3, tz_offset, 0) * 1000, updated_at = ?4
                     WHERE id = ?1 AND (taken_at IS NULL OR (tz_offset IS NULL AND ?3 IS NOT NULL))",
                    params![asset, t, e.tz_offset, now],
                )?;
            }
            let placed = match (e.latitude, e.longitude) {
                (Some(lat), Some(lon)) => {
                    tx.execute(
                        "UPDATE assets SET latitude = ?2, longitude = ?3, altitude = ?4,
                             place_id = NULL, place_version = NULL, updated_at = ?5
                         WHERE id = ?1 AND latitude IS NULL",
                        params![asset, lat, lon, e.altitude, now],
                    )? > 0
                }
                _ => false,
            };
            if placed && let Some(resolver) = places {
                crate::places::name_asset(
                    &tx,
                    resolver.as_ref(),
                    asset.get(),
                    &mut std::collections::HashMap::new(),
                )?;
                crate::fts::reindex_asset(&tx, asset.get())?;
            }
        }
        tx.commit()?;
        Ok(())
    }
}

impl crate::db::Reader<'_> {
    /// Written files of an account's backup and shared-albums folders last
    /// confirmed before `verified_before` (or never), least recently
    /// confirmed first: what a sync checks again. A file a check found
    /// missing or damaged that is no longer in iCloud is left out: it is
    /// checked again on request (see
    /// [`crate::db::Reader::unrecoverable_to_check`]), so that it does not
    /// take up every sync's checks; once its item is back in iCloud, it is
    /// taken again (and queued, if still missing or damaged). Up to
    /// `max_files` files and about `max_bytes`
    /// bytes: files are taken while the sizes of those before them add up
    /// to less than `max_bytes`, so the first one always is (unless the
    /// budget is 0), however big. One query, read only as far as needed.
    pub fn stale_backup_files(
        &self,
        account: AccountId,
        verified_before: i64,
        max_files: usize,
        max_bytes: u64,
    ) -> Result<Vec<CheckFile>> {
        self.snapshot(|c| {
            let mut stmt = c.prepare_cached(&format!(
                "SELECT {} FROM asset_files
                 WHERE account_id = ?1 AND destination IN ('backup', 'shared_albums')
                   AND local_path IS NOT NULL AND state IN ('downloaded', 'verified')
                   AND (check_problem IS NULL OR {})
                   AND coalesce(verified_at, 0) < ?2
                 ORDER BY coalesce(verified_at, 0), id LIMIT ?3",
                check_file_columns("asset_files"),
                in_icloud("asset_files")
            ))?;
            let mut rows = stmt.query(params![
                account,
                verified_before,
                crate::audit::limit(max_files)
            ])?;
            let mut out = Vec::new();
            let mut bytes = 0u64;
            while bytes < max_bytes {
                let Some(row) = rows.next()? else {
                    break;
                };
                let f = check_file_from_row(row)?;
                let size = f.size.and_then(|s| u64::try_from(s).ok()).unwrap_or(0);
                bytes = bytes.saturating_add(size);
                out.push(f);
            }
            Ok(out)
        })
    }

    /// Written files of an account (or of all accounts), in id order after
    /// `after`, for checking them again.
    pub fn files_to_check(
        &self,
        account: Option<AccountId>,
        after: Option<FileId>,
        limit: usize,
    ) -> Result<Vec<CheckFile>> {
        self.snapshot(|c| {
            Ok(c.prepare_cached(&format!(
                "SELECT {} FROM asset_files
                 WHERE local_path IS NOT NULL AND (?1 IS NULL OR account_id = ?1) AND id > ?2
                 ORDER BY id LIMIT ?3",
                check_file_columns("asset_files")
            ))?
            .query_map(
                params![
                    account,
                    after.map_or(0, FileId::get),
                    crate::audit::limit(limit)
                ],
                check_file_from_row,
            )?
            .collect::<rusqlite::Result<_>>()?)
        })
    }

    /// How far an account's downloads are. For the progress display (the
    /// server checks that the caller may see the account's status).
    pub fn download_counts(&self, account: AccountId) -> Result<DownloadCounts> {
        self.snapshot(|c| {
            let mut out = DownloadCounts::default();
            let mut stmt = c.prepare_cached(
                "SELECT state, count(*), coalesce(sum(coalesce(local_size, remote_size)), 0)
                 FROM asset_files WHERE account_id = ?1 GROUP BY state",
            )?;
            let rows = stmt.query_map([account], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, i64>(1)?,
                    r.get::<_, i64>(2)?,
                ))
            })?;
            for row in rows {
                let (state, n, bytes) = row?;
                match state.as_str() {
                    "pending" => {
                        out.pending = n;
                        out.pending_bytes += bytes;
                    }
                    "downloading" => {
                        out.downloading = n;
                        out.pending_bytes += bytes;
                    }
                    "downloaded" => {
                        out.downloaded = n;
                        out.done_bytes += bytes;
                    }
                    "verified" => {
                        out.verified = n;
                        out.done_bytes += bytes;
                    }
                    "failed" => out.failed = n,
                    "skipped" => out.skipped = n,
                    "removed" => out.removed = n,
                    _ => {}
                }
            }
            Ok(out)
        })
    }
}
