//! Users of the website, their sessions and second factor.
//!
//! The catalog stores what the server computes: password hashes, hashes of
//! session cookies and recovery codes, the ciphertext of TOTP secrets. It
//! never sees a password or a cookie in clear.

use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::audit::{self, Actor, AuditEntry, require_admin, require_self_or_system, super_admin};
use crate::db::{Reader, Writer};
use crate::error::{Error, Result, conflict_on_unique};
use crate::ids::{SessionId, UserId};
use crate::impersonation::{ActingEnd, end_where};
use crate::model::{Role, parse_word};
use crate::scope::{SESSION_COLUMNS, Session, session_from_row};
use crate::sql::parse_json;

/// A new user.
#[derive(Debug, Clone)]
pub struct NewUser<'a> {
    pub username: &'a str,
    pub display_name: &'a str,
    pub password_hash: Option<&'a str>,
    pub role: Role,
    pub locale: Option<&'a str>,
    pub must_change_password: bool,
}

/// A user, without secrets.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct User {
    pub id: UserId,
    pub username: String,
    pub display_name: String,
    pub role: Role,
    pub locale: Option<String>,
    pub preferences: Value,
    pub must_change_password: bool,
    pub disabled: bool,
    pub totp_enabled: bool,
    pub last_login_at: Option<i64>,
    /// When they last used the website: the later of the last sign-in and
    /// the last use of one of their web sessions (written at most once a
    /// minute per session). Neither API tokens nor the super administrator
    /// signed in as them count.
    pub last_active_at: Option<i64>,
    pub created_at: i64,
}

/// What signing in needs to know about a user.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UserCredentials {
    pub id: UserId,
    pub password_hash: Option<String>,
    pub disabled: bool,
    pub failed_logins: i64,
    pub locked_until: Option<i64>,
    pub totp_enabled: bool,
}

/// The super administrator, as other users may learn it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SuperAdministrator {
    pub id: UserId,
    pub username: String,
    pub display_name: String,
}

/// A user's stored TOTP secret (ciphertext).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TotpSecret {
    pub secret: Vec<u8>,
    pub key_id: String,
    pub confirmed: bool,
    pub last_used_step: Option<i64>,
}

const USER_COLUMNS: &str = "u.id, u.username, u.display_name, u.role, u.locale, u.preferences,
     u.must_change_password, u.disabled_at, u.last_login_at, u.created_at,
     EXISTS (SELECT 1 FROM user_totp t WHERE t.user_id = u.id AND t.confirmed_at IS NOT NULL),
     nullif(max(coalesce(u.last_login_at, 0), coalesce(u.last_active_at, 0)), 0)";

fn user_from_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<User> {
    let role: String = r.get(3)?;
    let prefs: Option<String> = r.get(5)?;
    Ok(User {
        id: r.get(0)?,
        username: r.get(1)?,
        display_name: r.get(2)?,
        role: parse_word(&role, Role::parse)?,
        locale: r.get(4)?,
        preferences: parse_json(prefs.as_deref()),
        must_change_password: r.get(6)?,
        disabled: r.get::<_, Option<i64>>(7)?.is_some(),
        last_login_at: r.get(8)?,
        created_at: r.get(9)?,
        totp_enabled: r.get(10)?,
        last_active_at: r.get(11)?,
    })
}

fn enabled_admins(conn: &Connection) -> Result<i64> {
    Ok(conn.query_row(
        "SELECT count(*) FROM users WHERE role IN ('super_admin', 'admin') AND disabled_at IS NULL",
        [],
        |r| r.get(0),
    )?)
}

fn user_exists(conn: &Connection, user: UserId) -> Result<()> {
    let found: Option<i64> = conn
        .prepare_cached("SELECT 1 FROM users WHERE id = ?1")?
        .query_row([user], |r| r.get(0))
        .optional()?;
    found.map(|_| ()).ok_or(Error::NotFound("user"))
}

