//! What the sync engine writes: records from iCloud, in batches.
//!
//! The input types belong to the catalog. The engine maps what the iCloud
//! client parsed into them and passes the raw record JSON along, so the
//! catalog never depends on the Apple protocol and fields that are not
//! extracted yet are not lost.
//!
//! Writes are idempotent and keyed by the record's identity (library and
//! record name). A batch of changes and the zone's new change token are
//! applied in one transaction: after a crash the token on disk always
//! matches the changes on disk, and the engine just asks again from there.
//! Records may arrive in any order (a membership before its album, an
//! asset before its master); links are kept as record names and resolved
//! when read.

use std::collections::{BTreeSet, HashMap};

use rusqlite::{Connection, OptionalExtension, params};
use serde::Serialize;
use serde_json::{Value, json};

use crate::db::Writer;
use crate::error::{Error, Result};
use crate::events::{self, EventDraft};
use crate::files::{self, Owner};
use crate::fts;
use crate::ids::{AccountId, AssetId, LibraryId, SyncRunId};
use crate::model::{Area, Destination, FileKind, IcloudState, MediaFlags, MediaKind};
use crate::places;
use crate::sql::{fnv1a, json_strings};

/// One file iCloud has for an asset or master.
#[derive(Debug, Clone, PartialEq)]
pub struct RemoteFile {
    pub kind: FileKind,
    pub destination: Destination,
    /// Whether the account's options want it downloaded.
    pub wanted: bool,
    /// Uniform Type Identifier.
    pub uti: Option<String>,
    pub width: Option<i64>,
    pub height: Option<i64>,
    pub size: Option<i64>,
    pub fingerprint: Option<String>,
    /// iCloud's `fileChecksum`.
    pub checksum: Option<String>,
}

/// Where a photo was taken.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, serde::Deserialize)]
pub struct Location {
    pub latitude: f64,
    pub longitude: f64,
    pub altitude: Option<f64>,
}

/// A `CPLAsset`, as the engine understood it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct AssetRecord {
    pub record_name: String,
    pub change_tag: Option<String>,
    pub master_record: Option<String>,
    /// Capture time, ms since the epoch (UTC).
    pub taken_at: Option<i64>,
    pub added_at: Option<i64>,
    /// Seconds east of UTC where it was taken.
    pub tz_offset: Option<i64>,
    pub tz_name: Option<String>,
    pub favorite: bool,
    pub hidden: bool,
    /// In Recently Deleted.
    pub trashed: bool,
    pub expunged: bool,
    pub date_expunged: Option<i64>,
    pub media_kind: MediaKind,
    pub flags: MediaFlags,
    /// The size to lay out (of the version shown).
    pub width: Option<i64>,
    pub height: Option<i64>,
    pub orientation: Option<i64>,
    pub duration_ms: Option<i64>,
    pub title: Option<String>,
    pub description: Option<String>,
    pub keywords: Vec<String>,
    pub location: Option<Location>,
    pub burst_id: Option<String>,
    pub burst_flags: Option<i64>,
    pub subtype: Option<i64>,
    pub subtype_v2: Option<i64>,
    pub hdr_type: Option<i64>,
    /// How it was edited; `None` when not edited.
    pub adjustment: Option<Value>,
    /// Shared library: who added it.
    pub contributors: Vec<String>,
    /// The asset's own files: edited versions and their renditions.
    pub files: Vec<RemoteFile>,
    /// Who is in it, as iCloud's devices found and the user confirmed;
    /// empty when nobody is (or the record does not say).
    pub faces: Vec<FaceRecord>,
    /// The version of the face analysis (`facesVersion`).
    pub faces_version: Option<i64>,
    /// Which version of the picture the faces were found on: `UNADJUSTED`,
    /// or the fingerprint of an edit (as in `adjustments_fingerprint`).
    pub faces_fingerprint: Option<String>,
    /// The fingerprint of the current edit.
    pub adjustments_fingerprint: Option<String>,
    /// The record as received (JSON text). Pre-signed download URLs are
    /// better left out: they expire within minutes, work without any other
    /// credential while they last, and make up much of a record's size.
    pub raw: Option<String>,
    /// In a shared album: what the album says about the item.
    pub shared: Option<SharedItemFacts>,
}

/// What a shared album says about one of its items.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SharedItemFacts {
    /// Who added it, as Apple names them (a member's id).
    pub contributor: Option<String>,
    /// Items added together share a batch.
    pub batch: Option<String>,
    /// When the batch was made (ms since the epoch).
    pub batch_at: Option<i64>,
    /// Its place in the album.
    pub position: Option<i64>,
    pub likes: Option<i64>,
}

/// A record the catalog keeps as received without reading it (a shared
/// album's posts, settings and quota, ...).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OtherRecord {
    pub record_name: String,
    pub record_type: String,
    pub change_tag: Option<String>,
    /// JSON text, without keys and links.
    pub raw: String,
}

/// A face in a photo. Positions are fractions of the picture as shown (the
/// version the faces were found on), from its bottom-left corner; the size
/// is the side of a square, a fraction of the longer side.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct FaceRecord {
    /// The `CPLPerson` it is; `None` for a face of nobody yet.
    pub person_record: Option<String>,
    pub center_x: Option<f64>,
    pub center_y: Option<f64>,
    pub size: Option<f64>,
    /// Bits: placed by the user, the person's key face.
    pub state: Option<i64>,
    /// The `CPLPerson`s the user said it is not.
    pub rejected: Vec<String>,
    pub name_source: Option<i64>,
    pub detection_type: Option<i64>,
    /// The body around it: centre x, centre y, width, height.
    pub body: Option<[f64; 4]>,
    /// A pet's face.
    pub pet: bool,
}

/// A `CPLMaster`, as the engine understood it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct MasterRecord {
    pub record_name: String,
    pub change_tag: Option<String>,
    pub filename: Option<String>,
    pub item_type: Option<String>,
    pub width: Option<i64>,
    pub height: Option<i64>,
    pub original_orientation: Option<i64>,
    pub trashed: bool,
    pub expunged: bool,
    /// What kind of item the master holds, as the engine decided it from
    /// its type and files. An asset whose own record does not say
    /// ([`MediaKind::Unknown`]) takes it, whichever arrives first.
    pub media_kind: MediaKind,
    /// Flags the master implies (Live Photo, RAW); added to its assets'.
    pub flags: MediaFlags,
    /// The original, its alternate, the Live Photo video, Apple's
    /// renditions.
    pub files: Vec<RemoteFile>,
    /// As for [`AssetRecord::raw`].
    pub raw: Option<String>,
}

/// A `CPLAlbum`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct AlbumRecord {
    pub record_name: String,
    pub change_tag: Option<String>,
    pub name: Option<String>,
    /// `albumType` as received: 0 album, 3 folder.
    pub kind: Option<i64>,
    /// One of the hidden root folders.
    pub internal: bool,
    pub parent_record: Option<String>,
    pub position: Option<i64>,
    pub sort_ascending: Option<bool>,
    pub sort_type: Option<i64>,
    pub trashed: bool,
    pub expunged: bool,
    pub raw: Option<String>,
}

/// A `CPLContainerRelation`: an asset in an album.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct MembershipRecord {
    pub record_name: String,
    pub change_tag: Option<String>,
    pub album_record: String,
    pub asset_record: String,
    pub position: Option<i64>,
    /// The album's cover.
    pub is_key: bool,
    pub raw: Option<String>,
}

/// A `CPLPerson`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct PersonRecord {
    pub record_name: String,
    pub change_tag: Option<String>,
    pub display_name: Option<String>,
    pub full_name: Option<String>,
    pub person_type: Option<i64>,
    pub verified_type: Option<i64>,
    pub detection_type: Option<i64>,
    pub manual_sort_order: Option<i64>,
    /// The person this one was merged into.
    pub merge_target: Option<String>,
    pub raw: Option<String>,
}

