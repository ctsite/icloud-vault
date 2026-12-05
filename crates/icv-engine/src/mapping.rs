//! From iCloud's records to the catalog's input types.
//!
//! The catalog does not know Apple's protocol; this module decides what a
//! record means for the copy of the library: which kind of item, which
//! files exist and which of them the account wants, where each file goes
//! (the backup folder or the cache). The raw record is kept, without its
//! pre-signed download URLs and wrapping keys.

use icv_catalog::{
    AlbumRecord, AssetRecord, Destination, FaceCropRecord, FaceRecord, FileKind, Location,
    MasterRecord, MediaFlags, MediaKind, MembershipRecord, PersonRecord, RawRecord, RecordChange,
    RemoteFile,
};
use icv_icloud::photos::faces::{Face, FaceAnalysis};
use icv_icloud::photos::records::{
    Album, AlbumKind, Asset, FaceCrop, LibraryInfo, Master, Membership, Person, Resource,
    ResourceKind,
};
use icv_icloud::photos::{Change, Record, classify};
use icv_media::{FileType, MediaClass};
use serde_json::{Value, json};

use crate::config::Versions;

/// The version of this mapping. Raising it makes the catalog rewrite rows
/// on their next delivery even when their change tag is the same, and the
/// server read the kept records again ([`reparse`]) for what the new
/// version adds. 2: who is in a photo, merged people, face crops of a face
/// said not to be someone.
pub const EXTRACT_VERSION: i64 = 2;

/// `assetSubtypeV2` of every screenshot seen so far. Other values are not
/// known yet.
const SUBTYPE_V2_SCREENSHOT: i64 = 3;

/// What one record became.
#[derive(Debug, Clone, PartialEq)]
pub enum Mapped {
    Change(RecordChange),
    /// A record type the copy does not need (`CPLJobStatus`, memories, ...).
    Ignored,
    /// A per-record error, for example a lookup of a missing name.
    Unavailable,
}

/// Maps one record.
pub fn map_record(record: &Record, versions: &Versions) -> Mapped {
    match classify(record) {
        Change::Asset(a) => Mapped::Change(RecordChange::Asset(Box::new(asset(
            &a,
            strip_raw(record),
            versions,
        )))),
        Change::Master(m) => Mapped::Change(RecordChange::Master(Box::new(master(
            &m,
            strip_raw(record),
            versions,
        )))),
        Change::Album(a) => Mapped::Change(RecordChange::Album(album(&a, strip_raw(record)))),
        Change::Membership(m) => match membership(&m, record, strip_raw(record)) {
            Some(m) => Mapped::Change(RecordChange::Membership(m)),
            None => Mapped::Ignored,
        },
        Change::Person(p) => Mapped::Change(RecordChange::Person(Box::new(person(
            &p,
            strip_raw(record),
        )))),
        Change::FaceCrop(f) => {
            Mapped::Change(RecordChange::FaceCrop(face_crop(&f, strip_raw(record))))
        }
        Change::LibraryInfo(i) => Mapped::Change(RecordChange::LibraryInfo(library_info(&i))),
        Change::Purged { record_name } => Mapped::Change(RecordChange::Gone { record_name }),
        Change::Other { .. } => Mapped::Ignored,
        Change::Unavailable { .. } => Mapped::Unavailable,
    }
}

/// A kept record as the current mapping reads it, for what a newer
/// version adds to rows written by an older one ([`EXTRACT_VERSION`]):
/// without its raw JSON (it is kept already) and with the files the
/// default options want (files are not taken from it).
pub fn reparse(raw: &RawRecord) -> Option<RecordChange> {
    let record: Record = serde_json::from_str(&raw.record).ok()?;
    match map_record(&record, &Versions::default()) {
        Mapped::Change(RecordChange::Asset(mut a)) => {
            a.raw = None;
            Some(RecordChange::Asset(a))
        }
        Mapped::Change(RecordChange::Person(mut p)) => {
            p.raw = None;
            Some(RecordChange::Person(p))
        }
        Mapped::Change(RecordChange::FaceCrop(mut f)) => {
            f.raw = None;
            Some(RecordChange::FaceCrop(f))
        }
        _ => None,
    }
}

