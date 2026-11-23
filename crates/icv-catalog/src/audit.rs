//! The audit log: administrative actions and sensitive access.

use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::db::{Reader, Writer};
use crate::error::Result;
use crate::ids::{AccountId, AuditId, TokenId, UserId};
use crate::model::Role;
use crate::sql::parse_json;

/// Who did something. Written into the audit log; for users, also checked
/// against what they are allowed to do.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Actor {
    pub user: Option<UserId>,
    pub token: Option<TokenId>,
    /// The client's address, as the server saw it.
    pub ip: Option<String>,
}

impl Actor {
    /// The service itself or its command line, run by whoever controls the
    /// host (first-time setup, `user reset-password`). Passes every
    /// permission check of the catalog.
    pub fn system() -> Self {
        Self::default()
    }

    pub fn user(user: UserId) -> Self {
        Self {
            user: Some(user),
            ..Self::default()
        }
    }

    pub fn token(token: TokenId) -> Self {
        Self {
            token: Some(token),
            ..Self::default()
        }
    }

    pub fn with_ip(mut self, ip: impl Into<String>) -> Self {
        self.ip = Some(ip.into());
        self
    }

    pub(crate) fn is_system(&self) -> bool {
        self.user.is_none() && self.token.is_none()
    }
}

/// One entry to write.
#[derive(Debug, Clone)]
pub struct AuditEntry<'a> {
    pub action: &'a str,
    pub target_type: Option<&'a str>,
    pub target_id: Option<i64>,
    pub account: Option<AccountId>,
    pub detail: Value,
}

impl<'a> AuditEntry<'a> {
    pub fn new(action: &'a str) -> Self {
        Self {
            action,
            target_type: None,
            target_id: None,
            account: None,
            detail: Value::Object(Default::default()),
        }
    }

    pub fn target(mut self, kind: &'a str, id: i64) -> Self {
        self.target_type = Some(kind);
        self.target_id = Some(id);
        self
    }

    pub fn account(mut self, account: AccountId) -> Self {
        self.account = Some(account);
        self
    }

    pub fn detail(mut self, detail: Value) -> Self {
        self.detail = detail;
        self
    }
}

/// A stored entry.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AuditRecord {
    pub id: AuditId,
    pub at: i64,
    pub actor_user: Option<UserId>,
    pub actor_token: Option<TokenId>,
    pub actor_name: Option<String>,
    pub action: String,
    pub target_type: Option<String>,
    pub target_id: Option<i64>,
    pub account: Option<AccountId>,
    pub ip: Option<String>,
    pub detail: Value,
}

/// Which entries to list, newest first.
#[derive(Debug, Clone, Default)]
pub struct AuditFilter<'a> {
    pub account: Option<AccountId>,
    pub action: Option<&'a str>,
    pub actor: Option<UserId>,
    /// Entries older than this one (keyset).
    pub before: Option<AuditId>,
    pub limit: usize,
}

pub(crate) fn record(
    conn: &Connection,
    actor: &Actor,
    entry: &AuditEntry<'_>,
    now: i64,
) -> Result<AuditId> {
    let name: Option<String> = match (actor.user, actor.token) {
        (Some(u), _) => conn
            .prepare_cached("SELECT username FROM users WHERE id = ?1")?
            .query_row([u], |r| r.get(0))
            .optional()?,
        (None, Some(t)) => conn
            .prepare_cached("SELECT 'token:' || name FROM api_tokens WHERE id = ?1")?
            .query_row([t], |r| r.get(0))
            .optional()?,
        (None, None) => Some("system".to_owned()),
    };
    // The target's name as it is now, so the entry stays readable after
    // the user, account or channel is gone.
    let target_name: Option<String> = match (entry.target_type, entry.target_id) {
        (Some("user"), Some(id)) => conn
            .prepare_cached("SELECT username FROM users WHERE id = ?1")?
            .query_row([id], |r| r.get(0))
            .optional()?,
        (Some("account"), Some(id)) => conn
            .prepare_cached("SELECT display_name FROM accounts WHERE id = ?1")?
            .query_row([id], |r| r.get(0))
            .optional()?,
        (Some("channel"), Some(id)) => conn
            .prepare_cached("SELECT name FROM notification_channels WHERE id = ?1")?
            .query_row([id], |r| r.get(0))
            .optional()?,
        _ => None,
    };
    let mut detail = entry.detail.clone();
    if let Some(n) = target_name {
        match &mut detail {
            Value::Object(o) => {
                o.entry("targetName").or_insert(Value::String(n));
            }
            Value::Null => detail = serde_json::json!({ "targetName": n }),
            _ => {}
        }
    }
    conn.prepare_cached(
        "INSERT INTO audit_log (at, actor_user_id, actor_token_id, actor_name, action,
                                target_type, target_id, account_id, ip, detail)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
    )?
    .execute(params![
        now,
        actor.user,
        actor.token,
        name,
        entry.action,
        entry.target_type,
        entry.target_id,
        entry.account,
        actor.ip,
        detail.to_string(),
    ])?;
    Ok(AuditId::new(conn.last_insert_rowid()))
}

