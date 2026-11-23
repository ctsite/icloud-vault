//! Names of the server-side indexes of the photo library.
//!
//! `records/query` takes an index name where CloudKit would take a record
//! type. Listing an index and counting it use different names: the listing
//! returns `CPLAsset` + `CPLMaster` pairs (`…AndMaster…`), the count
//! (`HyperionIndexCountLookup`, see [`super::PhotosClient::count`]) takes the
//! asset-only name. The asset-only names cannot be listed (`NOT_FOUND`).
//!
//! Exercised against a live library: listing [`ALL`], [`HIDDEN`],
//! [`RECENTLY_DELETED`], [`ALBUMS`], [`ALBUM_ITEMS`] and [`SMART_ALBUM`]
//! with the screenshot and favourite filters, and every count name except
//! [`count::album`]. The other smart album filter values are the ones
//! other iCloud Photos clients send.

use super::wire::{Filter, QueryRequest, ZoneId};

/// Every visible item: neither hidden nor in "Recently Deleted".
pub const ALL: &str = "CPLAssetAndMasterByAssetDateWithoutHiddenOrDeleted";
/// Hidden items.
pub const HIDDEN: &str = "CPLAssetAndMasterHiddenByAssetDate";
/// Items in "Recently Deleted", ordered by when they will be removed.
pub const RECENTLY_DELETED: &str = "CPLAssetAndMasterDeletedByExpungedDate";
/// The items of one smart album; needs a `smartAlbum` filter, see
/// [`SmartAlbum`].
pub const SMART_ALBUM: &str = "CPLAssetAndMasterInSmartAlbumByAssetDate";
/// The albums and folders of one folder (`parentId`), or the top level.
pub const ALBUMS: &str = "CPLAlbumByPositionLive";
/// The items of one album (`parentId`), with their memberships.
pub const ALBUM_ITEMS: &str = "CPLContainerRelationLiveByPosition";
/// Whether Apple has finished indexing the library.
pub const INDEXING_STATE: &str = "CheckIndexingState";

/// Names for [`super::PhotosClient::count`].
pub mod count {
    pub const ALL: &str = "CPLAssetByAssetDateWithoutHiddenOrDeleted";
    pub const HIDDEN: &str = "CPLAssetHiddenByAssetDate";
    pub const RECENTLY_DELETED: &str = "CPLAssetDeletedByExpungedDate";
    pub const BURSTS: &str = "CPLAssetBurstStackAssetByAssetDate";

    /// The items of one album.
    pub fn album(album_record_name: &str) -> String {
        format!("CPLContainerRelationNotDeletedByAssetDate:{album_record_name}")
    }
}

/// The smart albums Apple maintains from the items' attributes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SmartAlbum {
    Favorites,
    Videos,
    LivePhotos,
    Screenshots,
    Panoramas,
    SlowMotion,
    TimeLapse,
}

impl SmartAlbum {
    pub const ALL: [Self; 7] = [
        Self::Favorites,
        Self::Videos,
        Self::LivePhotos,
        Self::Screenshots,
        Self::Panoramas,
        Self::SlowMotion,
        Self::TimeLapse,
    ];

    /// The value of the `smartAlbum` filter when listing [`SMART_ALBUM`].
    pub fn filter_value(self) -> &'static str {
        match self {
            Self::Favorites => "FAVORITE",
            Self::Videos => "VIDEO",
            Self::LivePhotos => "LIVE",
            Self::Screenshots => "SCREENSHOT",
            Self::Panoramas => "PANORAMA",
            Self::SlowMotion => "SLOMO",
            Self::TimeLapse => "TIMELAPSE",
        }
    }

    /// The name to count the smart album with.
    pub fn count_name(self) -> &'static str {
        match self {
            Self::Favorites => "CPLAssetInSmartAlbumByAssetDate:Favorite",
            Self::Videos => "CPLAssetInSmartAlbumByAssetDate:Video",
            Self::LivePhotos => "CPLAssetInSmartAlbumByAssetDate:Live",
            Self::Screenshots => "CPLAssetInSmartAlbumByAssetDate:Screenshot",
            Self::Panoramas => "CPLAssetInSmartAlbumByAssetDate:Panorama",
            Self::SlowMotion => "CPLAssetInSmartAlbumByAssetDate:Slomo",
            Self::TimeLapse => "CPLAssetInSmartAlbumByAssetDate:Timelapse",
        }
    }
}

impl QueryRequest {
    /// A listing of an item index ([`ALL`], [`HIDDEN`], [`RECENTLY_DELETED`])
    /// from its first position. `results_limit` counts records, and Apple
    /// fills a page with whole asset + master pairs only, so a limit of 5
    /// returns 4 records.
    pub fn items(zone: ZoneId, index: &str) -> Self {
        Self::new(zone, index)
            .filter(Filter::equals_int("startRank", 0))
            .filter(Filter::equals_string("direction", "ASCENDING"))
    }

    /// A listing of one smart album.
    pub fn smart_album(zone: ZoneId, album: SmartAlbum) -> Self {
        Self::items(zone, SMART_ALBUM)
            .filter(Filter::equals_string("smartAlbum", album.filter_value()))
    }

    /// The albums and folders in `folder`, or at the top level.
    pub fn albums(zone: ZoneId, folder: Option<&str>) -> Self {
        let request = Self::new(zone, ALBUMS);
        match folder {
            Some(parent) => request.filter(Filter::equals_string("parentId", parent)),
            None => request,
        }
    }

    /// The items of an album, each as asset, master and membership.
    pub fn album_items(zone: ZoneId, album: &str) -> Self {
        Self::items(zone, ALBUM_ITEMS).filter(Filter::equals_string("parentId", album))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_smart_album_queries() {
        let q = QueryRequest::smart_album(ZoneId::primary(), SmartAlbum::Screenshots);
        let body = serde_json::to_value(&q).unwrap();
        assert_eq!(body["query"]["recordType"], SMART_ALBUM);
        let filters = body["query"]["filterBy"].as_array().unwrap();
        assert_eq!(filters.len(), 3);
        assert_eq!(filters[0]["fieldName"], "startRank");
        assert_eq!(filters[0]["fieldValue"]["type"], "INT64");
        assert_eq!(filters[2]["fieldName"], "smartAlbum");
        assert_eq!(filters[2]["fieldValue"]["value"], "SCREENSHOT");
        assert_eq!(
            SmartAlbum::Screenshots.count_name(),
            "CPLAssetInSmartAlbumByAssetDate:Screenshot"
        );
    }

    #[test]
    fn builds_album_queries() {
        let top = serde_json::to_value(QueryRequest::albums(ZoneId::primary(), None)).unwrap();
        assert!(top["query"].get("filterBy").is_none());
        let items =
            serde_json::to_value(QueryRequest::album_items(ZoneId::primary(), "album-1")).unwrap();
        assert_eq!(
            items["query"]["filterBy"][2]["fieldValue"]["value"],
            "album-1"
        );
        assert_eq!(
            count::album("album-1"),
            "CPLContainerRelationNotDeletedByAssetDate:album-1"
        );
    }
}
