//! Typed views of the photo library's records.
//!
//! [`classify`] turns one record from `changes/zone`, `records/query` or
//! `records/lookup` into a [`Change`]. The views read what they know and
//! ignore the rest; the raw [`Record`] stays the complete source.
//!
//! Checked against a live library: albums and folders (`CPLAlbum`), people
//! (`CPLPerson`), face crops (`CPLFaceCrop`), the library summary
//! (`CPLLibraryInfo`), indexing jobs (`CPLJobStatus`), and assets and
//! masters of still images, visible and in "Recently Deleted". Fields that
//! only edited items, videos, Live Photos, locations, captions or album
//! memberships carry (`adjustment…`, `resVid…`, `location…`, `captionEnc`,
//! `CPLContainerRelation`) follow what other iCloud Photos clients read.

use std::collections::BTreeMap;
use std::fmt;

use serde_json::Value;

use super::checksum::FileChecksum;
use super::enc::{self, Location};
use super::faces::{self, FaceAnalysis};
use super::wire::Record;

/// Record type names.
pub mod record_type {
    pub const ASSET: &str = "CPLAsset";
    pub const MASTER: &str = "CPLMaster";
    pub const ALBUM: &str = "CPLAlbum";
    pub const CONTAINER_RELATION: &str = "CPLContainerRelation";
    pub const PERSON: &str = "CPLPerson";
    pub const FACE_CROP: &str = "CPLFaceCrop";
    pub const LIBRARY_INFO: &str = "CPLLibraryInfo";
    /// Written into the zone when the indexing state is checked.
    pub const JOB_STATUS: &str = "CPLJobStatus";
    pub const MEMORY: &str = "CPLMemory";
    pub const SUGGESTION: &str = "CPLSuggestion";
    pub const SHARED_LIBRARY_QUOTA: &str = "CPLSharedLibraryQuota";
}

/// The internal top folder of the album tree.
pub const ROOT_FOLDER: &str = "----Root-Folder----";
/// The internal top folder of projects (books, cards, slideshows).
pub const PROJECT_ROOT_FOLDER: &str = "----Project-Root-Folder----";

/// The files a record can point to. Each is a group of fields named
/// `res<Kind>Res` (the file), `…FileType`, `…Width`, `…Height`,
/// `…Fingerprint` and sometimes `…FileSize`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum ResourceKind {
    /// The original file as imported.
    Original,
    /// The other half of a RAW + JPEG pair.
    OriginalAlt,
    /// The video of a Live Photo.
    OriginalVideoComplement,
    /// Full-size rendition; on an asset, the edited photo.
    JpegFull,
    JpegLarge,
    JpegMedium,
    JpegThumb,
    /// Full-size video rendition; on an asset, the edited video.
    VideoFull,
    VideoMedium,
    VideoSmall,
    /// On an asset: the edited video of a Live Photo.
    VideoComplement,
    /// Adjustment data (AAE).
    Sidecar,
    /// The image of a `CPLFaceCrop`.
    FaceCrop,
}

impl ResourceKind {
    pub const ALL: [Self; 13] = [
        Self::Original,
        Self::OriginalAlt,
        Self::OriginalVideoComplement,
        Self::JpegFull,
        Self::JpegLarge,
        Self::JpegMedium,
        Self::JpegThumb,
        Self::VideoFull,
        Self::VideoMedium,
        Self::VideoSmall,
        Self::VideoComplement,
        Self::Sidecar,
        Self::FaceCrop,
    ];

    /// The common start of the resource's field names.
    pub fn prefix(self) -> &'static str {
        match self {
            Self::Original => "resOriginal",
            Self::OriginalAlt => "resOriginalAlt",
            Self::OriginalVideoComplement => "resOriginalVidCompl",
            Self::JpegFull => "resJPEGFull",
            Self::JpegLarge => "resJPEGLarge",
            Self::JpegMedium => "resJPEGMed",
            Self::JpegThumb => "resJPEGThumb",
            Self::VideoFull => "resVidFull",
            Self::VideoMedium => "resVidMed",
            Self::VideoSmall => "resVidSmall",
            Self::VideoComplement => "resVidCompl",
            Self::Sidecar => "resSidecar",
            Self::FaceCrop => "resFaceCrop",
        }
    }

    /// The field that holds the file (type `ASSETID`).
    pub fn file_field(self) -> String {
        format!("{}Res", self.prefix())
    }
}

/// The file behind a resource: an `ASSETID` value.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct AssetFile {
    /// Bytes. Zero in some responses; see [`Resource::size`].
    pub size: Option<u64>,
    /// Pre-signed URL. It expires (about 15 minutes after the response) and
    /// needs no cookies.
    pub download_url: Option<String>,
    /// See [`FileChecksum`].
    pub file_checksum: Option<String>,
    /// A second checksum of unknown meaning.
    pub reference_checksum: Option<String>,
    /// Present even when the download is plain; not needed to read it.
    pub wrapping_key: Option<String>,
}

impl AssetFile {
    fn from_value(v: &Value) -> Self {
        let s = |k: &str| v.get(k).and_then(Value::as_str).map(str::to_owned);
        Self {
            size: v.get("size").and_then(Value::as_u64),
            download_url: s("downloadURL"),
            file_checksum: s("fileChecksum"),
            reference_checksum: s("referenceChecksum"),
            wrapping_key: s("wrappingKey"),
        }
    }

    pub fn checksum(&self) -> Option<FileChecksum> {
        FileChecksum::parse(self.file_checksum.as_deref()?)
    }

    /// When the download URL stops working, in seconds since the Unix epoch
    /// (its `e` query parameter).
    pub fn url_expires_at(&self) -> Option<i64> {
        let url = url::Url::parse(self.download_url.as_deref()?).ok()?;
        url.query_pairs()
            .find(|(k, _)| k == "e")
            .and_then(|(_, v)| v.parse().ok())
    }
}

impl fmt::Debug for AssetFile {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let present = |v: &Option<String>| if v.is_some() { "<set>" } else { "<none>" };
        f.debug_struct("AssetFile")
            .field("size", &self.size)
            .field("download_url", &present(&self.download_url))
            .field("file_checksum", &present(&self.file_checksum))
            .field("reference_checksum", &present(&self.reference_checksum))
            .field("wrapping_key", &present(&self.wrapping_key))
            .finish()
    }
}

