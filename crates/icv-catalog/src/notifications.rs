//! The website's notification centre, and the external channels.

use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::accounts::owner_of;
use crate::audit::{self, Actor, AuditEntry, require_admin};
use crate::db::{Reader, Writer};
use crate::error::Result;
use crate::ids::{AccountId, ChannelId, NotificationId, UserId};
use crate::sql::parse_json;

/// A notification as a user sees it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Notification {
    pub id: NotificationId,
    pub kind: String,
    pub severity: String,
    pub account: Option<AccountId>,
    pub payload: Value,
    pub created_at: i64,
    pub read_at: Option<i64>,
}

/// An external channel, sealed config included (for the sender).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Channel {
    pub id: ChannelId,
    pub kind: String,
    pub name: String,
    pub config: Vec<u8>,
    pub key_id: String,
    pub event_kinds: Vec<String>,
    pub enabled: bool,
}

pub(crate) fn notify(
    conn: &Connection,
    user: UserId,
    kind: &str,
    severity: &str,
    account: Option<AccountId>,
    payload: &Value,
    now: i64,
) -> Result<NotificationId> {
    conn.prepare_cached(
        "INSERT INTO notifications (user_id, kind, severity, account_id, payload, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
    )?
    .execute(params![
        user,
        kind,
        severity,
        account,
        payload.to_string(),
        now
    ])?;
    Ok(NotificationId::new(conn.last_insert_rowid()))
}

/// The `server_state` key of account notifications that had nobody to go
/// to (before first-run setup), kept for the first administrator.
const UNADDRESSED: &str = "notifications.unaddressed";
/// The most kept.
const MAX_UNADDRESSED: usize = 100;

/// An account notification nobody could receive yet.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct Unaddressed {
    kind: String,
    severity: String,
    account: AccountId,
    payload: Value,
    created_at: i64,
}

fn unaddressed(conn: &Connection) -> Result<Vec<Unaddressed>> {
    let text: Option<String> = conn
        .prepare_cached("SELECT value FROM server_state WHERE key = ?1")?
        .query_row([UNADDRESSED], |r| r.get(0))
        .optional()?;
    Ok(text
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default())
}

