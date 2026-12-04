//! The items of a shared album (`webgetassets`) as typed values.
//!
//! The service answers in CloudKit's record format, without zone ids: one
//! `CPLMaster` (the file and its renditions) and one `CPLAsset` (the entry
//! in the album) per item, all masters first. Both are read with the photo
//! library's own views ([`Master`], [`Asset`]); what only shared albums
//! carry (who added an item, its batch, likes) is in [`Contribution`]. The
//! raw records are kept.
//!
//! `offset` and `limit` of a request are positions in the album: the
//! answer holds the items from `offset` up to, not including, `limit`
//! (`limit` is an end, not a page size: an album read with a fixed
//! `limit` seems to end after the first page). Other clients send both as
//! strings.

use std::collections::HashMap;

use serde_json::{Map, Value};

use super::albums::{flag, int, text};
use crate::photos::FileChecksum;
use crate::photos::records::{Asset, Master, Resource, ResourceKind, record_type};
use crate::photos::wire::Record;

/// How long a download URL works after the page that holds it was read,
/// when the URL does not say: 180 minutes (another client's observation).
pub const URL_LIFETIME_S: i64 = 180 * 60;

/// One item of a shared album.
#[derive(Debug, Clone)]
pub struct SharedItem {
    /// Where it was in the album when read: the page's start plus its
    /// place among the page's assets.
    pub position: u64,
    /// The `CPLAsset` record, as received.
    pub asset: Record,
    /// The `CPLMaster` record, as received.
    pub master: Record,
    /// When the page was read, in seconds since the Unix epoch.
    pub fetched_at: i64,
}

impl SharedItem {
    /// The master as the photo library reads one.
    pub fn master_view(&self) -> Master {
        Master::from_record(&self.master)
    }

    /// The asset as the photo library reads one.
    pub fn asset_view(&self) -> Asset {
        Asset::from_record(&self.asset)
    }

    /// What only shared albums say about the item.
    pub fn contribution(&self) -> Contribution {
        Contribution::from_record(&self.asset)
    }

    /// The files of the item: the master's, then any the asset carries.
    pub fn resources(&self) -> Vec<Resource> {
        let mut all = crate::photos::records::resources(&self.master);
        all.extend(crate::photos::records::resources(&self.asset));
        all
    }

    /// One file of the item, the master's first.
    pub fn resource(&self, kind: ResourceKind) -> Option<Resource> {
        self.resources().into_iter().find(|r| r.kind == kind)
    }

    /// The `fileChecksum` of one of its files.
    pub fn checksum(&self, kind: ResourceKind) -> Option<FileChecksum> {
        self.resource(kind)?.file.checksum()
    }

    /// When the download URL of one of its files stops working: the URL's
    /// own expiry (`e`) if it has one, else [`URL_LIFETIME_S`] after the
    /// page was read.
    pub fn url_expires_at(&self, kind: ResourceKind) -> Option<i64> {
        let r = self.resource(kind)?;
        r.file.download_url.as_ref()?;
        Some(
            r.file
                .url_expires_at()
                .unwrap_or(self.fetched_at + URL_LIFETIME_S),
        )
    }
}

/// What a shared album's `CPLAsset` says beyond a library asset.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Contribution {
    /// `contributedBy`: who added the item (as Apple identifies them).
    pub contributed_by: Option<String>,
    /// `assetPosition`.
    pub asset_position: Option<i64>,
    /// `batchGroupId`: items added together share it.
    pub batch_group: Option<String>,
    /// `batchCreateDate`, in milliseconds.
    pub batch_created_ms: Option<i64>,
    /// `assetServerTimestampRefSec`.
    pub server_timestamp_s: Option<i64>,
    /// `pluginFields.likeCount`.
    pub like_count: Option<i64>,
    /// `pluginFields.likedByCaller`.
    pub liked_by_me: Option<bool>,
}

