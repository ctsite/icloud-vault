//! Errors of the media functions.

use std::path::PathBuf;
use std::time::Duration;

/// What went wrong. The messages name the tool and say what to do where
/// that helps; they never include the content of a file.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// The work needs a tool or a feature of a tool that is not available.
    /// Carries what was needed and why it is missing, for example "HEIC
    /// decoding" and "libvips has no HEIF loader".
    #[error("{what} is not available: {reason}")]
    Unsupported { what: String, reason: String },

    /// The file is not of a kind this crate handles.
    #[error("unsupported file type: {0}")]
    UnsupportedFile(String),

    /// A tool could not be started.
    #[error("could not start {tool}: {source}")]
    Spawn {
        tool: String,
        #[source]
        source: std::io::Error,
    },

    /// A tool ran longer than allowed and was killed.
    #[error("{tool} did not finish within {after:?} and was stopped")]
    Timeout { tool: String, after: Duration },

    /// A tool exited unsuccessfully (or was killed by a signal). `detail`
    /// is the end of what it wrote to stderr.
    #[error("{tool} failed ({status}): {detail}")]
    ToolFailed {
        tool: String,
        status: String,
        detail: String,
    },

    /// A tool's output was not what was expected (or was too large).
    #[error("unexpected output from {tool}: {detail}")]
    BadOutput { tool: String, detail: String },

    /// The file's metadata could not be read.
    #[error("could not read metadata: {0}")]
    Metadata(String),

    /// A request was invalid (for example a relative path).
    #[error("invalid request: {0}")]
    Invalid(String),

    #[error("{path}: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
}

impl Error {
    pub(crate) fn io(path: impl Into<PathBuf>, source: std::io::Error) -> Self {
        Self::Io {
            path: path.into(),
            source,
        }
    }

    pub(crate) fn unsupported(what: impl Into<String>, reason: impl Into<String>) -> Self {
        Self::Unsupported {
            what: what.into(),
            reason: reason.into(),
        }
    }

    /// Whether trying again later could help: a timeout, a tool that could
    /// not start for lack of resources or a file error may be load or a
    /// passing condition; a missing tool, a tool that rejects the file or
    /// an unsupported file will not change by waiting.
    pub fn is_retryable(&self) -> bool {
        match self {
            Self::Timeout { .. } | Self::Io { .. } => true,
            Self::Spawn { source, .. } => !matches!(
                source.kind(),
                std::io::ErrorKind::NotFound | std::io::ErrorKind::PermissionDenied
            ),
            _ => false,
        }
    }
}

pub type Result<T, E = Error> = std::result::Result<T, E>;