/// Notifies an account's owner and every enabled administrator, once each.
/// With nobody to tell (an account added from the host before first-run
/// setup), the notification is kept for the first administrator (see
/// [`Writer::deliver_unaddressed_notifications`]).
pub(crate) fn notify_account(
    conn: &Connection,
    account: AccountId,
    kind: &str,
    severity: &str,
    payload: &Value,
    now: i64,
) -> Result<usize> {
    let mut users: Vec<UserId> = conn
        .prepare_cached(
            "SELECT id FROM users WHERE role IN ('super_admin', 'admin') AND disabled_at IS NULL",
        )?
        .query_map([], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    if let Some(owner) = owner_of(conn, account)?
        && !users.contains(&owner)
    {
        users.push(owner);
    }
    if users.is_empty() {
        let mut held = unaddressed(conn)?;
        held.push(Unaddressed {
            kind: kind.to_owned(),
            severity: severity.to_owned(),
            account,
            payload: payload.clone(),
            created_at: now,
        });
        let skip = held.len().saturating_sub(MAX_UNADDRESSED);
        let held: Vec<_> = held.into_iter().skip(skip).collect();
        conn.execute(
            "INSERT INTO server_state (key, value, updated_at) VALUES (?1, ?2, ?3)
             ON CONFLICT (key) DO UPDATE SET value = excluded.value, updated_at = excluded.updated_at",
            params![UNADDRESSED, serde_json::to_string(&held)?, now],
        )?;
        return Ok(0);
    }
    for u in &users {
        notify(conn, *u, kind, severity, Some(account), payload, now)?;
    }
    Ok(users.len())
}

impl Writer<'_> {
    /// Adds a notification for one user.
    pub fn notify_user(
        &mut self,
        user: UserId,
        kind: &str,
        severity: &str,
        payload: &Value,
        now: i64,
    ) -> Result<NotificationId> {
        let tx = self.tx()?;
        let id = notify(&tx, user, kind, severity, None, payload, now)?;
        tx.commit()?;
        Ok(id)
    }

    /// Adds a notification for one user, about an account.
    pub fn notify_user_about(
        &mut self,
        user: UserId,
        kind: &str,
        severity: &str,
        account: AccountId,
        payload: &Value,
        now: i64,
    ) -> Result<NotificationId> {
        let tx = self.tx()?;
        let id = notify(&tx, user, kind, severity, Some(account), payload, now)?;
        tx.commit()?;
        Ok(id)
    }

    /// Gives `user` (the first administrator) the account notifications
    /// that had nobody to go to, as they were made; returns how many.
    /// Those about accounts that are gone are dropped.
    pub fn deliver_unaddressed_notifications(&mut self, user: UserId) -> Result<usize> {
        let tx = self.tx()?;
        let held = unaddressed(&tx)?;
        let mut n = 0;
        for h in &held {
            let exists: bool = tx.query_row(
                "SELECT EXISTS (SELECT 1 FROM accounts WHERE id = ?1)",
                [h.account],
                |r| r.get(0),
            )?;
            if exists {
                notify(
                    &tx,
                    user,
                    &h.kind,
                    &h.severity,
                    Some(h.account),
                    &h.payload,
                    h.created_at,
                )?;
                n += 1;
            }
        }
        tx.execute("DELETE FROM server_state WHERE key = ?1", [UNADDRESSED])?;
        tx.commit()?;
        Ok(n)
    }

    /// Adds a notification about an account for its owner and the
    /// administrators. Returns how many users were notified.
    pub fn notify_account(
        &mut self,
        account: AccountId,
        kind: &str,
        severity: &str,
        payload: &Value,
        now: i64,
    ) -> Result<usize> {
        let tx = self.tx()?;
        let n = notify_account(&tx, account, kind, severity, payload, now)?;
        tx.commit()?;
        Ok(n)
    }

    /// Adds a notification for every enabled administrator (system
    /// matters, such as low disk space).
    pub fn notify_admins(
        &mut self,
        kind: &str,
        severity: &str,
        payload: &Value,
        now: i64,
    ) -> Result<usize> {
        let tx = self.tx()?;
        let admins: Vec<UserId> = tx
            .prepare_cached(
                "SELECT id FROM users WHERE role IN ('super_admin', 'admin') AND disabled_at IS NULL",
            )?
            .query_map([], |r| r.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        for a in &admins {
            notify(&tx, *a, kind, severity, None, payload, now)?;
        }
        tx.commit()?;
        Ok(admins.len())
    }

    /// Marks a user's notifications read: the given ones, or all.
    pub fn mark_notifications_read(
        &mut self,
        user: UserId,
        ids: Option<&[NotificationId]>,
        now: i64,
    ) -> Result<usize> {
        let tx = self.tx()?;
        let n = match ids {
            None => tx.execute(
                "UPDATE notifications SET read_at = ?2 WHERE user_id = ?1 AND read_at IS NULL",
                params![user, now],
            )?,
            Some(ids) => {
                let mut n = 0;
                for id in ids {
                    n += tx.execute(
                        "UPDATE notifications SET read_at = ?3
                         WHERE user_id = ?1 AND id = ?2 AND read_at IS NULL",
                        params![user, id, now],
                    )?;
                }
                n
            }
        };
        tx.commit()?;
        Ok(n)
    }

    /// Marks read everyone's unread notifications of `kind` whose stored
    /// arguments include each of `args` (an object) with the same value:
    /// what they asked for is no longer needed. Returns them (user, id).
    pub fn settle_notifications(
        &mut self,
        kind: &str,
        args: &Value,
        now: i64,
    ) -> Result<Vec<(UserId, NotificationId)>> {
        let tx = self.tx()?;
        let mut settled = Vec::new();
        {
            let mut stmt = tx.prepare_cached(
                "UPDATE notifications SET read_at = ?3
                 WHERE kind = ?1 AND read_at IS NULL AND json_valid(payload)
                   AND NOT EXISTS (
                       SELECT 1 FROM json_each(?2) e
                       WHERE json_extract(notifications.payload, '$.args.\"' || e.key || '\"')
                             IS NOT e.value)
                 RETURNING user_id, id",
            )?;
            let rows = stmt.query_map(params![kind, args.to_string(), now], |r| {
                Ok((r.get(0)?, r.get(1)?))
            })?;
            for row in rows {
                settled.push(row?);
            }
        }
        tx.commit()?;
        Ok(settled)
    }

    /// Deletes notifications older than `before`.
    pub fn prune_notifications(&mut self, before: i64) -> Result<usize> {
        let tx = self.tx()?;
        let n = tx.execute("DELETE FROM notifications WHERE created_at < ?1", [before])?;
        tx.commit()?;
        Ok(n)
    }

    /// Adds an external channel. Administrators only.
    #[allow(clippy::too_many_arguments)]
    pub fn create_channel(
        &mut self,
        actor: &Actor,
        kind: &str,
        name: &str,
        sealed_config: &[u8],
        key_id: &str,
        event_kinds: &[String],
        now: i64,
    ) -> Result<ChannelId> {
        let tx = self.tx()?;
        require_admin(&tx, actor)?;
        tx.execute(
            "INSERT INTO notification_channels (kind, name, config, key_id, event_kinds,
                                                created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?6)",
            params![
                kind,
                name,
                sealed_config,
                key_id,
                serde_json::to_string(event_kinds)?,
                now
            ],
        )?;
        let id = ChannelId::new(tx.last_insert_rowid());
        audit::record(
            &tx,
            actor,
            &AuditEntry::new("channel.create").target("channel", id.get()),
            now,
        )?;
        tx.commit()?;
        Ok(id)
    }

    /// Removes an external channel. Administrators only.
    pub fn delete_channel(&mut self, actor: &Actor, id: ChannelId, now: i64) -> Result<()> {
        let tx = self.tx()?;
        require_admin(&tx, actor)?;
        // Written first, while its name can still be read.
        audit::record(
            &tx,
            actor,
            &AuditEntry::new("channel.delete").target("channel", id.get()),
            now,
        )?;
        tx.execute("DELETE FROM notification_channels WHERE id = ?1", [id])?;
        tx.commit()?;
        Ok(())
    }
}