/// The record as JSON, without what must not be stored: the pre-signed
/// download URLs (bearer links while they last), the wrapping keys, and a
/// person's contact details (`contactDescriptor`).
pub fn strip_raw(record: &Record) -> Option<String> {
    let mut v = serde_json::to_value(record).ok()?;
    if let Some(fields) = v.get_mut("fields").and_then(Value::as_object_mut) {
        fields.remove("contactDescriptor");
        for field in fields.values_mut() {
            if let Some(inner) = field.get_mut("value").and_then(Value::as_object_mut) {
                inner.remove("downloadURL");
                inner.remove("wrappingKey");
            }
        }
    }
    Some(v.to_string())
}

/// The kind of a file type, by its Uniform Type Identifier.
pub fn kind_of_uti(uti: Option<&str>) -> MediaKind {
    match uti.and_then(FileType::from_uti).map(FileType::class) {
        Some(MediaClass::Video) => MediaKind::Video,
        Some(MediaClass::Image | MediaClass::Raw) => MediaKind::Photo,
        _ => MediaKind::Unknown,
    }
}

fn is_raw(uti: Option<&str>) -> bool {
    uti.and_then(FileType::from_uti)
        .is_some_and(|t| t.class() == MediaClass::Raw)
}

fn remote(r: &Resource, kind: FileKind, destination: Destination, wanted: bool) -> RemoteFile {
    let int = |v: Option<u64>| v.and_then(|x| i64::try_from(x).ok());
    RemoteFile {
        kind,
        destination,
        wanted,
        uti: r.file_type.clone(),
        width: int(r.width),
        height: int(r.height),
        size: int(r.size()),
        fingerprint: r.fingerprint.clone(),
        checksum: r.file.file_checksum.clone(),
    }
}

/// Which catalog file a resource is and where it goes: on an asset the
/// full-size renditions are the edited versions (kept in the backup), on a
/// master they are only renditions.
pub fn file_kind(kind: ResourceKind, on_asset: bool) -> Option<(FileKind, Destination)> {
    use Destination::{Backup, Cache};
    Some(match kind {
        ResourceKind::Original => (FileKind::Original, Backup),
        ResourceKind::OriginalAlt => (FileKind::OriginalAlt, Backup),
        ResourceKind::OriginalVideoComplement => (FileKind::LiveVideo, Backup),
        ResourceKind::JpegFull if on_asset => (FileKind::Full, Backup),
        ResourceKind::VideoFull if on_asset => (FileKind::VideoFull, Backup),
        ResourceKind::VideoComplement => (FileKind::LiveVideoEdited, Backup),
        ResourceKind::Sidecar => (FileKind::Sidecar, Backup),
        ResourceKind::JpegFull => (FileKind::Full, Cache),
        ResourceKind::VideoFull => (FileKind::VideoFull, Cache),
        ResourceKind::JpegThumb => (FileKind::Thumb, Cache),
        ResourceKind::JpegMedium => (FileKind::Medium, Cache),
        ResourceKind::JpegLarge => (FileKind::Large, Cache),
        ResourceKind::VideoMedium => (FileKind::VideoMedium, Cache),
        ResourceKind::VideoSmall => (FileKind::VideoSmall, Cache),
        ResourceKind::FaceCrop => return None,
    })
}

/// Where each resource goes and whether the account wants it. Of Apple's
/// renditions only those the website uses: the thumbnail, the medium
/// still (or the large one without it), the medium video (or the small
/// one without it). Nothing is wanted of an item that is `gone`.
fn files(
    resources: &[Resource],
    on_asset: bool,
    versions: &Versions,
    gone: bool,
) -> Vec<RemoteFile> {
    let has = |k: ResourceKind| resources.iter().any(|r| r.kind == k);
    let has_medium_video = has(ResourceKind::VideoMedium);
    let has_medium_still = has(ResourceKind::JpegMedium);
    resources
        .iter()
        .filter_map(|r| {
            let (kind, dest) = file_kind(r.kind, on_asset)?;
            let wanted = match (kind, dest) {
                (FileKind::Original, _) => versions.originals,
                (FileKind::OriginalAlt, _) => versions.raw_pairs,
                (FileKind::LiveVideo, _) => versions.live_videos,
                (FileKind::Full | FileKind::VideoFull, Destination::Backup) => versions.edited,
                (FileKind::LiveVideoEdited, _) => versions.edited && versions.live_videos,
                (FileKind::Sidecar, _) => versions.edited,
                (
                    FileKind::Thumb | FileKind::Medium | FileKind::VideoMedium,
                    Destination::Cache,
                ) => versions.renditions,
                (FileKind::Large, Destination::Cache) => versions.renditions && !has_medium_still,
                (FileKind::VideoSmall, Destination::Cache) => {
                    versions.renditions && !has_medium_video
                }
                _ => false,
            };
            Some(remote(r, kind, dest, wanted && !gone))
        })
        .collect()
}

