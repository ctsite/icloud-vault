//! Typed views of what the folder service (`drivews`) and the document
//! service (`docws`) answer. Every view keeps the raw JSON it was read from.
//!
//! Seen on a real account (2026-11): ids are `<TYPE>::<zone>::<docwsid>`
//! (`FOLDER::com.apple.CloudDocs::root`, `FILE::com.apple.Numbers::<UUID>`,
//! an app library's `FOLDER::<bundle id>::documents`); names come without
//! their extension, which is a field of its own; dates are UTC
//! (`2021-03-04T05:06:07Z`); a file's etag is `<structure>::<content>`, the
//! change tags of its two CloudKit records, and a folder's etag is the change
//! tag of its `directory` record.

use serde_json::Value;

use super::client::{CLOUD_DOCS_ZONE, FolderRequest};
use super::error::DriveError;
use crate::photos::{Download, FileChecksum};

/// A download of a file of iCloud Drive (from a token's URL or a CloudKit
/// asset's): its body arrives in pieces with [`DriveDownload::chunk`].
pub struct DriveDownload {
    inner: Download,
    /// The HTTP status: 200 for the whole file, 206 for a range.
    pub status: u16,
    /// Where the returned bytes start in the file.
    pub offset: u64,
    /// The file's total size, from `Content-Range` or `Content-Length`.
    pub total_size: Option<u64>,
    /// How many bytes this response carries.
    pub content_length: Option<u64>,
}

impl DriveDownload {
    pub(crate) fn new(inner: Download) -> Self {
        Self {
            status: inner.status,
            offset: inner.offset,
            total_size: inner.total_size,
            content_length: inner.content_length,
            inner,
        }
    }

    /// The next piece of the body, or `None` at the end.
    pub async fn chunk(&mut self) -> Result<Option<bytes::Bytes>, DriveError> {
        Ok(self.inner.chunk().await?)
    }

    /// The response's headers.
    pub fn headers(&self) -> &reqwest::header::HeaderMap {
        &self.inner.headers
    }

    /// The response's media type, if it said.
    pub fn content_type(&self) -> Option<&str> {
        self.inner.content_type.as_deref()
    }
}

impl std::fmt::Debug for DriveDownload {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DriveDownload")
            .field("status", &self.status)
            .field("offset", &self.offset)
            .field("total_size", &self.total_size)
            .finish_non_exhaustive()
    }
}

/// A `drivewsid` taken apart.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct DriveId {
    /// `FOLDER`, `FILE`, `FILE_IN_SHARED_FOLDER`, ...
    pub kind: String,
    /// The CloudKit zone (an app library's bundle id, or
    /// `com.apple.CloudDocs`).
    pub zone: String,
    /// The `docwsid`: a UUID, or `root`, `documents`, `TRASH_ROOT`.
    pub doc: String,
}

impl DriveId {
    /// `None` unless the id has three parts.
    pub fn parse(id: &str) -> Option<Self> {
        let mut parts = id.splitn(3, "::");
        let kind = parts.next()?;
        let zone = parts.next()?;
        let doc = parts.next()?;
        if kind.is_empty() || zone.is_empty() || doc.is_empty() {
            return None;
        }
        Some(Self {
            kind: kind.to_owned(),
            zone: zone.to_owned(),
            doc: doc.to_owned(),
        })
    }

    pub fn folder(zone: &str, doc: &str) -> String {
        format!("FOLDER::{zone}::{doc}")
    }

    pub fn file(zone: &str, doc: &str) -> String {
        format!("FILE::{zone}::{doc}")
    }

    /// Whether the item lives in a folder someone else shares.
    pub fn in_shared_folder(&self) -> bool {
        self.kind.ends_with("_IN_SHARED_FOLDER")
    }
}

impl std::fmt::Display for DriveId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}::{}::{}", self.kind, self.zone, self.doc)
    }
}

/// What kind of item a listing names (`type`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ItemKind {
    Folder,
    File,
    /// An app's folder (Pages, Numbers, ...), listed in the root.
    AppLibrary,
    /// Anything else, kept as Apple wrote it.
    Other(String),
}

