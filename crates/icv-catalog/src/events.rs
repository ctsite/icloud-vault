//! The outbox of events, the pull API, webhooks and their deliveries.
//!
//! Events are written in the same transaction as the change they report,
//! so a committed change always has its event (at least once delivery).
//! Each event has a random `uid` for receivers to drop duplicates, and an
//! increasing `id` that is the pull cursor.
//!
//! Third parties never receive more than they could read: pulled events
//! are narrowed to the viewer's scope, and a webhook only gets events of
//! its accounts that its creator may still see. Events about assets that
//! are hidden, or were hidden when the event was written, go to neither
//! (only to web sessions that may open the hidden area).

use rusqlite::{Connection, OptionalExtension, params, params_from_iter};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::audit::{self, Actor, AuditEntry, require_admin};
use crate::db::{Reader, Writer};
use crate::error::{Error, Result};
use crate::ids::{AccountId, AssetId, DeliveryId, EventId, IntegrationId, SyncRunId, UserId};
use crate::model::RetryPolicy;
use crate::scope::Viewer;
use crate::sql::{parse_json, parse_strings, placeholders, random_hex};

pub const ASSET_ADDED: &str = "asset.added";
pub const ASSET_UPDATED: &str = "asset.updated";
pub const ASSET_DELETED_IN_ICLOUD: &str = "asset.deleted_in_icloud";
pub const ANNOTATION_CHANGED: &str = "annotation.changed";
pub const SYNC_COMPLETED: &str = "sync.completed";
pub const SYNC_FAILED: &str = "sync.failed";
pub const ACCOUNT_NEEDS_REAUTH: &str = "account.needs_reauth";
/// A test event for one webhook (its "send a test" button); it has no
/// account, so no other webhook and no pull ever sees it.
pub const WEBHOOK_TEST: &str = "webhook.test";

/// Every kind a webhook can subscribe to, in the order they are listed.
pub const EVENT_KINDS: &[&str] = &[
    ASSET_ADDED,
    ASSET_UPDATED,
    ASSET_DELETED_IN_ICLOUD,
    crate::vault::ASSET_TRASHED,
    crate::vault::ASSET_RESTORED,
    crate::vault::ASSET_PURGED,
    ANNOTATION_CHANGED,
    SYNC_COMPLETED,
    SYNC_FAILED,
    ACCOUNT_NEEDS_REAUTH,
    crate::vault::ACCOUNT_DELETIONS_HELD,
    crate::drive::FILE_ADDED,
    crate::drive::FILE_UPDATED,
    crate::drive::FILE_MOVED,
    crate::drive::FILE_DELETED_IN_ICLOUD,
    crate::drive::FILE_TRASHED,
    crate::drive::FILE_RESTORED,
    crate::drive::FILE_PURGED,
];

/// Drops events about assets that were hidden when the event was written,
/// or are hidden now: an event about a photo that was hidden later still
/// carries its title, file name and paths.
const HIDDEN_FILTER: &str = "AND e.hidden = 0
     AND NOT EXISTS (SELECT 1 FROM assets x WHERE x.id = e.asset_id AND x.hidden = 1)";

/// Event kinds about single assets; a batch webhook skips them.
pub const ASSET_KINDS: &[&str] = &[
    ASSET_ADDED,
    ASSET_UPDATED,
    ASSET_DELETED_IN_ICLOUD,
    crate::vault::ASSET_TRASHED,
    crate::vault::ASSET_RESTORED,
    crate::vault::ASSET_PURGED,
    ANNOTATION_CHANGED,
];

pub(crate) struct EventDraft<'a> {
    pub kind: &'a str,
    pub account: Option<AccountId>,
    pub asset: Option<AssetId>,
    pub run: Option<SyncRunId>,
    pub hidden: bool,
    pub payload: Value,
}

/// Writes an event. Nothing about an item of a shared album is written:
/// other people's photos are not given to third parties (`None` then).
pub(crate) fn emit(conn: &Connection, draft: &EventDraft<'_>, now: i64) -> Result<Option<EventId>> {
    if let Some(asset) = draft.asset {
        let shared: bool = conn
            .prepare_cached(
                "SELECT EXISTS (SELECT 1 FROM assets a JOIN libraries l ON l.id = a.library_id
                                WHERE a.id = ?1
                                  AND l.kind IN ('shared_collection', 'shared_stream'))",
            )?
            .query_row([asset], |r| r.get(0))?;
        if shared {
            return Ok(None);
        }
    }
    let uid = format!("evt_{}", random_hex(16)?);
    conn.prepare_cached(
        "INSERT INTO events (uid, kind, account_id, asset_id, run_id, hidden, payload, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
    )?
    .execute(params![
        uid,
        draft.kind,
        draft.account,
        draft.asset,
        draft.run,
        draft.hidden,
        draft.payload.to_string(),
        now
    ])?;
    Ok(Some(EventId::new(conn.last_insert_rowid())))
}

