//! iCloud Drive's CloudKit records (container `com.apple.clouddocs`), read
//! into typed values.
//!
//! Seen on a real account (2026-11), one zone per app library:
//! * `directory/<docwsid>` (record type `structure`): a folder. The zone's
//!   own root is `directory/root`; an app library's visible folder is
//!   `directory/documents`.
//! * `documentStructure/<docwsid>` (`structure`): a file's name, place and
//!   dates.
//! * `documentContent/<docwsid>` (`content`): a file's bytes (`fileContent`)
//!   and a preview (`thumb1024`).
//!
//! Names are in `encryptedBasename` (without the extension, which is the
//! field `extension`); on an account without Advanced Data Protection that
//! is base64 of UTF-8. Times are seconds. `countMetrics` of a folder starts
//! with the bytes (files and previews) and the number of files below it.
//! The folder service's etag of a file is
//! `<documentStructure tag>::<documentContent tag>`, of a folder its
//! `directory` record's tag. A deletion keeps the record type:
//! `{recordName, recordType, deleted: true}`.
//!
//! Recently Deleted (seen on a real account): an item moved there is not
//! deleted. Its structure record is changed: `parent` points to the zone's
//! hidden `.Trash` folder (in an app's zone, a folder inside `documents`),
//! and `restoreParent` (a reference to the folder it was in) and
//! `restorePath` (its path there) are added; its content record stays.

use serde_json::Value;

use crate::photos::{FileChecksum, Record, enc};

/// What a record describes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RecordKind {
    /// `directory/<id>`: a folder.
    Directory,
    /// `documentStructure/<id>`: a file's name, parent and dates.
    Structure,
    /// `documentContent/<id>`: a file's bytes.
    Content,
}

impl RecordKind {
    pub fn prefix(self) -> &'static str {
        match self {
            Self::Directory => "directory",
            Self::Structure => "documentStructure",
            Self::Content => "documentContent",
        }
    }

    /// Splits a record name into its kind and document id.
    pub fn split(record_name: &str) -> Option<(Self, &str)> {
        let (prefix, id) = record_name.split_once('/')?;
        let kind = match prefix {
            "directory" => Self::Directory,
            "documentStructure" => Self::Structure,
            "documentContent" => Self::Content,
            _ => return None,
        };
        (!id.is_empty()).then_some((kind, id))
    }

    /// The record name of a document id.
    pub fn record_name(self, doc: &str) -> String {
        format!("{}/{doc}", self.prefix())
    }
}

/// A file stored in CloudKit (an `ASSETID` field).
#[derive(Clone)]
pub struct Asset {
    pub size: Option<u64>,
    /// Pre-signed; seen valid for 900 seconds after the response. The URL
    /// of an empty file answers HTTP 400.
    pub url: Option<String>,
    /// `fileChecksum`: type `0x01` is salted SHA-1, checked on real files.
    pub checksum: Option<String>,
}

impl std::fmt::Debug for Asset {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Asset")
            .field("size", &self.size)
            .field("url", &self.url.as_ref().map(|_| "<set>"))
            .finish_non_exhaustive()
    }
}

impl Asset {
    fn read(record: &Record, field: &str) -> Option<Self> {
        let v = record.field(field)?.value;
        Some(Self {
            size: v.get("size").and_then(Value::as_u64),
            url: v
                .get("downloadURL")
                .and_then(Value::as_str)
                .map(str::to_owned),
            checksum: v
                .get("fileChecksum")
                .and_then(Value::as_str)
                .map(str::to_owned),
        })
    }

    pub fn file_checksum(&self) -> Option<FileChecksum> {
        FileChecksum::parse(self.checksum.as_deref()?)
    }
}

/// One record of iCloud Drive's CloudKit container.
#[derive(Clone)]
pub struct DriveRecord {
    pub kind: RecordKind,
    /// The `docwsid` (the part after the prefix).
    pub doc: String,
    pub deleted: bool,
    pub change_tag: Option<String>,
    /// The name without the extension.
    pub name: Option<String>,
    pub extension: Option<String>,
    /// The document id of the parent folder (`directory/<id>`). For an
    /// item in Recently Deleted, the zone's hidden `.Trash` folder.
    pub parent: Option<String>,
    /// Items in Recently Deleted (seen on a real account): the document id
    /// of the folder they were in, and their path there (relative to the
    /// zone's visible folder, with the extension).
    pub restore_parent: Option<String>,
    pub restore_path: Option<String>,
    /// Seconds since the Unix epoch.
    pub birth_time: Option<i64>,
    pub modified_time: Option<i64>,
    pub last_opened: Option<i64>,
    pub size: Option<u64>,
    /// The file's bytes (content records).
    pub content: Option<Asset>,
    /// A preview image (content records; seen as a JPEG).
    pub thumbnail: Option<Asset>,
    /// Extended attributes (structure records).
    pub xattr: Option<Asset>,
    pub count_metrics: Vec<i64>,
    pub hidden_extension: Option<bool>,
    pub executable: Option<bool>,
    pub writable: Option<bool>,
}