/// One file of a record, with what the record says about it.
#[derive(Debug, Clone, PartialEq)]
pub struct Resource {
    pub kind: ResourceKind,
    pub file: AssetFile,
    /// A Uniform Type Identifier such as `public.heic`; sometimes another
    /// word (other clients have seen `unsupported`).
    pub file_type: Option<String>,
    pub width: Option<u64>,
    pub height: Option<u64>,
    /// Equal to the file checksum on the files seen so far.
    pub fingerprint: Option<String>,
    /// `…FileSize`, where present.
    pub file_size: Option<u64>,
}

impl Resource {
    /// The file size, preferring a non-zero `size` of the file itself.
    pub fn size(&self) -> Option<u64> {
        self.file.size.filter(|s| *s > 0).or(self.file_size)
    }
}

/// Every resource a record carries.
pub fn resources(record: &Record) -> Vec<Resource> {
    ResourceKind::ALL
        .into_iter()
        .filter_map(|kind| {
            let p = kind.prefix();
            let file = record.field(&format!("{p}Res"))?;
            let uint = |suffix: &str| {
                record
                    .int(&format!("{p}{suffix}"))
                    .and_then(|v| u64::try_from(v).ok())
            };
            Some(Resource {
                kind,
                file: AssetFile::from_value(file.value),
                file_type: record.string(&format!("{p}FileType")).map(str::to_owned),
                width: uint("Width"),
                height: uint("Height"),
                fingerprint: record.string(&format!("{p}Fingerprint")).map(str::to_owned),
                file_size: uint("FileSize"),
            })
        })
        .collect()
}

/// How an asset was edited.
#[derive(Debug, Clone, PartialEq)]
pub struct Adjustment {
    /// `adjustmentType`, for example `com.apple.photo`; also
    /// `com.apple.video.slomo` for slow-motion videos.
    pub kind: String,
    /// The editing app (`adjustmentCreatorCode`).
    pub creator: Option<String>,
    pub render_type: Option<i64>,
    pub compound_version: Option<String>,
    pub source_type: Option<i64>,
}

/// A `CPLAsset`: the library entry the user sees, pointing to its file
/// (`CPLMaster`). Dates are milliseconds since the Unix epoch.
#[derive(Debug, Clone, PartialEq)]
pub struct Asset {
    pub record_name: String,
    pub change_tag: Option<String>,
    /// The `CPLMaster` record (`masterRef`).
    pub master: Option<String>,
    /// When it was taken (`assetDate`).
    pub asset_date: Option<i64>,
    /// When it was added to the library (`addedDate`).
    pub added_date: Option<i64>,
    /// Seconds east of UTC where it was taken.
    pub time_zone_offset: Option<i64>,
    pub time_zone_name: Option<String>,
    pub favorite: bool,
    pub hidden: bool,
    /// In "Recently Deleted" (`isDeleted`; the field is absent, not 0, on
    /// items that are not).
    pub trashed: bool,
    pub expunged: bool,
    /// When it leaves "Recently Deleted" for good: 30 days after it went in.
    pub date_expunged: Option<i64>,
    /// 0 on items in the library, 1 on items the user deleted. In a shared
    /// library 0 together with `trashed` means moved to a personal library.
    pub trash_reason: Option<i64>,
    /// Shared library: who removed it.
    pub deleted_by: Option<String>,
    /// Shared library: who added it.
    pub contributors: Vec<String>,
    pub orientation: Option<i64>,
    /// How long a video plays, in milliseconds (`duration`; 0 on stills).
    /// iCloud sends it as an `INT64` of milliseconds; a `DOUBLE`, which no
    /// response seen so far had, is read in the same unit and rounded.
    pub duration_ms: Option<i64>,
    pub subtype: Option<i64>,
    /// 3 on every screenshot seen so far (no other kind was there to
    /// compare with).
    pub subtype_v2: Option<i64>,
    pub hdr_type: Option<i64>,
    pub burst_id: Option<String>,
    pub burst_flags: Option<i64>,
    pub burst_flags_ext: Option<i64>,
    /// The title (`captionEnc`).
    pub caption: Option<String>,
    /// The caption shown under the title (`extendedDescEnc`).
    pub description: Option<String>,
    pub keywords: Vec<String>,
    pub location: Option<Location>,
    pub adjustment: Option<Adjustment>,
    /// The version of face detection run on it (`facesVersion`); 0 if none.
    pub faces_version: Option<i64>,
    /// Who is in it (`faces`): `None` when the field is absent or cannot be
    /// read (encrypted with Advanced Data Protection, say); empty when the
    /// photo has no confirmed face.
    pub faces: Option<FaceAnalysis>,
    /// Which version of the photo the faces were found on
    /// (`facesAdjustmentsFingerprint`): `UNADJUSTED` for the original, else
    /// the fingerprint of an edit ([`Asset::adjustments_fingerprint`]).
    pub faces_fingerprint: Option<String>,
    /// The fingerprint of the photo's current edit
    /// (`otherAdjustmentsFingerprint`).
    pub adjustments_fingerprint: Option<String>,
    /// When it was last added to the library (`mostRecentAddedDate`).
    pub most_recent_added_date: Option<i64>,
    /// Renditions that belong to the asset rather than the master: the
    /// edited versions and their smaller copies.
    pub resources: Vec<Resource>,
}