/// An event.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Event {
    pub id: EventId,
    pub uid: String,
    pub kind: String,
    pub account: Option<AccountId>,
    pub asset: Option<AssetId>,
    pub run: Option<SyncRunId>,
    pub payload: Value,
    pub created_at: i64,
}

const EVENT_COLUMNS: &str =
    "e.id, e.uid, e.kind, e.account_id, e.asset_id, e.run_id, e.payload, e.created_at";

fn event_from_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<Event> {
    let payload: Option<String> = r.get(6)?;
    Ok(Event {
        id: r.get(0)?,
        uid: r.get(1)?,
        kind: r.get(2)?,
        account: r.get(3)?,
        asset: r.get(4)?,
        run: r.get(5)?,
        payload: parse_json(payload.as_deref()),
        created_at: r.get(7)?,
    })
}

/// A webhook, without its secret.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Integration {
    pub id: IntegrationId,
    pub name: String,
    pub url: String,
    pub event_kinds: Vec<String>,
    pub filter: Value,
    pub batch: bool,
    pub enabled: bool,
    pub accounts: Vec<AccountId>,
    pub created_by: Option<UserId>,
    pub created_at: i64,
}

/// A new webhook.
#[derive(Debug, Clone)]
pub struct NewIntegration<'a> {
    pub name: &'a str,
    pub url: &'a str,
    /// The signing key, sealed by the caller.
    pub sealed_secret: &'a [u8],
    pub key_id: &'a str,
    /// Kinds to deliver; empty means all.
    pub event_kinds: &'a [String],
    /// Further conditions. Understood: `{"media_kinds": ["photo", "video"]}`,
    /// matched against the `media_kind` of asset events.
    pub filter: Value,
    /// Deliver only run and account events (`sync.completed`, ...), not one
    /// per asset.
    pub batch: bool,
    /// Required. Each must be visible to the creating administrator.
    pub accounts: &'a [AccountId],
}

/// Changes to a webhook; `None` leaves a field as it is.
#[derive(Debug, Clone, Default)]
pub struct IntegrationChange<'a> {
    pub name: Option<&'a str>,
    /// Changing where events go or which accounts they come from makes the
    /// one who changes it the webhook's creator (every account must be
    /// visible to them), so nobody can redirect another's reach.
    pub url: Option<&'a str>,
    pub event_kinds: Option<&'a [String]>,
    pub filter: Option<Value>,
    pub batch: Option<bool>,
    pub accounts: Option<&'a [AccountId]>,
    /// Turned on again, a webhook starts after the newest event.
    pub enabled: Option<bool>,
}

/// What a delivery worker needs to send one event.
#[derive(Debug, Clone)]
pub struct DeliveryTask {
    pub delivery: DeliveryId,
    /// 1 for the first try.
    pub attempt: i64,
    pub integration: IntegrationId,
    pub url: String,
    pub sealed_secret: Vec<u8>,
    pub key_id: String,
    pub event: Event,
}

/// How a try went.
#[derive(Debug, Clone, Default)]
pub struct DeliveryResult<'a> {
    pub success: bool,
    pub status: Option<i64>,
    pub error: Option<&'a str>,
    /// The first bytes of the response, for the delivery log.
    pub response_excerpt: Option<&'a str>,
    pub duration_ms: Option<i64>,
}

/// A delivery, for the delivery log.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Delivery {
    pub id: DeliveryId,
    pub integration: IntegrationId,
    pub event: EventId,
    /// The event's unique id, as receivers see it.
    pub event_uid: String,
    pub event_kind: String,
    pub state: String,
    pub attempts: i64,
    pub next_attempt_at: Option<i64>,
    pub last_status: Option<i64>,
    pub last_error: Option<String>,
    pub response_excerpt: Option<String>,
    pub duration_ms: Option<i64>,
    pub created_at: i64,
    pub delivered_at: Option<i64>,
}

