//! iCloud Photos, read through CloudKit's web service (`ckdatabasews`) the
//! way the icloud.com web client reads it.
//!
//! The library lives in the container `com.apple.photos.cloud`. The user's
//! own library is the zone `PrimarySync` of the private database; an iCloud
//! Shared Photo Library is a `SharedSync-<UUID>` zone. Every item is a pair
//! of records: a `CPLAsset` (the library entry: dates, flags, edits) that
//! points to a `CPLMaster` (the original file and Apple's renditions of it).
//!
//! [`PhotosClient`] makes the requests; [`ZoneCursor`] and [`QueryCursor`]
//! page through `changes/zone` and `records/query`; [`records`] turns raw
//! records into typed values. Everything reads, except
//! [`PhotosClient::move_to_recently_deleted`] ([`trash`]).

pub mod checksum;
pub(crate) mod client;
pub mod enc;
mod error;
pub mod faces;
pub mod index;
pub mod records;
pub mod sync;
pub mod trash;
pub mod wire;

pub use checksum::{ChecksumVerifier, FileChecksum};
pub use client::{
    ByteRange, CLIENT_BUILD_NUMBER, CLIENT_MASTERING_NUMBER, CONTAINER, Database, Download,
    IndexingState, MAX_CHANGES_PAGE, PhotosClient, RequestParams,
};
pub use error::PhotosError;
pub use records::{Change, ResourceKind, classify};
pub use sync::{QueryCursor, ZoneCursor};
pub use trash::{TrashOutcome, TrashTarget};
pub use wire::{DatabaseChanges, Record, SyncToken, Zone, ZoneId, ZoneKind};
