//! iCloud Drive's records in CloudKit: the container `com.apple.clouddocs`
//! on `ckdatabasews`, with a zone per app library (`com.apple.CloudDocs`
//! for the user's own drive, `com.apple.Pages`, ...).
//!
//! The same items `drivews` lists are records here: a folder is a
//! `directory/<docwsid>` record, a file a `documentStructure/<docwsid>`
//! record (name, parent, dates) plus a `documentContent/<docwsid>` record
//! (the file itself). `changes/database` and `changes/zone` work on this
//! container as on Photos', so a zone can be followed from a sync token.
//!
//! Read only, like the rest of [`crate::drive`]: no write request is
//! reachable through [`DriveRecordsClient`].

use super::error::DriveError;
use super::items::DriveDownload;
use crate::photos::wire::{ZoneChanges, ZoneChangesQuery};
use crate::photos::{
    ByteRange, Database, DatabaseChanges, PhotosClient, Record, SyncToken, Zone, ZoneCursor, ZoneId,
};

/// The CloudKit container of iCloud Drive.
pub const CONTAINER: &str = "com.apple.clouddocs";

/// Client for iCloud Drive's CloudKit container of one signed-in account.
pub struct DriveRecordsClient {
    inner: PhotosClient,
}

impl std::fmt::Debug for DriveRecordsClient {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DriveRecordsClient").finish_non_exhaustive()
    }
}

impl DriveRecordsClient {
    pub(crate) fn new(inner: PhotosClient) -> Self {
        Self { inner }
    }

    pub fn with_observer(self, observer: crate::auth::Observer) -> Self {
        Self {
            inner: self.inner.with_observer(observer),
        }
    }

    /// `zones/list`: a zone per app library, each with its sync token.
    pub async fn list_zones(&self, db: Database) -> Result<Vec<Zone>, DriveError> {
        Ok(self.inner.list_zones(db).await?)
    }

    /// `changes/database`: the zones that changed since `token`.
    pub async fn database_changes(
        &self,
        db: Database,
        token: Option<&SyncToken>,
    ) -> Result<DatabaseChanges, DriveError> {
        Ok(self.inner.database_changes(db, token).await?)
    }

    /// Fetches and takes in the next page of `cursor` (`changes/zone`);
    /// `None` once it is caught up. Pages can be empty with more to come.
    pub async fn next_changes(
        &self,
        db: Database,
        cursor: &mut ZoneCursor,
    ) -> Result<Option<Vec<Record>>, DriveError> {
        Ok(self.inner.next_changes(db, cursor).await?)
    }

    /// One `changes/zone` page for a query a [`ZoneCursor`] made (so the
    /// caller can retry the same page and then hand the answer to the
    /// cursor).
    pub async fn zone_changes(
        &self,
        db: Database,
        query: ZoneChangesQuery,
    ) -> Result<ZoneChanges, DriveError> {
        Ok(self.inner.zone_changes(db, query).await?)
    }

    /// `records/lookup` by record name (for example
    /// `documentContent/<docwsid>`), for fresh download URLs.
    pub async fn lookup(
        &self,
        db: Database,
        zone: &ZoneId,
        names: &[&str],
    ) -> Result<Vec<Record>, DriveError> {
        Ok(self.inner.lookup(db, zone, names, None).await?)
    }

    /// Starts downloading an asset's `downloadURL` (no cookies needed).
    pub async fn download(
        &self,
        url: &str,
        range: Option<ByteRange>,
    ) -> Result<DriveDownload, DriveError> {
        Ok(DriveDownload::new(self.inner.download(url, range).await?))
    }
}
