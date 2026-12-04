//! iCloud Shared Albums, read through the service the icloud.com web client
//! uses for them (`sharedstreams`). pyicloud
//! (`pyicloud/services/photos/shared_streams.py`, MIT-licensed) sends the
//! same requests.
//!
//! Shared albums are not the iCloud Shared Photo Library (a CloudKit zone,
//! see [`crate::photos`]): they are the albums the account shares with
//! invited people (owned) and the ones others share with it (subscribed).
//! [`SharedAlbumsClient::albums`] lists both; every album has a base URL of
//! its own for the requests about it, possibly on another host.
//! [`SharedAlbumsClient::asset_count`] counts an album's items and
//! [`AssetCursor`] pages through them; each item is a `CPLMaster` and a
//! `CPLAsset` record, read with the photo library's views
//! ([`SharedItem`]). Files are downloaded from pre-signed URLs like the
//! library's ([`SharedAlbumsClient::download_item`] reads an item again
//! when its URL has expired).
//!
//! Everything here reads; nothing in a shared album is changed.

mod albums;
mod client;
mod error;
mod items;

pub use albums::{AlbumList, SharedAlbum, Sharing};
pub use client::SharedAlbumsClient;
pub use error::SharedAlbumsError;
pub use items::{
    AssetCursor, AssetPage, Contribution, DEFAULT_PAGE_SIZE, SharedItem, URL_LIFETIME_S,
};