/// Errors unless the actor is the system or an enabled administrator.
pub(crate) fn require_admin(conn: &Connection, actor: &Actor) -> Result<()> {
    if actor.is_system() {
        return Ok(());
    }
    let Some(user) = actor.user else {
        return Err(crate::Error::Forbidden("only administrators may do this"));
    };
    if role_of(conn, user)?.is_some_and(Role::is_admin) {
        Ok(())
    } else {
        Err(crate::Error::Forbidden("only administrators may do this"))
    }
}

/// Errors unless the actor is the system or `user` themselves. Guards
/// what would let someone take over the super administrator.
pub(crate) fn require_self_or_system(actor: &Actor, user: UserId) -> Result<()> {
    if actor.is_system() || actor.user == Some(user) {
        Ok(())
    } else {
        Err(crate::Error::Forbidden(
            "only the super administrator may do this to their own user",
        ))
    }
}

/// The super administrator, if set up (enabled or not).
pub(crate) fn super_admin(conn: &Connection) -> Result<Option<UserId>> {
    Ok(conn
        .prepare_cached("SELECT id FROM users WHERE role = 'super_admin'")?
        .query_row([], |r| r.get(0))
        .optional()?)
}

/// The role of an enabled user.
pub(crate) fn role_of(conn: &Connection, user: UserId) -> Result<Option<Role>> {
    let role: Option<String> = conn
        .prepare_cached("SELECT role FROM users WHERE id = ?1 AND disabled_at IS NULL")?
        .query_row([user], |r| r.get(0))
        .optional()?;
    role.map(|r| Role::parse(&r)).transpose()
}

impl Writer<'_> {
    /// Writes an entry the catalog does not write by itself, for example a
    /// sign-in or a failed one.
    pub fn record_audit(
        &mut self,
        actor: &Actor,
        entry: &AuditEntry<'_>,
        now: i64,
    ) -> Result<AuditId> {
        let tx = self.tx()?;
        let id = record(&tx, actor, entry, now)?;
        tx.commit()?;
        Ok(id)
    }

    /// Deletes entries older than `before`; returns how many.
    pub fn prune_audit_log(&mut self, before: i64) -> Result<usize> {
        let tx = self.tx()?;
        let n = tx.execute("DELETE FROM audit_log WHERE at < ?1", [before])?;
        tx.commit()?;
        Ok(n)
    }
}

impl Reader<'_> {
    /// The audit log, newest first. For administrators; the server checks
    /// the role.
    pub fn audit_log(&self, filter: &AuditFilter<'_>) -> Result<Vec<AuditRecord>> {
        self.snapshot(|c| {
            let mut stmt = c.prepare_cached(
                "SELECT id, at, actor_user_id, actor_token_id, actor_name, action, target_type,
                        target_id, account_id, ip, detail
                 FROM audit_log
                 WHERE (?1 IS NULL OR account_id = ?1)
                   AND (?2 IS NULL OR action = ?2)
                   AND (?3 IS NULL OR actor_user_id = ?3)
                   AND (?4 IS NULL OR id < ?4)
                 ORDER BY id DESC LIMIT ?5",
            )?;
            let rows = stmt.query_map(
                params![
                    filter.account,
                    filter.action,
                    filter.actor,
                    filter.before,
                    limit(filter.limit)
                ],
                |r| {
                    let detail: Option<String> = r.get(10)?;
                    Ok(AuditRecord {
                        id: r.get(0)?,
                        at: r.get(1)?,
                        actor_user: r.get(2)?,
                        actor_token: r.get(3)?,
                        actor_name: r.get(4)?,
                        action: r.get(5)?,
                        target_type: r.get(6)?,
                        target_id: r.get(7)?,
                        account: r.get(8)?,
                        ip: r.get(9)?,
                        detail: parse_json(detail.as_deref()),
                    })
                },
            )?;
            Ok(rows.collect::<rusqlite::Result<_>>()?)
        })
    }
}

/// A page size between 1 and 1000 (0 means 100).
pub(crate) fn limit(n: usize) -> i64 {
    let n = if n == 0 { 100 } else { n.min(1000) };
    i64::try_from(n).unwrap_or(100)
}