impl Asset {
    pub fn from_record(r: &Record) -> Self {
        let s = |k: &str| r.string(k).map(str::to_owned);
        Self {
            record_name: r.record_name.clone(),
            change_tag: r.record_change_tag.clone(),
            master: r.reference("masterRef").map(str::to_owned),
            asset_date: r.int("assetDate"),
            added_date: r.int("addedDate"),
            time_zone_offset: r.int("timeZoneOffset"),
            time_zone_name: enc::text(r, "timeZoneNameEnc"),
            favorite: r.flag("isFavorite").unwrap_or(false),
            hidden: r.flag("isHidden").unwrap_or(false),
            trashed: r.flag("isDeleted").unwrap_or(false),
            expunged: r.flag("isExpunged").unwrap_or(false),
            date_expunged: r.int("dateExpunged"),
            trash_reason: r.int("trashReason"),
            deleted_by: r.reference("deletedBy").map(str::to_owned),
            contributors: r
                .references("contributors")
                .into_iter()
                .map(str::to_owned)
                .collect(),
            orientation: r.int("orientation"),
            duration_ms: r.field("duration").and_then(|f| {
                f.value.as_i64().or_else(|| {
                    f.value
                        .as_f64()
                        .filter(|d| d.is_finite())
                        .map(|d| d.round() as i64)
                })
            }),
            subtype: r.int("assetSubtype"),
            subtype_v2: r.int("assetSubtypeV2"),
            hdr_type: r.int("assetHDRType"),
            burst_id: s("burstId"),
            burst_flags: r.int("burstFlags"),
            burst_flags_ext: r.int("burstFlagsExt"),
            caption: enc::text(r, "captionEnc"),
            description: enc::text(r, "extendedDescEnc"),
            keywords: enc::keywords(r),
            location: enc::location(r),
            adjustment: s("adjustmentType").map(|kind| Adjustment {
                kind,
                creator: s("adjustmentCreatorCode"),
                render_type: r.int("adjustmentRenderType"),
                compound_version: s("adjustmentCompoundVersion"),
                source_type: r.int("adjustmentSourceType"),
            }),
            faces_version: r.int("facesVersion"),
            faces: r.bytes("faces").and_then(|b| faces::parse(&b).ok()),
            faces_fingerprint: s("facesAdjustmentsFingerprint").filter(|f| !f.is_empty()),
            adjustments_fingerprint: s("otherAdjustmentsFingerprint").filter(|f| !f.is_empty()),
            most_recent_added_date: r.int("mostRecentAddedDate"),
            resources: resources(r),
        }
    }
}

/// A `CPLMaster`: the original file and Apple's renditions of it. Several
/// assets can share one master.
#[derive(Debug, Clone, PartialEq)]
pub struct Master {
    pub record_name: String,
    pub change_tag: Option<String>,
    /// The original file name (`filenameEnc`).
    pub filename: Option<String>,
    /// Uniform Type Identifier of the original (`itemType`).
    pub item_type: Option<String>,
    pub original_orientation: Option<i64>,
    pub data_class_type: Option<i64>,
    /// When the file was created, as the importing device saw it
    /// (`originalCreationDate`); the asset's `assetDate` starts out equal.
    pub original_creation_date: Option<i64>,
    /// When it was imported into the library (`importDate`).
    pub import_date: Option<i64>,
    /// The importing app's bundle id (`importedByBundleIdentifierEnc`).
    pub imported_by_bundle_id: Option<String>,
    /// The importing app's name (`importedByDisplayNameEnc`).
    pub imported_by_name: Option<String>,
    /// The file's own metadata as Image I/O reads it (`mediaMetaDataEnc`, a
    /// property list whose `mediaMetaDataType` is `CGImageProperties`):
    /// pixel size, colour model and per-format dictionaries such as
    /// `{Exif}` and `{PNG}`.
    pub media_metadata: Option<plist::Dictionary>,
    /// In "Recently Deleted" (`isDeleted`), like its asset.
    pub trashed: bool,
    pub expunged: bool,
    /// When it leaves "Recently Deleted" for good.
    pub date_expunged: Option<i64>,
    pub contributors: Vec<String>,
    pub resources: Vec<Resource>,
}

impl Master {
    pub fn from_record(r: &Record) -> Self {
        Self {
            record_name: r.record_name.clone(),
            change_tag: r.record_change_tag.clone(),
            filename: enc::text(r, "filenameEnc"),
            item_type: r.string("itemType").map(str::to_owned),
            original_orientation: r.int("originalOrientation"),
            data_class_type: r.int("dataClassType"),
            original_creation_date: r.int("originalCreationDate"),
            import_date: r.int("importDate"),
            imported_by_bundle_id: enc::text(r, "importedByBundleIdentifierEnc"),
            imported_by_name: enc::text(r, "importedByDisplayNameEnc"),
            media_metadata: match enc::plist(r, "mediaMetaDataEnc") {
                Some(plist::Value::Dictionary(d)) => Some(d),
                _ => None,
            },
            trashed: r.flag("isDeleted").unwrap_or(false),
            expunged: r.flag("isExpunged").unwrap_or(false),
            date_expunged: r.int("dateExpunged"),
            contributors: r
                .references("contributors")
                .into_iter()
                .map(str::to_owned)
                .collect(),
            resources: resources(r),
        }
    }

    pub fn resource(&self, kind: ResourceKind) -> Option<&Resource> {
        self.resources.iter().find(|r| r.kind == kind)
    }
}

/// `albumType` of a `CPLAlbum`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AlbumKind {
    Album,
    Folder,
    Other(i64),
}

impl AlbumKind {
    fn from_code(code: i64) -> Self {
        match code {
            0 => Self::Album,
            3 => Self::Folder,
            other => Self::Other(other),
        }
    }
}

/// A user album or folder (`CPLAlbum`). Folders form a tree through
/// `parent`; top-level entries have no parent.
#[derive(Debug, Clone, PartialEq)]
pub struct Album {
    pub record_name: String,
    pub change_tag: Option<String>,
    /// `albumNameEnc`. The internal root folders have none.
    pub name: Option<String>,
    pub kind: Option<AlbumKind>,
    pub parent: Option<String>,
    pub position: Option<i64>,
    pub sort_ascending: Option<bool>,
    pub sort_type: Option<i64>,
    pub trashed: bool,
    pub expunged: bool,
}

impl Album {
    pub fn from_record(r: &Record) -> Self {
        Self {
            record_name: r.record_name.clone(),
            change_tag: r.record_change_tag.clone(),
            name: enc::text(r, "albumNameEnc"),
            kind: r.int("albumType").map(AlbumKind::from_code),
            parent: r.string("parentId").map(str::to_owned),
            position: r.int("position"),
            sort_ascending: r.flag("sortAscending"),
            sort_type: r.int("sortType"),
            trashed: r.flag("isDeleted").unwrap_or(false),
            expunged: r.flag("isExpunged").unwrap_or(false),
        }
    }

