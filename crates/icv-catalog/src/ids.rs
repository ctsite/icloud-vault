//! Typed row identifiers.
//!
//! An identifier says which row is meant; it grants nothing. Every read of
//! photos checks the identifier against a [`Viewer`](crate::Viewer)'s
//! scope, so identifiers may come straight from a URL.

use std::fmt;

use rusqlite::ToSql;
use rusqlite::types::{FromSql, FromSqlResult, ToSqlOutput, ValueRef};
use serde::{Deserialize, Serialize};

macro_rules! id_type {
    ($($(#[$meta:meta])* $name:ident;)*) => {$(
        $(#[$meta])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
        #[serde(transparent)]
        pub struct $name(i64);

        impl $name {
            pub const fn new(id: i64) -> Self {
                Self(id)
            }

            pub const fn get(self) -> i64 {
                self.0
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                self.0.fmt(f)
            }
        }

        impl ToSql for $name {
            fn to_sql(&self) -> rusqlite::Result<ToSqlOutput<'_>> {
                Ok(ToSqlOutput::from(self.0))
            }
        }

        impl FromSql for $name {
            fn column_result(value: ValueRef<'_>) -> FromSqlResult<Self> {
                i64::column_result(value).map(Self)
            }
        }
    )*};
}

id_type! {
    /// A user of the website.
    UserId;
    /// A web session.
    SessionId;
    /// An iCloud account (one Apple ID).
    AccountId;
    /// A library of an account: a CloudKit zone.
    LibraryId;
    /// A photo or video (a `CPLAsset`).
    AssetId;
    /// A `CPLMaster`.
    MasterId;
    /// A file of an asset or of its master.
    FileId;
    /// A file made for the website.
    DerivativeId;
    /// An album or folder.
    AlbumId;
    /// A person record.
    PersonId;
    /// A sync run.
    SyncRunId;
    /// A background job.
    JobId;
    /// An event of the outbox; also the pull cursor.
    EventId;
    /// A webhook integration.
    IntegrationId;
    /// A webhook delivery.
    DeliveryId;
    /// An API token.
    TokenId;
    /// An annotation.
    AnnotationId;
    /// A notification in the website's notification centre.
    NotificationId;
    /// An external notification channel.
    ChannelId;
    /// An entry of the audit log.
    AuditId;
    /// A run that frees iCloud space.
    FreeSpaceRunId;
    /// A CloudKit zone of iCloud Drive (the user's own drive or an app's).
    DriveZoneId;
    /// A folder or a file of iCloud Drive in the vault.
    DriveItemId;
    /// A content of a file of iCloud Drive (the current one or an earlier one).
    DriveFileId;
    /// A move of an account's folders.
    FolderMoveId;
}