/// A `CPLFaceCrop`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct FaceCropRecord {
    pub record_name: String,
    pub change_tag: Option<String>,
    pub person_record: Option<String>,
    pub crop_type: Option<i64>,
    /// A person the face was said not to be.
    pub rejected_person: Option<String>,
    pub image_size: Option<i64>,
    pub image_fingerprint: Option<String>,
    pub image_checksum: Option<String>,
    pub raw: Option<String>,
}

/// One change from iCloud.
#[derive(Debug, Clone, PartialEq)]
pub enum RecordChange {
    Asset(Box<AssetRecord>),
    Master(Box<MasterRecord>),
    Album(AlbumRecord),
    Membership(MembershipRecord),
    Person(Box<PersonRecord>),
    FaceCrop(FaceCropRecord),
    /// The library's counters (`CPLLibraryInfo`) as JSON.
    LibraryInfo(Value),
    /// Deleted for good: only the record name came back. Unknown names are
    /// ignored.
    Gone {
        record_name: String,
    },
    /// Kept as received.
    Other(Box<OtherRecord>),
}

/// A batch of changes for one library.
#[derive(Debug, Clone)]
pub struct ChangeBatch<'a> {
    pub library: LibraryId,
    pub changes: &'a [RecordChange],
    /// The zone's change token after these changes; saved in the same
    /// transaction. `None` keeps the stored one.
    pub sync_token: Option<&'a str>,
    pub run: Option<SyncRunId>,
    /// The version of the engine's record parsing. A stored row extracted
    /// by an older version is rewritten even when its change tag is the
    /// same, so parsing fixes reach existing rows.
    pub extract_version: i64,
    /// The generation from [`Writer::begin_enumeration`] while a full
    /// enumeration is running.
    pub enumeration: Option<i64>,
}

/// What a batch did.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct ApplyStats {
    pub assets_new: u64,
    pub assets_changed: u64,
    pub assets_unchanged: u64,
    /// Moved to iCloud's Recently Deleted (they stay in the vault).
    pub assets_trashed: u64,
    /// Back in iCloud's library.
    pub assets_restored: u64,
    /// No longer in iCloud (they stay in the vault).
    pub assets_gone: u64,
    /// Not taken in: no longer in iCloud when first seen.
    pub assets_skipped_gone: u64,
    pub masters: u64,
    pub albums: u64,
    pub memberships: u64,
    pub people: u64,
    pub face_crops: u64,
    pub gone_unknown: u64,
    /// Records of items the vault does not take (back), ignored.
    pub purged_skipped: u64,
    pub events: u64,
}

/// Which record types a full enumeration listed completely; rows of those
/// types it did not see are treated as deleted in iCloud.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct EnumerationCoverage {
    pub assets: bool,
    pub masters: bool,
    pub albums: bool,
    pub memberships: bool,
    pub people: bool,
}

impl EnumerationCoverage {
    pub fn all() -> Self {
        Self {
            assets: true,
            masters: true,
            albums: true,
            memberships: true,
            people: true,
        }
    }
}

/// What the catalog holds of a record, for planning without writing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecordState {
    pub record_name: String,
    /// The asset's id (for an asset).
    pub asset: Option<AssetId>,
    /// `CPLAsset` or `CPLMaster`.
    pub record_type: &'static str,
    pub change_tag: Option<String>,
    pub icloud_state: IcloudState,
    /// For an asset.
    pub area: Option<Area>,
    /// The record's files that are written.
    pub files_written: i64,
}

/// A stored raw record, for re-parsing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RawRecord {
    pub record_name: String,
    pub record_type: Option<String>,
    pub change_tag: Option<String>,
    pub record: String,
}

pub(crate) struct Ctx<'a> {
    pub library: LibraryId,
    pub account: AccountId,
    pub run: Option<SyncRunId>,
    pub extract_version: i64,
    pub enumeration: Option<i64>,
    pub now: i64,
    pub stats: &'a mut ApplyStats,
    /// Assets whose search text must be rebuilt.
    pub fts: BTreeSet<i64>,
    /// Assets that may now be complete and due for `asset.added`.
    pub announce: BTreeSet<i64>,
    /// Masters purged from the vault that a new asset uses again: their
    /// tombstone is gone, and the batch's record of them is applied again.
    pub retake: BTreeSet<String>,
    /// People written or removed: the names in the search follow them.
    pub people: BTreeSet<String>,
}

/// The metadata a user sees; its hash decides `asset.updated`.
#[derive(Serialize)]
struct Visible<'a> {
    taken_at: Option<i64>,
    tz_offset: Option<i64>,
    favorite: bool,
    hidden: bool,
    media_kind: i64,
    flags: i64,
    width: Option<i64>,
    height: Option<i64>,
    orientation: Option<i64>,
    duration_ms: Option<i64>,
    title: Option<&'a str>,
    description: Option<&'a str>,
    keywords: &'a [String],
    location: Option<Location>,
    place: Option<&'a str>,
    adjustment: Option<&'a Value>,
    master: Option<&'a str>,
    burst_id: Option<&'a str>,
}

fn visible_hash(a: &AssetRecord) -> Result<i64> {
    let v = Visible {
        taken_at: a.taken_at,
        tz_offset: a.tz_offset,
        favorite: a.favorite,
        hidden: a.hidden,
        media_kind: a.media_kind.code(),
        flags: a.flags.0,
        width: a.width,
        height: a.height,
        orientation: a.orientation,
        duration_ms: a.duration_ms,
        title: a.title.as_deref(),
        description: a.description.as_deref(),
        keywords: &a.keywords,
        location: a.location,
        // Places are found from the location, which counts already; the
        // field stays so that the hashes of earlier versions stay valid.
        place: None,
        adjustment: a.adjustment.as_ref(),
        master: a.master_record.as_deref(),
        burst_id: a.burst_id.as_deref(),
    };
    Ok(fnv1a(&serde_json::to_vec(&v)?))
}

/// The local capture time that orders the timeline.
pub(crate) fn sort_key(
    taken_at: Option<i64>,
    tz_offset: Option<i64>,
    added_at: Option<i64>,
    fallback: i64,
) -> i64 {
    match taken_at {
        Some(t) => t.saturating_add(tz_offset.unwrap_or(0).saturating_mul(1000)),
        None => added_at.unwrap_or(fallback),
    }
}

fn state_of(trashed: bool, expunged: bool) -> IcloudState {
    if expunged {
        IcloudState::Gone
    } else if trashed {
        IcloudState::RecentlyDeleted
    } else {
        IcloudState::Present
    }
}

fn put_raw(
    conn: &Connection,
    ctx: &Ctx<'_>,
    record_name: &str,
    record_type: &str,
    change_tag: Option<&str>,
    raw: Option<&str>,
) -> Result<()> {
    if let Some(raw) = raw {
        conn.prepare_cached(
            "INSERT INTO raw_records (library_id, record_name, record_type, change_tag, record, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)
             ON CONFLICT (library_id, record_name) DO UPDATE SET record_type = excluded.record_type,
                 change_tag = excluded.change_tag, record = excluded.record,
                 updated_at = excluded.updated_at",
        )?
        .execute(params![ctx.library, record_name, record_type, change_tag, raw, ctx.now])?;
    }
    Ok(())
}

fn stamp_seen(conn: &Connection, table: &str, id: i64, ctx: &Ctx<'_>) -> Result<()> {
    if let Some(generation) = ctx.enumeration {
        conn.prepare_cached(&format!(
            "UPDATE {table} SET seen_enumeration = ?2 WHERE id = ?1"
        ))?
        .execute(params![id, generation])?;
    }
    Ok(())
}

struct StoredAsset {
    id: i64,
    change_tag: Option<String>,
    extract_version: i64,
    meta_hash: Option<i64>,
    area: Area,
    icloud: IcloudState,
    hidden: bool,
    announced: bool,
    first_seen_at: i64,
}