    /// One of the internal root folders, not shown to users.
    pub fn is_internal(&self) -> bool {
        matches!(self.record_name.as_str(), ROOT_FOLDER | PROJECT_ROOT_FOLDER)
    }
}

/// An asset's membership in an album (`CPLContainerRelation`).
#[derive(Debug, Clone, PartialEq)]
pub struct Membership {
    pub record_name: String,
    /// The album (`containerId`).
    pub album: Option<String>,
    /// The asset (`itemId`).
    pub asset: Option<String>,
    pub position: Option<i64>,
    /// The album's cover.
    pub key_asset: bool,
}

impl Membership {
    pub fn from_record(r: &Record) -> Self {
        let named = membership_from_name(&r.record_name);
        Self {
            record_name: r.record_name.clone(),
            album: r
                .string("containerId")
                .or(named.map(|(_, album)| album))
                .map(str::to_owned),
            asset: r
                .string("itemId")
                .or(named.map(|(asset, _)| asset))
                .map(str::to_owned),
            position: r.int("position"),
            key_asset: r.flag("isKeyAsset").unwrap_or(false),
        }
    }
}

/// Splits a membership record name, `<asset>-IN-<album>`, into the asset
/// and the album. Lets a membership be identified after it was deleted for
/// good, when only the name is left.
pub fn membership_from_name(name: &str) -> Option<(&str, &str)> {
    let (asset, album) = name.split_once("-IN-")?;
    (!asset.is_empty() && !album.is_empty()).then_some((asset, album))
}

/// A person the devices recognised (`CPLPerson`).
#[derive(Debug, Clone, PartialEq)]
pub struct Person {
    pub record_name: String,
    pub change_tag: Option<String>,
    /// `displayName`; empty for a person the user has not named.
    pub display_name: Option<String>,
    /// `personFullNameEnc`.
    pub full_name: Option<String>,
    pub person_type: Option<i64>,
    pub verified_type: Option<i64>,
    /// `detectionTypeEnc`, a property-list integer.
    pub detection_type: Option<i64>,
    pub manual_sort_order: Option<i64>,
    /// The person this one was merged into (`mergeTargetRef`); such a
    /// person (`verifiedType` -2) has no faces or crops of their own.
    pub merge_target: Option<String>,
}

impl Person {
    pub fn from_record(r: &Record) -> Self {
        Self {
            record_name: r.record_name.clone(),
            change_tag: r.record_change_tag.clone(),
            display_name: enc::text(r, "displayName"),
            full_name: enc::text(r, "personFullNameEnc"),
            person_type: r.int("personType"),
            verified_type: r.int("verifiedType"),
            detection_type: enc::plist_int(r, "detectionTypeEnc"),
            manual_sort_order: r.int("manualSortOrder"),
            merge_target: r.reference("mergeTargetRef").map(str::to_owned),
        }
    }
}

/// The picture of a person's face used as their key photo (`CPLFaceCrop`).
#[derive(Debug, Clone, PartialEq)]
pub struct FaceCrop {
    pub record_name: String,
    pub change_tag: Option<String>,
    /// The `CPLPerson` (`personRef`).
    pub person: Option<String>,
    /// `type`.
    pub crop_type: Option<i64>,
    /// A person the face was said not to be (`rejectedPersonIdentifier`).
    pub rejected_person: Option<String>,
    /// The image (`resFaceCropRes`).
    pub image: Option<Resource>,
}

impl FaceCrop {
    pub fn from_record(r: &Record) -> Self {
        Self {
            record_name: r.record_name.clone(),
            change_tag: r.record_change_tag.clone(),
            person: r.reference("personRef").map(str::to_owned),
            crop_type: r.int("type"),
            rejected_person: enc::text(r, "rejectedPersonIdentifier"),
            image: resources(r)
                .into_iter()
                .find(|res| res.kind == ResourceKind::FaceCrop),
        }
    }
}

/// The library's counters (`CPLLibraryInfo`), updated with every change.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct LibraryInfo {
    /// Every `…Count` field: `photosCount`, `videosCount`,
    /// `hiddenPhotosCount`, `albumsCount`, `irisCount` (Live Photos), …
    pub counts: BTreeMap<String, i64>,
    pub feature_version: Option<i64>,
    pub library_info_version: Option<i64>,
}

impl LibraryInfo {
    pub fn from_record(r: &Record) -> Self {
        Self {
            counts: r
                .fields
                .keys()
                .filter(|k| k.ends_with("Count"))
                .filter_map(|k| Some((k.clone(), r.int(k)?)))
                .collect(),
            feature_version: r.int("featureVersion"),
            library_info_version: r.int("libraryInfoVersion"),
        }
    }

    pub fn count(&self, name: &str) -> Option<i64> {
        self.counts.get(name).copied()
    }
}

/// What one record means for a copy of the library.
#[derive(Debug, Clone, PartialEq)]
pub enum Change {
    Asset(Box<Asset>),
    Master(Box<Master>),
    Album(Album),
    Membership(Membership),
    Person(Person),
    FaceCrop(FaceCrop),
    LibraryInfo(LibraryInfo),
    /// Deleted for good: only the name is left, not even the type. A name
    /// of the form `<asset>-IN-<album>` was an album membership (see
    /// [`membership_from_name`]).
    Purged {
        record_name: String,
    },
    /// A record type a library copy does not need, such as `CPLJobStatus`,
    /// `CPLMemory` or `CPLSuggestion`.
    Other {
        record_type: String,
    },
    /// Not a record but a per-record error, for example `NOT_FOUND` from a
    /// lookup. Says nothing about whether the record was deleted.
    Unavailable {
        record_name: String,
        code: String,
        reason: Option<String>,
    },
}