impl Contribution {
    pub fn from_record(r: &Record) -> Self {
        let value = |name: &str| r.field(name).map(|f| f.value);
        let plugin = |name: &str| {
            r.extra
                .get("pluginFields")
                .and_then(|p| p.get(name))
                .and_then(|f| f.get("value").or(Some(f)))
        };
        Self {
            contributed_by: value("contributedBy")
                .and_then(|v| text(v).or_else(|| v.get("recordName").and_then(text))),
            asset_position: value("assetPosition").and_then(int),
            batch_group: value("batchGroupId").and_then(text),
            batch_created_ms: value("batchCreateDate").and_then(int),
            server_timestamp_s: value("assetServerTimestampRefSec").and_then(int),
            like_count: plugin("likeCount").and_then(int),
            liked_by_me: plugin("likedByCaller").and_then(flag),
        }
    }
}

/// One answer of `webgetassets`.
#[derive(Debug, Clone)]
pub struct AssetPage {
    /// The range asked for: positions `start` up to, not including, `end`.
    pub start: u64,
    pub end: u64,
    /// The items, in the album's order.
    pub items: Vec<SharedItem>,
    /// How many records came back.
    pub records: usize,
    /// Records that did not pair up (an asset without its master or a
    /// master without an asset), or of another type.
    pub unpaired: usize,
    /// Top-level keys besides `records`, as Apple sent them.
    pub extra: Map<String, Value>,
}

impl AssetPage {
    /// Pairs the records of one answer. `fetched_at` is when it was read.
    pub fn from_value(v: Value, start: u64, end: u64, fetched_at: i64) -> Self {
        let mut extra = match v {
            Value::Object(o) => o,
            _ => Map::new(),
        };
        let raw = match extra.remove("records") {
            Some(Value::Array(a)) => a,
            _ => Vec::new(),
        };
        let records: Vec<Record> = raw
            .into_iter()
            .filter_map(|r| serde_json::from_value(r).ok())
            .collect();
        let count = records.len();
        let mut masters: HashMap<String, &Record> = HashMap::new();
        let mut assets: Vec<&Record> = Vec::new();
        let mut other = 0;
        for r in &records {
            match r.record_type.as_deref() {
                Some(record_type::MASTER) => {
                    masters.insert(r.record_name.clone(), r);
                }
                Some(record_type::ASSET) => assets.push(r),
                _ => other += 1,
            }
        }
        let mut used: HashMap<&str, ()> = HashMap::new();
        let mut items = Vec::new();
        let mut unpaired = other;
        for a in assets {
            let master = a.reference("masterRef").and_then(|m| masters.get(m));
            match master {
                Some(m) => {
                    used.insert(m.record_name.as_str(), ());
                    items.push(SharedItem {
                        position: start + items.len() as u64,
                        asset: a.clone(),
                        master: (*m).clone(),
                        fetched_at,
                    });
                }
                None => unpaired += 1,
            }
        }
        unpaired += masters
            .keys()
            .filter(|k| !used.contains_key(k.as_str()))
            .count();
        Self {
            start,
            end,
            items,
            records: count,
            unpaired,
            extra,
        }
    }
}

/// Pages through a shared album: positions from 0 up to the count the
/// album reported (`webgetassetcount`), `page_size` at a time. Each request
/// asks for the range after the previous one; the walk ends at the count or
/// at a page without records.
#[derive(Debug, Clone)]
pub struct AssetCursor {
    next: u64,
    total: u64,
    page_size: u64,
    done: bool,
    pages: u64,
}

/// The page size another client uses.
pub const DEFAULT_PAGE_SIZE: u64 = 100;

impl AssetCursor {
    /// A walk over `total` items.
    pub fn new(total: u64) -> Self {
        Self {
            next: 0,
            total,
            page_size: DEFAULT_PAGE_SIZE,
            done: total == 0,
            pages: 0,
        }
    }

    pub fn with_page_size(mut self, n: u64) -> Self {
        self.page_size = n.max(1);
        self
    }

    /// Starts at another position (to resume a walk).
    pub fn starting_at(mut self, position: u64) -> Self {
        self.next = position;
        self.done = self.done || position >= self.total;
        self
    }

    /// The range of the next request, or `None` when the walk is over.
    pub fn next_range(&self) -> Option<(u64, u64)> {
        if self.done {
            return None;
        }
        let end = self.next.saturating_add(self.page_size).min(self.total);
        (end > self.next).then_some((self.next, end))
    }

    /// Takes in the answer to [`Self::next_range`].
    pub fn apply(&mut self, page: &AssetPage) {
        self.pages += 1;
        self.next = page.end.max(self.next);
        if page.records == 0 || self.next >= self.total {
            self.done = true;
        }
    }

