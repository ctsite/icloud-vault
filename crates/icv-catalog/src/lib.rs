//! The catalog of icloud-vault: one SQLite database that holds the users,
//! the iCloud accounts and who may see them, everything known about each
//! photo and its files, the sync state, the outbox of events and the audit
//! log.
//!
//! # The permission boundary
//!
//! This crate is the only place where "user X" becomes "the photos X may
//! see". Every read of photos, metadata, files, derivatives, albums,
//! search results, events or annotations takes a [`Viewer`], which only the
//! catalog can make (from a user, a web session or an API token). Each
//! such read resolves the viewer's scope again inside its own read
//! transaction and narrows its SQL to the viewer's libraries. An object
//! outside the scope reads as absent, the same as one that does not exist.
//! Administrators, the super administrator included, see no photos of an
//! account that is not shared with them, and nobody shares one with
//! themself. API tokens and webhooks never reach further than the
//! administrator who made them can see at the time they are used.
//!
//! Methods without a viewer that return photo data ([`Writer::claim_downloads`],
//! [`Writer::raw_records`], ...) are for the sync engine, not for answering
//! requests.
//!
//! # Connections
//!
//! [`Catalog`] holds one writing connection and a small pool of readers
//! (SQLite in WAL mode). All calls block: an async server runs them with
//! `spawn_blocking`, and the sync engine keeps its writes on one thread and
//! batches them. See [`Catalog`] for details.
//!
//! # Layout
//! * [`Reader`]: reads. Those about photos take a [`Viewer`].
//! * [`Writer`]: what the sync engine records (records, downloads, runs,
//!   jobs), and the management of users, accounts, grants, tokens and
//!   webhooks, each checked against an [`Actor`] and audited.

// Rows are often read into a tuple right where they are used.
#![allow(clippy::type_complexity)]

mod accounts;
mod audit;
mod db;
mod drive;
mod drive_site;
mod error;
mod events;
mod files;
mod folders;
mod free_space;
mod fts;
mod health;
pub mod ids;
mod impersonation;
mod ingest;
mod list;
pub mod migrations;
mod model;
mod notifications;
mod passkeys;
mod people;
mod places;
mod query;
mod rehearsal;
mod scope;
mod server;
mod settings;
mod shared_albums;
mod site;
mod sql;
mod storage;
pub mod time;
mod tokens;
mod users;
mod vault;
mod work;