fn stored_asset(
    conn: &Connection,
    library: LibraryId,
    record: &str,
) -> Result<Option<StoredAsset>> {
    Ok(conn
        .prepare_cached(
            "SELECT id, change_tag, extract_version, meta_hash, area, announced_at, first_seen_at,
                    icloud_state, hidden
             FROM assets WHERE library_id = ?1 AND record_name = ?2",
        )?
        .query_row(params![library, record], |r| {
            Ok(StoredAsset {
                id: r.get(0)?,
                change_tag: r.get(1)?,
                extract_version: r.get(2)?,
                meta_hash: r.get(3)?,
                area: Area::from_code(r.get(4)?),
                announced: r.get::<_, Option<i64>>(5)?.is_some(),
                first_seen_at: r.get(6)?,
                icloud: IcloudState::from_code(r.get(7)?),
                hidden: r.get(8)?,
            })
        })
        .optional()?)
}

fn unchanged(
    tag: &Option<String>,
    stored_tag: &Option<String>,
    stored_version: i64,
    version: i64,
) -> bool {
    tag.is_some() && tag == stored_tag && stored_version >= version
}

fn upsert_asset(conn: &Connection, ctx: &mut Ctx<'_>, a: &AssetRecord) -> Result<()> {
    // Removed from the vault (or never taken in): stays out.
    if is_purged(conn, ctx.library, &a.record_name)? {
        ctx.stats.purged_skipped += 1;
        return Ok(());
    }
    let old = stored_asset(conn, ctx.library, &a.record_name)?;
    let state = state_of(a.trashed, a.expunged);
    if let Some(o) = &old
        && o.icloud == state
        && unchanged(
            &a.change_tag,
            &o.change_tag,
            o.extract_version,
            ctx.extract_version,
        )
    {
        stamp_seen(conn, "assets", o.id, ctx)?;
        ctx.stats.assets_unchanged += 1;
        return Ok(());
    }
    let Some(o) = old.as_ref() else {
        if state == IcloudState::Gone {
            // Gone from iCloud before anything of it was backed up.
            tombstone(conn, ctx.library, &a.record_name, "CPLAsset", ctx.now)?;
            ctx.stats.assets_skipped_gone += 1;
            return Ok(());
        }
        // A new item on content purged from the vault (imported again,
        // say): its master is wanted again.
        if let Some(master) = a.master_record.as_deref()
            && is_purged(conn, ctx.library, master)?
        {
            untombstone(conn, ctx.library, master)?;
            ctx.retake.insert(master.to_owned());
        }
        return write_asset(conn, ctx, a, state, None);
    };
    if state == IcloudState::Present {
        return write_asset(conn, ctx, a, state, Some(o));
    }
    // It left iCloud (or stays out of it): the vault keeps it as it was
    // last seen there, in its place; only its iCloud state follows.
    left_icloud(
        conn,
        ctx,
        o,
        state,
        a.change_tag.as_deref(),
        a.date_expunged,
    )?;
    put_raw(
        conn,
        ctx,
        &a.record_name,
        "CPLAsset",
        a.change_tag.as_deref(),
        a.raw.as_deref(),
    )?;
    Ok(())
}

/// Records that an asset is no longer in iCloud's library; nothing else
/// about it changes.
fn left_icloud(
    conn: &Connection,
    ctx: &mut Ctx<'_>,
    o: &StoredAsset,
    state: IcloudState,
    change_tag: Option<&str>,
    expires: Option<i64>,
) -> Result<()> {
    conn.prepare_cached(
        "UPDATE assets SET icloud_state = ?2, left_icloud_at = coalesce(left_icloud_at, ?3),
             icloud_expires_at = CASE WHEN ?2 = 1 THEN ?4 END,
             change_tag = coalesce(?5, change_tag), extract_version = ?6,
             seen_enumeration = max(seen_enumeration, coalesce(?7, 0)), updated_at = ?3
         WHERE id = ?1",
    )?
    .execute(params![
        o.id,
        state.code(),
        ctx.now,
        expires,
        change_tag,
        ctx.extract_version,
        ctx.enumeration
    ])?;
    if state == IcloudState::Gone {
        files::drop_pending(conn, Owner::Asset(o.id), ctx.now)?;
    }
    if o.icloud == state {
        return Ok(());
    }
    match state {
        IcloudState::RecentlyDeleted => ctx.stats.assets_trashed += 1,
        _ => ctx.stats.assets_gone += 1,
    }
    if o.icloud == IcloudState::Present && o.announced {
        emit_asset_event(
            conn,
            ctx,
            events::ASSET_DELETED_IN_ICLOUD,
            AssetId::new(o.id),
            o.area,
            o.hidden,
        )?;
    }
    Ok(())
}

