//! What the server keeps beside the photos: the record of Apple sign-ins
//! (for the limits that keep Apple from locking an Apple ID), people's
//! choices of the external notification channels and what was sent
//! through them, the failure list with file names, an account's figures,
//! and the server's own bookkeeping.

use rusqlite::{OptionalExtension, params};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use crate::audit::{self, Actor, AuditEntry, require_admin};
use crate::db::{Reader, Writer};
use crate::error::{Error, Result};
use crate::ids::{AccountId, ChannelId, FileId, NotificationId, UserId};
use crate::notifications::Channel;
use crate::work::SyncFailure;

/// One sign-in to Apple the service started.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppleSignIn {
    pub id: i64,
    pub apple_key: String,
    pub account: Option<AccountId>,
    pub user: Option<UserId>,
    pub at: i64,
    /// `None` while it runs.
    pub outcome: Option<String>,
}

/// A person's choice about an external channel.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Subscription {
    pub channel: ChannelId,
    pub user: UserId,
    pub enabled: bool,
    /// Where it goes for this person (an ntfy topic, an e-mail address).
    pub address: Option<String>,
}

/// A message sent (or not) through an external channel.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChannelDelivery {
    pub id: i64,
    pub notification: Option<NotificationId>,
    pub channel: ChannelId,
    pub user: Option<UserId>,
    pub test: bool,
    /// `sent` or `failed`.
    pub status: String,
    pub attempts: i64,
    pub error: Option<String>,
    pub created_at: i64,
}

/// A failed item with the name people know its file by.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FailureDetail {
    pub failure: SyncFailure,
    pub file_name: Option<String>,
}

/// An account's figures for its page.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AccountFigures {
    /// Photos and videos in its library (hidden ones too, the trash not).
    pub items: i64,
    /// Bytes of its files in the backup folder.
    pub backup_bytes: i64,
    /// Items in the vault's trash.
    pub trash: i64,
}

