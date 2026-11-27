//! Errors of the iCloud Drive client.

use crate::photos::PhotosError;

/// What went wrong talking to iCloud Drive (`drivews`, `docws`) or to the
/// hosts that serve its files.
#[derive(Debug, thiserror::Error)]
pub enum DriveError {
    /// A transport error. The URL is removed from it: the service URLs carry
    /// account ids and download URLs are bearer links.
    #[error("request failed: {0}")]
    Http(reqwest::Error),
    /// The account login did not include iCloud Drive (`drivews`, `docws`).
    #[error("the account has no iCloud Drive service (drivews, docws)")]
    NoService,
    /// HTTP 401, 421 or 450: check the session with `/validate` before
    /// anything else; do not retry blindly.
    #[error("{step}: the session was rejected (HTTP {status})")]
    SessionRejected { step: &'static str, status: u16 },
    /// HTTP 423: the service wants the PCS cookies that an account with
    /// Advanced Data Protection only gets after a device consents.
    #[error("{step}: the service needs device consent for web access (HTTP 423)")]
    ConsentRequired { step: &'static str },
    /// HTTP 429 or 503, or a throttling code in the body.
    #[error("{step}: Apple is throttling requests (retry after {retry_after:?} s)")]
    Throttled {
        step: &'static str,
        retry_after: Option<u64>,
    },
    /// HTTP 404, or an item the service reports as unknown.
    #[error("{step}: not found")]
    NotFound { step: &'static str },
    /// Apple refused a CloudKit sync token: drop it and read the zone again
    /// from the start.
    #[error("{step}: the sync token was rejected ({reason:?})")]
    InvalidSyncToken {
        step: &'static str,
        reason: Option<String>,
    },
    /// A download URL has expired (HTTP 410). Ask for a new one.
    #[error("the download URL has expired")]
    UrlExpired,
    /// Any other error status.
    #[error("{step}: HTTP {status}, {code:?}: {reason:?}")]
    Server {
        step: &'static str,
        status: u16,
        code: Option<String>,
        reason: Option<String>,
    },
    /// The response did not have the expected shape.
    #[error("{step}: {detail}")]
    Protocol { step: &'static str, detail: String },
}

impl From<reqwest::Error> for DriveError {
    fn from(e: reqwest::Error) -> Self {
        Self::Http(e.without_url())
    }
}

impl From<PhotosError> for DriveError {
    fn from(e: PhotosError) -> Self {
        match e {
            PhotosError::Http(e) => Self::Http(e),
            PhotosError::NoService => Self::NoService,
            PhotosError::SessionRejected { step, status, .. } => {
                Self::SessionRejected { step, status }
            }
            PhotosError::Throttled { step, retry_after } => Self::Throttled { step, retry_after },
            PhotosError::ZoneNotFound { step } => Self::NotFound { step },
            PhotosError::InvalidSyncToken { step, reason } => {
                Self::InvalidSyncToken { step, reason }
            }
            PhotosError::UrlExpired => Self::UrlExpired,
            PhotosError::Server {
                step,
                status,
                code,
                reason,
            } => Self::Server {
                step,
                status,
                code,
                reason,
            },
            PhotosError::Protocol { step, detail } => Self::Protocol { step, detail },
        }
    }
}

impl DriveError {
    /// Whether the session should be checked (and possibly renewed) before
    /// anything else is attempted.
    pub fn is_session_problem(&self) -> bool {
        matches!(
            self,
            Self::SessionRejected { .. } | Self::ConsentRequired { .. }
        )
    }

    /// Whether the caller should pause before the next request.
    pub fn is_throttling(&self) -> bool {
        matches!(self, Self::Throttled { .. })
    }
}