/// Writes an asset that is in iCloud (or new) with everything its record
/// says. Its area follows its hidden flag, except that an asset in the
/// vault's trash stays there.
fn write_asset(
    conn: &Connection,
    ctx: &mut Ctx<'_>,
    a: &AssetRecord,
    state: IcloudState,
    old: Option<&StoredAsset>,
) -> Result<()> {
    let area = match old {
        Some(o) if o.area == Area::Trash => Area::Trash,
        _ => Area::of(a.hidden),
    };
    // A shared album's item whose record has no capture time or place
    // (the older kind) keeps what its file said.
    let filled;
    let a = match (&a.shared, old) {
        (Some(_), Some(o))
            if a.taken_at.is_none() || a.tz_offset.is_none() || a.location.is_none() =>
        {
            filled = with_file_facts(conn, o.id, a)?;
            &filled
        }
        _ => a,
    };
    let first_seen = old.map_or(ctx.now, |o| o.first_seen_at);
    let key = sort_key(a.taken_at, a.tz_offset, a.added_at, first_seen);
    let hash = visible_hash(a)?;
    // What the asset's own record leaves open, its master may know.
    let shape = master_shape(conn, ctx.library, a.master_record.as_deref())?;
    let media_kind = match (a.media_kind, shape) {
        (MediaKind::Unknown, Some(s)) => s.media_kind,
        (k, _) => k,
    };
    let flags = MediaFlags(a.flags.0 | shape.map_or(0, |s| s.flags.0));
    let width = a.width.or(shape.and_then(|s| s.width));
    let height = a.height.or(shape.and_then(|s| s.height));
    let expires = (state == IcloudState::RecentlyDeleted)
        .then_some(a.date_expunged)
        .flatten();
    let id: i64 = conn
        .prepare_cached(
            "INSERT INTO assets (library_id, account_id, record_name, change_tag, master_record,
                 taken_at, added_at, tz_offset, tz_name, sort_key, area, media_kind, flags,
                 favorite, hidden, icloud_state, left_icloud_at, icloud_expires_at, width,
                 height, orientation, duration_ms, title, description, keywords, latitude,
                 longitude, altitude, burst_id, burst_flags, subtype, subtype_v2, hdr_type,
                 edited, adjustment, contributors, meta_hash, extract_version, seen_enumeration,
                 first_seen_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16,
                 CASE WHEN ?16 <> 0 THEN ?40 END, ?17,
                 ?18, ?19, ?20, ?21, ?22, ?23, ?24, ?25, ?26, ?27, ?28, ?29, ?30, ?31, ?32,
                 ?33, ?34, ?35, ?36, ?37, coalesce(?38, 0), ?39, ?40)
             ON CONFLICT (library_id, record_name) DO UPDATE SET
                 change_tag = excluded.change_tag, master_record = excluded.master_record,
                 taken_at = excluded.taken_at, added_at = excluded.added_at,
                 tz_offset = excluded.tz_offset, tz_name = excluded.tz_name,
                 sort_key = excluded.sort_key, area = excluded.area,
                 media_kind = excluded.media_kind, flags = excluded.flags,
                 favorite = excluded.favorite, hidden = excluded.hidden,
                 icloud_state = excluded.icloud_state,
                 left_icloud_at = CASE WHEN excluded.icloud_state = 0 THEN NULL
                                       ELSE coalesce(left_icloud_at, excluded.updated_at) END,
                 icloud_expires_at = excluded.icloud_expires_at,
                 mirror_keep = CASE WHEN excluded.icloud_state = 0 THEN 0 ELSE mirror_keep END,
                 width = excluded.width, height = excluded.height,
                 orientation = excluded.orientation, duration_ms = excluded.duration_ms,
                 title = excluded.title, description = excluded.description,
                 keywords = excluded.keywords, latitude = excluded.latitude,
                 longitude = excluded.longitude, altitude = excluded.altitude,
                 -- The place was found from the coordinates: found again when
                 -- they change.
                 place_id = CASE WHEN latitude IS excluded.latitude
                                  AND longitude IS excluded.longitude THEN place_id END,
                 place_version = CASE WHEN latitude IS excluded.latitude
                                       AND longitude IS excluded.longitude THEN place_version END,
                 burst_id = excluded.burst_id,
                 burst_flags = excluded.burst_flags, subtype = excluded.subtype,
                 subtype_v2 = excluded.subtype_v2, hdr_type = excluded.hdr_type,
                 edited = excluded.edited, adjustment = excluded.adjustment,
                 contributors = excluded.contributors, meta_hash = excluded.meta_hash,
                 extract_version = excluded.extract_version,
                 seen_enumeration = max(seen_enumeration, excluded.seen_enumeration),
                 updated_at = excluded.updated_at
             RETURNING id",
        )?
        .query_row(
            params![
                ctx.library,                                 // 1
                ctx.account,                                 // 2
                a.record_name,                               // 3
                a.change_tag,                                // 4
                a.master_record,                             // 5
                a.taken_at,                                  // 6
                a.added_at,                                  // 7
                a.tz_offset,                                 // 8
                a.tz_name,                                   // 9
                key,                                         // 10
                area.code(),                                 // 11
                media_kind.code(),                           // 12
                flags.0,                                     // 13
                a.favorite,                                  // 14
                a.hidden,                                    // 15
                state.code(),                                // 16
                expires,                                     // 17
                width,                                       // 18
                height,                                      // 19
                a.orientation,                               // 20
                a.duration_ms,                               // 21
                a.title,                                     // 22
                a.description,                               // 23
                json_strings(&a.keywords),                   // 24
                a.location.map(|l| l.latitude),              // 25
                a.location.map(|l| l.longitude),             // 26
                a.location.and_then(|l| l.altitude),         // 27
                a.burst_id,                                  // 28
                a.burst_flags,                               // 29
                a.subtype,                                   // 30
                a.subtype_v2,                                // 31
                a.hdr_type,                                  // 32
                a.adjustment.is_some(),                      // 33
                a.adjustment.as_ref().map(Value::to_string), // 34
                json_strings(&a.contributors),               // 35
                hash,                                        // 36
                ctx.extract_version,                         // 37
                ctx.enumeration,                             // 38
                first_seen,                                  // 39
                ctx.now,                                     // 40
            ],
            |r| r.get(0),
        )?;
    put_raw(
        conn,
        ctx,
        &a.record_name,
        "CPLAsset",
        a.change_tag.as_deref(),
        a.raw.as_deref(),
    )?;
    files::sync_files(conn, ctx, Owner::Asset(id), &a.files)?;
    crate::people::write_faces(conn, ctx.library, id, a)?;
    if let Some(sh) = &a.shared {
        crate::shared_albums::put_item(conn, ctx.library, id, sh)?;
    }
    ctx.fts.insert(id);
    ctx.announce.insert(id);

    let Some(old) = old else {
        ctx.stats.assets_new += 1;
        return Ok(());
    };
    let restored = old.icloud != IcloudState::Present;
    let changed = old.meta_hash != Some(hash);
    if restored {
        ctx.stats.assets_restored += 1;
    }
    if changed || old.area != area {
        ctx.stats.assets_changed += 1;
    }
    if (restored || changed) && old.announced {
        emit_asset_event(
            conn,
            ctx,
            events::ASSET_UPDATED,
            AssetId::new(id),
            area,
            a.hidden,
        )?;
    }
    Ok(())
}

/// `a` with the capture time, time zone and place its file gave (kept in
/// `asset_exif`) where the record has none.
fn with_file_facts(conn: &Connection, asset: i64, a: &AssetRecord) -> Result<AssetRecord> {
    let row: Option<(
        Option<i64>,
        Option<i64>,
        Option<f64>,
        Option<f64>,
        Option<f64>,
    )> = conn
        .prepare_cached(
            "SELECT taken_at, tz_offset, latitude, longitude, altitude FROM asset_exif
             WHERE asset_id = ?1",
        )?
        .query_row([asset], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
        })
        .optional()?;
    let mut out = a.clone();
    if let Some((taken, tz, lat, lon, alt)) = row {
        // The file's time when the record has none, or when the record's
        // has no time zone and the file's does.
        if taken.is_some() && (out.taken_at.is_none() || (out.tz_offset.is_none() && tz.is_some()))
        {
            out.taken_at = taken;
            out.tz_offset = tz.or(out.tz_offset);
        }
        if out.location.is_none()
            && let (Some(latitude), Some(longitude)) = (lat, lon)
        {
            out.location = Some(Location {
                latitude,
                longitude,
                altitude: alt,
            });
        }
    }
    Ok(out)
}

pub(crate) fn area_word(area: Area) -> &'static str {
    match area {
        Area::Library => "library",
        Area::Hidden => "hidden",
        Area::Trash => "trash",
    }
}

pub(crate) fn emit_asset_event(
    conn: &Connection,
    ctx: &mut Ctx<'_>,
    kind: &str,
    asset: AssetId,
    area: Area,
    hidden: bool,
) -> Result<()> {
    let mut payload = files::asset_summary(conn, asset)?;
    if let Value::Object(map) = &mut payload {
        map.insert("area".into(), json!(area_word(area)));
    }
    events::emit(
        conn,
        &EventDraft {
            kind,
            account: Some(ctx.account),
            asset: Some(asset),
            run: ctx.run,
            hidden,
            payload,
        },
        ctx.now,
    )?;
    ctx.stats.events += 1;
    Ok(())
}