impl Writer<'_> {
    /// Notes a sign-in to Apple that is about to start; returns its id
    /// for [`Writer::finish_apple_sign_in`].
    pub fn begin_apple_sign_in(
        &mut self,
        apple_key: &str,
        account: Option<AccountId>,
        user: Option<UserId>,
        now: i64,
    ) -> Result<i64> {
        self.conn().execute(
            "INSERT INTO apple_sign_ins (apple_key, account_id, user_id, at) VALUES (?1, ?2, ?3, ?4)",
            params![apple_key, account, user, now],
        )?;
        Ok(self.conn().last_insert_rowid())
    }

    pub fn finish_apple_sign_in(&mut self, id: i64, outcome: &str) -> Result<()> {
        self.conn().execute(
            "UPDATE apple_sign_ins SET outcome = ?2 WHERE id = ?1",
            params![id, outcome],
        )?;
        Ok(())
    }

    /// Forgets sign-ins older than `before`.
    pub fn prune_apple_sign_ins(&mut self, before: i64) -> Result<usize> {
        Ok(self
            .conn()
            .execute("DELETE FROM apple_sign_ins WHERE at < ?1", [before])?)
    }

    /// Keeps a value of the server's own bookkeeping (not audited: these
    /// are positions, not settings people change).
    pub fn set_server_state<T: Serialize>(&mut self, key: &str, value: &T, now: i64) -> Result<()> {
        let text = serde_json::to_string(value)?;
        self.conn().execute(
            "INSERT INTO server_state (key, value, updated_at) VALUES (?1, ?2, ?3)
             ON CONFLICT (key) DO UPDATE SET value = excluded.value, updated_at = excluded.updated_at",
            params![key, text, now],
        )?;
        Ok(())
    }

    /// Changes an external channel. Administrators only; audited (without
    /// the settings, which hold secrets).
    #[allow(clippy::too_many_arguments)]
    pub fn update_channel(
        &mut self,
        actor: &Actor,
        id: ChannelId,
        name: Option<&str>,
        sealed_config: Option<(&[u8], &str)>,
        event_kinds: Option<&[String]>,
        enabled: Option<bool>,
        now: i64,
    ) -> Result<()> {
        let tx = self.tx()?;
        require_admin(&tx, actor)?;
        let kinds = event_kinds.map(serde_json::to_string).transpose()?;
        let n = tx.execute(
            "UPDATE notification_channels SET name = coalesce(?2, name),
                 config = coalesce(?3, config), key_id = coalesce(?4, key_id),
                 event_kinds = coalesce(?5, event_kinds), enabled = coalesce(?6, enabled),
                 updated_at = ?7
             WHERE id = ?1",
            params![
                id,
                name,
                sealed_config.map(|c| c.0),
                sealed_config.map(|c| c.1),
                kinds,
                enabled,
                now
            ],
        )?;
        if n == 0 {
            return Err(Error::NotFound("channel"));
        }
        audit::record(
            &tx,
            actor,
            &AuditEntry::new("channel.update").target("channel", id.get()),
            now,
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Sets a person's choice about a channel.
    pub fn set_channel_subscription(
        &mut self,
        channel: ChannelId,
        user: UserId,
        enabled: bool,
        address: Option<&str>,
        now: i64,
    ) -> Result<()> {
        let tx = self.tx()?;
        let exists: Option<i64> = tx
            .query_row(
                "SELECT 1 FROM notification_channels WHERE id = ?1",
                [channel],
                |r| r.get(0),
            )
            .optional()?;
        if exists.is_none() {
            return Err(Error::NotFound("channel"));
        }
        tx.execute(
            "INSERT INTO channel_subscriptions (channel_id, user_id, enabled, address, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT (channel_id, user_id) DO UPDATE SET enabled = excluded.enabled,
                 address = excluded.address, updated_at = excluded.updated_at",
            params![channel, user, enabled, address, now],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Records what happened to a message sent through a channel.
    #[allow(clippy::too_many_arguments)]
    pub fn record_channel_delivery(
        &mut self,
        notification: Option<NotificationId>,
        channel: ChannelId,
        user: Option<UserId>,
        test: bool,
        sent: bool,
        attempts: i64,
        error: Option<&str>,
        now: i64,
    ) -> Result<i64> {
        let error: Option<String> = error.map(|e| e.chars().take(500).collect());
        self.conn().execute(
            "INSERT INTO notification_deliveries (notification_id, channel_id, user_id, test,
                                                  status, attempts, error, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![
                notification,
                channel,
                user,
                test,
                if sent { "sent" } else { "failed" },
                attempts,
                error,
                now
            ],
        )?;
        Ok(self.conn().last_insert_rowid())
    }

    /// The files behind some failures of an account (others' are left
    /// out), queued again for the next run. Failures not tied to a file
    /// are marked resolved: the next run tries their step again. Returns
    /// how many files were queued.
    pub fn retry_sync_failures(
        &mut self,
        account: AccountId,
        failures: Option<&[i64]>,
        now: i64,
    ) -> Result<usize> {
        let ids: Vec<(i64, Option<FileId>)> = {
            let mut stmt = self.conn().prepare_cached(
                "SELECT id, file_id FROM sync_failures
                 WHERE account_id = ?1 AND resolved_at IS NULL",
            )?;
            stmt.query_map([account], |r| Ok((r.get(0)?, r.get(1)?)))?
                .collect::<rusqlite::Result<_>>()?
        };
        let chosen: Vec<(i64, Option<FileId>)> = match failures {
            None => ids,
            Some(want) => ids
                .into_iter()
                .filter(|(id, _)| want.contains(id))
                .collect(),
        };
        let files: Vec<FileId> = chosen.iter().filter_map(|(_, f)| *f).collect();
        for (id, file) in &chosen {
            if file.is_none() {
                self.conn().execute(
                    "UPDATE sync_failures SET resolved_at = ?2 WHERE id = ?1",
                    params![id, now],
                )?;
            }
        }
        if files.is_empty() {
            return Ok(0);
        }
        // Files waiting out their backoff are due now too.
        let mut waiting = 0;
        for f in &files {
            waiting += self.conn().execute(
                "UPDATE asset_files SET attempts = 0, next_attempt_at = NULL, updated_at = ?3
                 WHERE account_id = ?1 AND id = ?2 AND state = 'pending'
                   AND next_attempt_at IS NOT NULL",
                params![account, f, now],
            )?;
        }
        Ok(waiting + self.retry_failed_downloads(account, Some(&files), now)?)
    }
}

impl Reader<'_> {
    /// Sign-ins to Apple since `since` (all Apple IDs, or one), newest
    /// first.
    pub fn apple_sign_ins(&self, apple_key: Option<&str>, since: i64) -> Result<Vec<AppleSignIn>> {
        self.snapshot(|c| {
            let mut stmt = c.prepare_cached(
                "SELECT id, apple_key, account_id, user_id, at, outcome FROM apple_sign_ins
                 WHERE at >= ?1 AND (?2 IS NULL OR apple_key = ?2) ORDER BY at DESC, id DESC",
            )?;
            Ok(stmt
                .query_map(params![since, apple_key], |r| {
                    Ok(AppleSignIn {
                        id: r.get(0)?,
                        apple_key: r.get(1)?,
                        account: r.get(2)?,
                        user: r.get(3)?,
                        at: r.get(4)?,
                        outcome: r.get(5)?,
                    })
                })?
                .collect::<rusqlite::Result<_>>()?)
        })
    }

    /// A value of the server's own bookkeeping.
    pub fn server_state<T: DeserializeOwned>(&self, key: &str) -> Result<Option<T>> {
        self.snapshot(|c| {
            let text: Option<String> = c
                .prepare_cached("SELECT value FROM server_state WHERE key = ?1")?
                .query_row([key], |r| r.get(0))
                .optional()?;
            Ok(match text {
                Some(t) => Some(serde_json::from_str(&t)?),
                None => None,
            })
        })
    }

    /// One external channel, sealed settings included (for the sender).
    pub fn channel(&self, id: ChannelId) -> Result<Option<Channel>> {
        Ok(self.channels()?.into_iter().find(|c| c.id == id))
    }

    /// A person's choices about the channels.
    pub fn channel_subscriptions(&self, user: UserId) -> Result<Vec<Subscription>> {
        self.subscriptions("user_id", user.get())
    }

    /// Everyone's choices about one channel.
    pub fn channel_subscribers(&self, channel: ChannelId) -> Result<Vec<Subscription>> {
        self.subscriptions("channel_id", channel.get())
    }

    fn subscriptions(&self, column: &str, id: i64) -> Result<Vec<Subscription>> {
        self.snapshot(|c| {
            let mut stmt = c.prepare_cached(&format!(
                "SELECT channel_id, user_id, enabled, address FROM channel_subscriptions
                 WHERE {column} = ?1 ORDER BY channel_id, user_id"
            ))?;
            Ok(stmt
                .query_map([id], |r| {
                    Ok(Subscription {
                        channel: r.get(0)?,
                        user: r.get(1)?,
                        enabled: r.get(2)?,
                        address: r.get(3)?,
                    })
                })?
                .collect::<rusqlite::Result<_>>()?)
        })
    }

    /// What was sent through a channel, newest first.
    pub fn channel_deliveries(
        &self,
        channel: ChannelId,
        limit: usize,
    ) -> Result<Vec<ChannelDelivery>> {
        self.snapshot(|c| {
            let mut stmt = c.prepare_cached(
                "SELECT id, notification_id, channel_id, user_id, test, status, attempts, error,
                        created_at
                 FROM notification_deliveries WHERE channel_id = ?1 ORDER BY id DESC LIMIT ?2",
            )?;
            Ok(stmt
                .query_map(params![channel, audit::limit(limit)], |r| {
                    Ok(ChannelDelivery {
                        id: r.get(0)?,
                        notification: r.get(1)?,
                        channel: r.get(2)?,
                        user: r.get(3)?,
                        test: r.get(4)?,
                        status: r.get(5)?,
                        attempts: r.get(6)?,
                        error: r.get(7)?,
                        created_at: r.get(8)?,
                    })
                })?
                .collect::<rusqlite::Result<_>>()?)
        })
    }

    /// Notifications of every user after `after`, oldest first, with their
    /// user (for the server's dispatcher).
    pub fn notifications_after(
        &self,
        after: NotificationId,
        limit: usize,
    ) -> Result<Vec<(UserId, crate::notifications::Notification)>> {
        self.snapshot(|c| {
            let mut stmt = c.prepare_cached(
                "SELECT id, kind, severity, account_id, payload, created_at, read_at, user_id
                 FROM notifications WHERE id > ?1 ORDER BY id LIMIT ?2",
            )?;
            Ok(stmt
                .query_map(params![after, audit::limit(limit)], |r| {
                    let payload: Option<String> = r.get(4)?;
                    Ok((
                        r.get(7)?,
                        crate::notifications::Notification {
                            id: r.get(0)?,
                            kind: r.get(1)?,
                            severity: r.get(2)?,
                            account: r.get(3)?,
                            payload: crate::sql::parse_json(payload.as_deref()),
                            created_at: r.get(5)?,
                            read_at: r.get(6)?,
                        },
                    ))
                })?
                .collect::<rusqlite::Result<_>>()?)
        })
    }

    /// One notification of a user.
    pub fn notification(
        &self,
        user: UserId,
        id: NotificationId,
    ) -> Result<Option<crate::notifications::Notification>> {
        self.snapshot(|c| {
            Ok(c.query_row(
                "SELECT id, kind, severity, account_id, payload, created_at, read_at
                 FROM notifications WHERE user_id = ?1 AND id = ?2",
                params![user, id],
                |r| {
                    let payload: Option<String> = r.get(4)?;
                    Ok(crate::notifications::Notification {
                        id: r.get(0)?,
                        kind: r.get(1)?,
                        severity: r.get(2)?,
                        account: r.get(3)?,
                        payload: crate::sql::parse_json(payload.as_deref()),
                        created_at: r.get(5)?,
                        read_at: r.get(6)?,
                    })
                },
            )
            .optional()?)
        })
    }

    /// The newest notification's id (0 when none).
    pub fn latest_notification_id(&self) -> Result<NotificationId> {
        self.snapshot(|c| {
            Ok(NotificationId::new(c.query_row(
                "SELECT coalesce(max(id), 0) FROM notifications",
                [],
                |r| r.get(0),
            )?))
        })
    }

    /// The failures of an account still open (or all), newest first, with
    /// the file's name. For the owner and administrators; the server
    /// decides who sees the names.
    pub fn sync_failure_details(
        &self,
        account: AccountId,
        unresolved_only: bool,
        limit: usize,
    ) -> Result<Vec<FailureDetail>> {
        let failures = self.sync_failures(account, None, unresolved_only, limit)?;
        self.snapshot(|c| {
            let mut stmt = c.prepare_cached(
                "SELECT coalesce(
                     (SELECT m.filename FROM assets a
                      JOIN masters m ON m.library_id = a.library_id AND m.record_name = a.master_record
                      WHERE a.id = f.asset_id),
                     (SELECT m.filename FROM masters m WHERE m.id = f.master_id))
                 FROM asset_files f WHERE f.id = ?1",
            )?;
            let mut out = Vec::with_capacity(failures.len());
            for f in failures {
                let file_name: Option<String> = match f.file {
                    Some(file) => stmt.query_row([file], |r| r.get(0)).optional()?.flatten(),
                    // A file of iCloud Drive is named by the failure itself.
                    None if f.stage == "files" => f.record_name.clone(),
                    None => None,
                };
                out.push(FailureDetail {
                    failure: f,
                    file_name,
                });
            }
            Ok(out)
        })
    }

    /// An account's figures: items, bytes in the backup folder, the trash.
    pub fn account_figures(&self, account: AccountId) -> Result<AccountFigures> {
        self.snapshot(|c| {
            // Shared albums have their own figures.
            let items: i64 = c.query_row(
                concat!(
                    "SELECT count(*) FROM assets a WHERE a.account_id = ?1 AND a.area <> 2
                       AND ",
                    crate::model::in_photo_library!()
                ),
                [account],
                |r| r.get(0),
            )?;
            let trash: i64 = c.query_row(
                "SELECT count(*) FROM assets WHERE account_id = ?1 AND area = 2",
                [account],
                |r| r.get(0),
            )?;
            let backup_bytes: i64 = c.query_row(
                "SELECT coalesce(sum(local_size), 0) FROM asset_files
                 WHERE account_id = ?1 AND destination = 'backup' AND local_path IS NOT NULL",
                [account],
                |r| r.get(0),
            )?;
            Ok(AccountFigures {
                items,
                backup_bytes,
                trash,
            })
        })
    }

    /// The local files of an account in its backup folder (paths relative
    /// to it), for erasing them when the account is removed.
    pub fn backup_file_paths(&self, account: AccountId) -> Result<Vec<String>> {
        self.snapshot(|c| {
            let mut stmt = c.prepare_cached(
                "SELECT local_path FROM asset_files
                 WHERE account_id = ?1 AND destination = 'backup' AND local_path IS NOT NULL
                 ORDER BY id",
            )?;
            Ok(stmt
                .query_map([account], |r| r.get(0))?
                .collect::<rusqlite::Result<_>>()?)
        })
    }
}