pub use accounts::{
    Account, AccountFolder, AccountUpdate, FILES_SUBFOLDER, Grant, Library, NewAccount,
    PHOTOS_SUBFOLDER, SETTING_USERS_MAY_LINK, SHARED_ALBUMS_SUBFOLDER, SealedSecret,
    VisibleAccount, ZoneInput, shared_albums_dir_of, subfolders,
};
pub use audit::{Actor, AuditAction, AuditEntry, AuditFilter, AuditRecord};
pub use db::{
    Catalog, CatalogOptions, Reader, StatementCounts, StatementTally, Writer,
    latest_schema_version, schema_version_of,
};
pub use drive::{
    APP_DOCUMENTS_DOC, CLOUD_DOCS_ZONE, DRIVE_ROOT_DOC, DeletedRecord, DriveApplyStats, DriveBatch,
    DriveChange, DriveDownloadTask, DriveDownloaded, DriveLayout, DriveTreeRow, DriveZone,
    FILE_ADDED, FILE_DELETED_IN_ICLOUD, FILE_KINDS, FILE_MOVED, FILE_PURGED, FILE_RESTORED,
    FILE_TRASHED, FILE_UPDATED, FilesConfig, is_file_kind, top_doc,
};
pub use drive_site::{
    Crumb, DriveContent, DriveDetail, DriveEntry, DriveFigures, DriveFolderPage, DriveLocation,
    DriveRow, DriveRowPage, DriveSelection, DriveSort, DriveVersion, FILES_DELETIONS_HELD,
    FilesChanged, FilesUpdate, by_account as drive_by_account, natural_cmp, subtree_live_figures,
};
pub use error::{Error, Result};
pub use events::{
    ACCOUNT_NEEDS_REAUTH, ANNOTATION_CHANGED, ASSET_ADDED, ASSET_DELETED_IN_ICLOUD, ASSET_KINDS,
    ASSET_UPDATED, Delivery, DeliveryResult, DeliveryTask, EVENT_KINDS, Event, Integration,
    IntegrationChange, NewIntegration, SYNC_COMPLETED, SYNC_FAILED, WEBHOOK_TEST,
};
pub use files::{
    CheckFile, CheckRecorded, DerivativeInput, DownloadCounts, DownloadTask, Downloaded, Exif,
    LocalFile, MediaFile, MediaInputs,
};
pub use folders::{
    FolderMove, Folders, MoveCause, MoveState, MoveStep, NewFolderMove, StepOp, StepState,
};
pub use free_space::{
    AUDIT_FREE_SPACE_CANCEL, AUDIT_FREE_SPACE_RUN, FreeSpaceFilter, FreeSpaceItem, FreeSpaceRules,
    FreeSpaceRun, KeptFile, NewFreeSpaceRun, NewRunItem, Readiness, RunItem, StateCount,
    UNSUPPORTED_FLAGS, item_state, run_state,
};
pub use health::{
    AccountHealth, HealthFigures, ProblemCount, UnrecoverableFile, UnrecoverablePage,
};
pub use ids::*;
pub use impersonation::{
    ActingEnd, END_ACTION as ACTING_END_ACTION, START_ACTION as ACTING_START_ACTION,
};
pub use ingest::{
    AlbumRecord, ApplyStats, AssetRecord, ChangeBatch, EnumerationCoverage, FaceCropRecord,
    FaceRecord, Location, MasterRecord, MembershipRecord, OtherRecord, PersonRecord, RawRecord,
    RecordChange, RecordState, RemoteFile, SharedItemFacts,
};
pub use list::{
    BucketList, ListBucket, ListFacets, ListGranularity, ListItem, ListOrder, ListPage, ListQuery,
    MediaTypes, PageAt,
};
pub use model::{
    AccessRole, AccountStatus, Area, CheckProblem, CkDatabase, DerivativeSource, DerivativeState,
    Destination, DriveKind, FileKind, FileState, IcloudState, LibraryKind, MediaFlags, MediaKind,
    Purpose, Realm, RetryPolicy, Role, SmartAlbum, TokenScope, TrashReason, VaultMode, VaultPolicy,
};
pub use notifications::{Channel, Notification};
pub use passkeys::{AddRefused, NewPasskey, Passkey, PasskeySummary};
pub use people::{
    AvatarFile, CropTask, FaceBox, PersonInPhoto, PersonSummary, REREAD_BATCH, Reread,
};
pub use places::{FILL_BATCH, PlaceFill, PlaceInput, PlaceLabel, PlaceName, PlaceResolver};
pub use query::{
    AlbumRef, AlbumSummary, AssetDetail, AssetFilter, AssetSummary, Bucket, BucketKey, Counts,
    Cursor, DerivativeLocation, DerivativeSummary, FileLocation, FileSummary, Granularity,
    MasterInfo, Page, Person, RawAsset, SearchQuery, ThumbRef,
};
pub use rehearsal::{
    CatalogCopy, CopyRefusal, PROGRAM, ProgramNote, SealedOwner, SealedValue, WrittenFile,
    WrittenIn, open_copy,
};
pub use scope::{Narrowing, Principal, Session, Viewer};
pub use server::{AccountFigures, AppleSignIn, ChannelDelivery, FailureDetail, Subscription};
pub use shared_albums::{
    FollowAlbum, HeldAlbum, SHARED_ALBUM_HELD, SharedAlbumCard, SharedAlbumDetail,
    SharedAlbumFacts, SharedAlbumRow, SharedAlbumsFigures, SharedBatch, SharedHoldResolved,
    SharedItemInfo, SharedMember, strip_share_secrets,
};
pub use site::{
    AlbumPlace, AnnotationSource, AssetView, LabelSuggestion, MediaFileRef, MediaItem, Rendition,
    RenditionFile, SearchOptions, SharedLibrarySummary, Suggestions, VaultItem,
};
pub use storage::{
    KindBytes, STORAGE_DAYS_KEPT, STORAGE_SINCE_DAY, StorageDay, StorageKind, StorageUsage,
};
pub use tokens::{Annotation, ApiToken, MAX_ANNOTATION_BYTES, NewApiToken};
pub use users::{NewUser, SuperAdministrator, TotpSecret, User, UserCredentials};
pub use vault::{
    ACCOUNT_DELETIONS_HELD, ASSET_PURGED, ASSET_RESTORED, ASSET_TRASHED, MirrorSummary, PurgeFile,
    PurgePlan, TrashItem, VaultOnly,
};
pub use work::{
    Job, JobState, NewJob, Recovery, RunCause, RunError, RunKind, RunStatus, SyncFailure, SyncRun,
};