/// The download URLs a record carries, by catalog file kind, with when
/// each stops working (seconds since the epoch).
pub fn urls_of(record: &Record) -> Vec<(FileKind, String, Option<i64>)> {
    let on_asset = record.record_type.as_deref() == Some("CPLAsset");
    icv_icloud::photos::records::resources(record)
        .into_iter()
        .filter_map(|r| {
            let (kind, _) = file_kind(r.kind, on_asset)?;
            let expires = r.file.url_expires_at();
            Some((kind, r.file.download_url?, expires))
        })
        .collect()
}

/// Maps a `CPLAsset`.
pub fn asset(a: &Asset, raw: Option<String>, versions: &Versions) -> AssetRecord {
    // An item first seen expunged has nothing left to download; one first
    // seen in Recently Deleted is downloaded unless the account says not.
    let gone = a.expunged || (a.trashed && !versions.recently_deleted);
    let mut flags = MediaFlags::empty();
    if a.subtype_v2 == Some(SUBTYPE_V2_SCREENSHOT) {
        flags = flags | MediaFlags::SCREENSHOT;
    }
    if a.burst_id.is_some() {
        flags = flags | MediaFlags::BURST;
    }
    if a.hdr_type.is_some_and(|t| t > 0) {
        flags = flags | MediaFlags::HDR;
    }
    if a.adjustment
        .as_ref()
        .is_some_and(|x| x.kind == "com.apple.video.slomo")
    {
        flags = flags | MediaFlags::SLOW_MOTION;
    }
    // A duration says video; otherwise the master's type decides (the
    // catalog takes it from the master whichever arrives first).
    let duration_ms = a.duration_ms.filter(|d| *d > 0);
    let media_kind = if duration_ms.is_some() {
        MediaKind::Video
    } else {
        MediaKind::Unknown
    };
    let edited_full = a
        .resources
        .iter()
        .find(|r| matches!(r.kind, ResourceKind::JpegFull | ResourceKind::VideoFull));
    let dim = |v: Option<u64>| v.and_then(|x| i64::try_from(x).ok());
    AssetRecord {
        record_name: a.record_name.clone(),
        change_tag: a.change_tag.clone(),
        master_record: a.master.clone(),
        taken_at: a.asset_date,
        added_at: a.added_date,
        tz_offset: a.time_zone_offset,
        tz_name: a.time_zone_name.clone(),
        favorite: a.favorite,
        hidden: a.hidden,
        trashed: a.trashed,
        expunged: a.expunged,
        date_expunged: a.date_expunged,
        media_kind,
        flags,
        width: edited_full.and_then(|r| dim(r.width)),
        height: edited_full.and_then(|r| dim(r.height)),
        orientation: a.orientation,
        duration_ms,
        title: a.caption.clone(),
        description: a.description.clone(),
        keywords: a.keywords.clone(),
        location: a.location.as_ref().map(|l| Location {
            latitude: l.latitude,
            longitude: l.longitude,
            altitude: l.altitude,
        }),
        burst_id: a.burst_id.clone(),
        burst_flags: a.burst_flags,
        subtype: a.subtype,
        subtype_v2: a.subtype_v2,
        hdr_type: a.hdr_type,
        adjustment: a.adjustment.as_ref().map(|x| {
            json!({
                "type": x.kind,
                "creator": x.creator,
                "render_type": x.render_type,
                "compound_version": x.compound_version,
                "source_type": x.source_type,
            })
        }),
        contributors: a.contributors.clone(),
        shared: None,
        files: files(&a.resources, true, versions, gone),
        faces: a.faces.as_ref().map(faces_of).unwrap_or_default(),
        faces_version: a.faces_version,
        faces_fingerprint: a.faces_fingerprint.clone(),
        adjustments_fingerprint: a.adjustments_fingerprint.clone(),
        raw,
    }
}