impl std::fmt::Debug for DriveRecord {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DriveRecord")
            .field("kind", &self.kind)
            .field("deleted", &self.deleted)
            .field("change_tag", &self.change_tag)
            .field("size", &self.size)
            .finish_non_exhaustive()
    }
}

impl DriveRecord {
    /// `None` for a record of another kind.
    pub fn parse(record: &Record) -> Option<Self> {
        let (kind, doc) = RecordKind::split(&record.record_name)?;
        let parent = record
            .reference("parent")
            .and_then(RecordKind::split)
            .map(|(_, id)| id.to_owned());
        let restore_parent = record
            .reference("restoreParent")
            .and_then(RecordKind::split)
            .map(|(_, id)| id.to_owned());
        Some(Self {
            kind,
            doc: doc.to_owned(),
            deleted: record.deleted,
            change_tag: record.record_change_tag.clone(),
            restore_parent,
            restore_path: enc::text(record, "restorePath"),
            name: enc::text(record, "encryptedBasename"),
            extension: record
                .string("extension")
                .filter(|e| !e.is_empty())
                .map(str::to_owned),
            parent,
            birth_time: record.int("birthtime"),
            modified_time: record.int("mtime"),
            last_opened: record.int("lastOpenTime"),
            size: record.int("size").and_then(|n| u64::try_from(n).ok()),
            content: Asset::read(record, "fileContent"),
            thumbnail: Asset::read(record, "thumb1024"),
            xattr: Asset::read(record, "xattr"),
            count_metrics: record
                .field("countMetrics")
                .and_then(|f| f.value.as_array())
                .map(|a| a.iter().filter_map(Value::as_i64).collect())
                .unwrap_or_default(),
            hidden_extension: record.flag("hiddenExt"),
            executable: record.flag("executable"),
            writable: record.flag("writable"),
        })
    }

    /// The name with its extension.
    pub fn file_name(&self) -> Option<String> {
        let name = self.name.as_deref()?;
        Some(match &self.extension {
            Some(ext) => format!("{name}.{ext}"),
            None => name.to_owned(),
        })
    }

    /// A folder's (or a file's) bytes below it, previews included.
    pub fn total_bytes(&self) -> Option<i64> {
        self.count_metrics.first().copied()
    }

    /// How many files are below a folder (1 for a file).
    pub fn total_files(&self) -> Option<i64> {
        self.count_metrics.get(1).copied()
    }

    /// The `drivewsid` the folder service uses for this item in `zone`.
    pub fn drivewsid(&self, zone: &str) -> String {
        match self.kind {
            RecordKind::Directory => format!("FOLDER::{zone}::{}", self.doc),
            RecordKind::Structure | RecordKind::Content => format!("FILE::{zone}::{}", self.doc),
        }
    }
}

/// The folder service's etag of a file from its two records' change tags.
pub fn file_etag(structure_tag: &str, content_tag: &str) -> String {
    format!("{structure_tag}::{content_tag}")
}

#[cfg(test)]
mod tests {
    use base64::Engine;
    use base64::engine::general_purpose::STANDARD as B64;
    use serde_json::json;

    use super::*;

    const DOC: &str = "0F0E0D0C-0B0A-4908-8706-050403020100";

    fn rec(v: Value) -> Record {
        serde_json::from_value(v).unwrap()
    }

    fn name(s: &str) -> Value {
        json!({"type": "ENCRYPTED_BYTES", "value": B64.encode(s)})
    }

    #[test]
    fn splits_record_names() {
        assert_eq!(
            RecordKind::split(&format!("documentContent/{DOC}")),
            Some((RecordKind::Content, DOC))
        );
        assert_eq!(
            RecordKind::split("directory/root"),
            Some((RecordKind::Directory, "root"))
        );
        assert_eq!(RecordKind::split("CPLAsset/x"), None);
        assert_eq!(RecordKind::split("directory/"), None);
        assert_eq!(
            RecordKind::Structure.record_name(DOC),
            format!("documentStructure/{DOC}")
        );
    }