impl ItemKind {
    fn parse(t: Option<&str>) -> Self {
        match t {
            Some("FOLDER") => Self::Folder,
            Some("FILE") => Self::File,
            Some("APP_LIBRARY") => Self::AppLibrary,
            Some(other) => Self::Other(other.to_owned()),
            None => Self::Other(String::new()),
        }
    }
}

/// An item as a listing or `retrieveItemDetails` describes it.
#[derive(Clone)]
pub struct DriveItem {
    pub drivewsid: String,
    pub docwsid: Option<String>,
    /// Another id of the same document (only in listings).
    pub item_id: Option<String>,
    pub zone: Option<String>,
    pub kind: ItemKind,
    /// The name without its extension.
    pub name: String,
    pub extension: Option<String>,
    pub parent_id: Option<String>,
    pub etag: Option<String>,
    pub size: Option<u64>,
    /// Milliseconds since the Unix epoch.
    pub created: Option<i64>,
    pub modified: Option<i64>,
    pub changed: Option<i64>,
    pub last_opened: Option<i64>,
    /// Folders: how many items the listing says it has.
    pub number_of_items: Option<u64>,
    pub file_count: Option<u64>,
    pub direct_children_count: Option<u64>,
    pub asset_quota: Option<u64>,
    /// Set on the items of a shared folder; send it back to list them.
    pub share_id: Option<Value>,
    /// Set on items in Recently Deleted (where they came from).
    pub restore_path: Option<Value>,
    /// Items in Recently Deleted: when iCloud empties them from it (seen on
    /// a real account: the time they were deleted plus 30 days).
    pub expires: Option<i64>,
    /// `OK`, or for example `ID_INVALID` for a folder that is not there.
    pub status: Option<String>,
    pub raw: Value,
}

impl std::fmt::Debug for DriveItem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // Names are personal data.
        f.debug_struct("DriveItem")
            .field("kind", &self.kind)
            .field("zone", &self.zone)
            .field("size", &self.size)
            .field("etag", &self.etag)
            .finish_non_exhaustive()
    }
}

impl DriveItem {
    pub fn from_value(raw: Value) -> Self {
        let s = |k: &str| raw.get(k).and_then(Value::as_str).map(str::to_owned);
        let n = |k: &str| {
            raw.get(k).and_then(|v| {
                v.as_u64()
                    .or_else(|| v.as_str().and_then(|s| s.parse().ok()))
            })
        };
        let t = |k: &str| raw.get(k).and_then(Value::as_str).and_then(parse_date);
        Self {
            drivewsid: s("drivewsid").unwrap_or_default(),
            docwsid: s("docwsid"),
            item_id: s("item_id"),
            zone: s("zone"),
            kind: ItemKind::parse(raw.get("type").and_then(Value::as_str)),
            name: s("name").unwrap_or_default(),
            extension: s("extension").filter(|e| !e.is_empty()),
            parent_id: s("parentId"),
            etag: s("etag"),
            size: n("size"),
            created: t("dateCreated"),
            modified: t("dateModified"),
            changed: t("dateChanged"),
            last_opened: t("lastOpenTime"),
            number_of_items: n("numberOfItems"),
            file_count: n("fileCount"),
            direct_children_count: n("directChildrenCount"),
            asset_quota: n("assetQuota"),
            share_id: raw.get("shareID").filter(|v| !v.is_null()).cloned(),
            restore_path: raw.get("restorePath").filter(|v| !v.is_null()).cloned(),
            expires: t("dateExpiration"),
            status: s("status"),
            raw,
        }
    }

    /// The name with its extension, as the Files app shows it.
    pub fn file_name(&self) -> String {
        match &self.extension {
            Some(ext) => format!("{}.{ext}", self.name),
            None => self.name.clone(),
        }
    }

    /// Whether the item has children to list.
    pub fn is_folder(&self) -> bool {
        matches!(self.kind, ItemKind::Folder | ItemKind::AppLibrary)
            || matches!(&self.kind, ItemKind::Other(k) if k == "APP_CONTAINER")
    }

    pub fn id(&self) -> Option<DriveId> {
        DriveId::parse(&self.drivewsid)
    }

    /// The zone, from the item or from its id.
    pub fn zone_name(&self) -> Option<String> {
        self.zone.clone().or_else(|| self.id().map(|id| id.zone))
    }