/// The faces of a photo, people's and pets', for the catalog.
fn faces_of(analysis: &FaceAnalysis) -> Vec<FaceRecord> {
    let one = |f: &Face, pet: bool| FaceRecord {
        person_record: f.person.clone(),
        center_x: f.center_x,
        center_y: f.center_y,
        size: f.size,
        state: f.state.and_then(|v| i64::try_from(v).ok()),
        rejected: f.rejected.clone(),
        name_source: f.name_source.and_then(|v| i64::try_from(v).ok()),
        detection_type: f.detection_type.and_then(|v| i64::try_from(v).ok()),
        body: f.body,
        pet,
    };
    analysis
        .faces
        .iter()
        .map(|f| one(f, false))
        .chain(analysis.pets.iter().map(|f| one(f, true)))
        .collect()
}

/// Maps a `CPLMaster`.
pub fn master(m: &Master, raw: Option<String>, versions: &Versions) -> MasterRecord {
    let gone = m.expunged || (m.trashed && !versions.recently_deleted);
    let original = m.resource(ResourceKind::Original);
    let uti = m
        .item_type
        .as_deref()
        .or(original.and_then(|r| r.file_type.as_deref()));
    let mut flags = MediaFlags::empty();
    if m.resource(ResourceKind::OriginalVideoComplement).is_some() {
        flags = flags | MediaFlags::LIVE_PHOTO;
    }
    if is_raw(uti)
        || m.resource(ResourceKind::OriginalAlt)
            .is_some_and(|r| is_raw(r.file_type.as_deref()))
    {
        flags = flags | MediaFlags::RAW;
    }
    let dim = |v: Option<u64>| v.and_then(|x| i64::try_from(x).ok());
    MasterRecord {
        record_name: m.record_name.clone(),
        change_tag: m.change_tag.clone(),
        filename: m.filename.clone(),
        item_type: m.item_type.clone(),
        width: original.and_then(|r| dim(r.width)),
        height: original.and_then(|r| dim(r.height)),
        original_orientation: m.original_orientation,
        trashed: m.trashed,
        expunged: m.expunged,
        media_kind: kind_of_uti(uti),
        flags,
        files: files(&m.resources, false, versions, gone),
        raw,
    }
}

fn album(a: &Album, raw: Option<String>) -> AlbumRecord {
    AlbumRecord {
        record_name: a.record_name.clone(),
        change_tag: a.change_tag.clone(),
        name: a.name.clone(),
        kind: a.kind.map(|k| match k {
            AlbumKind::Album => 0,
            AlbumKind::Folder => 3,
            AlbumKind::Other(n) => n,
        }),
        internal: a.is_internal(),
        parent_record: a.parent.clone(),
        position: a.position,
        sort_ascending: a.sort_ascending,
        sort_type: a.sort_type,
        trashed: a.trashed,
        expunged: a.expunged,
        raw,
    }
}

fn membership(m: &Membership, record: &Record, raw: Option<String>) -> Option<MembershipRecord> {
    Some(MembershipRecord {
        record_name: m.record_name.clone(),
        change_tag: record.record_change_tag.clone(),
        album_record: m.album.clone()?,
        asset_record: m.asset.clone()?,
        position: m.position,
        is_key: m.key_asset,
        raw,
    })
}

fn person(p: &Person, raw: Option<String>) -> PersonRecord {
    PersonRecord {
        record_name: p.record_name.clone(),
        change_tag: p.change_tag.clone(),
        display_name: p.display_name.clone(),
        full_name: p.full_name.clone(),
        person_type: p.person_type,
        verified_type: p.verified_type,
        detection_type: p.detection_type,
        manual_sort_order: p.manual_sort_order,
        merge_target: p.merge_target.clone(),
        raw,
    }
}