fn upsert_master(conn: &Connection, ctx: &mut Ctx<'_>, m: &MasterRecord) -> Result<()> {
    if is_purged(conn, ctx.library, &m.record_name)? {
        // Purged with its last item; taken again only when an item of the
        // vault uses it.
        let used: Option<i64> = conn
            .prepare_cached(
                "SELECT 1 FROM assets WHERE library_id = ?1 AND master_record = ?2 LIMIT 1",
            )?
            .query_row(params![ctx.library, m.record_name], |r| r.get(0))
            .optional()?;
        if used.is_none() {
            ctx.stats.purged_skipped += 1;
            return Ok(());
        }
        untombstone(conn, ctx.library, &m.record_name)?;
    }
    let old: Option<(i64, Option<String>, i64, i64)> = conn
        .prepare_cached(
            "SELECT id, change_tag, extract_version, icloud_state FROM masters
             WHERE library_id = ?1 AND record_name = ?2",
        )?
        .query_row(params![ctx.library, m.record_name], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
        })
        .optional()?;
    let state = state_of(m.trashed, m.expunged);
    if let Some((id, tag, version, stored)) = &old
        && *stored == state.code()
        && unchanged(&m.change_tag, tag, *version, ctx.extract_version)
    {
        stamp_seen(conn, "masters", *id, ctx)?;
        return Ok(());
    }
    if old.is_none() && state == IcloudState::Gone {
        let used: Option<i64> = conn
            .prepare_cached(
                "SELECT 1 FROM assets WHERE library_id = ?1 AND master_record = ?2 LIMIT 1",
            )?
            .query_row(params![ctx.library, m.record_name], |r| r.get(0))
            .optional()?;
        if used.is_none() {
            // Gone from iCloud before anything of it was backed up.
            tombstone(conn, ctx.library, &m.record_name, "CPLMaster", ctx.now)?;
            ctx.stats.purged_skipped += 1;
            return Ok(());
        }
    }
    let id: i64 = conn
        .prepare_cached(
            "INSERT INTO masters (library_id, account_id, record_name, change_tag, filename,
                 item_type, width, height, original_orientation, icloud_state, extract_version,
                 seen_enumeration, first_seen_at, updated_at, media_kind, flags)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, coalesce(?12, 0), ?13, ?13,
                     ?14, ?15)
             ON CONFLICT (library_id, record_name) DO UPDATE SET
                 change_tag = excluded.change_tag, filename = excluded.filename,
                 item_type = excluded.item_type, width = excluded.width, height = excluded.height,
                 original_orientation = excluded.original_orientation,
                 icloud_state = excluded.icloud_state, extract_version = excluded.extract_version,
                 media_kind = excluded.media_kind, flags = excluded.flags,
                 seen_enumeration = max(seen_enumeration, excluded.seen_enumeration),
                 updated_at = excluded.updated_at
             RETURNING id",
        )?
        .query_row(
            params![
                ctx.library,
                ctx.account,
                m.record_name,
                m.change_tag,
                m.filename,
                m.item_type,
                m.width,
                m.height,
                m.original_orientation,
                state.code(),
                ctx.extract_version,
                ctx.enumeration,
                ctx.now,
                m.media_kind.code(),
                m.flags.0
            ],
            |r| r.get(0),
        )?;
    // Assets that arrived first learn their kind and size now.
    conn.prepare_cached(
        "UPDATE assets SET media_kind = CASE WHEN media_kind = 0 THEN ?3 ELSE media_kind END,
             flags = flags | ?4, width = coalesce(width, ?5), height = coalesce(height, ?6)
         WHERE library_id = ?1 AND master_record = ?2",
    )?
    .execute(params![
        ctx.library,
        m.record_name,
        m.media_kind.code(),
        m.flags.0,
        m.width,
        m.height
    ])?;
    put_raw(
        conn,
        ctx,
        &m.record_name,
        "CPLMaster",
        m.change_tag.as_deref(),
        m.raw.as_deref(),
    )?;
    files::sync_files(conn, ctx, Owner::Master(id), &m.files)?;
    ctx.stats.masters += 1;
    // The assets of this master: their file name and completeness changed.
    let assets: Vec<i64> = conn
        .prepare_cached("SELECT id FROM assets WHERE library_id = ?1 AND master_record = ?2")?
        .query_map(params![ctx.library, m.record_name], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    for a in assets {
        ctx.fts.insert(a);
        ctx.announce.insert(a);
    }
    Ok(())
}

/// Assets that are members of an album, by id.
fn album_member_assets(
    conn: &Connection,
    library: LibraryId,
    album_record: &str,
) -> Result<Vec<i64>> {
    Ok(conn
        .prepare_cached(
            "SELECT a.id FROM album_members m
             JOIN assets a ON a.library_id = m.library_id AND a.record_name = m.asset_record
             WHERE m.library_id = ?1 AND m.album_record = ?2",
        )?
        .query_map(params![library, album_record], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?)
}

fn asset_id_of(conn: &Connection, library: LibraryId, record: &str) -> Result<Option<i64>> {
    Ok(conn
        .prepare_cached("SELECT id FROM assets WHERE library_id = ?1 AND record_name = ?2")?
        .query_row(params![library, record], |r| r.get(0))
        .optional()?)
}

fn upsert_album(conn: &Connection, ctx: &mut Ctx<'_>, a: &AlbumRecord) -> Result<()> {
    let old: Option<(i64, Option<String>, i64, Option<String>, i64)> = conn
        .prepare_cached(
            "SELECT id, change_tag, extract_version, name, icloud_state FROM albums
             WHERE library_id = ?1 AND record_name = ?2",
        )?
        .query_row(params![ctx.library, a.record_name], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
        })
        .optional()?;
    let state = state_of(a.trashed, a.expunged);
    if let Some((id, tag, version, _, stored)) = &old
        && *stored == state.code()
        && unchanged(&a.change_tag, tag, *version, ctx.extract_version)
    {
        stamp_seen(conn, "albums", *id, ctx)?;
        return Ok(());
    }
    conn.prepare_cached(
        "INSERT INTO albums (library_id, account_id, record_name, change_tag, name, kind, internal,
             parent_record, position, sort_ascending, sort_type, icloud_state, extract_version,
             seen_enumeration, first_seen_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, coalesce(?14, 0), ?15, ?15)
         ON CONFLICT (library_id, record_name) DO UPDATE SET
             change_tag = excluded.change_tag, name = excluded.name, kind = excluded.kind,
             internal = excluded.internal, parent_record = excluded.parent_record,
             position = excluded.position, sort_ascending = excluded.sort_ascending,
             sort_type = excluded.sort_type, icloud_state = excluded.icloud_state,
             extract_version = excluded.extract_version,
             seen_enumeration = max(seen_enumeration, excluded.seen_enumeration),
             updated_at = excluded.updated_at",
    )?
    .execute(params![
        ctx.library,
        ctx.account,
        a.record_name,
        a.change_tag,
        a.name,
        a.kind,
        a.internal,
        a.parent_record,
        a.position,
        a.sort_ascending,
        a.sort_type,
        state.code(),
        ctx.extract_version,
        ctx.enumeration,
        ctx.now
    ])?;
    put_raw(
        conn,
        ctx,
        &a.record_name,
        "CPLAlbum",
        a.change_tag.as_deref(),
        a.raw.as_deref(),
    )?;
    ctx.stats.albums += 1;
    // Members may have arrived in an earlier batch: a new album, a new
    // name or a new state all change their search text.
    let renamed = old
        .as_ref()
        .is_none_or(|(_, _, _, name, st)| *name != a.name || *st != state.code());
    if renamed {
        ctx.fts
            .extend(album_member_assets(conn, ctx.library, &a.record_name)?);
    }
    Ok(())
}

fn upsert_membership(conn: &Connection, ctx: &mut Ctx<'_>, m: &MembershipRecord) -> Result<()> {
    let id: i64 = conn
        .prepare_cached(
            "INSERT INTO album_members (library_id, record_name, album_record, asset_record,
                 position, is_key, seen_enumeration, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, coalesce(?7, 0), ?8)
             ON CONFLICT (library_id, record_name) DO UPDATE SET
                 album_record = excluded.album_record, asset_record = excluded.asset_record,
                 position = excluded.position, is_key = excluded.is_key,
                 icloud_removed_at = NULL,
                 seen_enumeration = max(seen_enumeration, excluded.seen_enumeration),
                 updated_at = excluded.updated_at
             RETURNING id",
        )?
        .query_row(
            params![
                ctx.library,
                m.record_name,
                m.album_record,
                m.asset_record,
                m.position,
                m.is_key,
                ctx.enumeration,
                ctx.now
            ],
            |r| r.get(0),
        )?;
    let _ = id;
    put_raw(
        conn,
        ctx,
        &m.record_name,
        "CPLContainerRelation",
        m.change_tag.as_deref(),
        m.raw.as_deref(),
    )?;
    ctx.stats.memberships += 1;
    if let Some(asset) = asset_id_of(conn, ctx.library, &m.asset_record)? {
        ctx.fts.insert(asset);
    }
    Ok(())
}

