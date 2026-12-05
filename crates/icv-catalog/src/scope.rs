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
//! user, whatever their role: administrators, the super administrator
//! included, get nothing more (the super administrator sees someone else's
//! photos only by signing in as them). The scope of a token is the token's
//! accounts that its creator may still see, with the token's own
//! permissions. Hidden photos are in scope only for a web session whose
//! password was confirmed again recently; API tokens never see them.

use rusqlite::{Connection, OptionalExtension, params_from_iter};

use crate::db::Reader;
use crate::error::{Error, Result};
use crate::ids::{AccountId, LibraryId, SessionId, TokenId, UserId};
use crate::model::{Area, LibraryKind, Role, TokenScope};
use crate::sql::placeholders;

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
///
/// A web session has one identity at a time: its own user's, or, while the
/// super administrator signs in as someone, that person's. A viewer made
/// for one identity of a session reads nothing once the session has
/// another (or the same one again, later).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Viewer {
    principal: Principal,
    session: Option<SessionId>,
    /// When the session began to act as the principal; `None` for the
    /// session's own user.
    acting_since: Option<i64>,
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

    /// Whether this is a session signed in as someone else, and since
    /// when.
    pub fn acting_since(&self) -> Option<i64> {
        self.acting_since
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
    /// The client's address when the session was made.
    pub ip: Option<String>,
    pub user_agent: Option<String>,
    /// How it was signed in: `password`, `password_totp`,
    /// `password_recovery_code`, `passkey` or `setup` (`None` before this
    /// was kept).
    pub sign_in_method: Option<String>,
    /// The user the session acts as: the super administrator signed in as
    /// someone else. `None` for the session's own user.
    pub acting_as: Option<UserId>,
    /// When it began to act as `acting_as`.
    pub acting_since: Option<i64>,
    /// The last activity while acting (for the idle limit).
    pub acting_seen_at: Option<i64>,
    /// The user the session last acted as, once that ended.
    pub acting_ended_as: Option<UserId>,
    /// Why that ended, as the audit log has it ([`crate::ActingEnd`]).
    pub acting_end_reason: Option<String>,
    /// When the session's own user last confirmed it was them (the hidden
    /// area's opening aside: signing in as someone leaves this alone).
    pub confirmed_at: Option<i64>,
    /// How: `password` or `passkey`.
    pub confirmed_with: Option<String>,
}

impl Session {
    /// The stretch of acting as someone: who, since when.
    pub fn acting(&self) -> Option<(UserId, i64)> {
        self.acting_as.zip(self.acting_since)
    }
}

/// What a viewer may see right now. Internal: resolved per read.
#[derive(Debug, Clone)]
pub(crate) struct Scope {
    /// Sorted.
    pub accounts: Vec<AccountId>,
    /// The photo libraries of those accounts (not their shared albums).
    pub libraries: Vec<ScopeLibrary>,
    /// The shared albums of those accounts; none for API tokens (other
    /// people's photos are not given to third parties).
    pub shared_albums: Vec<ScopeSharedAlbum>,
    pub hidden: bool,
    pub catalog_read: bool,
    pub files_read: bool,
    pub annotations_write: bool,
    pub namespace: Option<String>,
    /// Sorted: the accounts whose iCloud Drive backup the viewer sees
    /// (owner, viewer with files; for a token, those
    /// of its accounts its creator sees the files of, with `drive:read`).
    pub drive_accounts: Vec<AccountId>,
    /// Users always; tokens with `drive:read`.
    pub drive_read: bool,
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct ScopeLibrary {
    pub id: LibraryId,
    pub account: AccountId,
    pub kind: LibraryKind,
}

/// A copy of a shared album the viewer may see: the album of one of the
/// viewer's accounts. Two accounts with the same album have a copy each,
/// with the same key.
#[derive(Debug, Clone)]
pub(crate) struct ScopeSharedAlbum {
    pub library: LibraryId,
    pub account: AccountId,
    pub key: String,
    /// Shared with its account now.
    pub shared_now: bool,
    /// Its account owns the album.
    pub owned: bool,
}

impl ScopeSharedAlbum {
    /// The order in which copies of one album are preferred: one still
    /// shared, then the owner's, then the account linked first.
    fn rank(&self) -> (bool, bool, AccountId, LibraryId) {
        (!self.shared_now, !self.owned, self.account, self.library)
    }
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

    /// Whether the library is one the viewer sees: a photo library or a
    /// copy of a shared album.
    pub fn has_library(&self, id: LibraryId) -> bool {
        self.libraries.iter().any(|l| l.id == id) || self.shared_album(id).is_some()
    }