    /// The document id, from the item or from its id.
    pub fn document_id(&self) -> Option<String> {
        self.docwsid.clone().or_else(|| self.id().map(|id| id.doc))
    }

    /// A file's etag taken apart: the change tags of its structure record
    /// (name, place, dates) and of its content record (the bytes).
    pub fn etag_parts(&self) -> Option<(&str, &str)> {
        self.etag.as_deref()?.split_once("::")
    }

    /// The request that lists this folder (with its share, if any).
    pub fn folder_request(&self) -> FolderRequest {
        FolderRequest {
            drivewsid: self.drivewsid.clone(),
            share_id: self.share_id.clone(),
        }
    }

    /// The owner's record name of an item in a folder someone else shares,
    /// needed to download it.
    pub fn shared_owner(&self) -> Option<&str> {
        if !self.id().is_some_and(|id| id.in_shared_folder()) {
            return None;
        }
        self.raw
            .get("owner")?
            .get("ownerRecordName")?
            .as_str()
            .filter(|s| !s.is_empty())
    }
}

/// One folder of a `retrieveItemDetailsInFolders` answer, paired with what
/// was asked: the answer for a folder that is not there carries no id.
#[derive(Debug, Clone)]
pub struct Listing {
    /// The `drivewsid` that was asked for.
    pub asked: String,
    /// The folder itself (without its children). For Recently Deleted its
    /// `drivewsid` is `TRASH_ROOT`.
    pub folder: DriveItem,
    pub children: Vec<DriveItem>,
}

impl Listing {
    pub(crate) fn from_value(asked: String, mut raw: Value) -> Self {
        let children = match raw.as_object_mut().and_then(|o| o.remove("items")) {
            Some(Value::Array(items)) => items.into_iter().map(DriveItem::from_value).collect(),
            _ => Vec::new(),
        };
        Self {
            asked,
            folder: DriveItem::from_value(raw),
            children,
        }
    }

    /// Whether the folder was found: `status` is absent (Recently Deleted)
    /// or `OK`.
    pub fn found(&self) -> bool {
        self.folder.status.as_deref().is_none_or(|s| s == "OK")
    }
}

/// A pre-signed URL from `download/by_id`, with its checksums.
#[derive(Clone)]
pub struct FileToken {
    pub url: String,
    /// The `fileChecksum` of what the URL serves (type `0x01`: salted
    /// SHA-1, checked on real files).
    pub signature: Option<String>,
    pub reference_signature: Option<String>,
}

impl std::fmt::Debug for FileToken {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // The URL is a bearer link.
        f.debug_struct("FileToken")
            .field("signature", &self.signature.is_some())
            .finish_non_exhaustive()
    }
}

impl FileToken {
    fn from_value(v: &Value) -> Option<Self> {
        let s = |k: &str| v.get(k).and_then(Value::as_str).map(str::to_owned);
        Some(Self {
            url: s("url")?,
            signature: s("signature"),
            reference_signature: s("reference_signature"),
        })
    }

    pub fn checksum(&self) -> Option<FileChecksum> {
        FileChecksum::parse(self.signature.as_deref()?)
    }
}

/// The answer of `download/by_id`.
#[derive(Clone)]
pub struct DownloadToken {
    /// A file's content.
    pub data: Option<FileToken>,
    /// A package (a folder the Finder shows as one file), as one download.
    pub package: Option<FileToken>,
    /// A ready-made preview image (a JPEG, seen 720 px wide).
    pub thumbnail: Option<FileToken>,
    /// Like the listing's etag.
    pub double_etag: Option<String>,
    pub raw: Value,
}

impl std::fmt::Debug for DownloadToken {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DownloadToken")
            .field("data", &self.data)
            .field("package", &self.package)
            .field("thumbnail", &self.thumbnail)
            .field("double_etag", &self.double_etag)
            .finish_non_exhaustive()
    }
}

impl DownloadToken {
    pub fn from_value(raw: Value) -> Self {
        let tok = |k: &str| raw.get(k).and_then(FileToken::from_value);
        Self {
            data: tok("data_token"),
            package: tok("package_token"),
            thumbnail: tok("thumbnail_token"),
            double_etag: raw
                .get("double_etag")
                .and_then(Value::as_str)
                .map(str::to_owned),
            raw,
        }
    }