/// The accounts a webhook may receive events of right now: its own, as
/// far as its creator may still see them.
fn integration_accounts(conn: &Connection, id: IntegrationId) -> Result<Vec<AccountId>> {
    let mut stmt = conn.prepare_cached(
        "SELECT ia.account_id FROM integration_accounts ia
         JOIN integrations i ON i.id = ia.integration_id
         JOIN users u ON u.id = i.created_by AND u.disabled_at IS NULL
         WHERE ia.integration_id = ?1
           AND EXISTS (SELECT 1 FROM account_access g
                       WHERE g.account_id = ia.account_id AND g.user_id = i.created_by)
         ORDER BY ia.account_id",
    )?;
    Ok(stmt
        .query_map([id], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?)
}

/// The accounts of a webhook whose files its creator sees now: `file.*`
/// events go only there.
fn integration_drive_accounts(conn: &Connection, id: IntegrationId) -> Result<Vec<AccountId>> {
    let mut stmt = conn.prepare_cached(
        "SELECT ia.account_id FROM integration_accounts ia
         JOIN integrations i ON i.id = ia.integration_id
         JOIN users u ON u.id = i.created_by AND u.disabled_at IS NULL
         WHERE ia.integration_id = ?1
           AND EXISTS (SELECT 1 FROM account_access g
                       WHERE g.account_id = ia.account_id AND g.user_id = i.created_by
                         AND (g.role = 'owner' OR g.files = 1))
         ORDER BY ia.account_id",
    )?;
    Ok(stmt
        .query_map([id], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?)
}

/// Checks that every account is visible to `actor` (the system may use
/// any). Tokens and webhooks pass photos to third parties, so an
/// administrator, the super administrator included, cannot give one access
/// they do not have themselves.
pub(crate) fn require_accounts_visible(
    conn: &Connection,
    actor: &Actor,
    accounts: &[AccountId],
) -> Result<()> {
    if accounts.is_empty() {
        return Err(Error::Invalid("at least one account is required".into()));
    }
    for a in accounts {
        let exists: Option<i64> = conn
            .prepare_cached("SELECT 1 FROM accounts WHERE id = ?1")?
            .query_row([a], |r| r.get(0))
            .optional()?;
        if exists.is_none() {
            return Err(Error::NotFound("account"));
        }
        if let Some(user) = actor.user {
            let granted: Option<i64> = conn
                .prepare_cached(
                    "SELECT 1 FROM account_access WHERE account_id = ?1 AND user_id = ?2",
                )?
                .query_row(params![a, user], |r| r.get(0))
                .optional()?;
            if granted.is_none() {
                return Err(Error::Forbidden("only accounts you see can be chosen"));
            }
        } else if !actor.is_system() {
            return Err(Error::Forbidden("only administrators may do this"));
        }
    }
    Ok(())
}

impl Reader<'_> {
    /// Events after a cursor, oldest first, narrowed to the viewer's
    /// accounts (and without hidden assets unless the viewer may see
    /// them). Tokens need `catalog:read` (photos, runs, accounts) or
    /// `drive:read` (`file.*`, of the accounts whose files the viewer
    /// sees); each brings only its own kinds.
    pub fn events(
        &self,
        viewer: &Viewer,
        after: Option<EventId>,
        limit: usize,
    ) -> Result<Vec<Event>> {
        self.scoped(viewer, |c, scope| {
            if !scope.catalog_read && !scope.drive_read {
                scope.require_catalog()?;
            }
            let photo_accounts: &[AccountId] = if scope.catalog_read {
                &scope.accounts
            } else {
                &[]
            };
            let drive_accounts: &[AccountId] = if scope.drive_read {
                &scope.drive_accounts
            } else {
                &[]
            };
            if photo_accounts.is_empty() && drive_accounts.is_empty() {
                return Ok(Vec::new());
            }
            let sql = format!(
                "SELECT {EVENT_COLUMNS} FROM events e
                 WHERE e.id > ?
                   AND ((e.account_id IN ({}) AND {}) OR (e.account_id IN ({}) AND NOT {}))
                   {}
                 ORDER BY e.id LIMIT ?",
                placeholders(photo_accounts.len().max(1)),
                crate::drive::NOT_FILE_EVENT,
                placeholders(drive_accounts.len().max(1)),
                crate::drive::NOT_FILE_EVENT,
                if scope.hidden { "" } else { HIDDEN_FILTER }
            );
            let mut args: Vec<i64> = vec![after.map_or(0, EventId::get)];
            if photo_accounts.is_empty() {
                args.push(0);
            }
            args.extend(photo_accounts.iter().map(|a| a.get()));
            if drive_accounts.is_empty() {
                args.push(0);
            }
            args.extend(drive_accounts.iter().map(|a| a.get()));
            args.push(audit::limit(limit));
            let mut stmt = c.prepare_cached(&sql)?;
            Ok(stmt
                .query_map(params_from_iter(args), event_from_row)?
                .collect::<rusqlite::Result<_>>()?)
        })
    }

    /// The newest event id, to start pulling from "now".
    pub fn latest_event_id(&self) -> Result<Option<EventId>> {
        self.snapshot(|c| Ok(c.query_row("SELECT max(id) FROM events", [], |r| r.get(0))?))
    }

    /// The webhooks. For administrators.
    pub fn integrations(&self) -> Result<Vec<Integration>> {
        self.snapshot(|c| integrations_where(c, None))
    }

    /// One webhook.
    pub fn integration(&self, id: IntegrationId) -> Result<Option<Integration>> {
        self.snapshot(|c| Ok(integrations_where(c, Some(id))?.into_iter().next()))
    }

    /// The state of each webhook's latest delivery that was tried
    /// (`delivered`, `failed`, or `pending` after a failed try), for the
    /// webhook's status. Webhooks that tried nothing yet are left out.
    pub fn latest_delivery_states(&self) -> Result<Vec<(IntegrationId, String)>> {
        self.snapshot(|c| {
            let mut stmt = c.prepare_cached(
                "SELECT d.integration_id, d.state FROM deliveries d
                 WHERE d.id = (SELECT max(x.id) FROM deliveries x
                               WHERE x.integration_id = d.integration_id AND x.attempts > 0
                                 AND x.state <> 'delivering')",
            )?;
            Ok(stmt
                .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
                .collect::<rusqlite::Result<_>>()?)
        })
    }

    /// One delivery of a webhook.
    pub fn delivery(&self, integration: IntegrationId, id: DeliveryId) -> Result<Option<Delivery>> {
        self.snapshot(|c| {
            Ok(c.prepare_cached(&format!(
                "SELECT {DELIVERY_COLUMNS} FROM deliveries d JOIN events e ON e.id = d.event_id
                 WHERE d.integration_id = ?1 AND d.id = ?2"
            ))?
            .query_row(params![integration, id], delivery_from_row)
            .optional()?)
        })
    }

    /// A webhook's delivery log, newest first.
    pub fn deliveries(
        &self,
        integration: IntegrationId,
        before: Option<DeliveryId>,
        limit: usize,
    ) -> Result<Vec<Delivery>> {
        self.snapshot(|c| {
            let mut stmt = c.prepare_cached(&format!(
                "SELECT {DELIVERY_COLUMNS} FROM deliveries d JOIN events e ON e.id = d.event_id
                 WHERE d.integration_id = ?1 AND (?2 IS NULL OR d.id < ?2)
                 ORDER BY d.id DESC LIMIT ?3"
            ))?;
            Ok(stmt
                .query_map(
                    params![integration, before, audit::limit(limit)],
                    delivery_from_row,
                )?
                .collect::<rusqlite::Result<_>>()?)
        })
    }
}

const DELIVERY_COLUMNS: &str = "d.id, d.integration_id, d.event_id, e.kind, d.state, d.attempts,
     d.next_attempt_at, d.last_status, d.last_error, d.response_excerpt, d.duration_ms,
     d.created_at, d.delivered_at, e.uid";

fn delivery_from_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<Delivery> {
    Ok(Delivery {
        id: r.get(0)?,
        integration: r.get(1)?,
        event: r.get(2)?,
        event_uid: r.get(13)?,
        event_kind: r.get(3)?,
        state: r.get(4)?,
        attempts: r.get(5)?,
        next_attempt_at: r.get(6)?,
        last_status: r.get(7)?,
        last_error: r.get(8)?,
        response_excerpt: r.get(9)?,
        duration_ms: r.get(10)?,
        created_at: r.get(11)?,
        delivered_at: r.get(12)?,
    })
}

/// The webhooks, or one of them.
fn integrations_where(c: &Connection, id: Option<IntegrationId>) -> Result<Vec<Integration>> {
    let mut stmt = c.prepare_cached(
        "SELECT id, name, url, event_kinds, filter, batch, enabled, created_by, created_at
         FROM integrations WHERE ?1 IS NULL OR id = ?1 ORDER BY id",
    )?;
    let rows: Vec<Integration> = stmt
        .query_map([id], |r| {
            let kinds: Option<String> = r.get(3)?;
            let filter: Option<String> = r.get(4)?;
            Ok(Integration {
                id: r.get(0)?,
                name: r.get(1)?,
                url: r.get(2)?,
                event_kinds: parse_strings(kinds.as_deref()),
                filter: parse_json(filter.as_deref()),
                batch: r.get(5)?,
                enabled: r.get(6)?,
                accounts: Vec::new(),
                created_by: r.get(7)?,
                created_at: r.get(8)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?;
    let mut out = Vec::with_capacity(rows.len());
    let mut acc = c.prepare_cached(
        "SELECT account_id FROM integration_accounts WHERE integration_id = ?1 ORDER BY account_id",
    )?;
    for mut i in rows {
        i.accounts = acc
            .query_map([i.id], |r| r.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        out.push(i);
    }
    Ok(out)
}

/// Whether a queued delivery may still go out: a test event always; any
/// other only while its account is one the webhook may receive now and its
/// photo is not hidden.
fn still_deliverable(conn: &Connection, integration: IntegrationId, event: &Event) -> Result<bool> {
    if event.kind == WEBHOOK_TEST {
        return Ok(true);
    }
    let Some(account) = event.account else {
        return Ok(false);
    };
    let reach = if crate::drive::is_file_kind(&event.kind) {
        integration_drive_accounts(conn, integration)?
    } else {
        integration_accounts(conn, integration)?
    };
    if !reach.contains(&account) {
        return Ok(false);
    }
    let hidden: bool = conn
        .prepare_cached(
            "SELECT e.hidden OR EXISTS (SELECT 1 FROM assets x WHERE x.id = e.asset_id AND x.hidden = 1)
             FROM events e WHERE e.id = ?1",
        )?
        .query_row([event.id], |r| r.get(0))?;
    Ok(!hidden)
}

impl Writer<'_> {
    /// Adds a webhook. Administrators only, and only for accounts they may
    /// see themselves. New webhooks start after the newest event.
    pub fn create_integration(
        &mut self,
        actor: &Actor,
        new: &NewIntegration<'_>,
        now: i64,
    ) -> Result<IntegrationId> {
        let tx = self.tx()?;
        require_admin(&tx, actor)?;
        require_accounts_visible(&tx, actor, new.accounts)?;
        tx.execute(
            "INSERT INTO integrations (name, url, secret, key_id, event_kinds, filter, batch,
                                       event_cursor, created_by, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, (SELECT coalesce(max(id), 0) FROM events),
                     ?8, ?9, ?9)",
            params![
                new.name,
                new.url,
                new.sealed_secret,
                new.key_id,
                serde_json::to_string(new.event_kinds)?,
                new.filter.to_string(),
                new.batch,
                actor.user,
                now
            ],
        )?;
        let id = IntegrationId::new(tx.last_insert_rowid());
        for a in new.accounts {
            tx.execute(
                "INSERT INTO integration_accounts (integration_id, account_id) VALUES (?1, ?2)",
                params![id, a],
            )?;
        }
        audit::record(
            &tx,
            actor,
            &AuditEntry::new("integration.create")
                .target("integration", id.get())
                .detail(json!({ "name": new.name, "url": new.url, "accounts": new.accounts })),
            now,
        )?;
        tx.commit()?;
        Ok(id)
    }

    /// Seals a webhook's signing key under its id (after
    /// [`Writer::create_integration`] made it with a placeholder).
    pub fn set_integration_secret(
        &mut self,
        id: IntegrationId,
        sealed_secret: &[u8],
        key_id: &str,
    ) -> Result<()> {
        let tx = self.tx()?;
        let n = tx.execute(
            "UPDATE integrations SET secret = ?2, key_id = ?3 WHERE id = ?1",
            params![id, sealed_secret, key_id],
        )?;
        if n == 0 {
            return Err(Error::NotFound("integration"));
        }
        tx.commit()?;
        Ok(())
    }

    /// Turns a webhook on or off. Administrators only. Turned on again, it
    /// starts after the newest event: what happened while it was off is
    /// not sent.
    pub fn set_integration_enabled(
        &mut self,
        actor: &Actor,
        id: IntegrationId,
        enabled: bool,
        now: i64,
    ) -> Result<()> {
        self.update_integration(
            actor,
            id,
            &IntegrationChange {
                enabled: Some(enabled),
                ..IntegrationChange::default()
            },
            now,
        )
    }

    /// Changes a webhook. Administrators only. A new address or new
    /// accounts need every account to be visible to the one changing it,
    /// who becomes the webhook's creator (its reach is bound to its
    /// creator's). Audited: `integration.update` for the settings,
    /// `integration.enable` / `integration.disable` for the switch.
    pub fn update_integration(
        &mut self,
        actor: &Actor,
        id: IntegrationId,
        change: &IntegrationChange<'_>,
        now: i64,
    ) -> Result<()> {
        let tx = self.tx()?;
        require_admin(&tx, actor)?;
        let was: Option<(bool, Option<UserId>)> = tx
            .query_row(
                "SELECT enabled, created_by FROM integrations WHERE id = ?1",
                [id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        let Some((was_enabled, _)) = was else {
            return Err(Error::NotFound("integration"));
        };
        let reach = change.url.is_some() || change.accounts.is_some();
        if reach {
            let accounts = match change.accounts {
                Some(a) => a.to_vec(),
                None => tx
                    .prepare_cached(
                        "SELECT account_id FROM integration_accounts WHERE integration_id = ?1",
                    )?
                    .query_map([id], |r| r.get(0))?
                    .collect::<rusqlite::Result<_>>()?,
            };
            require_accounts_visible(&tx, actor, &accounts)?;
            if let Some(user) = actor.user {
                tx.execute(
                    "UPDATE integrations SET created_by = ?2 WHERE id = ?1",
                    params![id, user],
                )?;
            }
        }
        if let Some(name) = change.name {
            tx.execute(
                "UPDATE integrations SET name = ?2 WHERE id = ?1",
                params![id, name],
            )?;
        }
        if let Some(url) = change.url {
            tx.execute(
                "UPDATE integrations SET url = ?2 WHERE id = ?1",
                params![id, url],
            )?;
        }
        if let Some(kinds) = change.event_kinds {
            tx.execute(
                "UPDATE integrations SET event_kinds = ?2 WHERE id = ?1",
                params![id, serde_json::to_string(kinds)?],
            )?;
        }
        if let Some(filter) = &change.filter {
            tx.execute(
                "UPDATE integrations SET filter = ?2 WHERE id = ?1",
                params![id, filter.to_string()],
            )?;
        }
        if let Some(batch) = change.batch {
            tx.execute(
                "UPDATE integrations SET batch = ?2 WHERE id = ?1",
                params![id, batch],
            )?;
        }
        if let Some(accounts) = change.accounts {
            tx.execute(
                "DELETE FROM integration_accounts WHERE integration_id = ?1",
                [id],
            )?;
            for a in accounts {
                tx.execute(
                    "INSERT OR IGNORE INTO integration_accounts (integration_id, account_id)
                     VALUES (?1, ?2)",
                    params![id, a],
                )?;
            }
        }
        let settings = change.name.is_some()
            || reach
            || change.event_kinds.is_some()
            || change.filter.is_some()
            || change.batch.is_some();
        if settings {
            let mut changed = Vec::new();
            for (field, set) in [
                ("name", change.name.is_some()),
                ("url", change.url.is_some()),
                ("events", change.event_kinds.is_some()),
                ("filter", change.filter.is_some()),
                ("batch", change.batch.is_some()),
                ("accounts", change.accounts.is_some()),
            ] {
                if set {
                    changed.push(field);
                }
            }
            audit::record(
                &tx,
                actor,
                &AuditEntry::new("integration.update")
                    .target("integration", id.get())
                    .detail(json!({ "fields": changed, "url": change.url,
                                    "accounts": change.accounts })),
                now,
            )?;
        }
        if let Some(enabled) = change.enabled
            && enabled != was_enabled
        {
            tx.execute(
                "UPDATE integrations SET enabled = ?2,
                     event_cursor = CASE WHEN ?2 THEN (SELECT coalesce(max(id), 0) FROM events)
                                         ELSE event_cursor END
                 WHERE id = ?1",
                params![id, enabled],
            )?;
            audit::record(
                &tx,
                actor,
                &AuditEntry::new(if enabled {
                    "integration.enable"
                } else {
                    "integration.disable"
                })
                .target("integration", id.get()),
                now,
            )?;
        }
        tx.execute(
            "UPDATE integrations SET updated_at = ?2 WHERE id = ?1",
            params![id, now],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Removes a webhook and its delivery log. Administrators only.
    pub fn delete_integration(&mut self, actor: &Actor, id: IntegrationId, now: i64) -> Result<()> {
        let tx = self.tx()?;
        require_admin(&tx, actor)?;
        let n = tx.execute("DELETE FROM integrations WHERE id = ?1", [id])?;
        if n == 0 {
            return Err(Error::NotFound("integration"));
        }
        audit::record(
            &tx,
            actor,
            &AuditEntry::new("integration.delete").target("integration", id.get()),
            now,
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Queues a test event for one webhook (also one that is off): a
    /// `webhook.test` event without an account, which no other webhook and
    /// no pull sees, and its delivery. Administrators only.
    pub fn queue_test_delivery(
        &mut self,
        actor: &Actor,
        id: IntegrationId,
        now: i64,
    ) -> Result<DeliveryId> {
        let tx = self.tx()?;
        require_admin(&tx, actor)?;
        let exists: Option<i64> = tx
            .query_row("SELECT 1 FROM integrations WHERE id = ?1", [id], |r| {
                r.get(0)
            })
            .optional()?;
        if exists.is_none() {
            return Err(Error::NotFound("integration"));
        }
        let event = emit(
            &tx,
            &EventDraft {
                kind: WEBHOOK_TEST,
                account: None,
                asset: None,
                run: None,
                hidden: false,
                payload: json!({ "integration": id }),
            },
            now,
        )?;
        tx.execute(
            "INSERT INTO deliveries (integration_id, event_id, state, next_attempt_at,
                                     created_at, updated_at)
             VALUES (?1, ?2, 'pending', ?3, ?3, ?3)",
            params![id, event, now],
        )?;
        let delivery = DeliveryId::new(tx.last_insert_rowid());
        tx.commit()?;
        Ok(delivery)
    }

    /// Creates deliveries for events the enabled webhooks have not seen,
    /// reading at most `max_events` events per webhook. Returns how many
    /// deliveries were created.
    pub fn fan_out_deliveries(&mut self, max_events: usize, now: i64) -> Result<usize> {
        let tx = self.tx()?;
        let hooks: Vec<(IntegrationId, i64, Option<String>, Option<String>, bool)> = tx
            .prepare_cached(
                "SELECT id, event_cursor, event_kinds, filter, batch FROM integrations WHERE enabled = 1",
            )?
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)))?
            .collect::<rusqlite::Result<_>>()?;
        let mut created = 0;
        for (id, cursor, kinds, filter, batch) in hooks {
            let kinds = parse_strings(kinds.as_deref());
            let filter = parse_json(filter.as_deref());
            let media: Option<Vec<String>> = filter
                .get("media_kinds")
                .and_then(|v| serde_json::from_value(v.clone()).ok());
            let accounts = integration_accounts(&tx, id)?;
            let drive_accounts = integration_drive_accounts(&tx, id)?;
            let events: Vec<(EventId, String, Option<AccountId>, bool, Option<String>)> = tx
                .prepare_cached(
                    "SELECT e.id, e.kind, e.account_id,
                            e.hidden OR EXISTS (SELECT 1 FROM assets x
                                                WHERE x.id = e.asset_id AND x.hidden = 1),
                            e.payload
                     FROM events e WHERE e.id > ?1 ORDER BY e.id LIMIT ?2",
                )?
                .query_map(params![cursor, audit::limit(max_events)], |r| {
                    Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
                })?
                .collect::<rusqlite::Result<_>>()?;
            let Some(last) = events.last().map(|e| e.0) else {
                continue;
            };
            for (event, kind, account, hidden, payload) in events {
                // `file.*` only when chosen by name, and only where the
                // creator sees the files: a webhook made for photos never
                // starts receiving files.
                let file = crate::drive::is_file_kind(&kind);
                let reach = if file { &drive_accounts } else { &accounts };
                let wanted = !hidden
                    && account.is_some_and(|a| reach.contains(&a))
                    && (if file {
                        kinds.contains(&kind) && !batch
                    } else {
                        kinds.is_empty() || kinds.contains(&kind)
                    })
                    && !(batch && ASSET_KINDS.contains(&kind.as_str()))
                    && media.as_ref().is_none_or(|m| {
                        let p = parse_json(payload.as_deref());
                        p.get("media_kind")
                            .and_then(Value::as_str)
                            .is_none_or(|k| m.iter().any(|x| x == k))
                    });
                if wanted {
                    created += tx.execute(
                        "INSERT OR IGNORE INTO deliveries (integration_id, event_id, state,
                                                           next_attempt_at, created_at, updated_at)
                         VALUES (?1, ?2, 'pending', ?3, ?3, ?3)",
                        params![id, event, now],
                    )?;
                }
            }
            tx.execute(
                "UPDATE integrations SET event_cursor = ?2 WHERE id = ?1",
                params![id, last],
            )?;
        }
        tx.commit()?;
        Ok(created)
    }

    /// Claims deliveries that are due, for `lease_ms`.
    pub fn claim_deliveries(
        &mut self,
        limit: usize,
        lease_ms: i64,
        now: i64,
    ) -> Result<Vec<DeliveryTask>> {
        let tx = self.tx()?;
        let ids: Vec<DeliveryId> = tx
            .prepare_cached(
                "SELECT d.id FROM deliveries d JOIN integrations i ON i.id = d.integration_id
                 JOIN events e ON e.id = d.event_id
                 WHERE (i.enabled = 1 OR e.kind = 'webhook.test')
                   AND ((d.state = 'pending' AND coalesce(d.next_attempt_at, 0) <= ?1)
                     OR (d.state = 'delivering' AND d.lease_until <= ?1))
                 ORDER BY d.next_attempt_at, d.id LIMIT ?2",
            )?
            .query_map(params![now, audit::limit(limit)], |r| r.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        let mut out = Vec::with_capacity(ids.len());
        for id in ids {
            tx.execute(
                "UPDATE deliveries SET state = 'delivering', lease_until = ?2,
                     attempts = attempts + 1, updated_at = ?3 WHERE id = ?1",
                params![id, now + lease_ms, now],
            )?;
            let task = tx.query_row(
                &format!(
                    "SELECT d.id, d.attempts, i.id, i.url, i.secret, i.key_id, {EVENT_COLUMNS}
                     FROM deliveries d JOIN integrations i ON i.id = d.integration_id
                     JOIN events e ON e.id = d.event_id WHERE d.id = ?1"
                ),
                [id],
                |r| {
                    let payload: Option<String> = r.get(12)?;
                    Ok(DeliveryTask {
                        delivery: r.get(0)?,
                        attempt: r.get(1)?,
                        integration: r.get(2)?,
                        url: r.get(3)?,
                        sealed_secret: r.get(4)?,
                        key_id: r.get(5)?,
                        event: Event {
                            id: r.get(6)?,
                            uid: r.get(7)?,
                            kind: r.get(8)?,
                            account: r.get(9)?,
                            asset: r.get(10)?,
                            run: r.get(11)?,
                            payload: parse_json(payload.as_deref()),
                            created_at: r.get(13)?,
                        },
                    })
                },
            )?;
            if still_deliverable(&tx, task.integration, &task.event)? {
                out.push(task);
            } else {
                // The account was taken from the webhook (or its creator)
                // or the photo hidden since it was queued: not sent.
                tx.execute(
                    "UPDATE deliveries SET state = 'failed', lease_until = NULL,
                         next_attempt_at = NULL, last_status = NULL, last_error = 'withheld',
                         response_excerpt = NULL, duration_ms = NULL, updated_at = ?2
                     WHERE id = ?1",
                    params![id, now],
                )?;
            }
        }
        tx.commit()?;
        Ok(out)
    }

    /// Records how a try went. A failure is retried with backoff until the
    /// policy gives up.
    pub fn finish_delivery(
        &mut self,
        id: DeliveryId,
        result: &DeliveryResult<'_>,
        retry: &RetryPolicy,
        now: i64,
    ) -> Result<()> {
        let tx = self.tx()?;
        let row: Option<(i64, String)> = tx
            .query_row(
                "SELECT d.attempts, e.kind FROM deliveries d JOIN events e ON e.id = d.event_id
                 WHERE d.id = ?1",
                [id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        let (attempts, kind) = row.ok_or(Error::NotFound("delivery"))?;
        // A test is tried once: its result is what the button shows.
        let (state, next) = if result.success {
            ("delivered", None)
        } else if attempts >= retry.max_attempts || kind == WEBHOOK_TEST {
            ("failed", None)
        } else {
            ("pending", Some(now + retry.delay(attempts)))
        };
        tx.execute(
            "UPDATE deliveries SET state = ?2, next_attempt_at = ?3, lease_until = NULL,
                 last_status = ?4, last_error = ?5, response_excerpt = ?6, duration_ms = ?7,
                 delivered_at = CASE WHEN ?2 = 'delivered' THEN ?8 END, updated_at = ?8
             WHERE id = ?1",
            params![
                id,
                state,
                next,
                result.status,
                result.error,
                result
                    .response_excerpt
                    .map(|s| s.chars().take(2000).collect::<String>()),
                result.duration_ms,
                now
            ],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Queues a delivery of a webhook again (the "resend" button): the same
    /// event, its tries counted from 0, the last try's result kept until
    /// the next one. One being sent right now is left alone. Whether it
    /// may still go out is checked when it is sent.
    pub fn redeliver(
        &mut self,
        actor: &Actor,
        integration: IntegrationId,
        id: DeliveryId,
        now: i64,
    ) -> Result<()> {
        let tx = self.tx()?;
        require_admin(&tx, actor)?;
        let n = tx.execute(
            "UPDATE deliveries SET state = CASE WHEN state = 'delivering' THEN state ELSE 'pending' END,
                 attempts = CASE WHEN state = 'delivering' THEN attempts ELSE 0 END,
                 next_attempt_at = CASE WHEN state = 'delivering' THEN next_attempt_at ELSE ?3 END,
                 delivered_at = CASE WHEN state = 'delivering' THEN delivered_at END,
                 updated_at = ?3
             WHERE id = ?1 AND integration_id = ?2",
            params![id, integration, now],
        )?;
        if n == 0 {
            return Err(Error::NotFound("delivery"));
        }
        tx.commit()?;
        Ok(())
    }

    /// Deletes events older than `before` (with their deliveries), keeping
    /// any that a webhook has not delivered or given up on yet.
    pub fn prune_events(&mut self, before: i64) -> Result<usize> {
        let tx = self.tx()?;
        let n = tx.execute(
            "DELETE FROM events WHERE created_at < ?1
               AND NOT EXISTS (SELECT 1 FROM deliveries d WHERE d.event_id = events.id
                               AND d.state IN ('pending', 'delivering'))
               AND id <= (SELECT coalesce(min(event_cursor), 9223372036854775807)
                          FROM integrations WHERE enabled = 1)",
            [before],
        )?;
        tx.commit()?;
        Ok(n)
    }
}