    #[test]
    fn reads_a_file_s_two_records() {
        let structure = rec(json!({
            "recordName": format!("documentStructure/{DOC}"),
            "recordType": "structure",
            "recordChangeTag": "k2",
            "fields": {
                "encryptedBasename": name("Caf\u{e9} list"),
                "extension": {"type": "STRING", "value": "csv"},
                "parent": {"type": "REFERENCE", "value": {"recordName": "directory/documents", "action": "VALIDATE"}},
                "birthtime": {"type": "INT64", "value": 1_700_000_000},
                "lastOpenTime": {"type": "INT64", "value": 1_700_000_100},
                "countMetrics": {"type": "INT64_LIST", "value": [42_335, 1, 0, 0, 0]},
                "hiddenExt": {"type": "INT64", "value": 0},
                "executable": {"type": "INT64", "value": 0},
                "writable": {"type": "INT64", "value": 1}
            }
        }));
        let s = DriveRecord::parse(&structure).unwrap();
        assert_eq!(s.kind, RecordKind::Structure);
        assert_eq!(s.doc, DOC);
        assert_eq!(s.file_name().as_deref(), Some("Caf\u{e9} list.csv"));
        assert_eq!(s.parent.as_deref(), Some("documents"));
        assert_eq!(s.birth_time, Some(1_700_000_000));
        assert_eq!(s.total_bytes(), Some(42_335));
        assert_eq!(s.total_files(), Some(1));
        assert_eq!(s.writable, Some(true));
        assert_eq!(s.hidden_extension, Some(false));
        assert_eq!(
            s.drivewsid("com.apple.Numbers"),
            format!("FILE::com.apple.Numbers::{DOC}")
        );

        let content = rec(json!({
            "recordName": format!("documentContent/{DOC}"),
            "recordType": "content",
            "recordChangeTag": "k1",
            "fields": {
                "encryptedBasename": name("Caf\u{e9} list"),
                "size": {"type": "INT64", "value": 41_235},
                "mtime": {"type": "INT64", "value": 1_700_000_000},
                "fileContent": {"type": "ASSETID", "value": {"size": 41_235,
                    "downloadURL": "https://content.example.invalid/x/${f}?e=1",
                    "fileChecksum": "Ab6hPhp1gE5oTJRFM9H59W9cu5Kq", "wrappingKey": "k", "referenceChecksum": "r"}},
                "thumb1024": {"type": "ASSETID", "value": {"size": 1000, "downloadURL": "https://content.example.invalid/t"}}
            }
        }));
        let c = DriveRecord::parse(&content).unwrap();
        assert_eq!(c.kind, RecordKind::Content);
        assert_eq!(c.size, Some(41_235));
        let asset = c.content.as_ref().unwrap();
        assert_eq!(asset.size, Some(41_235));
        assert_eq!(asset.file_checksum().unwrap().kind(), 1);
        assert_eq!(c.thumbnail.as_ref().unwrap().size, Some(1000));
        assert!(
            !format!("{c:?}").contains("example"),
            "URLs stay out of logs"
        );
        assert_eq!(
            file_etag(
                s.change_tag.as_deref().unwrap(),
                c.change_tag.as_deref().unwrap()
            ),
            "k2::k1"
        );
    }

    #[test]
    fn reads_folders_and_deletions() {
        let dir = rec(json!({
            "recordName": "directory/documents",
            "recordType": "structure",
            "recordChangeTag": "4p",
            "fields": {
                "encryptedBasename": name("Documents"),
                "parent": {"type": "REFERENCE", "value": {"recordName": "directory/root", "action": "VALIDATE"}},
                "countMetrics": {"type": "INT64_LIST", "value": [88_000, 3, 0, 0, 4]}
            }
        }));
        let d = DriveRecord::parse(&dir).unwrap();
        assert_eq!(d.kind, RecordKind::Directory);
        assert_eq!(d.parent.as_deref(), Some("root"));
        assert_eq!(d.total_files(), Some(3));
        assert_eq!(
            d.drivewsid("com.apple.Pages"),
            "FOLDER::com.apple.Pages::documents"
        );

        let gone = rec(
            json!({"recordName": format!("documentContent/{DOC}"), "recordType": "content", "deleted": true}),
        );
        let g = DriveRecord::parse(&gone).unwrap();
        assert!(g.deleted);
        assert!(g.name.is_none() && g.content.is_none());

        let other =
            rec(json!({"recordName": "PrimarySync-0000-LI", "recordType": "CPLLibraryInfo"}));
        assert!(DriveRecord::parse(&other).is_none());
    }
}