    /// The URL of the content: the file's, or the package's.
    pub fn content(&self) -> Option<&FileToken> {
        self.data.as_ref().or(self.package.as_ref())
    }
}

/// Whether an id names a folder of the user's own drive (the zone
/// `com.apple.CloudDocs`) rather than an app library.
pub fn in_cloud_docs(id: &str) -> bool {
    DriveId::parse(id).is_some_and(|i| i.zone == CLOUD_DOCS_ZONE)
}

/// Parses `YYYY-MM-DDTHH:MM:SS[.fff](Z|±HH:MM)` into milliseconds since the
/// Unix epoch.
pub fn parse_date(s: &str) -> Option<i64> {
    let s = s.trim();
    let (date, rest) = s.split_once('T')?;
    let mut d = date.split('-');
    let year: i64 = d.next()?.parse().ok()?;
    let month: i64 = d.next()?.parse().ok()?;
    let day: i64 = d.next()?.parse().ok()?;
    if d.next().is_some() || !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    let (clock, offset_s) = if let Some(c) = rest.strip_suffix('Z') {
        (c, 0)
    } else {
        let at = rest.rfind(['+', '-'])?;
        let (c, off) = rest.split_at(at);
        let sign = if off.starts_with('-') { -1 } else { 1 };
        let (h, m) = off[1..].split_once(':').unwrap_or((&off[1..], "0"));
        let off: i64 = h.parse::<i64>().ok()? * 3600 + m.parse::<i64>().ok()? * 60;
        (c, sign * off)
    };
    let (hms, frac) = clock.split_once('.').unwrap_or((clock, ""));
    let mut t = hms.split(':');
    let h: i64 = t.next()?.parse().ok()?;
    let mi: i64 = t.next()?.parse().ok()?;
    let sec: i64 = t.next().unwrap_or("0").parse().ok()?;
    if h > 23 || mi > 59 || sec > 60 {
        return None;
    }
    let ms: i64 = if frac.is_empty() {
        0
    } else {
        let digits: String = frac.chars().take(3).collect();
        format!("{digits:0<3}").parse().ok()?
    };
    let days = days_from_civil(year, month, day);
    Some(((days * 86_400 + h * 3600 + mi * 60 + sec) - offset_s) * 1000 + ms)
}