/// Classifies one record. Records still in the trash ("Recently Deleted")
/// come back as their own type with `trashed` set.
pub fn classify(record: &Record) -> Change {
    if let Some(code) = &record.server_error_code {
        return Change::Unavailable {
            record_name: record.record_name.clone(),
            code: code.clone(),
            reason: record.reason.clone(),
        };
    }
    let Some(kind) = record.record_type.as_deref() else {
        return Change::Purged {
            record_name: record.record_name.clone(),
        };
    };
    if record.deleted {
        return Change::Purged {
            record_name: record.record_name.clone(),
        };
    }
    match kind {
        record_type::ASSET => Change::Asset(Box::new(Asset::from_record(record))),
        record_type::MASTER => Change::Master(Box::new(Master::from_record(record))),
        record_type::ALBUM => Change::Album(Album::from_record(record)),
        record_type::CONTAINER_RELATION => Change::Membership(Membership::from_record(record)),
        record_type::PERSON => Change::Person(Person::from_record(record)),
        record_type::FACE_CROP => Change::FaceCrop(FaceCrop::from_record(record)),
        record_type::LIBRARY_INFO => Change::LibraryInfo(LibraryInfo::from_record(record)),
        other => Change::Other {
            record_type: other.to_owned(),
        },
    }
}

#[cfg(test)]
mod tests {
    use base64::Engine;
    use base64::engine::general_purpose::STANDARD as BASE64;
    use serde_json::json;

    use super::*;

    fn record(v: Value) -> Record {
        serde_json::from_value(v).unwrap()
    }

    fn b64(s: &str) -> String {
        BASE64.encode(s.as_bytes())
    }

    fn bplist(value: plist::Value) -> String {
        let mut out = Vec::new();
        value.to_writer_binary(&mut out).unwrap();
        BASE64.encode(out)
    }

    fn asset_file(size: u64) -> Value {
        json!({
            "size": size,
            "downloadURL": "https://files.example.invalid/B/abc/${f}?o=x&e=1700000900",
            "fileChecksum": "Ab6hPhp1gE5oTJRFM9H59W9cu5Kq",
            "referenceChecksum": "AW2cWT2PxzWixMKuuNMTHJ8CJ3sH",
            "wrappingKey": "AAAAAAAAAAAAAAAAAAAAAA==",
        })
    }

    #[test]
    fn reads_albums_and_folders() {
        let folder = record(json!({
            "recordName": "11111111-2222-4333-8444-555555555555",
            "recordType": "CPLAlbum",
            "recordChangeTag": "a1",
            "fields": {
                "albumNameEnc": {"type": "ENCRYPTED_BYTES", "value": b64("Trips")},
                "albumType": {"type": "INT64", "value": 3},
                "isDeleted": {"type": "INT64", "value": 0},
                "position": {"type": "INT64", "value": 1024},
                "sortAscending": {"type": "INT64", "value": 1},
                "sortType": {"type": "INT64", "value": 0},
            },
        }));
        let Change::Album(f) = classify(&folder) else {
            panic!("not an album")
        };
        assert_eq!(f.name.as_deref(), Some("Trips"));
        assert_eq!(f.kind, Some(AlbumKind::Folder));
        assert_eq!(f.parent, None);
        assert_eq!(f.sort_ascending, Some(true));
        assert!(!f.trashed && !f.is_internal());

        // Without remapEnums the types are spelled NUMBER_INT64.
        let album = record(json!({
            "recordName": "66666666-7777-4888-9999-000000000000",
            "recordType": "CPLAlbum",
            "fields": {
                "albumNameEnc": {"type": "ENCRYPTED_BYTES", "value": b64("Été 2019")},
                "albumType": {"type": "NUMBER_INT64", "value": 0},
                "parentId": {"type": "STRING", "value": "11111111-2222-4333-8444-555555555555"},
            },
        }));
        let Change::Album(a) = classify(&album) else {
            panic!("not an album")
        };
        assert_eq!(a.name.as_deref(), Some("Été 2019"));
        assert_eq!(a.kind, Some(AlbumKind::Album));
        assert_eq!(a.parent.as_deref(), Some(f.record_name.as_str()));

        let root = record(json!({
            "recordName": ROOT_FOLDER,
            "recordType": "CPLAlbum",
            "fields": {"albumType": {"type": "INT64", "value": 3}},
        }));
        let Change::Album(r) = classify(&root) else {
            panic!("not an album")
        };
        assert!(r.is_internal());
        assert_eq!(r.name, None);
    }

    #[test]
    fn reads_people_and_face_crops() {
        let person = record(json!({
            "recordName": "aaaaaaaa-bbbb-4ccc-8ddd-eeeeeeeeeeee",
            "recordType": "CPLPerson",
            "fields": {
                "displayName": {"type": "ENCRYPTED_BYTES", "value": ""},
                "personFullNameEnc": {"type": "ENCRYPTED_BYTES", "value": b64("Alex Example")},
                "detectionTypeEnc": {"type": "ENCRYPTED_BYTES", "value": bplist(1.into())},
                "personType": {"type": "INT64", "value": 0},
                "verifiedType": {"type": "INT64", "value": 2},
                "manualSortOrder": {"type": "INT64", "value": 1024},
            },
        }));
        let Change::Person(p) = classify(&person) else {
            panic!("not a person")
        };
        assert_eq!(p.display_name, None);
        assert_eq!(p.full_name.as_deref(), Some("Alex Example"));
        assert_eq!(p.detection_type, Some(1));
        assert_eq!(p.verified_type, Some(2));

        let crop = record(json!({
            "recordName": "ffffffff-0000-4111-8222-333333333333",
            "recordType": "CPLFaceCrop",
            "fields": {
                "personRef": {"type": "REFERENCE", "value": {
                    "recordName": "aaaaaaaa-bbbb-4ccc-8ddd-eeeeeeeeeeee", "action": "NONE",
                    "zoneID": {"zoneName": "PrimarySync"}}},
                "resFaceCropRes": {"type": "ASSETID", "value": asset_file(2048)},
                "resFaceCropFileSize": {"type": "INT64", "value": 2048},
                "resFaceCropFingerprint": {"type": "STRING", "value": "Ab6hPhp1gE5oTJRFM9H59W9cu5Kq"},
                "type": {"type": "INT64", "value": 12},
            },
        }));
        let Change::FaceCrop(c) = classify(&crop) else {
            panic!("not a face crop")
        };
        assert_eq!(c.person.as_deref(), Some(p.record_name.as_str()));
        let image = c.image.unwrap();
        assert_eq!(image.size(), Some(2048));
        assert_eq!(image.file.url_expires_at(), Some(1_700_000_900));
        assert_eq!(image.file.checksum().unwrap().kind(), 1);
        let debug = format!("{image:?}");
        assert!(!debug.contains("example.invalid") && !debug.contains("AAAAAAAA"));
        assert_eq!(c.rejected_person, None);
    }

