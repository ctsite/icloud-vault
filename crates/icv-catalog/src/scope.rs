//! Who is reading, and which photos that lets them see.
//!
//! A [`Viewer`] names a principal: a user (optionally through a web
//! session) or an API token. It can only be obtained from the catalog,
//! which checks that the principal exists and may sign in. It holds no
//! permissions itself: every read resolves the viewer's scope again inside
//! its own read transaction, so a revoked grant, a disabled user, an ended
//! session or a revoked token takes effect on the next read, even for a
//! `Viewer` kept across a long export.
//!
//! The scope of a user is the set of accounts in `account_access` for that
//! user; administrators get nothing more. The scope of a token is the
//! token's accounts that its creator may still see, with the token's own
//! permissions. Hidden photos are in scope only for a web session whose
//! password was confirmed again recently; API tokens never see them.

use rusqlite::{Connection, OptionalExtension, params, params_from_iter};

use crate::db::Reader;
use crate::error::{Error, Result};
use crate::ids::{AccountId, LibraryId, SessionId, TokenId, UserId};
use crate::model::{Area, LibraryKind, TokenScope};
use crate::sql::placeholders;
use crate::time::now_ms;

/// Who a [`Viewer`] is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Principal {
    User(UserId),
    ApiToken(TokenId),
}

/// The principal of a read of photos. Made only by
/// [`Reader::viewer_for_user`], [`Reader::viewer_for_session`] and
/// [`Reader::viewer_for_api_token`]; it cannot be built, defaulted or
/// deserialized elsewhere.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Viewer {
    principal: Principal,
    session: Option<SessionId>,
}

impl Viewer {
    pub fn principal(&self) -> Principal {
        self.principal
    }

    /// The user behind the viewer, if it is a user.
    pub fn user(&self) -> Option<UserId> {
        match self.principal {
            Principal::User(u) => Some(u),
            Principal::ApiToken(_) => None,
        }
    }

    /// The token behind the viewer, if it is an API token.
    pub fn token(&self) -> Option<TokenId> {
        match self.principal {
            Principal::ApiToken(t) => Some(t),
            Principal::User(_) => None,
        }
    }

    pub fn session(&self) -> Option<SessionId> {
        self.session
    }
}

/// A web session, as stored.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Session {
    pub id: SessionId,
    pub user_id: UserId,
    pub mfa_pending: bool,
    pub elevated_until: Option<i64>,
    pub created_at: i64,
    pub last_seen_at: i64,
    pub expires_at: i64,
}

/// What a viewer may see right now. Internal: resolved per read.
#[derive(Debug, Clone)]
pub(crate) struct Scope {
    /// Sorted.
    pub accounts: Vec<AccountId>,
    pub libraries: Vec<ScopeLibrary>,
    pub hidden: bool,
    pub catalog_read: bool,
    pub files_read: bool,
    pub annotations_write: bool,
    pub namespace: Option<String>,
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct ScopeLibrary {
    pub id: LibraryId,
    pub account: AccountId,
    pub kind: LibraryKind,
}

/// Narrowing a scope further, as requested by the caller. Accounts or
/// libraries outside the scope simply match nothing.
#[derive(Debug, Clone, Default)]
pub struct Narrowing<'a> {
    pub accounts: Option<&'a [AccountId]>,
    pub libraries: Option<&'a [LibraryId]>,
    pub library_kind: Option<LibraryKind>,
}

impl Scope {
    pub fn has_account(&self, account: AccountId) -> bool {
        self.accounts.binary_search(&account).is_ok()
    }

    /// The libraries to read, after the caller's narrowing.
    pub fn libraries(&self, n: &Narrowing<'_>) -> Vec<LibraryId> {
        self.libraries
            .iter()
            .filter(|l| n.accounts.is_none_or(|a| a.contains(&l.account)))
            .filter(|l| n.libraries.is_none_or(|ids| ids.contains(&l.id)))
            .filter(|l| n.library_kind.is_none_or(|k| k == l.kind))
            .map(|l| l.id)
            .collect()
    }

    /// Reads of metadata need `catalog:read` (users always have it).
    pub fn require_catalog(&self) -> Result<()> {
        if self.catalog_read {
            Ok(())
        } else {
            Err(Error::Forbidden("the token lacks catalog:read"))
        }
    }