pub(crate) fn upsert_person(conn: &Connection, ctx: &mut Ctx<'_>, p: &PersonRecord) -> Result<()> {
    conn.prepare_cached(
        "INSERT INTO people (library_id, account_id, record_name, change_tag, display_name,
             full_name, person_type, verified_type, detection_type, manual_sort_order,
             extract_version, seen_enumeration, first_seen_at, updated_at, merge_target,
             canonical)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, coalesce(?12, 0), ?13, ?13, ?14,
             ?3)
         ON CONFLICT (library_id, record_name) DO UPDATE SET
             change_tag = excluded.change_tag, display_name = excluded.display_name,
             full_name = excluded.full_name, person_type = excluded.person_type,
             verified_type = excluded.verified_type, detection_type = excluded.detection_type,
             manual_sort_order = excluded.manual_sort_order,
             merge_target = excluded.merge_target,
             extract_version = excluded.extract_version,
             seen_enumeration = max(seen_enumeration, excluded.seen_enumeration),
             updated_at = excluded.updated_at",
    )?
    .execute(params![
        ctx.library,
        ctx.account,
        p.record_name,
        p.change_tag,
        p.display_name,
        p.full_name,
        p.person_type,
        p.verified_type,
        p.detection_type,
        p.manual_sort_order,
        ctx.extract_version,
        ctx.enumeration,
        ctx.now,
        p.merge_target,
    ])?;
    ctx.people.insert(p.record_name.clone());
    put_raw(
        conn,
        ctx,
        &p.record_name,
        "CPLPerson",
        p.change_tag.as_deref(),
        p.raw.as_deref(),
    )?;
    ctx.stats.people += 1;
    Ok(())
}

pub(crate) fn upsert_face_crop(
    conn: &Connection,
    ctx: &mut Ctx<'_>,
    f: &FaceCropRecord,
) -> Result<()> {
    conn.prepare_cached(
        "INSERT INTO face_crops (library_id, account_id, record_name, change_tag, person_record,
             crop_type, image_size, image_fingerprint, image_checksum, extract_version,
             seen_enumeration, first_seen_at, updated_at, rejected_person)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, coalesce(?11, 0), ?12, ?12, ?13)
         ON CONFLICT (library_id, record_name) DO UPDATE SET
             change_tag = excluded.change_tag, person_record = excluded.person_record,
             crop_type = excluded.crop_type, image_size = excluded.image_size,
             -- A new image is fetched again; the one in the cache serves until then.
             image_state = CASE WHEN image_fingerprint IS excluded.image_fingerprint
                                THEN image_state END,
             image_attempts = CASE WHEN image_fingerprint IS excluded.image_fingerprint
                                   THEN image_attempts ELSE 0 END,
             image_next_at = CASE WHEN image_fingerprint IS excluded.image_fingerprint
                                  THEN image_next_at END,
             image_fingerprint = excluded.image_fingerprint,
             rejected_person = excluded.rejected_person,
             image_checksum = excluded.image_checksum, extract_version = excluded.extract_version,
             seen_enumeration = max(seen_enumeration, excluded.seen_enumeration),
             updated_at = excluded.updated_at",
    )?
    .execute(params![
        ctx.library,
        ctx.account,
        f.record_name,
        f.change_tag,
        f.person_record,
        f.crop_type,
        f.image_size,
        f.image_fingerprint,
        f.image_checksum,
        ctx.extract_version,
        ctx.enumeration,
        ctx.now,
        f.rejected_person,
    ])?;
    put_raw(
        conn,
        ctx,
        &f.record_name,
        "CPLFaceCrop",
        f.change_tag.as_deref(),
        f.raw.as_deref(),
    )?;
    ctx.stats.face_crops += 1;
    Ok(())
}

/// A record that is gone for good (only its name came back, or a full
/// listing did not return it). An asset stays in the vault, now marked as
/// no longer in iCloud; a master stops waiting for downloads; an album and
/// an album membership are marked, and the end of the sync decides
/// ([`Writer::settle_relations`]); people and face crops are removed.
fn gone(conn: &Connection, ctx: &mut Ctx<'_>, record_name: &str) -> Result<()> {
    let lib = ctx.library;
    if let Some(o) = stored_asset(conn, lib, record_name)? {
        left_icloud(conn, ctx, &o, IcloudState::Gone, None, None)?;
        return Ok(());
    }
    let master: Option<i64> = conn
        .prepare_cached("SELECT id FROM masters WHERE library_id = ?1 AND record_name = ?2")?
        .query_row(params![lib, record_name], |r| r.get(0))
        .optional()?;
    if let Some(id) = master {
        master_gone(conn, ctx, id, record_name)?;
        return Ok(());
    }
    let album = conn
        .prepare_cached(
            "UPDATE albums SET icloud_state = 2, updated_at = ?3
             WHERE library_id = ?1 AND record_name = ?2",
        )?
        .execute(params![lib, record_name, ctx.now])?;
    if album > 0 {
        return Ok(());
    }
    let member = conn
        .prepare_cached(
            "UPDATE album_members SET icloud_removed_at = coalesce(icloud_removed_at, ?3)
             WHERE library_id = ?1 AND record_name = ?2",
        )?
        .execute(params![lib, record_name, ctx.now])?;
    if member > 0 {
        return Ok(());
    }
    let person = conn
        .prepare_cached("DELETE FROM people WHERE library_id = ?1 AND record_name = ?2")?
        .execute(params![lib, record_name])?;
    if person > 0 {
        ctx.people.insert(record_name.to_owned());
    }
    let n = person
        + conn
            .prepare_cached("DELETE FROM face_crops WHERE library_id = ?1 AND record_name = ?2")?
            .execute(params![lib, record_name])?;
    drop_raw(conn, lib, record_name)?;
    if n == 0 {
        ctx.stats.gone_unknown += 1;
    }
    Ok(())
}

/// What an asset can take from its master.
#[derive(Debug, Clone, Copy)]
struct MasterShape {
    media_kind: MediaKind,
    flags: MediaFlags,
    width: Option<i64>,
    height: Option<i64>,
}

fn master_shape(
    conn: &Connection,
    library: LibraryId,
    master: Option<&str>,
) -> Result<Option<MasterShape>> {
    let Some(name) = master else {
        return Ok(None);
    };
    Ok(conn
        .prepare_cached(
            "SELECT media_kind, flags, width, height FROM masters
             WHERE library_id = ?1 AND record_name = ?2",
        )?
        .query_row(params![library, name], |r| {
            Ok(MasterShape {
                media_kind: MediaKind::from_code(r.get(0)?),
                flags: MediaFlags(r.get(1)?),
                width: r.get(2)?,
                height: r.get(3)?,
            })
        })
        .optional()?)
}

fn untombstone(conn: &Connection, library: LibraryId, record_name: &str) -> Result<()> {
    conn.prepare_cached("DELETE FROM purged_records WHERE library_id = ?1 AND record_name = ?2")?
        .execute(params![library, record_name])?;
    Ok(())
}

fn is_purged(conn: &Connection, library: LibraryId, record_name: &str) -> Result<bool> {
    Ok(conn
        .prepare_cached("SELECT 1 FROM purged_records WHERE library_id = ?1 AND record_name = ?2")?
        .query_row(params![library, record_name], |_| Ok(()))
        .optional()?
        .is_some())
}

/// Remembers a record name the vault does not take (back).
pub(crate) fn tombstone(
    conn: &Connection,
    library: LibraryId,
    record_name: &str,
    record_type: &str,
    now: i64,
) -> Result<()> {
    conn.prepare_cached(
        "INSERT INTO purged_records (library_id, record_name, record_type, purged_at)
         VALUES (?1, ?2, ?3, ?4)
         ON CONFLICT (library_id, record_name) DO UPDATE SET purged_at = excluded.purged_at",
    )?
    .execute(params![library, record_name, record_type, now])?;
    drop_raw(conn, library, record_name)
}

fn drop_raw(conn: &Connection, library: LibraryId, record_name: &str) -> Result<()> {
    conn.prepare_cached("DELETE FROM raw_records WHERE library_id = ?1 AND record_name = ?2")?
        .execute(params![library, record_name])?;
    Ok(())
}

