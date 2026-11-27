//! iCloud Drive, read through the services the icloud.com web client uses:
//! the folder service `drivews` (listings and item details) and the
//! document service `docws` (download tokens). The same requests are made
//! by pyicloud (`pyicloud/services/drive.py`) and rclone's iCloud Drive
//! backend, both MIT-licensed.
//!
//! Items are addressed by a `drivewsid` of the form `<TYPE>::<zone>::<id>`:
//! [`ROOT_ID`] is the root of the user's drive, [`TRASH_ID`] its Recently
//! Deleted folder. Files are downloaded in two steps: [`DriveClient::download_token`]
//! hands out a pre-signed URL, which [`DriveClient::download`] fetches.
//!
//! Everything here reads; nothing in iCloud Drive is changed.

mod client;
mod cloudkit;
mod error;

pub use client::{CLOUD_DOCS_ZONE, DriveClient, FolderRequest, ROOT_ID, Service, TRASH_ID};
pub use cloudkit::{CONTAINER as CLOUDKIT_CONTAINER, DriveRecordsClient};
pub use error::DriveError;