    /// Reads of file contents need `files:read` (users always have it).
    pub fn require_files(&self) -> Result<()> {
        if self.files_read {
            Ok(())
        } else {
            Err(Error::Forbidden("the token lacks files:read"))
        }
    }

    /// Whether an area may be listed at all.
    pub fn area_allowed(&self, area: Area) -> Result<()> {
        if area == Area::Hidden && !self.hidden {
            Err(Error::HiddenLocked)
        } else {
            Ok(())
        }
    }
}

/// Resolves the scope of a viewer at `now`.
pub(crate) fn resolve(conn: &Connection, viewer: &Viewer, now: i64) -> Result<Scope> {
    let (accounts, hidden, perms, namespace) = match viewer.principal {
        Principal::User(user) => {
            if !user_active(conn, user)? {
                return Err(Error::Unauthenticated);
            }
            let hidden = match viewer.session {
                None => false,
                Some(sid) => {
                    let s = session_row(conn, sid)?.ok_or(Error::Unauthenticated)?;
                    if s.user_id != user || s.mfa_pending || s.expires_at <= now {
                        return Err(Error::Unauthenticated);
                    }
                    s.elevated_until.is_some_and(|t| t > now)
                }
            };
            let accounts = query_ids(
                conn,
                "SELECT account_id FROM account_access WHERE user_id = ?1 ORDER BY account_id",
                user.get(),
            )?;
            (accounts, hidden, (true, true, false), None)
        }
        Principal::ApiToken(token) => {
            let row: Option<(Option<i64>, Option<i64>, Option<i64>, Option<String>)> = conn
                .prepare_cached(
                    "SELECT created_by, expires_at, revoked_at, namespace FROM api_tokens WHERE id = ?1",
                )?
                .query_row([token], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
                .optional()?;
            let Some((Some(creator), expires_at, None, namespace)) = row else {
                return Err(Error::Unauthenticated);
            };
            if expires_at.is_some_and(|t| t <= now) || !user_active(conn, UserId::new(creator))? {
                return Err(Error::Unauthenticated);
            }
            let accounts = {
                let mut stmt = conn.prepare_cached(
                    "SELECT t.account_id FROM api_token_accounts t
                     JOIN account_access g ON g.account_id = t.account_id AND g.user_id = ?2
                     WHERE t.token_id = ?1 ORDER BY t.account_id",
                )?;
                stmt.query_map(params![token, creator], |r| r.get(0))?
                    .collect::<rusqlite::Result<Vec<AccountId>>>()?
            };
            let scopes: Vec<String> = conn
                .prepare_cached("SELECT scope FROM api_token_scopes WHERE token_id = ?1")?
                .query_map([token], |r| r.get(0))?
                .collect::<rusqlite::Result<_>>()?;
            let has = |s: TokenScope| scopes.iter().any(|x| x == s.as_str());
            (
                accounts,
                false,
                (
                    has(TokenScope::CatalogRead),
                    has(TokenScope::FilesRead),
                    has(TokenScope::AnnotationsWrite),
                ),
                namespace,
            )
        }
    };
    let libraries = if accounts.is_empty() {
        Vec::new()
    } else {
        let sql = format!(
            "SELECT id, account_id, kind FROM libraries WHERE account_id IN ({}) ORDER BY id",
            placeholders(accounts.len())
        );
        let mut stmt = conn.prepare_cached(&sql)?;
        stmt.query_map(params_from_iter(accounts.iter()), |r| {
            let kind: String = r.get(2)?;
            Ok(ScopeLibrary {
                id: r.get(0)?,
                account: r.get(1)?,
                kind: crate::model::parse_word(&kind, LibraryKind::parse)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?
    };
    Ok(Scope {
        accounts,
        libraries,
        hidden,
        catalog_read: perms.0,
        files_read: perms.1,
        annotations_write: perms.2,
        namespace,
    })
}

fn user_active(conn: &Connection, user: UserId) -> Result<bool> {
    let disabled: Option<Option<i64>> = conn
        .prepare_cached("SELECT disabled_at FROM users WHERE id = ?1")?
        .query_row([user], |r| r.get(0))
        .optional()?;
    Ok(matches!(disabled, Some(None)))
}

fn query_ids(conn: &Connection, sql: &str, id: i64) -> Result<Vec<AccountId>> {
    Ok(conn
        .prepare_cached(sql)?
        .query_map([id], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?)
}

pub(crate) const SESSION_COLUMNS: &str =
    "id, user_id, mfa_pending, elevated_until, created_at, last_seen_at, expires_at";

pub(crate) fn session_from_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<Session> {
    Ok(Session {
        id: r.get(0)?,
        user_id: r.get(1)?,
        mfa_pending: r.get(2)?,
        elevated_until: r.get(3)?,
        created_at: r.get(4)?,
        last_seen_at: r.get(5)?,
        expires_at: r.get(6)?,
    })
}

fn session_row(conn: &Connection, id: SessionId) -> Result<Option<Session>> {
    Ok(conn
        .prepare_cached(&format!(
            "SELECT {SESSION_COLUMNS} FROM user_sessions WHERE id = ?1"
        ))?
        .query_row([id], session_from_row)
        .optional()?)
}

impl Reader<'_> {
    /// A viewer for a user, without a web session (so without the hidden
    /// area). `None` when the user does not exist or is disabled.
    pub fn viewer_for_user(&self, user: UserId) -> Result<Option<Viewer>> {
        self.snapshot(|c| {
            Ok(user_active(c, user)?.then_some(Viewer {
                principal: Principal::User(user),
                session: None,
            }))
        })
    }

    /// A viewer for the web session whose cookie hashes to `token_hash`.
    /// `None` when there is no such session, it expired, it still waits
    /// for the second factor, or its user is disabled.
    pub fn viewer_for_session(&self, token_hash: &[u8]) -> Result<Option<(Viewer, Session)>> {
        let now = now_ms();
        self.snapshot(|c| {
            let s = c
                .prepare_cached(&format!(
                    "SELECT {SESSION_COLUMNS} FROM user_sessions WHERE token_hash = ?1"
                ))?
                .query_row([token_hash], session_from_row)
                .optional()?;
            let Some(s) = s else { return Ok(None) };
            if s.mfa_pending || s.expires_at <= now || !user_active(c, s.user_id)? {
                return Ok(None);
            }
            Ok(Some((
                Viewer {
                    principal: Principal::User(s.user_id),
                    session: Some(s.id),
                },
                s,
            )))
        })
    }

    /// A viewer for the API token that hashes to `token_hash`. `None` when
    /// there is no such token, it was revoked or expired, or its creator is
    /// disabled.
    pub fn viewer_for_api_token(&self, token_hash: &[u8]) -> Result<Option<Viewer>> {
        let now = now_ms();
        self.snapshot(|c| {
            let id: Option<TokenId> = c
                .prepare_cached("SELECT id FROM api_tokens WHERE token_hash = ?1")?
                .query_row([token_hash], |r| r.get(0))
                .optional()?;
            let Some(id) = id else { return Ok(None) };
            let viewer = Viewer {
                principal: Principal::ApiToken(id),
                session: None,
            };
            match resolve(c, &viewer, now) {
                Ok(_) => Ok(Some(viewer)),
                Err(Error::Unauthenticated) => Ok(None),
                Err(e) => Err(e),
            }
        })
    }

    /// The accounts the viewer may see right now.
    pub fn visible_accounts(&self, viewer: &Viewer) -> Result<Vec<AccountId>> {
        self.snapshot(|c| Ok(resolve(c, viewer, now_ms())?.accounts))
    }

    /// Whether the viewer may open the hidden area right now.
    pub fn may_see_hidden(&self, viewer: &Viewer) -> Result<bool> {
        self.snapshot(|c| Ok(resolve(c, viewer, now_ms())?.hidden))
    }

    /// Runs a read of photos: one read transaction, the viewer's scope
    /// resolved inside it.
    pub(crate) fn scoped<T>(
        &self,
        viewer: &Viewer,
        f: impl FnOnce(&Connection, &Scope) -> Result<T>,
    ) -> Result<T> {
        self.snapshot(|c| {
            let scope = resolve(c, viewer, now_ms())?;
            f(c, &scope)
        })
    }
}