fn master_gone(conn: &Connection, ctx: &mut Ctx<'_>, id: i64, record_name: &str) -> Result<()> {
    conn.prepare_cached("UPDATE masters SET icloud_state = 2, updated_at = ?2 WHERE id = ?1")?
        .execute(params![id, ctx.now])?;
    files::drop_pending(conn, Owner::Master(id), ctx.now)?;
    let assets: Vec<i64> = conn
        .prepare_cached("SELECT id FROM assets WHERE library_id = ?1 AND master_record = ?2")?
        .query_map(params![ctx.library, record_name], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    ctx.announce.extend(assets);
    Ok(())
}

fn library_account(conn: &Connection, library: LibraryId) -> Result<AccountId> {
    conn.prepare_cached("SELECT account_id FROM libraries WHERE id = ?1")?
        .query_row([library], |r| r.get(0))
        .optional()?
        .ok_or(Error::NotFound("library"))
}

/// Rebuilds search text and sends `asset.added` where due.
pub(crate) fn finish(conn: &Connection, ctx: &mut Ctx<'_>) -> Result<()> {
    if !ctx.people.is_empty() {
        let people = std::mem::take(&mut ctx.people);
        ctx.fts
            .extend(crate::people::settle(conn, ctx.library, &people)?);
    }
    for id in std::mem::take(&mut ctx.fts) {
        fts::reindex_asset(conn, id)?;
    }
    for id in std::mem::take(&mut ctx.announce) {
        files::announce_if_complete(conn, ctx, AssetId::new(id))?;
    }
    Ok(())
}

impl crate::db::Reader<'_> {
    /// What the catalog holds of these assets and masters of a library
    /// (names it does not know are left out). For a dry run.
    pub fn record_states(&self, library: LibraryId, names: &[&str]) -> Result<Vec<RecordState>> {
        self.snapshot(|c| {
            let mut out = Vec::new();
            for name in names {
                let asset: Option<(i64, Option<String>, i64, i64)> = c
                    .prepare_cached(
                        "SELECT id, change_tag, icloud_state, area FROM assets
                         WHERE library_id = ?1 AND record_name = ?2",
                    )?
                    .query_row(params![library, name], |r| {
                        Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
                    })
                    .optional()?;
                if let Some((id, tag, state, area)) = asset {
                    let written: i64 = c
                        .prepare_cached(
                            "SELECT count(*) FROM asset_files WHERE asset_id = ?1
                             AND local_path IS NOT NULL",
                        )?
                        .query_row([id], |r| r.get(0))?;
                    out.push(RecordState {
                        record_name: (*name).to_owned(),
                        asset: Some(AssetId::new(id)),
                        record_type: "CPLAsset",
                        change_tag: tag,
                        icloud_state: IcloudState::from_code(state),
                        area: Some(Area::from_code(area)),
                        files_written: written,
                    });
                    continue;
                }
                let master: Option<(i64, Option<String>, i64)> = c
                    .prepare_cached(
                        "SELECT id, change_tag, icloud_state FROM masters
                         WHERE library_id = ?1 AND record_name = ?2",
                    )?
                    .query_row(params![library, name], |r| {
                        Ok((r.get(0)?, r.get(1)?, r.get(2)?))
                    })
                    .optional()?;
                if let Some((id, tag, state)) = master {
                    let written: i64 = c
                        .prepare_cached(
                            "SELECT count(*) FROM asset_files WHERE master_id = ?1
                             AND local_path IS NOT NULL",
                        )?
                        .query_row([id], |r| r.get(0))?;
                    out.push(RecordState {
                        record_name: (*name).to_owned(),
                        asset: None,
                        record_type: "CPLMaster",
                        change_tag: tag,
                        icloud_state: IcloudState::from_code(state),
                        area: None,
                        files_written: written,
                    });
                }
            }
            Ok(out)
        })
    }
}