fn face_crop(f: &FaceCrop, raw: Option<String>) -> FaceCropRecord {
    let image = f.image.as_ref();
    FaceCropRecord {
        record_name: f.record_name.clone(),
        change_tag: f.change_tag.clone(),
        person_record: f.person.clone(),
        crop_type: f.crop_type,
        rejected_person: f.rejected_person.clone(),
        image_size: image
            .and_then(|r| r.size())
            .and_then(|s| i64::try_from(s).ok()),
        image_fingerprint: image.and_then(|r| r.fingerprint.clone()),
        image_checksum: image.and_then(|r| r.file.file_checksum.clone()),
        raw,
    }
}

fn library_info(i: &LibraryInfo) -> Value {
    json!({
        "counts": i.counts,
        "feature_version": i.feature_version,
        "library_info_version": i.library_info_version,
    })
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

    fn file(size: u64) -> Value {
        json!({
            "size": size,
            "downloadURL": "https://files.example.invalid/x/${f}?e=1700000900",
            "fileChecksum": "Ab6hPhp1gE5oTJRFM9H59W9cu5Kq",
            "wrappingKey": "AAAAAAAAAAAAAAAAAAAAAA==",
        })
    }

    fn int(v: i64) -> Value {
        json!({"type": "INT64", "value": v})
    }

    fn master_json(live: bool, deleted: Option<(i64, i64)>) -> Value {
        let mut fields = json!({
            "filenameEnc": {"type": "ENCRYPTED_BYTES", "value": BASE64.encode("IMG_0001.HEIC")},
            "itemType": {"type": "STRING", "value": "public.heic"},
            "resOriginalRes": {"type": "ASSETID", "value": file(2_000_000)},
            "resOriginalFileType": {"type": "STRING", "value": "public.heic"},
            "resOriginalWidth": int(4032),
            "resOriginalHeight": int(3024),
            "resJPEGThumbRes": {"type": "ASSETID", "value": file(20_000)},
            "resJPEGThumbFileType": {"type": "STRING", "value": "public.jpeg"},
            "resJPEGMedRes": {"type": "ASSETID", "value": file(600_000)},
            "resJPEGLargeRes": {"type": "ASSETID", "value": file(900_000)},
        });
        if live {
            fields["resOriginalVidComplRes"] = json!({"type": "ASSETID", "value": file(3_000_000)});
            fields["resOriginalVidComplFileType"] =
                json!({"type": "STRING", "value": "com.apple.quicktime-movie"});
        }
        if let Some((d, e)) = deleted {
            fields["isDeleted"] = int(d);
            fields["isExpunged"] = int(e);
        }
        json!({"recordName": "AYmadeUpMaster", "recordType": "CPLMaster",
               "recordChangeTag": "m1", "fields": fields})
    }

    #[test]
    fn maps_a_master_and_strips_bearer_links() {
        let r = record(master_json(true, None));
        let Mapped::Change(RecordChange::Master(m)) = map_record(&r, &Versions::default()) else {
            panic!("not a master")
        };
        assert_eq!(m.media_kind, MediaKind::Photo);
        assert!(m.flags.contains(MediaFlags::LIVE_PHOTO));
        assert_eq!((m.width, m.height), (Some(4032), Some(3024)));
        let kinds: Vec<_> = m
            .files
            .iter()
            .map(|f| (f.kind, f.destination, f.wanted))
            .collect();
        assert!(kinds.contains(&(FileKind::Original, Destination::Backup, true)));
        assert!(kinds.contains(&(FileKind::LiveVideo, Destination::Backup, true)));
        assert!(kinds.contains(&(FileKind::Thumb, Destination::Cache, true)));
        assert!(kinds.contains(&(FileKind::Medium, Destination::Cache, true)));
        // The large rendition only when there is no medium one.
        assert!(kinds.contains(&(FileKind::Large, Destination::Cache, false)));
        let raw = m.raw.unwrap();
        assert!(!raw.contains("downloadURL") && !raw.contains("wrappingKey"));
        assert!(raw.contains("fileChecksum"));
    }

    #[test]
    fn versions_decide_what_is_wanted() {
        let r = record(master_json(true, None));
        let v = Versions {
            live_videos: false,
            renditions: false,
            ..Versions::default()
        };
        let Mapped::Change(RecordChange::Master(m)) = map_record(&r, &v) else {
            panic!()
        };
        for f in &m.files {
            assert_eq!(f.wanted, f.kind == FileKind::Original, "{:?}", f.kind);
        }
    }

    #[test]
    fn nothing_is_wanted_of_an_item_first_seen_expunged() {
        let r = record(master_json(false, Some((1, 1))));
        let Mapped::Change(RecordChange::Master(m)) = map_record(&r, &Versions::default()) else {
            panic!()
        };
        assert!(m.expunged && m.files.iter().all(|f| !f.wanted));
        // In Recently Deleted: still wanted, unless the account says not.
        let r = record(master_json(false, Some((1, 0))));
        let Mapped::Change(RecordChange::Master(m)) = map_record(&r, &Versions::default()) else {
            panic!()
        };
        assert!(m.files.iter().any(|f| f.wanted));
        let v = Versions {
            recently_deleted: false,
            ..Versions::default()
        };
        let Mapped::Change(RecordChange::Master(m)) = map_record(&r, &v) else {
            panic!()
        };
        assert!(m.files.iter().all(|f| !f.wanted));
    }

    #[test]
    fn maps_assets_with_edits_and_screenshots() {
        let r = record(json!({
            "recordName": "0F0F0F0F-1E1E-4D2D-8C3C-4B4B4B4B4B4B",
            "recordType": "CPLAsset",
            "recordChangeTag": "a1",
            "fields": {
                "masterRef": {"type": "REFERENCE", "value": {"recordName": "AYmadeUpMaster"}},
                "assetDate": {"type": "TIMESTAMP", "value": 1_600_000_000_000_i64},
                "timeZoneOffset": int(3600),
                "isFavorite": int(1),
                "isHidden": int(0),
                "assetSubtypeV2": int(3),
                "duration": int(0),
                "adjustmentType": {"type": "STRING", "value": "com.apple.photo"},
                "resJPEGFullRes": {"type": "ASSETID", "value": file(800_000)},
                "resJPEGFullFileType": {"type": "STRING", "value": "public.jpeg"},
                "resJPEGFullWidth": int(4000),
                "resJPEGFullHeight": int(3000),
            }
        }));
        let Mapped::Change(RecordChange::Asset(a)) = map_record(&r, &Versions::default()) else {
            panic!("not an asset")
        };
        assert_eq!(a.media_kind, MediaKind::Unknown, "the master decides");
        assert!(a.flags.contains(MediaFlags::SCREENSHOT));
        assert!(a.favorite && a.adjustment.is_some());
        assert_eq!((a.width, a.height), (Some(4000), Some(3000)));
        assert_eq!(a.files.len(), 1);
        assert_eq!(
            (a.files[0].kind, a.files[0].destination, a.files[0].wanted),
            (FileKind::Full, Destination::Backup, true)
        );
        assert_eq!(a.duration_ms, None);
    }

    #[test]
    fn a_videos_duration_stays_in_milliseconds() {
        let r = record(json!({
            "recordName": "1E1E1E1E-2D2D-4C3C-8B4B-5A5A5A5A5A5A",
            "recordType": "CPLAsset",
            "recordChangeTag": "a1",
            "fields": {
                "masterRef": {"type": "REFERENCE", "value": {"recordName": "AYmadeUpVideoMaster"}},
                "assetDate": {"type": "TIMESTAMP", "value": 1_600_000_000_000_i64},
                "duration": int(7250),
            }
        }));
        let Mapped::Change(RecordChange::Asset(a)) = map_record(&r, &Versions::default()) else {
            panic!("not an asset")
        };
        assert_eq!(a.duration_ms, Some(7250), "7.25 seconds");
        assert_eq!(a.media_kind, MediaKind::Video);
    }

    #[test]
    fn maps_deletions_and_ignores_other_types() {
        let gone = record(json!({"recordName": "X", "deleted": true}));
        assert_eq!(
            map_record(&gone, &Versions::default()),
            Mapped::Change(RecordChange::Gone {
                record_name: "X".into()
            })
        );
        let job = record(json!({"recordName": "J", "recordType": "CPLJobStatus", "fields": {}}));
        assert_eq!(map_record(&job, &Versions::default()), Mapped::Ignored);
        let rel = record(
            json!({"recordName": "a-IN-b", "recordType": "CPLContainerRelation",
                               "recordChangeTag": "r1", "fields": {"position": int(1)}}),
        );
        let Mapped::Change(RecordChange::Membership(m)) = map_record(&rel, &Versions::default())
        else {
            panic!()
        };
        assert_eq!(
            (m.asset_record.as_str(), m.album_record.as_str()),
            ("a", "b")
        );
        assert_eq!(m.change_tag.as_deref(), Some("r1"));
        let missing = record(json!({"recordName": "N", "serverErrorCode": "NOT_FOUND"}));
        assert_eq!(
            map_record(&missing, &Versions::default()),
            Mapped::Unavailable
        );
    }

    #[test]
    fn kinds_follow_the_type() {
        assert_eq!(kind_of_uti(Some("public.heic")), MediaKind::Photo);
        assert_eq!(
            kind_of_uti(Some("com.apple.quicktime-movie")),
            MediaKind::Video
        );
        assert_eq!(kind_of_uti(Some("com.adobe.raw-image")), MediaKind::Photo);
        assert_eq!(kind_of_uti(Some("public.text")), MediaKind::Unknown);
        assert_eq!(kind_of_uti(None), MediaKind::Unknown);
    }
    #[test]
    fn faces_and_merges_are_mapped_and_contact_details_left_out() {
        let faces = icv_testkit::icloud::faces_field(&[
            (Some("P-1"), 0.25, 0.75, 0.1),
            (None, 0.6, 0.4, 0.05),
        ]);
        let asset = record(json!({
            "recordName": "A1", "recordType": "CPLAsset", "recordChangeTag": "t1",
            "fields": {
                "faces": {"type": "ENCRYPTED_BYTES", "value": BASE64.encode(&faces)},
                "facesVersion": int(15),
                "facesAdjustmentsFingerprint": {"type": "STRING", "value": "UNADJUSTED"},
                "people": {"type": "UNKNOWN_LIST", "value": []},
            },
        }));
        let Mapped::Change(RecordChange::Asset(a)) = map_record(&asset, &Versions::default())
        else {
            panic!()
        };
        assert_eq!(a.faces.len(), 2);
        assert_eq!(a.faces[0].person_record.as_deref(), Some("P-1"));
        assert_eq!(a.faces[0].center_y, Some(0.75));
        assert_eq!(a.faces[1].person_record, None);
        assert_eq!(a.faces_version, Some(15));
        assert_eq!(a.faces_fingerprint.as_deref(), Some("UNADJUSTED"));
        let person = record(json!({
            "recordName": "P-2", "recordType": "CPLPerson", "recordChangeTag": "p1",
            "fields": {
                "personFullNameEnc": {"type": "ENCRYPTED_BYTES", "value": BASE64.encode("Alex Example")},
                "verifiedType": int(-2),
                "mergeTargetRef": {"type": "REFERENCE", "value": {"recordName": "P-1", "action": "NONE"}},
                "contactDescriptor": {"type": "BYTES", "value": BASE64.encode("made-up card")},
            },
        }));
        let Mapped::Change(RecordChange::Person(p)) = map_record(&person, &Versions::default())
        else {
            panic!()
        };
        assert_eq!(p.merge_target.as_deref(), Some("P-1"));
        let raw = p.raw.unwrap();
        assert!(!raw.contains("contactDescriptor"), "{raw}");
        assert!(raw.contains("mergeTargetRef"));
        // Read again from what is kept: the same, without the raw JSON.
        let again = reparse(&RawRecord {
            record_name: "A1".into(),
            record_type: Some("CPLAsset".into()),
            change_tag: Some("t1".into()),
            record: strip_raw(&asset).unwrap(),
        });
        let Some(RecordChange::Asset(b)) = again else {
            panic!()
        };
        assert_eq!(b.faces, a.faces);
        assert_eq!(b.raw, None);
        let album = RawRecord {
            record_name: "B".into(),
            record_type: Some("CPLAlbum".into()),
            change_tag: None,
            record: json!({"recordName": "B", "recordType": "CPLAlbum", "fields": {}}).to_string(),
        };
        assert_eq!(reparse(&album), None);
    }
}