    /// Requests made so far.
    pub fn pages(&self) -> u64 {
        self.pages
    }

    pub fn is_done(&self) -> bool {
        self.next_range().is_none()
    }
}

#[cfg(test)]
mod tests {
    use base64::Engine;
    use base64::engine::general_purpose::STANDARD as BASE64;
    use serde_json::json;

    use super::*;

    fn master(name: &str, file: &str, uti: &str, w: u64, h: u64) -> Value {
        json!({
            "recordName": name,
            "recordType": "CPLMaster",
            "recordChangeTag": "1a",
            "fields": {
                "filenameEnc": {"type": "BYTES", "value": BASE64.encode(file)},
                "originalCreationDate": {"type": "TIMESTAMP", "value": 1_690_000_000_000_i64},
                "dataClassType": {"type": "NUMBER_INT64", "value": 1},
                "resourceState": {"type": "NUMBER_INT64", "value": 0},
                "resOriginalRes": {"type": "ASSETID", "value": {
                    "size": 0,
                    "downloadURL": "https://files.example.invalid/x/${f}?o=1&e=1700010800",
                    "fileChecksum": "AQIDBAUGBwgJCgsMDQ4PEBESExQV",
                    "wrappingKey": null
                }},
                "resOriginalFileType": {"type": "STRING", "value": uti},
                "resOriginalFileSize": {"type": "NUMBER_INT64", "value": 345_678},
                "resOriginalWidth": {"type": "NUMBER_INT64", "value": w},
                "resOriginalHeight": {"type": "NUMBER_INT64", "value": h},
                "resJPEGThumbRes": {"type": "ASSETID", "value": {
                    "size": 0,
                    "downloadURL": "https://files.example.invalid/t/${f}",
                    "fileChecksum": "AQIDBAUGBwgJCgsMDQ4PEBESExQW"
                }},
                "resJPEGThumbFileType": {"type": "STRING", "value": "public.jpeg"},
                "resJPEGThumbFileSize": {"type": "NUMBER_INT64", "value": 9_000}
            }
        })
    }

    fn asset(name: &str, master: &str, by: Value) -> Value {
        json!({
            "recordName": name,
            "recordType": "CPLAsset",
            "fields": {
                "masterRef": {"type": "REFERENCE", "value": {"recordName": master, "action": "DELETE_SELF"}},
                "addedDate": {"type": "TIMESTAMP", "value": 1_700_000_100_000_i64},
                "assetPosition": {"type": "NUMBER_INT64", "value": 3},
                "batchGroupId": {"type": "STRING", "value": "B-1"},
                "batchCreateDate": {"type": "TIMESTAMP", "value": 1_700_000_050_000_i64},
                "assetServerTimestampRefSec": {"type": "NUMBER_INT64", "value": 1_700_000_100},
                "contributedBy": by,
                "duration": {"type": "NUMBER_INT64", "value": 0}
            },
            "pluginFields": {"likeCount": {"value": 2}, "likedByCaller": {"value": true}}
        })
    }

