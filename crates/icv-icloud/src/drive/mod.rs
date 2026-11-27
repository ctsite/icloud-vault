//! iCloud Drive, read through the services the icloud.com web client uses:
//! the folder service `drivews` (listings and item details), the document
//! service `docws` (download tokens) and the drive's CloudKit container
//! `com.apple.clouddocs` (records and their changes). pyicloud
//! (`pyicloud/services/drive.py`) and rclone's iCloud Drive backend, both
//! MIT-licensed, send the same `drivews` and `docws` requests.
//!
//! Items are addressed by a `drivewsid` of the form `<TYPE>::<zone>::<id>`:
//! [`ROOT_ID`] is the root of the user's drive, [`TRASH_ID`] its Recently
//! Deleted folder, and each app library (Pages, Numbers, ...) is a zone of
//! its own. [`TreeWalk`] lists the folders breadth first. Files are
//! downloaded in two steps: [`DriveClient::download_token`] hands out a
//! pre-signed URL, which [`DriveClient::download`] fetches (ranges work, and
//! the token's signature checks the bytes). [`DriveRecordsClient`] reads the
//! same items as CloudKit records ([`DriveRecord`]), which a sync token can
//! follow.
//!
//! Everything here reads; nothing in iCloud Drive is changed.

mod client;
mod cloudkit;
mod error;
pub mod items;
pub mod records;
mod walk;

pub use client::{CLOUD_DOCS_ZONE, DriveClient, FolderRequest, ROOT_ID, Service, TRASH_ID};
pub use cloudkit::{CONTAINER as CLOUDKIT_CONTAINER, DriveRecordsClient};
pub use error::DriveError;
pub use items::{DownloadToken, DriveDownload, DriveId, DriveItem, FileToken, ItemKind, Listing};
pub use records::{Asset, DriveRecord, RecordKind};
pub use walk::{TreeWalk, WalkPage, Walked};