impl Writer<'_> {
    /// Creates a user. Administrators only. The super administrator is
    /// made once, at first-time setup, by the system; afterwards the role
    /// only moves with [`Writer::transfer_super_admin`].
    pub fn create_user(&mut self, actor: &Actor, user: &NewUser<'_>, now: i64) -> Result<UserId> {
        let username = user.username.trim();
        if username.is_empty() || username.len() > 64 {
            return Err(Error::Invalid("a username has 1 to 64 characters".into()));
        }
        let tx = self.tx()?;
        require_admin(&tx, actor)?;
        if user.role == Role::SuperAdmin {
            if !actor.is_system() {
                return Err(Error::Forbidden(
                    "the super administrator is created at first-time setup",
                ));
            }
            if super_admin(&tx)?.is_some() {
                return Err(Error::Conflict(
                    "there is already a super administrator".into(),
                ));
            }
        }
        tx.execute(
            "INSERT INTO users (username, display_name, password_hash, role, locale,
                                must_change_password, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?7)",
            params![
                username,
                user.display_name,
                user.password_hash,
                user.role,
                user.locale,
                user.must_change_password,
                now
            ],
        )
        .map_err(|e| conflict_on_unique(e, "username already taken"))?;
        let id = UserId::new(tx.last_insert_rowid());
        audit::record(
            &tx,
            actor,
            &AuditEntry::new("user.create")
                .target("user", id.get())
                .detail(json!({ "username": username, "role": user.role })),
            now,
        )?;
        tx.commit()?;
        Ok(id)
    }

    /// Sets a password hash. A user may change their own; administrators
    /// may reset anyone's.
    pub fn set_password_hash(
        &mut self,
        actor: &Actor,
        user: UserId,
        password_hash: &str,
        must_change: bool,
        now: i64,
    ) -> Result<()> {
        let tx = self.tx()?;
        if actor.user != Some(user) {
            require_admin(&tx, actor)?;
        }
        if super_admin(&tx)? == Some(user) {
            // Whoever can reset this password can read every photo.
            require_self_or_system(actor, user)?;
        }
        let n = tx.execute(
            "UPDATE users SET password_hash = ?2, must_change_password = ?3, failed_logins = 0,
                              locked_until = NULL, updated_at = ?4 WHERE id = ?1",
            params![user, password_hash, must_change, now],
        )?;
        if n == 0 {
            return Err(Error::NotFound("user"));
        }
        audit::record(
            &tx,
            actor,
            &AuditEntry::new(if actor.user == Some(user) {
                "user.password_change"
            } else {
                "user.password_reset"
            })
            .target("user", user.get()),
            now,
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Changes a user's role between administrator and user. Refuses to
    /// remove the last administrator. The super administrator role is
    /// neither given nor taken here: see [`Writer::transfer_super_admin`].
    pub fn set_role(&mut self, actor: &Actor, user: UserId, role: Role, now: i64) -> Result<()> {
        if role == Role::SuperAdmin {
            return Err(Error::Invalid(
                "the super administrator role moves only by a transfer".into(),
            ));
        }
        let tx = self.tx()?;
        require_admin(&tx, actor)?;
        user_exists(&tx, user)?;
        if super_admin(&tx)? == Some(user) {
            return Err(Error::Conflict(
                "transfer the super administrator role to someone else first".into(),
            ));
        }
        tx.execute(
            "UPDATE users SET role = ?2, updated_at = ?3 WHERE id = ?1",
            params![user, role, now],
        )?;
        if enabled_admins(&tx)? == 0 {
            return Err(Error::Conflict(
                "the last administrator cannot be demoted".into(),
            ));
        }
        audit::record(
            &tx,
            actor,
            &AuditEntry::new("user.role")
                .target("user", user.get())
                .detail(json!({ "role": role })),
            now,
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Disables or enables a user. Disabling ends their sessions.
    pub fn set_user_disabled(
        &mut self,
        actor: &Actor,
        user: UserId,
        disabled: bool,
        now: i64,
    ) -> Result<()> {
        let tx = self.tx()?;
        require_admin(&tx, actor)?;
        user_exists(&tx, user)?;
        if disabled && super_admin(&tx)? == Some(user) {
            return Err(Error::Conflict(
                "the super administrator cannot be disabled; transfer the role first".into(),
            ));
        }
        tx.execute(
            "UPDATE users SET disabled_at = CASE WHEN ?2 THEN coalesce(disabled_at, ?3) END,
                              updated_at = ?3 WHERE id = ?1",
            params![user, disabled, now],
        )?;
        if disabled {
            if enabled_admins(&tx)? == 0 {
                return Err(Error::Conflict(
                    "the last administrator cannot be disabled".into(),
                ));
            }
            end_where(&tx, "acting_as = ?1", [user], ActingEnd::UserDisabled, now)?;
            end_where(&tx, "user_id = ?1", [user], ActingEnd::SignedOut, now)?;
            tx.execute("DELETE FROM user_sessions WHERE user_id = ?1", [user])?;
        }
        audit::record(
            &tx,
            actor,
            &AuditEntry::new(if disabled {
                "user.disable"
            } else {
                "user.enable"
            })
            .target("user", user.get()),
            now,
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Hands the super administrator role to another enabled user; the
    /// previous holder becomes an administrator. Only the current holder
    /// (or the system, from the host) may do this, and it is audited. The
    /// blanket access to photos moves at once: both users' next reads see
    /// the change.
    pub fn transfer_super_admin(&mut self, actor: &Actor, to: UserId, now: i64) -> Result<()> {
        let tx = self.tx()?;
        let from = super_admin(&tx)?.ok_or(Error::NotFound("super administrator"))?;
        require_self_or_system(actor, from)?;
        if actor.user.is_some() && audit::role_of(&tx, from)?.is_none() {
            return Err(Error::Forbidden("a disabled user cannot transfer the role"));
        }
        if to == from {
            return Err(Error::Invalid("the user already holds the role".into()));
        }
        if audit::role_of(&tx, to)?.is_none() {
            return Err(Error::NotFound("enabled user"));
        }
        // Signing in as others was the role's; it ends with it.
        end_where(&tx, "user_id = ?1", [from], ActingEnd::RoleTransferred, now)?;
        // In this order, so there is never a second holder.
        tx.execute(
            "UPDATE users SET role = 'admin', updated_at = ?2 WHERE id = ?1",
            params![from, now],
        )?;
        tx.execute(
            "UPDATE users SET role = 'super_admin', updated_at = ?2 WHERE id = ?1",
            params![to, now],
        )?;
        audit::record(
            &tx,
            actor,
            &AuditEntry::new("user.super_admin_transfer")
                .target("user", to.get())
                .detail(json!({ "from": from, "to": to })),
            now,
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Deletes a user, their sessions, grants and notifications.
    pub fn delete_user(&mut self, actor: &Actor, user: UserId, now: i64) -> Result<()> {
        let tx = self.tx()?;
        require_admin(&tx, actor)?;
        user_exists(&tx, user)?;
        if super_admin(&tx)? == Some(user) {
            return Err(Error::Conflict(
                "the super administrator cannot be deleted; transfer the role first".into(),
            ));
        }
        // Written first, while the name can still be read.
        end_where(&tx, "acting_as = ?1", [user], ActingEnd::UserDeleted, now)?;
        end_where(&tx, "user_id = ?1", [user], ActingEnd::SignedOut, now)?;
        audit::record(
            &tx,
            actor,
            &AuditEntry::new("user.delete").target("user", user.get()),
            now,
        )?;
        tx.execute("DELETE FROM users WHERE id = ?1", [user])?;
        if enabled_admins(&tx)? == 0 {
            return Err(Error::Conflict(
                "the last administrator cannot be deleted".into(),
            ));
        }
        tx.commit()?;
        Ok(())
    }

    /// Updates what a user may change about themselves.
    pub fn update_profile(
        &mut self,
        user: UserId,
        display_name: Option<&str>,
        locale: Option<Option<&str>>,
        preferences: Option<&Value>,
        now: i64,
    ) -> Result<()> {
        let tx = self.tx()?;
        user_exists(&tx, user)?;
        if let Some(name) = display_name {
            tx.execute(
                "UPDATE users SET display_name = ?2, updated_at = ?3 WHERE id = ?1",
                params![user, name, now],
            )?;
        }
        if let Some(locale) = locale {
            tx.execute(
                "UPDATE users SET locale = ?2, updated_at = ?3 WHERE id = ?1",
                params![user, locale, now],
            )?;
        }
        if let Some(prefs) = preferences {
            tx.execute(
                "UPDATE users SET preferences = ?2, updated_at = ?3 WHERE id = ?1",
                params![user, prefs.to_string(), now],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    /// Counts a failed sign-in; after `lock_after` in a row the user is
    /// locked for `lock_ms`. Returns the lock's end, if locked.
    pub fn record_login_failure(
        &mut self,
        user: UserId,
        lock_after: i64,
        lock_ms: i64,
        now: i64,
    ) -> Result<Option<i64>> {
        self.count_login_failure(user, lock_after, lock_ms, now)
            .map(|(_, until)| until)
    }

    /// Counts a failed sign-in and returns the failures in a row and the
    /// lock's end, if locked. A lock that has run out starts the count
    /// again.
    pub fn count_login_failure(
        &mut self,
        user: UserId,
        lock_after: i64,
        lock_ms: i64,
        now: i64,
    ) -> Result<(i64, Option<i64>)> {
        let tx = self.tx()?;
        // SET expressions see the row as it was.
        let row: Option<(i64, Option<i64>)> = tx
            .query_row(
                "UPDATE users SET
                     failed_logins = CASE WHEN locked_until IS NOT NULL AND locked_until <= ?3
                                          THEN 1 ELSE failed_logins + 1 END,
                     locked_until = CASE
                         WHEN locked_until IS NOT NULL AND locked_until <= ?3
                             THEN CASE WHEN 1 >= ?2 THEN ?3 + ?4 END
                         WHEN failed_logins + 1 >= ?2 THEN ?3 + ?4
                         ELSE locked_until END
                 WHERE id = ?1 RETURNING failed_logins, locked_until",
                params![user, lock_after, now, lock_ms],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        tx.commit()?;
        let (count, until) = row.ok_or(Error::NotFound("user"))?;
        Ok((count, until.filter(|t| *t > now)))
    }

    /// Clears the failure count and stamps the sign-in.
    pub fn record_login_success(&mut self, user: UserId, now: i64) -> Result<()> {
        let tx = self.tx()?;
        tx.execute(
            "UPDATE users SET failed_logins = 0, locked_until = NULL, last_login_at = ?2
             WHERE id = ?1",
            params![user, now],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Stores a new web session. `mfa_pending` sessions grant nothing until
    /// [`Writer::complete_session_mfa`].
    #[allow(clippy::too_many_arguments)]
    pub fn create_session(
        &mut self,
        user: UserId,
        token_hash: &[u8],
        mfa_pending: bool,
        expires_at: i64,
        ip: Option<&str>,
        user_agent: Option<&str>,
        now: i64,
    ) -> Result<SessionId> {
        let tx = self.tx()?;
        user_exists(&tx, user)?;
        tx.execute(
            "INSERT INTO user_sessions (user_id, token_hash, mfa_pending, ip, user_agent,
                                        created_at, last_seen_at, expires_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?6, ?7)",
            params![
                user,
                token_hash,
                mfa_pending,
                ip,
                user_agent,
                now,
                expires_at
            ],
        )
        .map_err(|e| conflict_on_unique(e, "session token already in use"))?;
        let id = SessionId::new(tx.last_insert_rowid());
        tx.commit()?;
        Ok(id)
    }

    /// Records how a session was signed in (see
    /// [`Session::sign_in_method`](crate::Session::sign_in_method)).
    pub fn set_session_sign_in_method(&mut self, session: SessionId, method: &str) -> Result<()> {
        let tx = self.tx()?;
        tx.execute(
            "UPDATE user_sessions SET sign_in_method = ?2 WHERE id = ?1",
            params![session, method],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Stamps a sign-in that does not touch the password's failure count
    /// or lock (a passkey).
    pub fn record_sign_in_time(&mut self, user: UserId, now: i64) -> Result<()> {
        let tx = self.tx()?;
        tx.execute(
            "UPDATE users SET last_login_at = ?2 WHERE id = ?1",
            params![user, now],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// The second factor was given.
    pub fn complete_session_mfa(&mut self, session: SessionId, now: i64) -> Result<()> {
        self.session_update(
            "UPDATE user_sessions SET mfa_pending = 0, last_seen_at = ?2 WHERE id = ?1",
            session,
            now,
        )
    }

    /// The password was confirmed again: the hidden area opens until
    /// `until`.
    pub fn elevate_session(&mut self, session: SessionId, until: i64, now: i64) -> Result<()> {
        let tx = self.tx()?;
        let n = tx.execute(
            "UPDATE user_sessions SET elevated_until = ?2, last_seen_at = ?3
             WHERE id = ?1 AND mfa_pending = 0",
            params![session, until, now],
        )?;
        if n == 0 {
            return Err(Error::NotFound("session"));
        }
        tx.commit()?;
        Ok(())
    }

    /// Gives a session a new cookie (its hash), in one step with what
    /// changed its privileges: the second factor was given
    /// (`complete_mfa`), or the password was confirmed again (`elevate_until`
    /// opens the hidden area until then). The old cookie stops working at
    /// once, so a cookie seen before the change is worth nothing after it.
    pub fn rotate_session(
        &mut self,
        session: SessionId,
        new_token_hash: &[u8],
        complete_mfa: bool,
        elevate_until: Option<i64>,
        now: i64,
    ) -> Result<()> {
        let tx = self.tx()?;
        let n = tx
            .execute(
                "UPDATE user_sessions SET token_hash = ?2,
                     mfa_pending = CASE WHEN ?3 THEN 0 ELSE mfa_pending END,
                     elevated_until = coalesce(?4, elevated_until),
                     last_seen_at = ?5
                 WHERE id = ?1 AND (?4 IS NULL OR mfa_pending = 0 OR ?3)",
                params![session, new_token_hash, complete_mfa, elevate_until, now],
            )
            .map_err(|e| conflict_on_unique(e, "session token already in use"))?;
        if n == 0 {
            return Err(Error::NotFound("session"));
        }
        tx.commit()?;
        Ok(())
    }

    /// Notes that the session's own user confirmed it was them at `now`,
    /// `with` (`password` or `passkey`), whether or not the hidden area
    /// opens too.
    pub fn note_session_confirmed(
        &mut self,
        session: SessionId,
        with: &str,
        now: i64,
    ) -> Result<()> {
        let tx = self.tx()?;
        tx.execute(
            "UPDATE user_sessions SET confirmed_at = ?2, confirmed_with = ?3
             WHERE id = ?1 AND (confirmed_at IS NULL OR confirmed_at <= ?2)",
            params![session, now, with],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Signs out one of `user`'s own sessions. Returns false when the
    /// session does not exist or belongs to someone else.
    pub fn delete_user_session(&mut self, user: UserId, session: SessionId) -> Result<bool> {
        let now = self.clock.now_ms();
        let tx = self.tx()?;
        end_where(
            &tx,
            "id = ?1 AND user_id = ?2",
            params![session, user],
            ActingEnd::SignedOut,
            now,
        )?;
        let n = tx.execute(
            "DELETE FROM user_sessions WHERE id = ?1 AND user_id = ?2",
            params![session, user],
        )?;
        tx.commit()?;
        Ok(n > 0)
    }

    /// Keeps at most `keep` of a user's sessions, the most recently used;
    /// signs out the rest. Returns how many were removed.
    pub fn trim_user_sessions(&mut self, user: UserId, keep: usize) -> Result<usize> {
        let keep = i64::try_from(keep).unwrap_or(i64::MAX);
        let now = self.clock.now_ms();
        let tx = self.tx()?;
        const BEYOND: &str = "user_id = ?1 AND id NOT IN (
                 SELECT id FROM user_sessions WHERE user_id = ?1
                 ORDER BY last_seen_at DESC, id DESC LIMIT ?2)";
        end_where(&tx, BEYOND, params![user, keep], ActingEnd::SignedOut, now)?;
        let n = tx.execute(
            &format!("DELETE FROM user_sessions WHERE {BEYOND}"),
            params![user, keep],
        )?;
        tx.commit()?;
        Ok(n)
    }

    /// Extends a session that is being used, and stamps its user's last
    /// activity.
    pub fn touch_session(&mut self, session: SessionId, expires_at: i64, now: i64) -> Result<()> {
        let tx = self.tx()?;
        tx.execute(
            "UPDATE user_sessions SET last_seen_at = ?2, expires_at = max(expires_at, ?3)
             WHERE id = ?1",
            params![session, now, expires_at],
        )?;
        tx.execute(
            "UPDATE users SET last_active_at = max(coalesce(last_active_at, 0), ?2)
             WHERE id = (SELECT user_id FROM user_sessions WHERE id = ?1)",
            params![session, now],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Signs a session out.
    pub fn delete_session(&mut self, session: SessionId) -> Result<()> {
        let now = self.clock.now_ms();
        let tx = self.tx()?;
        end_where(&tx, "id = ?1", [session], ActingEnd::SignedOut, now)?;
        tx.execute("DELETE FROM user_sessions WHERE id = ?1", [session])?;
        tx.commit()?;
        Ok(())
    }

    /// Signs a user out everywhere, except perhaps one session.
    pub fn delete_user_sessions(&mut self, user: UserId, keep: Option<SessionId>) -> Result<usize> {
        let now = self.clock.now_ms();
        let tx = self.tx()?;
        end_where(
            &tx,
            "user_id = ?1 AND (?2 IS NULL OR id <> ?2)",
            params![user, keep],
            ActingEnd::SignedOut,
            now,
        )?;
        let n = tx.execute(
            "DELETE FROM user_sessions WHERE user_id = ?1 AND (?2 IS NULL OR id <> ?2)",
            params![user, keep],
        )?;
        tx.commit()?;
        Ok(n)
    }

    /// Deletes expired sessions.
    pub fn prune_sessions(&mut self, now: i64) -> Result<usize> {
        let tx = self.tx()?;
        end_where(
            &tx,
            "expires_at <= ?1",
            [now],
            ActingEnd::SessionExpired,
            now,
        )?;
        let n = tx.execute("DELETE FROM user_sessions WHERE expires_at <= ?1", [now])?;
        tx.commit()?;
        Ok(n)
    }

    fn session_update(&mut self, sql: &str, session: SessionId, now: i64) -> Result<()> {
        let tx = self.tx()?;
        let n = tx.execute(sql, params![session, now])?;
        if n == 0 {
            return Err(Error::NotFound("session"));
        }
        tx.commit()?;
        Ok(())
    }

    /// Stores a new, unconfirmed TOTP secret (ciphertext), replacing an
    /// unconfirmed one. A confirmed second factor is never replaced here:
    /// it has to be removed first ([`Writer::remove_totp`], which checks who
    /// asks), so a stolen session cannot switch it off by starting over.
    pub fn set_totp_secret(
        &mut self,
        user: UserId,
        secret: &[u8],
        key_id: &str,
        now: i64,
    ) -> Result<()> {
        let tx = self.tx()?;
        user_exists(&tx, user)?;
        let confirmed: Option<i64> = tx
            .query_row(
                "SELECT 1 FROM user_totp WHERE user_id = ?1 AND confirmed_at IS NOT NULL",
                [user],
                |r| r.get(0),
            )
            .optional()?;
        if confirmed.is_some() {
            return Err(Error::Conflict(
                "the second factor is already set up; remove it first".into(),
            ));
        }
        tx.execute(
            "INSERT INTO user_totp (user_id, secret, key_id, created_at) VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT (user_id) DO UPDATE SET secret = excluded.secret,
                 key_id = excluded.key_id, confirmed_at = NULL, last_used_step = NULL,
                 created_at = excluded.created_at",
            params![user, secret, key_id, now],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Records that a TOTP code of time step `step` was accepted. Returns
    /// false (and changes nothing) when that step or a later one was used
    /// already: a replay. The first accepted code confirms the secret.
    pub fn use_totp_step(&mut self, user: UserId, step: i64, now: i64) -> Result<bool> {
        let tx = self.tx()?;
        let n = tx.execute(
            "UPDATE user_totp SET last_used_step = ?2, confirmed_at = coalesce(confirmed_at, ?3)
             WHERE user_id = ?1 AND (last_used_step IS NULL OR last_used_step < ?2)",
            params![user, step, now],
        )?;
        if n == 1 {
            audit::record(
                &tx,
                &Actor::user(user),
                &AuditEntry::new("user.totp_used").target("user", user.get()),
                now,
            )?;
        }
        tx.commit()?;
        Ok(n == 1)
    }

    /// Removes a user's second factor and recovery codes.
    pub fn remove_totp(&mut self, actor: &Actor, user: UserId, now: i64) -> Result<()> {
        let tx = self.tx()?;
        if actor.user != Some(user) {
            require_admin(&tx, actor)?;
        }
        if super_admin(&tx)? == Some(user) {
            require_self_or_system(actor, user)?;
        }
        tx.execute("DELETE FROM user_totp WHERE user_id = ?1", [user])?;
        tx.execute("DELETE FROM totp_recovery_codes WHERE user_id = ?1", [user])?;
        audit::record(
            &tx,
            actor,
            &AuditEntry::new("user.totp_remove").target("user", user.get()),
            now,
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Replaces a user's recovery codes (hashes).
    pub fn replace_recovery_codes(
        &mut self,
        user: UserId,
        hashes: &[Vec<u8>],
        now: i64,
    ) -> Result<()> {
        let tx = self.tx()?;
        user_exists(&tx, user)?;
        tx.execute("DELETE FROM totp_recovery_codes WHERE user_id = ?1", [user])?;
        for h in hashes {
            tx.execute(
                "INSERT INTO totp_recovery_codes (user_id, code_hash, created_at) VALUES (?1, ?2, ?3)",
                params![user, h, now],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    /// Uses up a recovery code. Returns false if it does not exist or was
    /// used.
    pub fn use_recovery_code(&mut self, user: UserId, hash: &[u8], now: i64) -> Result<bool> {
        let tx = self.tx()?;
        let n = tx.execute(
            "UPDATE totp_recovery_codes SET used_at = ?3
             WHERE user_id = ?1 AND code_hash = ?2 AND used_at IS NULL",
            params![user, hash, now],
        )?;
        if n > 0 {
            audit::record(
                &tx,
                &Actor::user(user),
                &AuditEntry::new("user.recovery_code_used").target("user", user.get()),
                now,
            )?;
        }
        tx.commit()?;
        Ok(n > 0)
    }
}

impl Reader<'_> {
    pub fn user(&self, id: UserId) -> Result<Option<User>> {
        self.snapshot(|c| {
            Ok(c.prepare_cached(&format!(
                "SELECT {USER_COLUMNS} FROM users u WHERE u.id = ?1"
            ))?
            .query_row([id], user_from_row)
            .optional()?)
        })
    }

    /// All users, by name. For administrators.
    pub fn users(&self) -> Result<Vec<User>> {
        self.snapshot(|c| {
            let mut stmt = c.prepare_cached(&format!(
                "SELECT {USER_COLUMNS} FROM users u ORDER BY u.username"
            ))?;
            Ok(stmt
                .query_map([], user_from_row)?
                .collect::<rusqlite::Result<_>>()?)
        })
    }

    /// What signing in needs, by username (case-insensitive).
    pub fn user_credentials(&self, username: &str) -> Result<Option<UserCredentials>> {
        self.snapshot(|c| {
            Ok(c.prepare_cached(
                "SELECT u.id, u.password_hash, u.disabled_at, u.failed_logins, u.locked_until,
                        EXISTS (SELECT 1 FROM user_totp t WHERE t.user_id = u.id
                                AND t.confirmed_at IS NOT NULL)
                 FROM users u WHERE u.username = ?1",
            )?
            .query_row([username.trim()], |r| {
                Ok(UserCredentials {
                    id: r.get(0)?,
                    password_hash: r.get(1)?,
                    disabled: r.get::<_, Option<i64>>(2)?.is_some(),
                    failed_logins: r.get(3)?,
                    locked_until: r.get(4)?,
                    totp_enabled: r.get(5)?,
                })
            })
            .optional()?)
        })
    }

    /// The password hash of a user (to confirm the password again).
    pub fn password_hash(&self, user: UserId) -> Result<Option<String>> {
        self.snapshot(|c| {
            Ok(
                c.prepare_cached("SELECT password_hash FROM users WHERE id = ?1")?
                    .query_row([user], |r| r.get(0))
                    .optional()?
                    .flatten(),
            )
        })
    }

    /// Whether any administrator exists.
    pub fn has_admin(&self) -> Result<bool> {
        self.snapshot(|c| Ok(enabled_admins(c)? > 0))
    }

    /// Who the super administrator is: the one user who sees every
    /// account's photos, which the website tells everyone. `None` until
    /// first-time setup. Needs no viewer: it reveals no photos.
    pub fn super_admin(&self) -> Result<Option<SuperAdministrator>> {
        self.snapshot(|c| {
            Ok(c.prepare_cached(
                "SELECT id, username, display_name FROM users WHERE role = 'super_admin'",
            )?
            .query_row([], |r| {
                Ok(SuperAdministrator {
                    id: r.get(0)?,
                    username: r.get(1)?,
                    display_name: r.get(2)?,
                })
            })
            .optional()?)
        })
    }

    /// A session by its cookie hash, also one that waits for the second
    /// factor. Use [`Reader::viewer_for_session`] to read photos.
    pub fn session_by_token(&self, token_hash: &[u8]) -> Result<Option<Session>> {
        self.snapshot(|c| {
            Ok(c.prepare_cached(&format!(
                "SELECT {SESSION_COLUMNS} FROM user_sessions WHERE token_hash = ?1"
            ))?
            .query_row([token_hash], session_from_row)
            .optional()?)
        })
    }

    /// A user's sessions, newest first.
    pub fn sessions(&self, user: UserId) -> Result<Vec<Session>> {
        self.snapshot(|c| {
            let mut stmt = c.prepare_cached(&format!(
                "SELECT {SESSION_COLUMNS} FROM user_sessions WHERE user_id = ?1 ORDER BY id DESC"
            ))?;
            Ok(stmt
                .query_map([user], session_from_row)?
                .collect::<rusqlite::Result<_>>()?)
        })
    }

    /// How many of a user's recovery codes are still unused.
    pub fn recovery_codes_remaining(&self, user: UserId) -> Result<i64> {
        self.snapshot(|c| {
            Ok(c.query_row(
                "SELECT count(*) FROM totp_recovery_codes WHERE user_id = ?1 AND used_at IS NULL",
                [user],
                |r| r.get(0),
            )?)
        })
    }

    pub fn totp_secret(&self, user: UserId) -> Result<Option<TotpSecret>> {
        self.snapshot(|c| {
            Ok(c.prepare_cached(
                "SELECT secret, key_id, confirmed_at, last_used_step FROM user_totp WHERE user_id = ?1",
            )?
            .query_row([user], |r| {
                Ok(TotpSecret {
                    secret: r.get(0)?,
                    key_id: r.get(1)?,
                    confirmed: r.get::<_, Option<i64>>(2)?.is_some(),
                    last_used_step: r.get(3)?,
                })
            })
            .optional()?)
        })
    }
}