impl Reader<'_> {
    /// A user's notifications, newest first.
    pub fn notifications(
        &self,
        user: UserId,
        unread_only: bool,
        before: Option<NotificationId>,
        limit: usize,
    ) -> Result<Vec<Notification>> {
        self.snapshot(|c| {
            let mut stmt = c.prepare_cached(
                "SELECT id, kind, severity, account_id, payload, created_at, read_at
                 FROM notifications
                 WHERE user_id = ?1 AND (?2 = 0 OR read_at IS NULL) AND (?3 IS NULL OR id < ?3)
                 ORDER BY id DESC LIMIT ?4",
            )?;
            Ok(stmt
                .query_map(
                    params![user, unread_only, before, audit::limit(limit)],
                    |r| {
                        let payload: Option<String> = r.get(4)?;
                        Ok(Notification {
                            id: r.get(0)?,
                            kind: r.get(1)?,
                            severity: r.get(2)?,
                            account: r.get(3)?,
                            payload: parse_json(payload.as_deref()),
                            created_at: r.get(5)?,
                            read_at: r.get(6)?,
                        })
                    },
                )?
                .collect::<rusqlite::Result<_>>()?)
        })
    }

    pub fn unread_notifications(&self, user: UserId) -> Result<i64> {
        self.snapshot(|c| {
            Ok(c.query_row(
                "SELECT count(*) FROM notifications WHERE user_id = ?1 AND read_at IS NULL",
                [user],
                |r| r.get(0),
            )?)
        })
    }

    /// The external channels, for the sender.
    pub fn channels(&self) -> Result<Vec<Channel>> {
        self.snapshot(|c| {
            let mut stmt = c.prepare_cached(
                "SELECT id, kind, name, config, key_id, event_kinds, enabled
                 FROM notification_channels ORDER BY id",
            )?;
            Ok(stmt
                .query_map([], |r| {
                    let kinds: Option<String> = r.get(5)?;
                    Ok(Channel {
                        id: r.get(0)?,
                        kind: r.get(1)?,
                        name: r.get(2)?,
                        config: r.get(3)?,
                        key_id: r.get(4)?,
                        event_kinds: crate::sql::parse_strings(kinds.as_deref()),
                        enabled: r.get(6)?,
                    })
                })?
                .collect::<rusqlite::Result<_>>()?)
        })
    }
}
