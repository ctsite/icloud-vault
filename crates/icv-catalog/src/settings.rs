//! Instance-wide settings: one JSON value per key.

use rusqlite::{Connection, OptionalExtension, params};
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::json;

use crate::audit::{self, Actor, AuditEntry, require_admin};
use crate::db::{Reader, Writer};
use crate::error::Result;

pub(crate) fn get<T: DeserializeOwned>(conn: &Connection, key: &str) -> Result<Option<T>> {
    let text: Option<String> = conn
        .prepare_cached("SELECT value FROM settings WHERE key = ?1")?
        .query_row([key], |r| r.get(0))
        .optional()?;
    Ok(match text {
        Some(t) => Some(serde_json::from_str(&t)?),
        None => None,
    })
}

impl Reader<'_> {
    /// A setting, or `None` when never set.
    pub fn setting<T: DeserializeOwned>(&self, key: &str) -> Result<Option<T>> {
        self.snapshot(|c| get(c, key))
    }
}

impl Writer<'_> {
    /// Changes a setting. Administrators only; the change is audited
    /// (without the value, which may be sensitive).
    pub fn set_setting<T: Serialize>(
        &mut self,
        actor: &Actor,
        key: &str,
        value: &T,
        now: i64,
    ) -> Result<()> {
        let text = serde_json::to_string(value)?;
        let tx = self.tx()?;
        require_admin(&tx, actor)?;
        tx.execute(
            "INSERT INTO settings (key, value, updated_at) VALUES (?1, ?2, ?3)
             ON CONFLICT (key) DO UPDATE SET value = excluded.value, updated_at = excluded.updated_at",
            params![key, text, now],
        )?;
        audit::record(
            &tx,
            actor,
            &AuditEntry::new("settings.update").detail(json!({ "key": key })),
            now,
        )?;
        tx.commit()?;
        Ok(())
    }
}
