//! Errors of the CloudKit photos client.

/// What went wrong talking to CloudKit or the download hosts.
#[derive(Debug, thiserror::Error)]
pub enum PhotosError {
    #[error("request failed: {0}")]
    Http(#[from] reqwest::Error),
    /// The account login did not include the CloudKit service.
    #[error("the account has no CloudKit service (ckdatabasews)")]
    NoService,
    /// HTTP 401, 421 or 450, or an authentication error in the body. Check
    /// the session with `/validate` before anything else; do not retry blindly.
    #[error("{step}: the session was rejected (HTTP {status}, {code:?})")]
    SessionRejected {
        step: &'static str,
        status: u16,
        code: Option<String>,
    },
    /// HTTP 429 or 503, or `THROTTLED` / `TRY_AGAIN_LATER` in the body.
    #[error("{step}: Apple is throttling requests (retry after {retry_after:?} s)")]
    Throttled {
        step: &'static str,
        retry_after: Option<u64>,
    },
    /// The zone does not exist (`ZONE_NOT_FOUND`).
    #[error("{step}: zone not found")]
    ZoneNotFound { step: &'static str },
    /// Apple refused a sync token (`BAD_REQUEST` on `changes/zone` or
    /// `changes/database`). Drop the token and enumerate the zone again.
    #[error("{step}: the sync token was rejected ({reason:?})")]
    InvalidSyncToken {
        step: &'static str,
        reason: Option<String>,
    },
    /// A download URL has expired (HTTP 410). Fetch the record again for a
    /// fresh URL.
    #[error("the download URL has expired")]
    UrlExpired,
    /// Any other error status or server error code.
    #[error("{step}: HTTP {status}, server error {code:?}: {reason:?}")]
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

impl PhotosError {
    /// Whether the session should be checked (and possibly renewed) before
    /// anything else is attempted.
    pub fn is_session_problem(&self) -> bool {
        matches!(self, Self::SessionRejected { .. })
    }

    /// Whether the caller should pause before the next request.
    pub fn is_throttling(&self) -> bool {
        matches!(self, Self::Throttled { .. })
    }
}