    #[test]
    fn reads_merged_people_and_crops_of_a_rejected_face() {
        let merged = record(json!({
            "recordName": "11111111-bbbb-4ccc-8ddd-eeeeeeeeeeee",
            "recordType": "CPLPerson",
            "fields": {
                "verifiedType": {"type": "INT64", "value": -2},
                "mergeTargetRef": {"type": "REFERENCE", "value": {
                    "recordName": "aaaaaaaa-bbbb-4ccc-8ddd-eeeeeeeeeeee", "action": "NONE",
                    "zoneID": {"zoneName": "PrimarySync"}}},
            },
        }));
        let Change::Person(p) = classify(&merged) else {
            panic!("not a person")
        };
        assert_eq!(
            p.merge_target.as_deref(),
            Some("aaaaaaaa-bbbb-4ccc-8ddd-eeeeeeeeeeee")
        );
        let crop = record(json!({
            "recordName": "ffffffff-0000-4111-8222-444444444444",
            "recordType": "CPLFaceCrop",
            "fields": {
                "rejectedPersonIdentifier": {"type": "ENCRYPTED_BYTES",
                    "value": b64("aaaaaaaa-bbbb-4ccc-8ddd-eeeeeeeeeeee")},
                "type": {"type": "INT64", "value": 5},
            },
        }));
        let Change::FaceCrop(c) = classify(&crop) else {
            panic!("not a face crop")
        };
        assert_eq!(
            c.rejected_person.as_deref(),
            Some("aaaaaaaa-bbbb-4ccc-8ddd-eeeeeeeeeeee")
        );
        assert_eq!(c.person, None);
    }

    #[test]
    fn reads_who_is_in_a_photo_and_which_version_they_were_found_on() {
        use super::super::faces::tests::{Writer, face_bytes};
        let faces = Writer::default()
            .int(1, 1)
            .bytes(
                2,
                &face_bytes(Some("aaaaaaaa-bbbb-4ccc-8ddd-eeeeeeeeeeee"), 0.4, 0.6, 0.1),
            )
            .bytes(2, &face_bytes(None, 0.7, 0.5, 0.05))
            .0;
        let base = |fields: Value| {
            record(json!({
                "recordName": "AAAAAAAA-0000-4000-8000-000000000001",
                "recordType": "CPLAsset",
                "fields": fields,
            }))
        };
        let a = Asset::from_record(&base(json!({
            "faces": {"type": "ENCRYPTED_BYTES", "value": BASE64.encode(&faces)},
            "facesVersion": {"type": "INT64", "value": 15},
            "facesAdjustmentsFingerprint": {"type": "STRING", "value": "AbCdEfGhIjKlMnOpQrStUvWxYz01"},
            "otherAdjustmentsFingerprint": {"type": "STRING", "value": "AbCdEfGhIjKlMnOpQrStUvWxYz01"},
            "people": {"type": "UNKNOWN_LIST", "value": []},
        })));
        let found = a.faces.unwrap();
        assert_eq!(found.faces.len(), 2);
        assert_eq!(
            found.faces[0].person.as_deref(),
            Some("aaaaaaaa-bbbb-4ccc-8ddd-eeeeeeeeeeee")
        );
        assert_eq!(a.faces_version, Some(15));
        assert_eq!(a.faces_fingerprint, a.adjustments_fingerprint);
        assert!(a.faces_fingerprint.is_some());
        // An empty field: analysed, nobody confirmed.
        let a = Asset::from_record(&base(json!({
            "faces": {"type": "ENCRYPTED_BYTES", "value": ""},
            "facesAdjustmentsFingerprint": {"type": "STRING", "value": "UNADJUSTED"},
        })));
        assert_eq!(a.faces, Some(FaceAnalysis::default()));
        assert_eq!(a.faces_fingerprint.as_deref(), Some("UNADJUSTED"));
        assert_eq!(a.adjustments_fingerprint, None);
        // No field, or one that is not a face analysis (encrypted, say).
        assert_eq!(Asset::from_record(&base(json!({}))).faces, None);
        let a = Asset::from_record(&base(json!({
            "faces": {"type": "ENCRYPTED_BYTES", "value": BASE64.encode([0xff; 16])},
        })));
        assert_eq!(a.faces, None);
    }

    #[test]
    fn reads_library_counts_and_ignores_job_status() {
        let info = record(json!({
            "recordName": "PrimarySync-0000-LI",
            "recordType": "CPLLibraryInfo",
            "fields": {
                "photosCount": {"type": "INT64", "value": 12},
                "videosCount": {"type": "INT64", "value": 3},
                "irisCount": {"type": "INT64", "value": 2},
                "featureVersion": {"type": "INT64", "value": 21},
                "lastSyncedToken": {"type": "STRING", "value": ""},
            },
        }));
        let Change::LibraryInfo(i) = classify(&info) else {
            panic!("not library info")
        };
        assert_eq!(i.count("photosCount"), Some(12));
        assert_eq!(i.counts.len(), 3);
        assert_eq!(i.feature_version, Some(21));

        let job = record(json!({
            "recordName": "PrimarySync-0000-JS",
            "recordType": "CPLJobStatus",
            "fields": {"result": {"type": "BYTES", "value": "CgA="}},
        }));
        assert_eq!(
            classify(&job),
            Change::Other {
                record_type: "CPLJobStatus".into()
            }
        );
    }

