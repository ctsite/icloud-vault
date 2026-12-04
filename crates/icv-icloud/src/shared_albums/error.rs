//! Errors of the shared albums client.

use crate::photos::PhotosError;

/// What went wrong talking to the shared albums service (`sharedstreams`)
/// or to the hosts that serve its files.
#[derive(Debug, thiserror::Error)]
pub enum SharedAlbumsError {
    /// A transport error. The URL is removed from it: the service URLs carry
    /// account ids and album tokens, and download URLs are bearer links.
    #[error("request failed: {0}")]
    Http(reqwest::Error),
    /// The account login did not include the service (`sharedstreams`).
    #[error("the account has no shared albums service (sharedstreams)")]
    NoService,
    /// HTTP 401, 421 or 450: check the session with `/validate` before
    /// anything else; do not retry blindly.
    #[error("{step}: the session was rejected (HTTP {status})")]
    SessionRejected { step: &'static str, status: u16 },
    /// HTTP 429 or 503, or a throttling code in the body.
    #[error("{step}: Apple is throttling requests (retry after {retry_after:?} s)")]
    Throttled {
        step: &'static str,
        retry_after: Option<u64>,
    },
    /// HTTP 330: the request reached another partition than the one that
    /// holds the account (or the album). Another client reads the right
    /// host from `X-Apple-MMe-Host` in the body and asks again there.
    #[error("{step}: the service answered from the wrong partition (HTTP 330)")]
    WrongPartition {
        step: &'static str,
        host: Option<String>,
    },
    /// HTTP 404, or an item that is no longer in its album.
    #[error("{step}: not found")]
    NotFound { step: &'static str },
    /// A download URL has expired (HTTP 410). Read the item's page again
    /// for a fresh one.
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

impl From<reqwest::Error> for SharedAlbumsError {
    fn from(e: reqwest::Error) -> Self {
        Self::Http(e.without_url())
    }
}

impl From<PhotosError> for SharedAlbumsError {
    fn from(e: PhotosError) -> Self {
        match e {
            PhotosError::Http(e) => Self::Http(e),
            PhotosError::NoService => Self::NoService,
            PhotosError::SessionRejected { step, status, .. } => {
                Self::SessionRejected { step, status }
            }
            PhotosError::Throttled { step, retry_after } => Self::Throttled { step, retry_after },
            PhotosError::ZoneNotFound { step } => Self::NotFound { step },
            PhotosError::InvalidSyncToken { step, reason } => Self::Server {
                step,
                status: 400,
                code: Some("BAD_REQUEST".into()),
                reason,
            },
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

impl SharedAlbumsError {
    /// Whether the session should be checked (and possibly renewed) before
    /// anything else is attempted.
    pub fn is_session_problem(&self) -> bool {
        matches!(self, Self::SessionRejected { .. })
    }

    /// Whether the caller should pause before the next request.
    pub fn is_throttling(&self) -> bool {
        matches!(self, Self::Throttled { .. })
    }

    /// Whether a download failed because its URL no longer works: expired
    /// (410), or refused the way the download host refuses a URL it does
    /// not know (400, 403, 404). A fresh URL may work.
    pub fn is_stale_url(&self) -> bool {
        matches!(
            self,
            Self::UrlExpired
                | Self::Server {
                    step: "download",
                    status: 400 | 403 | 404,
                    ..
                }
        )
    }
}
