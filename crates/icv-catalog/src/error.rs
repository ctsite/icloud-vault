use thiserror::Error;

/// Errors of the catalog.
#[derive(Debug, Error)]
pub enum Error {
    #[error("database error: {0}")]
    Sqlite(#[from] rusqlite::Error),

    #[error("JSON error: {0}")]
    Json(#[from] serde_json::Error),

    #[error("random number generator failed: {0}")]
    Random(#[from] getrandom::Error),

    /// The database was written by a newer version of icloud-vault.
    #[error("the database schema is version {found}, newer than the {supported} this build knows")]
    SchemaTooNew { found: i64, supported: i64 },

    /// A migration failed; the database is left at the version before it.
    #[error("migration {version} ({name}) failed: {source}")]
    Migration {
        version: i64,
        name: &'static str,
        #[source]
        source: rusqlite::Error,
    },

    /// The principal of a [`Viewer`](crate::Viewer) is gone: the user was
    /// disabled or deleted, the session ended, the token was revoked or
    /// expired.
    #[error("the viewer is no longer signed in")]
    Unauthenticated,

    /// The hidden area needs a recently confirmed password.
    #[error("the hidden area is locked")]
    HiddenLocked,

    /// The principal may not do this. Reads of photos never return this for
    /// a single object: an object outside the viewer's scope is reported
    /// as absent, the same as one that does not exist.
    #[error("not allowed: {0}")]
    Forbidden(&'static str),

    /// A management object (user, account, token, ...) does not exist.
    #[error("{0} not found")]
    NotFound(&'static str),

    /// A uniqueness rule was broken, for example a username already taken.
    #[error("conflict: {0}")]
    Conflict(String),

    /// An argument was not acceptable.
    #[error("invalid input: {0}")]
    Invalid(String),
}

pub type Result<T, E = Error> = std::result::Result<T, E>;

/// Turns a UNIQUE constraint failure into [`Error::Conflict`].
pub(crate) fn conflict_on_unique(err: rusqlite::Error, what: &str) -> Error {
    if let rusqlite::Error::SqliteFailure(e, _) = &err
        && matches!(
            e.extended_code,
            rusqlite::ffi::SQLITE_CONSTRAINT_UNIQUE | rusqlite::ffi::SQLITE_CONSTRAINT_PRIMARYKEY
        )
    {
        return Error::Conflict(what.to_owned());
    }
    Error::Sqlite(err)
}