    #[test]
    fn reads_purged_records_and_memberships() {
        let gone = record(json!({
            "recordName": "12345678-aaaa-4bbb-8ccc-1234567890ab-IN-abcdefab-1111-4222-8333-444444444444",
            "recordType": null,
            "deleted": true,
            "recordChangeTag": "z9",
        }));
        let Change::Purged { record_name } = classify(&gone) else {
            panic!("not purged")
        };
        let (asset, album) = membership_from_name(&record_name).unwrap();
        assert_eq!(asset, "12345678-aaaa-4bbb-8ccc-1234567890ab");
        assert_eq!(album, "abcdefab-1111-4222-8333-444444444444");
        assert_eq!(membership_from_name("plain-name"), None);

        // A lookup of a missing name is an error, not a deletion.
        let missing = record(json!({
            "recordName": "no-such-record",
            "serverErrorCode": "NOT_FOUND",
            "reason": "Record not found",
        }));
        assert!(matches!(
            classify(&missing),
            Change::Unavailable { ref code, .. } if code == "NOT_FOUND"
        ));

        let rel = record(json!({
            "recordName": "a1-IN-b2",
            "recordType": "CPLContainerRelation",
            "fields": {
                "isKeyAsset": {"type": "INT64", "value": 1},
                "position": {"type": "INT64", "value": 2048},
            },
        }));
        let Change::Membership(m) = classify(&rel) else {
            panic!("not a membership")
        };
        assert_eq!(
            (m.asset.as_deref(), m.album.as_deref()),
            (Some("a1"), Some("b2"))
        );
        assert!(m.key_asset);
    }

    #[test]
    fn reads_assets_and_masters() {
        let master = record(json!({
            "recordName": "AYmadeUpMasterRecordName01",
            "recordType": "CPLMaster",
            "fields": {
                "filenameEnc": {"type": "ENCRYPTED_BYTES", "value": b64("IMG_0001.HEIC")},
                "itemType": {"type": "STRING", "value": "public.heic"},
                "resOriginalRes": {"type": "ASSETID", "value": asset_file(1_234_567)},
                "resOriginalFileType": {"type": "STRING", "value": "public.heic"},
                "resOriginalWidth": {"type": "INT64", "value": 4032},
                "resOriginalHeight": {"type": "INT64", "value": 3024},
                "resOriginalVidComplRes": {"type": "ASSETID", "value": asset_file(2_000_000)},
                "resOriginalVidComplFileType": {"type": "STRING", "value": "com.apple.quicktime-movie"},
                "resJPEGThumbRes": {"type": "ASSETID", "value": asset_file(9_000)},
                "resJPEGThumbFileType": {"type": "STRING", "value": "public.jpeg"},
            },
        }));
        let Change::Master(m) = classify(&master) else {
            panic!("not a master")
        };
        assert_eq!(m.filename.as_deref(), Some("IMG_0001.HEIC"));
        assert_eq!(m.resources.len(), 3);
        let original = m.resource(ResourceKind::Original).unwrap();
        assert_eq!((original.width, original.height), (Some(4032), Some(3024)));
        assert!(m.resource(ResourceKind::OriginalVideoComplement).is_some());

        let asset = record(json!({
            "recordName": "0f0f0f0f-1e1e-4d2d-8c3c-4b4b4b4b4b4b",
            "recordType": "CPLAsset",
            "fields": {
                "masterRef": {"type": "REFERENCE", "value": {"recordName": "AYmadeUpMasterRecordName01", "action": "DELETE_SELF"}},
                "assetDate": {"type": "TIMESTAMP", "value": 1_600_000_000_000_i64},
                "addedDate": {"type": "TIMESTAMP", "value": 1_600_000_100_000_i64},
                "timeZoneOffset": {"type": "INT64", "value": 3600},
                "isFavorite": {"type": "INT64", "value": 1},
                "isHidden": {"type": "INT64", "value": 0},
                "captionEnc": {"type": "ENCRYPTED_BYTES", "value": b64("Harbour at dusk")},
                "keywordsEnc": {"type": "ENCRYPTED_BYTES", "value": bplist(plist::Value::Array(vec!["boats".into()]))},
                "adjustmentType": {"type": "STRING", "value": "com.apple.photo"},
                "adjustmentCreatorCode": {"type": "STRING", "value": "com.apple.mobileslideshow"},
                "duration": {"type": "DOUBLE", "value": 0.0},
                "resJPEGFullRes": {"type": "ASSETID", "value": asset_file(800_000)},
                "resJPEGFullFileType": {"type": "STRING", "value": "public.jpeg"},
            },
        }));
        let Change::Asset(a) = classify(&asset) else {
            panic!("not an asset")
        };
        assert_eq!(a.master.as_deref(), Some(m.record_name.as_str()));
        assert_eq!(a.asset_date, Some(1_600_000_000_000));
        assert_eq!(a.time_zone_offset, Some(3600));
        assert!(a.favorite && !a.hidden && !a.trashed);
        assert_eq!(a.caption.as_deref(), Some("Harbour at dusk"));
        assert_eq!(a.keywords, vec!["boats"]);
        assert_eq!(a.adjustment.as_ref().unwrap().kind, "com.apple.photo");
        assert_eq!(a.resources[0].kind, ResourceKind::JpegFull);

        // In the trash: still a full record, with isDeleted set.
        let trashed = record(json!({
            "recordName": "0f0f0f0f-1e1e-4d2d-8c3c-4b4b4b4b4b4b",
            "recordType": "CPLAsset",
            "deleted": false,
            "fields": {
                "isDeleted": {"type": "INT64", "value": 1},
                "masterRef": {"type": "REFERENCE", "value": {"recordName": "AYmadeUpMasterRecordName01"}},
                "isFavorite": null,
            },
        }));
        let Change::Asset(t) = classify(&trashed) else {
            panic!("not an asset")
        };
        assert!(t.trashed && !t.favorite);
    }