    #[test]
    fn pairs_masters_and_assets_in_the_albums_order() {
        // Masters first, then assets in the album's order.
        let v = json!({
            "records": [
                master("Mb", "IMG_0002.JPG", "public.jpeg", 2048, 1536),
                master("Ma", "IMG_0001.MP4", "public.mpeg-4", 1280, 720),
                master("Mz", "orphan.JPG", "public.jpeg", 10, 10),
                asset("A1", "Ma", json!({"type": "STRING", "value": "c-one"})),
                asset("A2", "Mb", json!({"type": "REFERENCE", "value": {"recordName": "c-two"}})),
                asset("A3", "missing", json!({"type": "STRING", "value": "c-one"})),
            ],
            "albumctag": "x"
        });
        let page = AssetPage::from_value(v, 10, 13, 1_700_000_000);
        assert_eq!(page.records, 6);
        assert_eq!(page.items.len(), 2);
        assert_eq!(page.unpaired, 2);
        assert!(page.extra.contains_key("albumctag"));
        let first = &page.items[0];
        assert_eq!(first.position, 10);
        assert_eq!(first.asset.record_name, "A1");
        assert_eq!(first.master.record_name, "Ma");
        assert_eq!(page.items[1].position, 11);

        // The library's views read the shared records.
        let m = first.master_view();
        assert_eq!(m.filename.as_deref(), Some("IMG_0001.MP4"));
        assert_eq!(m.original_creation_date, Some(1_690_000_000_000));
        assert_eq!(m.item_type, None);
        let original = first.resource(ResourceKind::Original).unwrap();
        assert_eq!(original.file_type.as_deref(), Some("public.mpeg-4"));
        assert_eq!(original.file.size, Some(0));
        assert_eq!(original.size(), Some(345_678));
        assert_eq!((original.width, original.height), (Some(1280), Some(720)));
        assert!(original.file.wrapping_key.is_none());
        assert_eq!(first.checksum(ResourceKind::Original).unwrap().kind(), 1);
        let a = first.asset_view();
        assert_eq!(a.master.as_deref(), Some("Ma"));
        assert_eq!(a.added_date, Some(1_700_000_100_000));
        assert_eq!(a.asset_date, None);
        assert!(!a.favorite);

        // What only shared albums carry.
        let c = first.contribution();
        assert_eq!(c.contributed_by.as_deref(), Some("c-one"));
        assert_eq!(c.asset_position, Some(3));
        assert_eq!(c.batch_group.as_deref(), Some("B-1"));
        assert_eq!(c.batch_created_ms, Some(1_700_000_050_000));
        assert_eq!(c.server_timestamp_s, Some(1_700_000_100));
        assert_eq!(c.like_count, Some(2));
        assert_eq!(c.liked_by_me, Some(true));
        assert_eq!(
            page.items[1].contribution().contributed_by.as_deref(),
            Some("c-two")
        );

        // The raw records go back out as they came.
        let back = serde_json::to_value(&first.asset).unwrap();
        assert_eq!(back["pluginFields"]["likeCount"]["value"], 2);
        assert_eq!(back["fields"]["batchGroupId"]["value"], "B-1");
    }

    #[test]
    fn urls_expire_by_their_own_word_or_after_three_hours() {
        let v = json!({"records": [
            master("Ma", "a.jpg", "public.jpeg", 1, 1),
            asset("A1", "Ma", json!(null)),
        ]});
        let page = AssetPage::from_value(v, 0, 1, 1_700_000_000);
        let item = &page.items[0];
        assert_eq!(
            item.url_expires_at(ResourceKind::Original),
            Some(1_700_010_800)
        );
        assert_eq!(
            item.url_expires_at(ResourceKind::JpegThumb),
            Some(1_700_000_000 + URL_LIFETIME_S)
        );
        assert_eq!(item.url_expires_at(ResourceKind::VideoMedium), None);
        assert_eq!(item.contribution().contributed_by, None);
    }

    #[test]
    fn an_empty_answer_has_no_items() {
        let page = AssetPage::from_value(json!({"records": []}), 0, 100, 0);
        assert!(page.items.is_empty() && page.records == 0 && page.unpaired == 0);
        let page = AssetPage::from_value(json!({}), 0, 100, 0);
        assert!(page.items.is_empty());
    }

    #[test]
    fn walks_by_ranges_up_to_the_count() {
        let mut c = AssetCursor::new(250);
        let mut ranges = Vec::new();
        while let Some((s, e)) = c.next_range() {
            ranges.push((s, e));
            let page = AssetPage {
                start: s,
                end: e,
                items: Vec::new(),
                records: ((e - s) * 2) as usize,
                unpaired: 0,
                extra: Map::new(),
            };
            c.apply(&page);
        }
        assert_eq!(ranges, vec![(0, 100), (100, 200), (200, 250)]);
        assert_eq!(c.pages(), 3);

        // An empty page ends the walk early; an empty album needs no request.
        let mut c = AssetCursor::new(500).with_page_size(30);
        assert_eq!(c.next_range(), Some((0, 30)));
        c.apply(&AssetPage::from_value(json!({"records": []}), 0, 30, 0));
        assert!(c.is_done());
        assert!(AssetCursor::new(0).next_range().is_none());
        assert_eq!(
            AssetCursor::new(10).starting_at(7).next_range(),
            Some((7, 10))
        );
        assert!(AssetCursor::new(10).starting_at(10).next_range().is_none());
    }
}