impl Writer<'_> {
    /// Applies a batch of changes and saves the zone's new token, all in
    /// one transaction.
    pub fn apply_changes(&mut self, batch: &ChangeBatch<'_>, now: i64) -> Result<ApplyStats> {
        let places = self.places.clone();
        let tx = self.tx()?;
        let account = library_account(&tx, batch.library)?;
        if let Some(generation) = batch.enumeration {
            let current: i64 = tx
                .query_row(
                    "SELECT enumeration FROM libraries WHERE id = ?1 AND enumerating = 1",
                    [batch.library],
                    |r| r.get(0),
                )
                .optional()?
                .unwrap_or(-1);
            if current != generation {
                return Err(Error::Invalid("no such enumeration is running".into()));
            }
        }
        let mut stats = ApplyStats::default();
        let mut ctx = Ctx {
            library: batch.library,
            account,
            run: batch.run,
            extract_version: batch.extract_version,
            enumeration: batch.enumeration,
            now,
            stats: &mut stats,
            fts: BTreeSet::new(),
            announce: BTreeSet::new(),
            retake: BTreeSet::new(),
            people: BTreeSet::new(),
        };
        for change in batch.changes {
            match change {
                RecordChange::Asset(a) => upsert_asset(&tx, &mut ctx, a)?,
                RecordChange::Master(m) => upsert_master(&tx, &mut ctx, m)?,
                RecordChange::Album(a) => upsert_album(&tx, &mut ctx, a)?,
                RecordChange::Membership(m) => upsert_membership(&tx, &mut ctx, m)?,
                RecordChange::Person(p) => upsert_person(&tx, &mut ctx, p)?,
                RecordChange::FaceCrop(f) => upsert_face_crop(&tx, &mut ctx, f)?,
                RecordChange::LibraryInfo(info) => {
                    tx.prepare_cached(
                        "UPDATE libraries SET info = ?2, updated_at = ?3 WHERE id = ?1",
                    )?
                    .execute(params![batch.library, info.to_string(), now])?;
                }
                RecordChange::Gone { record_name } => gone(&tx, &mut ctx, record_name)?,
                RecordChange::Other(o) => put_raw(
                    &tx,
                    &ctx,
                    &o.record_name,
                    &o.record_type,
                    o.change_tag.as_deref(),
                    Some(&o.raw),
                )?,
            }
        }
        // Masters a new asset of this batch took back from a tombstone may
        // have come before it: apply them again.
        if !ctx.retake.is_empty() {
            for change in batch.changes {
                if let RecordChange::Master(m) = change
                    && ctx.retake.contains(&m.record_name)
                {
                    upsert_master(&tx, &mut ctx, m)?;
                }
            }
        }
        // The places of the items written (new, or with new coordinates).
        if let Some(resolver) = places {
            let mut cache = HashMap::new();
            for id in &ctx.fts {
                places::name_asset(&tx, resolver.as_ref(), *id, &mut cache)?;
            }
        }
        finish(&tx, &mut ctx)?;
        if let Some(token) = batch.sync_token {
            tx.prepare_cached(
                "UPDATE libraries SET sync_token = ?2, sync_token_at = ?3, updated_at = ?3 WHERE id = ?1",
            )?
            .execute(params![batch.library, token, now])?;
        }
        tx.commit()?;
        Ok(stats)
    }

    /// Starts a full enumeration of a library (first sync, or after iCloud
    /// rejected the token). Returns its generation, to pass in every
    /// [`ChangeBatch`] of the enumeration.
    pub fn begin_enumeration(&mut self, library: LibraryId, now: i64) -> Result<i64> {
        let tx = self.tx()?;
        let generation: Option<i64> = tx
            .query_row(
                "UPDATE libraries SET enumeration = enumeration + 1, enumerating = 1, updated_at = ?2
                 WHERE id = ?1 RETURNING enumeration",
                params![library, now],
                |r| r.get(0),
            )
            .optional()?;
        let generation = generation.ok_or(Error::NotFound("library"))?;
        tx.commit()?;
        Ok(generation)
    }

    /// Ends a full enumeration: rows of the covered types that it did not
    /// see are no longer in iCloud and treated like [`RecordChange::Gone`]
    /// (assets stay in the vault). Saves the token and the completion time.
    pub fn finish_enumeration(
        &mut self,
        library: LibraryId,
        generation: i64,
        coverage: &EnumerationCoverage,
        sync_token: Option<&str>,
        run: Option<SyncRunId>,
        now: i64,
    ) -> Result<ApplyStats> {
        let tx = self.tx()?;
        let account = library_account(&tx, library)?;
        let current: Option<i64> = tx
            .query_row(
                "SELECT enumeration FROM libraries WHERE id = ?1 AND enumerating = 1",
                [library],
                |r| r.get(0),
            )
            .optional()?;
        if current != Some(generation) {
            return Err(Error::Invalid("no such enumeration is running".into()));
        }
        let mut stats = ApplyStats::default();
        let mut ctx = Ctx {
            library,
            account,
            run,
            extract_version: 0,
            enumeration: None,
            now,
            stats: &mut stats,
            fts: BTreeSet::new(),
            announce: BTreeSet::new(),
            retake: BTreeSet::new(),
            people: BTreeSet::new(),
        };
        let unseen = |table: &str, extra: &str| -> Result<Vec<String>> {
            Ok(tx
                .prepare(&format!(
                    "SELECT record_name FROM {table}
                     WHERE library_id = ?1 AND seen_enumeration < ?2 {extra}"
                ))?
                .query_map(params![library, generation], |r| r.get(0))?
                .collect::<rusqlite::Result<_>>()?)
        };
        let mut names = Vec::new();
        if coverage.assets {
            names.extend(unseen("assets", "AND icloud_state <> 2")?);
        }
        if coverage.masters {
            names.extend(unseen("masters", "AND icloud_state <> 2")?);
        }
        if coverage.albums {
            names.extend(unseen("albums", "AND icloud_state <> 2")?);
        }
        if coverage.memberships {
            names.extend(unseen("album_members", "AND icloud_removed_at IS NULL")?);
        }
        if coverage.people {
            names.extend(unseen("people", "")?);
            names.extend(unseen("face_crops", "")?);
        }
        for name in &names {
            gone(&tx, &mut ctx, name)?;
        }
        finish(&tx, &mut ctx)?;
        tx.execute(
            "UPDATE libraries SET enumerating = 0, full_sync_at = ?2, updated_at = ?2,
                 sync_token = coalesce(?3, sync_token),
                 sync_token_at = CASE WHEN ?3 IS NULL THEN sync_token_at ELSE ?2 END
             WHERE id = ?1",
            params![library, now, sync_token],
        )?;
        tx.commit()?;
        Ok(stats)
    }

    /// A shared album is no longer shared with the account (a complete
    /// listing did not have it, or its share went): it is marked not
    /// shared now, since `now`, and its items are no longer in iCloud for
    /// the account (they stay in the vault). Its token is forgotten, so
    /// that a share again lists it whole. Returns `false` when it was
    /// marked already.
    pub fn unshare_shared_album(
        &mut self,
        library: LibraryId,
        run: Option<SyncRunId>,
        now: i64,
    ) -> Result<bool> {
        let tx = self.tx()?;
        let n = tx.execute(
            "UPDATE shared_albums SET unshared_at = ?2, updated_at = ?2
             WHERE library_id = ?1 AND unshared_at IS NULL",
            params![library, now],
        )?;
        if n == 0 {
            return Ok(false);
        }
        tx.execute(
            "UPDATE libraries SET sync_token = NULL, enumerating = 0, updated_at = ?2
             WHERE id = ?1",
            params![library, now],
        )?;
        let account = library_account(&tx, library)?;
        let mut stats = ApplyStats::default();
        let mut ctx = Ctx {
            library,
            account,
            run,
            extract_version: 0,
            enumeration: None,
            now,
            stats: &mut stats,
            fts: BTreeSet::new(),
            announce: BTreeSet::new(),
            retake: BTreeSet::new(),
            people: BTreeSet::new(),
        };
        let names: Vec<String> = tx
            .prepare(
                "SELECT record_name FROM assets WHERE library_id = ?1 AND icloud_state <> 2
                 UNION ALL
                 SELECT record_name FROM masters WHERE library_id = ?1 AND icloud_state <> 2",
            )?
            .query_map([library], |r| r.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        for name in &names {
            gone(&tx, &mut ctx, name)?;
        }
        finish(&tx, &mut ctx)?;
        tx.commit()?;
        Ok(true)
    }

    /// Decides what iCloud's deletions of album relations mean, at the end
    /// of a sync: a relation iCloud no longer has is removed only when its
    /// photo is still in iCloud (a real removal from the album); the
    /// relations of photos that left iCloud stay, as last seen. An album
    /// iCloud deleted stays while it holds photos that live only in the
    /// vault, and goes once it holds none. Returns how many relations and
    /// albums were removed.
    pub fn settle_relations(&mut self, library: LibraryId, now: i64) -> Result<(usize, usize)> {
        let tx = self.tx()?;
        // Relations that really went: their photo is still in iCloud (or
        // not in the vault at all).
        let present = "NOT EXISTS (SELECT 1 FROM assets a WHERE a.library_id = m.library_id
                           AND a.record_name = m.asset_record AND a.icloud_state <> 0)";
        let removed: Vec<(String, String)> = tx
            .prepare(&format!(
                "DELETE FROM album_members AS m WHERE m.library_id = ?1
                   AND (m.icloud_removed_at IS NOT NULL
                        OR m.album_record IN (SELECT record_name FROM albums
                                              WHERE library_id = ?1 AND icloud_state <> 0))
                   AND {present}
                 RETURNING record_name, asset_record"
            ))?
            .query_map([library], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<rusqlite::Result<_>>()?;
        let mut touched = BTreeSet::new();
        for (name, asset) in &removed {
            drop_raw(&tx, library, name)?;
            if let Some(a) = asset_id_of(&tx, library, asset)? {
                touched.insert(a);
            }
        }
        let albums = drop_empty_gone_albums(&tx, library)?;
        for a in touched {
            fts::reindex_asset(&tx, a)?;
        }
        let _ = now;
        tx.commit()?;
        Ok((removed.len(), albums.len()))
    }

    /// Stored raw records of a library, in record name order after
    /// `after`, for re-parsing them with a newer engine. `record_type`
    /// narrows to one type.
    pub fn raw_records(
        &mut self,
        library: LibraryId,
        record_type: Option<&str>,
        after: Option<&str>,
        limit: usize,
    ) -> Result<Vec<RawRecord>> {
        let conn = self.conn();
        let mut stmt = conn.prepare_cached(
            "SELECT record_name, record_type, change_tag, record FROM raw_records
             WHERE library_id = ?1 AND (?2 IS NULL OR record_type = ?2)
               AND (?3 IS NULL OR record_name > ?3)
             ORDER BY record_name LIMIT ?4",
        )?;
        Ok(stmt
            .query_map(
                params![library, record_type, after, crate::audit::limit(limit)],
                |r| {
                    Ok(RawRecord {
                        record_name: r.get(0)?,
                        record_type: r.get(1)?,
                        change_tag: r.get(2)?,
                        record: r.get(3)?,
                    })
                },
            )?
            .collect::<rusqlite::Result<_>>()?)
    }
}

/// Removes the library's albums that are gone from iCloud and keep no photo
/// of the vault (nor an album inside them). Returns their record names.
pub(crate) fn drop_empty_gone_albums(tx: &Connection, library: LibraryId) -> Result<Vec<String>> {
    let albums: Vec<String> = tx
        .prepare_cached(
            "DELETE FROM albums AS b WHERE b.library_id = ?1 AND b.icloud_state <> 0
               AND NOT EXISTS (SELECT 1 FROM album_members m WHERE m.library_id = b.library_id
                               AND m.album_record = b.record_name)
               AND NOT EXISTS (SELECT 1 FROM albums c WHERE c.library_id = b.library_id
                               AND c.parent_record = b.record_name)
             RETURNING record_name",
        )?
        .query_map([library], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    for a in &albums {
        drop_raw(tx, library, a)?;
    }
    Ok(albums)
}