    #[test]
    fn reads_a_trashed_still_image() {
        let mut meta = plist::Dictionary::new();
        meta.insert("PixelWidth".into(), 1200.into());
        meta.insert("PixelHeight".into(), 800.into());
        let mut exif = plist::Dictionary::new();
        exif.insert("PixelXDimension".into(), 1200.into());
        meta.insert("{Exif}".into(), plist::Value::Dictionary(exif));
        let int = |v: i64| json!({"type": "INT64", "value": v});
        let master = record(json!({
            "recordName": "AYanotherMadeUpMasterName2",
            "recordType": "CPLMaster",
            "recordChangeTag": "m2",
            "fields": {
                "filenameEnc": {"type": "ENCRYPTED_BYTES", "value": b64("Capture 7.png")},
                "itemType": {"type": "STRING", "value": "public.png"},
                "dataClassType": int(1),
                "originalOrientation": int(1),
                "originalCreationDate": {"type": "TIMESTAMP", "value": 1_500_000_000_000_i64},
                "importDate": {"type": "TIMESTAMP", "value": 1_500_000_500_000_i64},
                "importedBy": int(5),
                "importedByBundleIdentifierEnc": {"type": "ENCRYPTED_BYTES", "value": b64("org.example.importer")},
                "importedByDisplayNameEnc": {"type": "ENCRYPTED_BYTES", "value": b64("Importer")},
                "mediaMetaDataEnc": {"type": "ENCRYPTED_BYTES", "value": bplist(plist::Value::Dictionary(meta))},
                "mediaMetaDataType": {"type": "STRING", "value": "CGImageProperties"},
                "isDeleted": int(1),
                "dateExpunged": {"type": "TIMESTAMP", "value": 1_502_592_500_000_i64},
                "videoFrameRate": int(0),
                "resOriginalRes": {"type": "ASSETID", "value": asset_file(50_000)},
                "resOriginalFileSize": int(50_000),
                "resOriginalFileType": {"type": "STRING", "value": "public.png"},
                "resOriginalWidth": int(1200),
                "resOriginalHeight": int(800),
                "resJPEGThumbRes": {"type": "ASSETID", "value": asset_file(9_000)},
                "resJPEGThumbFileSize": int(9_000),
                "resJPEGThumbFileType": {"type": "STRING", "value": "public.jpeg"},
                "resJPEGThumbWidth": int(509),
                "resJPEGThumbHeight": int(339),
            },
        }));
        let Change::Master(m) = classify(&master) else {
            panic!("not a master")
        };
        assert!(m.trashed && !m.expunged);
        assert_eq!(m.date_expunged, Some(1_502_592_500_000));
        assert_eq!(m.original_creation_date, Some(1_500_000_000_000));
        assert_eq!(
            m.imported_by_bundle_id.as_deref(),
            Some("org.example.importer")
        );
        assert_eq!(m.imported_by_name.as_deref(), Some("Importer"));
        let meta = m.media_metadata.as_ref().unwrap();
        assert_eq!(
            meta.get("PixelWidth")
                .and_then(plist::Value::as_unsigned_integer),
            Some(1200)
        );
        assert!(meta.get("{Exif}").is_some());
        let thumb = m.resource(ResourceKind::JpegThumb).unwrap();
        assert_eq!(
            (thumb.width, thumb.height, thumb.size()),
            (Some(509), Some(339), Some(9_000))
        );

        let asset = record(json!({
            "recordName": "13579BDF-2468-4ACE-8BDF-0123456789AB",
            "recordType": "CPLAsset",
            "fields": {
                "masterRef": {"type": "REFERENCE", "value": {
                    "recordName": "AYanotherMadeUpMasterName2", "action": "DELETE_SELF",
                    "zoneID": {"zoneName": "PrimarySync"}}},
                "assetDate": {"type": "TIMESTAMP", "value": 1_500_000_000_000_i64},
                "addedDate": {"type": "TIMESTAMP", "value": 1_500_000_500_000_i64},
                "mostRecentAddedDate": {"type": "TIMESTAMP", "value": 1_500_000_600_000_i64},
                "timeZoneOffset": int(0),
                "timeZoneNameEnc": {"type": "ENCRYPTED_BYTES", "value": b64("Europe/Lisbon")},
                "keywordsEnc": {"type": "ENCRYPTED_BYTES", "value": bplist(plist::Value::Array(vec![]))},
                "isFavorite": int(0),
                "isHidden": int(0),
                "isDeleted": int(1),
                "isExpunged": int(0),
                "trashReason": int(1),
                "dateExpunged": {"type": "TIMESTAMP", "value": 1_502_592_500_000_i64},
                "duration": int(0),
                "assetSubtype": int(0),
                "assetSubtypeV2": int(3),
                "adjustmentRenderType": int(0),
                "adjustmentSourceType": int(0),
                "facesVersion": int(0),
                "people": {"type": "UNKNOWN_LIST", "value": []},
            },
        }));
        let Change::Asset(a) = classify(&asset) else {
            panic!("not an asset")
        };
        assert!(a.trashed && !a.expunged && !a.hidden && !a.favorite);
        assert_eq!(a.trash_reason, Some(1));
        assert_eq!(a.time_zone_name.as_deref(), Some("Europe/Lisbon"));
        assert!(a.keywords.is_empty());
        assert_eq!(a.duration_ms, Some(0));
        assert_eq!(a.subtype_v2, Some(3));
        assert_eq!(
            a.adjustment, None,
            "render and source types alone are no edit"
        );
        assert_eq!(a.faces_version, Some(0));
        assert_eq!(a.most_recent_added_date, Some(1_500_000_600_000));
        assert!(a.resources.is_empty());

        // A record deleted for good carries nothing but its name.
        let gone = record(json!({"recordName": "AYanotherMadeUpMasterName2", "deleted": true}));
        assert!(matches!(classify(&gone), Change::Purged { .. }));
    }

    #[test]
    fn a_videos_duration_is_in_milliseconds() {
        let video = |duration: Value| {
            let r = record(json!({
                "recordName": "2468ACE0-1357-4BDF-8ACE-13579BDF0246",
                "recordType": "CPLAsset",
                "fields": {
                    "masterRef": {"type": "REFERENCE", "value": {
                        "recordName": "AYmadeUpVideoMasterName003", "action": "DELETE_SELF"}},
                    "assetDate": {"type": "TIMESTAMP", "value": 1_600_000_000_000_i64},
                    "duration": duration,
                },
            }));
            let Change::Asset(a) = classify(&r) else {
                panic!("not an asset")
            };
            a.duration_ms
        };
        // How iCloud sends it: a clip of 4.25 seconds.
        assert_eq!(video(json!({"type": "INT64", "value": 4250})), Some(4250));
        // Never seen: the same unit, rounded to the millisecond.
        assert_eq!(
            video(json!({"type": "DOUBLE", "value": 4250.6})),
            Some(4251)
        );
        assert_eq!(video(json!({"type": "INT64", "value": null})), None);
    }
}
