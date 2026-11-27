//! API tokens for third parties, and the annotations they write back.

use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::audit::{self, Actor, AuditEntry, require_admin};
use crate::db::{Reader, Writer};
use crate::error::{Error, Result, conflict_on_unique};
use crate::events::{self, EventDraft, require_accounts_visible};
use crate::fts;
use crate::ids::{AccountId, AnnotationId, AssetId, TokenId, UserId};
use crate::model::TokenScope;
use crate::query::visible_asset;
use crate::scope::{self, Viewer};
use crate::sql::parse_json;

/// A new API token. The caller makes the token, shows it once and passes
/// only its hash.
#[derive(Debug, Clone)]
pub struct NewApiToken<'a> {
    pub name: &'a str,
    pub token_hash: &'a [u8],
    /// The first characters, to recognise the token in a list.
    pub hint: Option<&'a str>,
    pub scopes: &'a [TokenScope],
    /// Required; each must be visible to the creating administrator.
    pub accounts: &'a [AccountId],
    /// Where it writes annotations; required with `annotations:write`.
    pub namespace: Option<&'a str>,
    pub expires_at: Option<i64>,
}

/// A token, without its hash.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ApiToken {
    pub id: TokenId,
    pub name: String,
    pub hint: Option<String>,
    pub scopes: Vec<TokenScope>,
    pub accounts: Vec<AccountId>,
    pub namespace: Option<String>,
    pub created_by: Option<UserId>,
    pub created_at: i64,
    pub expires_at: Option<i64>,
    pub last_used_at: Option<i64>,
    pub revoked_at: Option<i64>,
}

/// One annotation.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Annotation {
    pub id: AnnotationId,
    pub asset: AssetId,
    pub namespace: String,
    pub body: Value,
    pub token: Option<TokenId>,
    pub created_at: i64,
    pub updated_at: i64,
}

/// Longest annotation body accepted, in bytes of JSON.
pub const MAX_ANNOTATION_BYTES: usize = 256 * 1024;
/// Longest searchable text kept from one annotation.
const MAX_ANNOTATION_TEXT: usize = 16 * 1024;

fn valid_namespace(ns: &str) -> bool {
    !ns.is_empty()
        && ns.len() <= 64
        && ns
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'))
}

/// Every string value in a JSON document, for the search index.
fn text_of(body: &Value, out: &mut String) {
    match body {
        Value::String(s) => {
            if out.len() < MAX_ANNOTATION_TEXT {
                out.push_str(s);
                out.push(' ');
            }
        }
        Value::Array(items) => items.iter().for_each(|v| text_of(v, out)),
        Value::Object(map) => map.values().for_each(|v| text_of(v, out)),
        _ => {}
    }
}

pub(crate) const ANNOTATION_COLUMNS: &str =
    "id, asset_id, namespace, body, token_id, created_at, updated_at";

pub(crate) fn annotation_from_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<Annotation> {
    let body: Option<String> = r.get(3)?;
    Ok(Annotation {
        id: r.get(0)?,
        asset: r.get(1)?,
        namespace: r.get(2)?,
        body: parse_json(body.as_deref()),
        token: r.get(4)?,
        created_at: r.get(5)?,
        updated_at: r.get(6)?,
    })
}

