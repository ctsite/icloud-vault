//! Errors of the engine.

use std::path::{Path, PathBuf};

use icv_icloud::AuthError;
use icv_icloud::photos::PhotosError;

/// What stopped an operation of the engine.
#[derive(Debug, thiserror::Error)]
pub enum EngineError {
    #[error(transparent)]
    Catalog(#[from] icv_catalog::Error),

    #[error("{path}: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },

    #[error("iCloud: {0}")]
    Photos(#[from] PhotosError),

    #[error("iCloud Drive: {0}")]
    Drive(#[from] icv_icloud::drive::DriveError),

    #[error("iCloud shared albums: {0}")]
    SharedAlbums(#[from] icv_icloud::shared_albums::SharedAlbumsError),

    #[error("sign-in service: {0}")]
    Auth(#[from] AuthError),

    /// The saved session is not valid any more. A person has to sign in
    /// again; the engine never does.
    #[error("the iCloud session is not valid; the account needs to be signed in again")]
    NeedsReauth,

    /// There is no saved session for the account.
    #[error("no iCloud session is stored for this account")]
    NoSession,

    /// Apple asked to slow down and the engine stopped (by configuration or
    /// after waiting too often).
    #[error("Apple is throttling requests (retry after {retry_after:?} s)")]
    Throttled { retry_after: Option<u64> },

    /// CloudKit kept rejecting the session although it validated.
    #[error("iCloud rejected the session after it was checked again")]
    SessionRejected,

    /// Too many items failed in a row; the account's sync is paused.
    #[error("paused after {0} failures in a row")]
    Paused(u32),

    /// Another sync of the account runs (in this process or another).
    #[error("a sync of this account is already running")]
    Busy,

    #[error("cancelled")]
    Cancelled,

    /// The account's folders are moving (or a move stopped half way): it
    /// does not sync until they are in one place.
    #[error("the account's folders are moving")]
    FolderMoving,

    #[error("invalid configuration: {0}")]
    Config(String),

    #[error("{0}")]
    Invalid(String),

    #[error("the background task failed: {0}")]
    Task(String),
}

pub type Result<T, E = EngineError> = std::result::Result<T, E>;

impl EngineError {
    /// A stable code for why a run stopped, and its arguments, for the
    /// website to word (the `Display` text is technical English).
    pub fn code(&self) -> (&'static str, serde_json::Value) {
        use serde_json::json;
        match self {
            Self::NeedsReauth | Self::NoSession => (crate::sync::SESSION_EXPIRED, json!({})),
            Self::Throttled { retry_after } => (
                "sync.throttled",
                json!({ "retryAfterSeconds": retry_after }),
            ),
            Self::SessionRejected => ("sync.session_rejected", json!({})),
            Self::Paused(n) => ("sync.paused_failures", json!({ "failures": n })),
            Self::Busy => ("sync.already_running", json!({})),
            Self::FolderMoving => ("account.folder_moving", json!({})),
            Self::Cancelled => ("sync.cancelled", json!({})),
            Self::Io { source, .. } if source.kind() == std::io::ErrorKind::StorageFull => {
                ("sync.disk_full", json!({}))
            }
            Self::Io { .. } => ("sync.write_failed", json!({})),
            Self::Config(_) | Self::Invalid(_) => ("sync.config_invalid", json!({})),
            Self::Photos(_) | Self::Auth(_) | Self::Drive(_) | Self::SharedAlbums(_) => {
                ("sync.icloud_error", json!({}))
            }
            Self::Catalog(_) | Self::Task(_) => ("sync.failed", json!({})),
        }
    }

    pub(crate) fn io(path: impl AsRef<Path>, source: std::io::Error) -> Self {
        Self::Io {
            path: path.as_ref().to_path_buf(),
            source,
        }
    }
}

impl From<tokio::task::JoinError> for EngineError {
    fn from(e: tokio::task::JoinError) -> Self {
        Self::Task(e.to_string())
    }
}