    /// A copy of a shared album the viewer sees.
    pub fn shared_album(&self, id: LibraryId) -> Option<&ScopeSharedAlbum> {
        self.shared_albums.iter().find(|s| s.library == id)
    }

    /// The copies of the shared album `key` the viewer sees (of these
    /// accounts), the preferred one first.
    pub fn copies_of(&self, key: &str, accounts: Option<&[AccountId]>) -> Vec<&ScopeSharedAlbum> {
        let mut v: Vec<&ScopeSharedAlbum> = self
            .shared_albums
            .iter()
            .filter(|s| s.key == key && accounts.is_none_or(|a| a.contains(&s.account)))
            .collect();
        v.sort_by_key(|s| s.rank());
        v
    }

    /// One copy of each shared album the viewer sees (of these accounts):
    /// the one that opens. Two accounts with the same album show it once.
    pub fn shared_album_choice(&self, accounts: Option<&[AccountId]>) -> Vec<&ScopeSharedAlbum> {
        let mut best: std::collections::BTreeMap<&str, &ScopeSharedAlbum> =
            std::collections::BTreeMap::new();
        for s in &self.shared_albums {
            if accounts.is_some_and(|a| !a.contains(&s.account)) {
                continue;
            }
            match best.get(s.key.as_str()) {
                Some(b) if b.rank() <= s.rank() => {}
                _ => {
                    best.insert(&s.key, s);
                }
            }
        }
        let mut out: Vec<&ScopeSharedAlbum> = best.into_values().collect();
        out.sort_by_key(|s| s.library);
        out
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

    pub fn has_drive_account(&self, account: AccountId) -> bool {
        self.drive_accounts.binary_search(&account).is_ok()
    }

    /// The drive accounts to read, after the caller's narrowing.
    pub fn drive_accounts(&self, narrow: Option<&[AccountId]>) -> Vec<AccountId> {
        self.drive_accounts
            .iter()
            .filter(|a| narrow.is_none_or(|n| n.contains(a)))
            .copied()
            .collect()
    }

    /// Reads of the backup of iCloud Drive need `drive:read` (users always
    /// have it).
    pub fn require_drive(&self) -> Result<()> {
        if self.drive_read {
            Ok(())
        } else {
            Err(Error::Forbidden("the token lacks drive:read"))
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
    let (accounts, hidden, perms, namespace, drive_accounts) = match viewer.principal {
        Principal::User(user) => {
            if active_role(conn, user)?.is_none() {
                return Err(Error::Unauthenticated);
            };
            let hidden = match viewer.session {
                None => false,
                Some(sid) => {
                    let s = session_row(conn, sid)?.ok_or(Error::Unauthenticated)?;
                    if !session_is(conn, &s, user, viewer.acting_since)?
                        || s.mfa_pending
                        || s.expires_at <= now
                    {
                        return Err(Error::Unauthenticated);
                    }
                    s.elevated_until.is_some_and(|t| t > now)
                }
            };
            let accounts = accounts_of(conn, user)?;
            let drive = drive_accounts_of(conn, user)?;
            (accounts, hidden, (true, true, false, true), None, drive)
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
            let creator = UserId::new(creator);
            if active_role(conn, creator)?.is_none() || expires_at.is_some_and(|t| t <= now) {
                return Err(Error::Unauthenticated);
            }
            // The token's accounts, as far as its creator may see them now.
            let visible = accounts_of(conn, creator)?;
            let accounts = {
                let mut stmt = conn.prepare_cached(
                    "SELECT account_id FROM api_token_accounts WHERE token_id = ?1
                     ORDER BY account_id",
                )?;
                stmt.query_map([token], |r| r.get::<_, AccountId>(0))?
                    .filter(|a| a.as_ref().is_ok_and(|a| visible.binary_search(a).is_ok()))
                    .collect::<rusqlite::Result<Vec<AccountId>>>()?
            };
            let scopes: Vec<String> = conn
                .prepare_cached("SELECT scope FROM api_token_scopes WHERE token_id = ?1")?
                .query_map([token], |r| r.get(0))?
                .collect::<rusqlite::Result<_>>()?;
            let has = |s: TokenScope| scopes.iter().any(|x| x == s.as_str());
            let drive = if has(TokenScope::DriveRead) {
                let seen = drive_accounts_of(conn, creator)?;
                accounts
                    .iter()
                    .filter(|a| seen.binary_search(a).is_ok())
                    .copied()
                    .collect()
            } else {
                Vec::new()
            };
            (
                accounts,
                false,
                (
                    has(TokenScope::CatalogRead),
                    has(TokenScope::FilesRead),
                    has(TokenScope::AnnotationsWrite),
                    has(TokenScope::DriveRead),
                ),
                namespace,
                drive,
            )
        }
    };
    let libraries: Vec<ScopeLibrary> = if accounts.is_empty() {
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
    let (shared, libraries): (Vec<ScopeLibrary>, Vec<ScopeLibrary>) = libraries
        .into_iter()
        .partition(|l| l.kind.is_shared_album());
    // Third parties never see shared albums.
    let shared_albums = if shared.is_empty() || matches!(viewer.principal, Principal::ApiToken(_)) {
        Vec::new()
    } else {
        let sql = format!(
            "SELECT library_id, account_id, album_key, unshared_at IS NULL, owned
             FROM shared_albums WHERE library_id IN ({}) ORDER BY library_id",
            placeholders(shared.len())
        );
        let mut stmt = conn.prepare_cached(&sql)?;
        stmt.query_map(params_from_iter(shared.iter().map(|l| l.id)), |r| {
            Ok(ScopeSharedAlbum {
                library: r.get(0)?,
                account: r.get(1)?,
                key: r.get(2)?,
                shared_now: r.get(3)?,
                owned: r.get(4)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?
    };
    Ok(Scope {
        accounts,
        libraries,
        shared_albums,
        hidden,
        catalog_read: perms.0,
        files_read: perms.1,
        annotations_write: perms.2,
        namespace,
        drive_accounts,
        drive_read: perms.3,
    })
}

/// Whether a session's identity is `user`: the session's own user while it
/// acts as nobody, or the user it acts as (since `acting_since`) while its
/// own user is still the super administrator.
fn session_is(
    conn: &Connection,
    s: &Session,
    user: UserId,
    acting_since: Option<i64>,
) -> Result<bool> {
    Ok(match (s.acting(), acting_since) {
        (None, None) => s.user_id == user && s.acting_since.is_none(),
        (Some((as_, since)), Some(want)) => {
            as_ == user
                && since == want
                && s.user_id != user
                && active_role(conn, s.user_id)? == Some(Role::SuperAdmin)
        }
        _ => false,
    })
}

/// The role of a user who exists and is not disabled.
fn active_role(conn: &Connection, user: UserId) -> Result<Option<Role>> {
    crate::audit::role_of(conn, user)
}

fn user_active(conn: &Connection, user: UserId) -> Result<bool> {
    Ok(active_role(conn, user)?.is_some())
}

/// The accounts a user may see photos of, sorted: those granted to them in
/// `account_access` (owned or shared with them), whatever their role.
pub(crate) fn accounts_of(conn: &Connection, user: UserId) -> Result<Vec<AccountId>> {
    Ok(conn
        .prepare_cached(
            "SELECT account_id FROM account_access WHERE user_id = ?1 ORDER BY account_id",
        )?
        .query_map([user], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?)
}

/// The accounts a user sees the files of, sorted: those they own and those
/// they view with files.
pub(crate) fn drive_accounts_of(conn: &Connection, user: UserId) -> Result<Vec<AccountId>> {
    Ok(conn
        .prepare_cached(
            "SELECT account_id FROM account_access
             WHERE user_id = ?1 AND (role = 'owner' OR files = 1) ORDER BY account_id",
        )?
        .query_map([user], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?)
}

pub(crate) const SESSION_COLUMNS: &str = "id, user_id, mfa_pending, elevated_until, created_at, last_seen_at, expires_at, ip, user_agent, sign_in_method, acting_as, acting_since, acting_seen_at, acting_ended_as, acting_end_reason, confirmed_at, confirmed_with";

pub(crate) fn session_from_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<Session> {
    Ok(Session {
        id: r.get(0)?,
        user_id: r.get(1)?,
        mfa_pending: r.get(2)?,
        elevated_until: r.get(3)?,
        created_at: r.get(4)?,
        last_seen_at: r.get(5)?,
        expires_at: r.get(6)?,
        ip: r.get(7)?,
        user_agent: r.get(8)?,
        sign_in_method: r.get(9)?,
        acting_as: r.get(10)?,
        acting_since: r.get(11)?,
        acting_seen_at: r.get(12)?,
        acting_ended_as: r.get(13)?,
        acting_end_reason: r.get(14)?,
        confirmed_at: r.get(15)?,
        confirmed_with: r.get(16)?,
    })
}

pub(crate) fn session_row(conn: &Connection, id: SessionId) -> Result<Option<Session>> {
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
                acting_since: None,
            }))
        })
    }

    /// A viewer for the web session whose cookie hashes to `token_hash`,
    /// for the session's identity: its own user's, or the user it acts as
    /// (the super administrator signed in as someone else). `None` when
    /// there is no such session, it expired, it still waits for the second
    /// factor, its user (or the one it acts as) is disabled, or it acts as
    /// someone while its user is no longer the super administrator.
    pub fn viewer_for_session(&self, token_hash: &[u8]) -> Result<Option<(Viewer, Session)>> {
        let now = self.clock.now_ms();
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
            let (user, acting_since) = match s.acting() {
                None => (s.user_id, None),
                Some((as_, since)) => (as_, Some(since)),
            };
            if !user_active(c, user)? || !session_is(c, &s, user, acting_since)? {
                return Ok(None);
            }
            Ok(Some((
                Viewer {
                    principal: Principal::User(user),
                    session: Some(s.id),
                    acting_since,
                },
                s,
            )))
        })
    }

    /// A viewer for the API token that hashes to `token_hash`. `None` when
    /// there is no such token, it was revoked or expired, or its creator is
    /// disabled.
    pub fn viewer_for_api_token(&self, token_hash: &[u8]) -> Result<Option<Viewer>> {
        let now = self.clock.now_ms();
        self.snapshot(|c| {
            let id: Option<TokenId> = c
                .prepare_cached("SELECT id FROM api_tokens WHERE token_hash = ?1")?
                .query_row([token_hash], |r| r.get(0))
                .optional()?;
            let Some(id) = id else { return Ok(None) };
            let viewer = Viewer {
                principal: Principal::ApiToken(id),
                session: None,
                acting_since: None,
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
        self.snapshot(|c| Ok(resolve(c, viewer, self.clock.now_ms())?.accounts))
    }

    /// The accounts whose files (the backup of iCloud Drive) the viewer may
    /// see right now.
    pub fn visible_drive_accounts(&self, viewer: &Viewer) -> Result<Vec<AccountId>> {
        self.snapshot(|c| Ok(resolve(c, viewer, self.clock.now_ms())?.drive_accounts))
    }

    /// Whether the viewer may open the hidden area right now.
    pub fn may_see_hidden(&self, viewer: &Viewer) -> Result<bool> {
        self.snapshot(|c| Ok(resolve(c, viewer, self.clock.now_ms())?.hidden))
    }

    /// Runs a read of photos: one read transaction, the viewer's scope
    /// resolved inside it.
    pub(crate) fn scoped<T>(
        &self,
        viewer: &Viewer,
        f: impl FnOnce(&Connection, &Scope) -> Result<T>,
    ) -> Result<T> {
        self.snapshot(|c| {
            let scope = resolve(c, viewer, self.clock.now_ms())?;
            f(c, &scope)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Actor, Catalog, NewUser};

    /// The catalog refuses to disable the super administrator, but if the
    /// column says so anyway (a restored backup, a manual edit), the
    /// access to their own accounts ends with it.
    #[test]
    fn a_disabled_super_administrator_sees_nothing() {
        let catalog = Catalog::open_in_memory().unwrap();
        let root = catalog
            .writer()
            .unwrap()
            .create_user(
                &Actor::system(),
                &NewUser {
                    username: "root",
                    display_name: "root",
                    password_hash: None,
                    role: Role::SuperAdmin,
                    locale: None,
                    must_change_password: false,
                },
                0,
            )
            .unwrap();
        {
            let w = catalog.writer().unwrap();
            w.conn()
                .execute_batch(
                    "INSERT INTO accounts (id, display_name, apple_id, backup_dir, layout_template,
                                           created_at, updated_at)
                     VALUES (1, 'a', 'a@example.invalid', '/p/a', 'x', 0, 0);
                     INSERT INTO account_access (account_id, user_id, role, granted_at)
                     VALUES (1, 1, 'owner', 0)",
                )
                .unwrap();
        }
        let viewer = catalog
            .reader()
            .unwrap()
            .viewer_for_user(root)
            .unwrap()
            .unwrap();
        assert_eq!(
            catalog.reader().unwrap().visible_accounts(&viewer).unwrap(),
            [AccountId::new(1)]
        );
        {
            let w = catalog.writer().unwrap();
            w.conn()
                .execute("UPDATE users SET disabled_at = 1 WHERE id = ?1", [root])
                .unwrap();
        }
        let r = catalog.reader().unwrap();
        assert!(matches!(
            r.visible_accounts(&viewer),
            Err(Error::Unauthenticated)
        ));
        assert!(r.viewer_for_user(root).unwrap().is_none());
    }
}