/// Days since 1970-01-01 of a proleptic Gregorian date.
fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    const DOC: &str = "0F0E0D0C-0B0A-4908-8706-050403020100";

    #[test]
    fn parses_ids() {
        let id = DriveId::parse(&format!("FILE::com.apple.CloudDocs::{DOC}")).unwrap();
        assert_eq!(id.kind, "FILE");
        assert_eq!(id.zone, "com.apple.CloudDocs");
        assert_eq!(id.doc, DOC);
        assert_eq!(id.to_string(), format!("FILE::com.apple.CloudDocs::{DOC}"));
        assert!(!id.in_shared_folder());
        assert!(DriveId::parse("TRASH_ROOT").is_none());
        assert!(DriveId::parse("FOLDER::::root").is_none());
        assert!(
            DriveId::parse("FILE_IN_SHARED_FOLDER::com.apple.CloudDocs::x")
                .unwrap()
                .in_shared_folder()
        );
        assert!(in_cloud_docs("FOLDER::com.apple.CloudDocs::root"));
        assert!(!in_cloud_docs("FOLDER::com.apple.Pages::documents"));
    }

    #[test]
    fn parses_dates() {
        assert_eq!(parse_date("1970-01-01T00:00:00Z"), Some(0));
        assert_eq!(parse_date("2021-03-04T05:06:07Z"), Some(1_614_834_367_000));
        // The same moment with an offset, and with milliseconds.
        assert_eq!(
            parse_date("2021-03-03T22:06:07-07:00"),
            Some(1_614_834_367_000)
        );
        assert_eq!(
            parse_date("2021-03-04T05:06:07.25Z"),
            Some(1_614_834_367_250)
        );
        assert_eq!(parse_date("2000-02-29T12:00:00Z"), Some(951_825_600_000));
        assert_eq!(parse_date("yesterday"), None);
        assert_eq!(parse_date("2023-13-02T06:27:45Z"), None);
    }

    #[test]
    fn reads_a_file() {
        let raw = json!({
            "dateChanged": "2019-07-08T09:10:15Z",
            "dateCreated": "2019-07-08T09:10:11Z",
            "dateModified": "2019-07-08T09:10:11Z",
            "docwsid": DOC,
            "drivewsid": format!("FILE::com.apple.Numbers::{DOC}"),
            "etag": "k2::k1",
            "extension": "csv",
            "item_id": "CAEQAyIQ",
            "lastOpenTime": "2019-07-08T09:10:11Z",
            "name": "Budget",
            "parentId": "FOLDER::com.apple.Numbers::documents",
            "size": 41235,
            "type": "FILE",
            "zone": "com.apple.Numbers"
        });
        let it = DriveItem::from_value(raw);
        assert_eq!(it.kind, ItemKind::File);
        assert_eq!(it.file_name(), "Budget.csv");
        assert_eq!(it.size, Some(41_235));
        assert_eq!(it.etag_parts(), Some(("k2", "k1")));
        assert_eq!(it.created, parse_date("2019-07-08T09:10:11Z"));
        assert_eq!(it.zone_name().as_deref(), Some("com.apple.Numbers"));
        assert_eq!(it.document_id().as_deref(), Some(DOC));
        assert!(!it.is_folder());
        assert!(it.shared_owner().is_none());
        assert!(
            !format!("{it:?}").contains("Budget"),
            "names stay out of logs"
        );
    }

    #[test]
    fn reads_listings_by_position() {
        let root = json!({
            "drivewsid": "FOLDER::com.apple.CloudDocs::root", "docwsid": "root",
            "etag": "7c", "type": "FOLDER", "status": "OK", "numberOfItems": 2,
            "zone": "com.apple.CloudDocs", "name": "",
            "items": [
                {"drivewsid": "FOLDER::com.apple.Pages::documents", "docwsid": "documents",
                 "type": "APP_LIBRARY", "zone": "com.apple.Pages", "name": "Pages", "etag": "4p"},
                {"drivewsid": format!("FOLDER::com.apple.CloudDocs::{DOC}"), "docwsid": DOC,
                 "type": "FOLDER", "zone": "com.apple.CloudDocs", "name": "Trips", "etag": "1a"}
            ]
        });
        let l = Listing::from_value("FOLDER::com.apple.CloudDocs::root".into(), root);
        assert!(l.found());
        assert_eq!(l.children.len(), 2);
        assert!(l.children.iter().all(DriveItem::is_folder));
        assert_eq!(l.children[0].kind, ItemKind::AppLibrary);
        assert!(l.folder.raw.get("items").is_none());

        let missing = json!({"items": [], "numberOfItems": 0, "status": "ID_INVALID"});
        let l = Listing::from_value(format!("FOLDER::com.apple.CloudDocs::{DOC}"), missing);
        assert!(!l.found());
        assert_eq!(l.folder.drivewsid, "");

        let trash = json!({"drivewsid": "TRASH_ROOT", "items": [], "numberOfItems": 0});
        let l = Listing::from_value("FOLDER::com.apple.CloudDocs::TRASH_ROOT".into(), trash);
        assert!(l.found());
    }

    #[test]
    fn reads_download_tokens() {
        let raw = json!({
            "document_id": DOC,
            "double_etag": "k2::k1",
            "data_token": {"url": "https://content.example.invalid/a", "signature": "Ab6hPhp1gE5oTJRFM9H59W9cu5Kq",
                           "reference_signature": "AQ==", "wrapping_key": "x", "token": "y"},
            "thumbnail_token": {"url": "https://content.example.invalid/t", "signature": "AQ=="}
        });
        let t = DownloadToken::from_value(raw);
        let data = t.content().unwrap();
        assert_eq!(data.url, "https://content.example.invalid/a");
        assert_eq!(data.checksum().unwrap().kind(), 1);
        assert!(t.package.is_none());
        assert!(t.thumbnail.is_some());
        assert!(!format!("{t:?}").contains("content.example"));
        let pkg = DownloadToken::from_value(
            json!({"package_token": {"url": "https://p.example.invalid/z"}}),
        );
        assert_eq!(pkg.content().unwrap().url, "https://p.example.invalid/z");
    }
}