impl Writer<'_> {
    /// Creates an API token. Administrators only, and only for accounts
    /// they may see themselves: a token passes photos to a third party, so
    /// it cannot reach further than its creator. At use, the token's
    /// accounts are again narrowed to what the creator may see then.
    pub fn create_api_token(
        &mut self,
        actor: &Actor,
        token: &NewApiToken<'_>,
        now: i64,
    ) -> Result<TokenId> {
        if token.scopes.is_empty() {
            return Err(Error::Invalid("a token needs at least one scope".into()));
        }
        if let Some(ns) = token.namespace
            && !valid_namespace(ns)
        {
            return Err(Error::Invalid(
                "a namespace has 1 to 64 letters, digits, dots, dashes or underscores".into(),
            ));
        }
        if token.scopes.contains(&TokenScope::AnnotationsWrite) && token.namespace.is_none() {
            return Err(Error::Invalid("annotations:write needs a namespace".into()));
        }
        let tx = self.tx()?;
        require_admin(&tx, actor)?;
        if actor.user.is_none() {
            // A token needs a living creator to bound it.
            return Err(Error::Forbidden(
                "a token must be created by an administrator",
            ));
        }
        require_accounts_visible(&tx, actor, token.accounts)?;
        tx.execute(
            "INSERT INTO api_tokens (name, token_hash, hint, namespace, created_by, created_at,
                                     expires_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![
                token.name,
                token.token_hash,
                token.hint,
                token.namespace,
                actor.user,
                now,
                token.expires_at
            ],
        )
        .map_err(|e| conflict_on_unique(e, "token hash already in use"))?;
        let id = TokenId::new(tx.last_insert_rowid());
        for s in token.scopes {
            tx.execute(
                "INSERT OR IGNORE INTO api_token_scopes (token_id, scope) VALUES (?1, ?2)",
                params![id, s],
            )?;
        }
        for a in token.accounts {
            tx.execute(
                "INSERT OR IGNORE INTO api_token_accounts (token_id, account_id) VALUES (?1, ?2)",
                params![id, a],
            )?;
        }
        audit::record(
            &tx,
            actor,
            &AuditEntry::new("token.create")
                .target("token", id.get())
                .detail(json!({
                    "name": token.name,
                    "scopes": token.scopes,
                    "accounts": token.accounts,
                    "namespace": token.namespace,
                })),
            now,
        )?;
        tx.commit()?;
        Ok(id)
    }

    /// Revokes a token. Administrators only. An unknown or already revoked
    /// token is not found.
    pub fn revoke_api_token(&mut self, actor: &Actor, token: TokenId, now: i64) -> Result<()> {
        let tx = self.tx()?;
        require_admin(&tx, actor)?;
        let n = tx.execute(
            "UPDATE api_tokens SET revoked_at = ?2 WHERE id = ?1 AND revoked_at IS NULL",
            params![token, now],
        )?;
        if n == 0 {
            return Err(Error::NotFound("token"));
        }
        audit::record(
            &tx,
            actor,
            &AuditEntry::new("token.revoke").target("token", token.get()),
            now,
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Stamps a token's last use, at most once a minute.
    pub fn touch_api_token(&mut self, token: TokenId, now: i64) -> Result<()> {
        let tx = self.tx()?;
        tx.execute(
            "UPDATE api_tokens SET last_used_at = ?2
             WHERE id = ?1 AND (last_used_at IS NULL OR last_used_at < ?2 - 60000)",
            params![token, now],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Writes (or replaces) an annotation. Only API tokens with
    /// `annotations:write`, only in their own namespace, and only on assets
    /// they may see. Updates the search index and writes
    /// `annotation.changed`.
    pub fn put_annotation(
        &mut self,
        viewer: &Viewer,
        asset: AssetId,
        namespace: &str,
        body: &Value,
        now: i64,
    ) -> Result<AnnotationId> {
        let text = body.to_string();
        if text.len() > MAX_ANNOTATION_BYTES {
            return Err(Error::Invalid("the annotation is too large".into()));
        }
        let tx = self.tx()?;
        let scope = scope::resolve(&tx, viewer, now)?;
        check_annotation_writer(&scope, namespace)?;
        let Some(info) = visible_asset(&tx, &scope, asset)? else {
            return Err(Error::NotFound("asset"));
        };
        let mut searchable = String::new();
        text_of(body, &mut searchable);
        let id: AnnotationId = tx.query_row(
            "INSERT INTO annotations (asset_id, namespace, token_id, body, text, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?6)
             ON CONFLICT (asset_id, namespace) DO UPDATE SET token_id = excluded.token_id,
                 body = excluded.body, text = excluded.text, updated_at = excluded.updated_at
             RETURNING id",
            params![asset, namespace, viewer.token(), text, searchable.trim(), now],
            |r| r.get(0),
        )?;
        fts::reindex_asset(&tx, asset.get())?;
        events::emit(
            &tx,
            &EventDraft {
                kind: events::ANNOTATION_CHANGED,
                account: Some(info.account),
                asset: Some(asset),
                run: None,
                hidden: info.hidden,
                payload: json!({ "asset": asset, "account": info.account, "namespace": namespace,
                                 "deleted": false }),
            },
            now,
        )?;
        tx.commit()?;
        Ok(id)
    }

    /// Deletes an annotation, under the same rules as writing one.
    pub fn delete_annotation(
        &mut self,
        viewer: &Viewer,
        asset: AssetId,
        namespace: &str,
        now: i64,
    ) -> Result<bool> {
        let tx = self.tx()?;
        let scope = scope::resolve(&tx, viewer, now)?;
        check_annotation_writer(&scope, namespace)?;
        let Some(info) = visible_asset(&tx, &scope, asset)? else {
            return Err(Error::NotFound("asset"));
        };
        let n = tx.execute(
            "DELETE FROM annotations WHERE asset_id = ?1 AND namespace = ?2",
            params![asset, namespace],
        )?;
        if n > 0 {
            fts::reindex_asset(&tx, asset.get())?;
            events::emit(
                &tx,
                &EventDraft {
                    kind: events::ANNOTATION_CHANGED,
                    account: Some(info.account),
                    asset: Some(asset),
                    run: None,
                    hidden: info.hidden,
                    payload: json!({ "asset": asset, "account": info.account,
                                     "namespace": namespace, "deleted": true }),
                },
                now,
            )?;
        }
        tx.commit()?;
        Ok(n > 0)
    }
}

fn check_annotation_writer(scope: &scope::Scope, namespace: &str) -> Result<()> {
    if !scope.annotations_write {
        return Err(Error::Forbidden(
            "only tokens with annotations:write may write annotations",
        ));
    }
    if scope.namespace.as_deref() != Some(namespace) {
        return Err(Error::Forbidden("a token writes only in its own namespace"));
    }
    Ok(())
}

impl Reader<'_> {
    /// The tokens. For administrators.
    pub fn api_tokens(&self) -> Result<Vec<ApiToken>> {
        self.snapshot(|c| {
            let mut stmt = c.prepare_cached(
                "SELECT id, name, hint, namespace, created_by, created_at, expires_at,
                        last_used_at, revoked_at
                 FROM api_tokens ORDER BY id",
            )?;
            let mut tokens: Vec<ApiToken> = stmt
                .query_map([], |r| {
                    Ok(ApiToken {
                        id: r.get(0)?,
                        name: r.get(1)?,
                        hint: r.get(2)?,
                        scopes: Vec::new(),
                        accounts: Vec::new(),
                        namespace: r.get(3)?,
                        created_by: r.get(4)?,
                        created_at: r.get(5)?,
                        expires_at: r.get(6)?,
                        last_used_at: r.get(7)?,
                        revoked_at: r.get(8)?,
                    })
                })?
                .collect::<rusqlite::Result<_>>()?;
            let mut scopes = c.prepare_cached(
                "SELECT scope FROM api_token_scopes WHERE token_id = ?1 ORDER BY scope",
            )?;
            let mut accounts = c.prepare_cached(
                "SELECT account_id FROM api_token_accounts WHERE token_id = ?1 ORDER BY account_id",
            )?;
            for t in &mut tokens {
                let words: Vec<String> = scopes
                    .query_map([t.id], |r| r.get(0))?
                    .collect::<rusqlite::Result<_>>()?;
                t.scopes = words
                    .iter()
                    .filter_map(|w| TokenScope::parse(w).ok())
                    .collect();
                t.accounts = accounts
                    .query_map([t.id], |r| r.get(0))?
                    .collect::<rusqlite::Result<_>>()?;
            }
            Ok(tokens)
        })
    }

    /// The annotations of an asset the viewer may see (`None` otherwise).
    pub fn annotations(&self, viewer: &Viewer, asset: AssetId) -> Result<Option<Vec<Annotation>>> {
        self.scoped(viewer, |c, scope| {
            scope.require_catalog()?;
            if visible_asset(c, scope, asset)?.is_none() {
                return Ok(None);
            }
            let mut stmt = c.prepare_cached(&format!(
                "SELECT {ANNOTATION_COLUMNS} FROM annotations WHERE asset_id = ?1 ORDER BY namespace"
            ))?;
            Ok(Some(
                stmt.query_map([asset], annotation_from_row)?
                    .collect::<rusqlite::Result<_>>()?,
            ))
        })
    }

    /// One annotation by namespace, if the viewer may see the asset.
    pub fn annotation(
        &self,
        viewer: &Viewer,
        asset: AssetId,
        namespace: &str,
    ) -> Result<Option<Annotation>> {
        self.scoped(viewer, |c, scope| {
            scope.require_catalog()?;
            if visible_asset(c, scope, asset)?.is_none() {
                return Ok(None);
            }
            Ok(c.prepare_cached(&format!(
                "SELECT {ANNOTATION_COLUMNS} FROM annotations WHERE asset_id = ?1 AND namespace = ?2"
            ))?
            .query_row(params![asset, namespace], annotation_from_row)
            .optional()?)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn namespaces_and_text() {
        assert!(valid_namespace("com.example.tagger"));
        assert!(!valid_namespace(""));
        assert!(!valid_namespace("a b"));
        assert!(!valid_namespace("x/y"));
        let mut out = String::new();
        text_of(
            &json!({"tags": ["boat", "sea"], "score": 0.9, "faces": [{"name": "Alex"}]}),
            &mut out,
        );
        let mut words: Vec<&str> = out.split_whitespace().collect();
        words.sort_unstable();
        assert_eq!(words, vec!["Alex", "boat", "sea"]);
    }
}
