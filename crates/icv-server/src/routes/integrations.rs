//! Integrations: API tokens for analysis services (read the vault, write
//! annotations back), webhooks that tell them about new photos and
//! finished syncs, and the events they can pull instead.
//!
//! Administrators set them up, and only for iCloud accounts they can see
//! themselves; at use, the catalog narrows a token's or a webhook's
//! accounts again to what its creator sees then.

use axum::Json;
use axum::extract::State;
use axum::response::{IntoResponse, Response};
use http::StatusCode;
use icv_catalog::{
    AccountId, Annotation, ApiToken, AssetId, Delivery, DeliveryId, EVENT_KINDS, Integration,
    IntegrationChange, IntegrationId, MAX_ANNOTATION_BYTES, NewApiToken, NewIntegration, TokenId,
    TokenScope, UserId,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use utoipa::{IntoParams, ToSchema};

use crate::auth::{Admin, Caller, TokenAuth};
use crate::error::{ApiError, ApiResult, Problem};
use crate::extract::{ApiJson, ApiPath, ApiQuery};
use crate::state::AppState;
use crate::util::{parse_rfc3339, rfc3339, rfc3339_opt};

/// Longest name of a token or webhook, in characters.
const MAX_NAME: usize = 100;

fn invalid() -> ApiError {
    ApiError::new(StatusCode::UNPROCESSABLE_ENTITY, "validation.failed")
}

/// A trimmed name of 1 to 100 characters, or a field error.
pub(crate) fn name_of(input: &str, err: &mut ApiError) -> Option<String> {
    let n = input.trim();
    if n.is_empty() || n.chars().count() > MAX_NAME || n.chars().any(char::is_control) {
        *err = err.clone().field("name", "name.required");
        return None;
    }
    Some(n.to_owned())
}

/// The accounts named in a request: an unknown id is `404 not_found`, one
/// the administrator cannot see `403 integration.account_not_visible`.
/// (An empty list is a field error the caller reports first.)
pub(crate) async fn visible_accounts(
    state: &AppState,
    user: UserId,
    ids: &[String],
) -> ApiResult<Vec<AccountId>> {
    let mut parsed = Vec::with_capacity(ids.len());
    for id in ids {
        let id = crate::extract::parse_id("accounts", id).map_err(|_| ApiError::not_found())?;
        let id = AccountId::new(id);
        if !parsed.contains(&id) {
            parsed.push(id);
        }
    }
    let wanted = parsed.clone();
    let (missing, visible) = state
        .db(move |c| {
            let r = c.reader()?;
            let mut missing = false;
            for a in &wanted {
                missing |= r.account(*a)?.is_none();
            }
            let visible = match r.viewer_for_user(user)? {
                Some(v) => r.visible_accounts(&v)?,
                None => Vec::new(),
            };
            Ok((missing, visible))
        })
        .await?;
    if missing {
        return Err(ApiError::not_found().detail("no such iCloud account"));
    }
    if parsed.iter().any(|a| !visible.contains(a)) {
        return Err(ApiError::new(
            StatusCode::FORBIDDEN,
            "integration.account_not_visible",
        ));
    }
    Ok(parsed)
}

fn id_of(field: &str, id: &str) -> ApiResult<i64> {
    crate::extract::parse_id(field, id).map_err(|_| ApiError::not_found())
}

// ---------------------------------------------------------------------------
// API tokens

/// An API token, without the token itself.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ApiTokenView {
    pub id: String,
    pub name: String,
    /// The first characters of the token (`icv_7Kq2`), to recognise it.
    pub hint: Option<String>,
    /// `catalog:read`, `files:read`, `annotations:write`.
    pub scopes: Vec<String>,
    /// The iCloud accounts it may reach (at use, also narrowed to what its
    /// creator may see then).
    pub accounts: Vec<String>,
    /// Where it writes annotations; set with `annotations:write`.
    pub namespace: Option<String>,
    /// The administrator who made it.
    pub created_by: Option<String>,
    pub created_at: String,
    /// Null: it does not expire.
    pub expires_at: Option<String>,
    pub last_used_at: Option<String>,
}

impl From<&ApiToken> for ApiTokenView {
    fn from(t: &ApiToken) -> Self {
        Self {
            id: t.id.to_string(),
            name: t.name.clone(),
            hint: t.hint.clone(),
            // In the order the scopes are listed everywhere.
            scopes: TokenScope::ALL
                .iter()
                .filter(|s| t.scopes.contains(s))
                .map(|s| s.as_str().to_owned())
                .collect(),
            accounts: t.accounts.iter().map(ToString::to_string).collect(),
            namespace: t.namespace.clone(),
            created_by: t.created_by.map(|u| u.to_string()),
            created_at: rfc3339(t.created_at),
            expires_at: rfc3339_opt(t.expires_at),
            last_used_at: rfc3339_opt(t.last_used_at),
        }
    }
}

#[derive(Debug, Serialize, ToSchema)]
pub struct ApiTokenList {
    pub items: Vec<ApiTokenView>,
}

/// The API tokens that are not revoked, oldest first (administrators).
/// Expired ones stay listed until revoked.
#[utoipa::path(get, path = "/api/v1/tokens", tag = "integrations",
    responses((status = 200, body = ApiTokenList), (status = 403, body = Problem)),
    security(("session" = [])))]
pub async fn list_tokens(
    State(state): State<AppState>,
    _admin: Admin,
) -> ApiResult<Json<ApiTokenList>> {
    let tokens = state.db(|c| c.reader()?.api_tokens()).await?;
    Ok(Json(ApiTokenList {
        items: tokens
            .iter()
            .filter(|t| t.revoked_at.is_none())
            .map(ApiTokenView::from)
            .collect(),
    }))
}

/// A new API token.
#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct NewTokenRequest {
    /// 1 to 100 characters.
    pub name: String,
    /// At least one of `catalog:read`, `files:read`, `annotations:write`.
    pub scopes: Vec<String>,
    /// At least one; each an iCloud account the administrator can see.
    pub accounts: Vec<String>,
    /// Required with `annotations:write`: 1 to 64 letters, digits, dots,
    /// dashes or underscores. Ignored without it.
    #[serde(default)]
    pub namespace: Option<String>,
    /// In the future (RFC 3339), or null for a token that does not expire.
    #[serde(default)]
    pub expires_at: Option<String>,
}

/// A token just made: the only time the token itself is shown.
#[derive(Debug, Serialize, ToSchema)]
pub struct CreatedToken {
    pub token: ApiTokenView,
    /// The token (`icv_` and 32 letters and digits); send it as
    /// `Authorization: Bearer <secret>`.
    pub secret: String,
}

/// Whether a namespace is 1 to 64 letters, digits, dots, dashes or
/// underscores.
pub(crate) fn valid_namespace(ns: &str) -> bool {
    (1..=64).contains(&ns.len())
        && ns
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_'))
}

/// Makes an API token (administrators): shown once in this answer, kept
/// only as a hash. Audited (`token.create`).
#[utoipa::path(post, path = "/api/v1/tokens", tag = "integrations",
    request_body = NewTokenRequest,
    responses((status = 201, body = CreatedToken),
        (status = 403, body = Problem, description = "`auth.forbidden`, `integration.account_not_visible`"),
        (status = 404, body = Problem, description = "An unknown account"),
        (status = 422, body = Problem, description = "`validation.failed`: `name.required`, `token.scopes_required`, `integration.accounts_required`, `token.namespace_required`, `token.namespace_invalid`, `token.expiry_past`")),
    extensions(("x-while-impersonating" = json!("unavailable"))),
    security(("session" = []), ("csrf" = [])))]
pub async fn create_token(
    State(state): State<AppState>,
    Admin(s): Admin,
    ApiJson(req): ApiJson<NewTokenRequest>,
) -> ApiResult<Response> {
    let mut err = invalid();
    let name = name_of(&req.name, &mut err);
    let mut scopes = Vec::new();
    for word in &req.scopes {
        match TokenScope::parse(word) {
            Ok(s) if !scopes.contains(&s) => scopes.push(s),
            Ok(_) => {}
            Err(_) => err = err.field("scopes", "value.invalid"),
        }
    }
    if req.scopes.is_empty() {
        err = err.field("scopes", "token.scopes_required");
    }
    if req.accounts.is_empty() {
        err = err.field("accounts", "integration.accounts_required");
    }
    let writes = scopes.contains(&TokenScope::AnnotationsWrite);
    let namespace = req
        .namespace
        .as_deref()
        .map(str::trim)
        .filter(|n| !n.is_empty() && writes)
        .map(str::to_owned);
    match namespace.as_deref() {
        None if writes => err = err.field("namespace", "token.namespace_required"),
        Some(ns) if !valid_namespace(ns) => {
            err = err.field("namespace", "token.namespace_invalid");
        }
        _ => {}
    }
    let now = state.now_ms();
    let expires_at = match req.expires_at.as_deref() {
        None => None,
        Some(text) => match parse_rfc3339(text) {
            Some(t) if t > now => Some(t),
            Some(_) => {
                err = err.field("expiresAt", "token.expiry_past");
                None
            }
            None => {
                err = err.field("expiresAt", "value.invalid");
                None
            }
        },
    };
    let Some(name) = name.filter(|_| err.fields.is_empty()) else {
        return Err(err);
    };
    let accounts = visible_accounts(&state, s.user.id, &req.accounts).await?;
    let (secret, hash, hint) = crate::auth::new_api_token();
    let actor = s.actor();
    let id = state
        .db(move |c| {
            c.writer()?.create_api_token(
                &actor,
                &NewApiToken {
                    name: &name,
                    token_hash: &hash,
                    hint: Some(&hint),
                    scopes: &scopes,
                    accounts: &accounts,
                    namespace: namespace.as_deref(),
                    expires_at,
                },
                now,
            )
        })
        .await?;
    let token = token_by_id(&state, id)
        .await?
        .ok_or_else(|| ApiError::internal("the new token is gone"))?;
    Ok((
        StatusCode::CREATED,
        Json(CreatedToken {
            token: ApiTokenView::from(&token),
            secret: secret.to_string(),
        }),
    )
        .into_response())
}

async fn token_by_id(state: &AppState, id: TokenId) -> ApiResult<Option<ApiToken>> {
    state
        .db(move |c| Ok(c.reader()?.api_tokens()?.into_iter().find(|t| t.id == id)))
        .await
}

/// Revokes an API token (administrators): it stops working at once. An
/// unknown or already revoked token is `404`. Audited (`token.revoke`).
#[utoipa::path(delete, path = "/api/v1/tokens/{id}", tag = "integrations",
    params(("id" = String, Path)),
    responses((status = 204), (status = 403, body = Problem), (status = 404, body = Problem)),
    extensions(("x-while-impersonating" = json!("unavailable"))),
    security(("session" = []), ("csrf" = [])))]
pub async fn revoke_token(
    State(state): State<AppState>,
    Admin(s): Admin,
    ApiPath(id): ApiPath<String>,
) -> ApiResult<StatusCode> {
    let id = TokenId::new(id_of("id", &id)?);
    let (actor, now) = (s.actor(), state.now_ms());
    state
        .db(move |c| c.writer()?.revoke_api_token(&actor, id, now))
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

// ---------------------------------------------------------------------------
// Webhooks

/// A webhook, without its signing secret.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct WebhookView {
    pub id: String,
    pub name: String,
    pub url: String,
    /// The kinds delivered.
    pub events: Vec<String>,
    pub accounts: Vec<String>,
    /// Only asset events of these media kinds (`photo`, `video`); empty:
    /// both.
    pub media_kinds: Vec<String>,
    /// Only run and account events, not one per photo.
    pub batch: bool,
    pub enabled: bool,
    /// The administrator whose reach bounds it: who made it, or who last
    /// changed its address or accounts.
    pub created_by: Option<String>,
    pub created_at: String,
    /// `disabled` when off; else from the latest delivery that was tried:
    /// `ok` (delivered), `failing` (failed, or waiting to be tried again),
    /// `idle` (nothing tried yet).
    pub status: String,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct WebhookList {
    pub items: Vec<WebhookView>,
}

fn media_kinds_of(i: &Integration) -> Vec<String> {
    i.filter
        .get("media_kinds")
        .and_then(|v| serde_json::from_value::<Vec<String>>(v.clone()).ok())
        .unwrap_or_default()
}

fn webhook_view(i: &Integration, latest: Option<&str>) -> WebhookView {
    let status = if !i.enabled {
        "disabled"
    } else {
        match latest {
            None => "idle",
            Some("delivered") => "ok",
            Some(_) => "failing",
        }
    };
    WebhookView {
        id: i.id.to_string(),
        name: i.name.clone(),
        url: i.url.clone(),
        // No choice stored: every kind but the files' (those are sent only
        // when chosen by name).
        events: if i.event_kinds.is_empty() {
            EVENT_KINDS
                .iter()
                .filter(|k| !icv_catalog::is_file_kind(k))
                .map(|k| (*k).to_owned())
                .collect()
        } else {
            i.event_kinds.clone()
        },
        accounts: i.accounts.iter().map(ToString::to_string).collect(),
        media_kinds: media_kinds_of(i),
        batch: i.batch,
        enabled: i.enabled,
        created_by: i.created_by.map(|u| u.to_string()),
        created_at: rfc3339(i.created_at),
        status: status.to_owned(),
    }
}

async fn webhook_by_id(state: &AppState, id: IntegrationId) -> ApiResult<WebhookView> {
    let (hook, states) = state
        .db(move |c| {
            let r = c.reader()?;
            Ok((r.integration(id)?, r.latest_delivery_states()?))
        })
        .await?;
    let hook = hook.ok_or_else(ApiError::not_found)?;
    let latest = states
        .iter()
        .find(|(i, _)| *i == id)
        .map(|(_, s)| s.as_str());
    Ok(webhook_view(&hook, latest))
}

/// The webhooks (administrators).
#[utoipa::path(get, path = "/api/v1/webhooks", tag = "integrations",
    responses((status = 200, body = WebhookList), (status = 403, body = Problem)),
    security(("session" = [])))]
pub async fn list_webhooks(
    State(state): State<AppState>,
    _admin: Admin,
) -> ApiResult<Json<WebhookList>> {
    let (hooks, states) = state
        .db(|c| {
            let r = c.reader()?;
            Ok((r.integrations()?, r.latest_delivery_states()?))
        })
        .await?;
    Ok(Json(WebhookList {
        items: hooks
            .iter()
            .map(|h| {
                let latest = states
                    .iter()
                    .find(|(i, _)| *i == h.id)
                    .map(|(_, s)| s.as_str());
                webhook_view(h, latest)
            })
            .collect(),
    }))
}

/// Whether a webhook address is `http(s)://host[:port][/path][?query]`
/// without credentials or a fragment. Addresses in the local network are
/// allowed: self-hosted analysis services usually live there.
pub(crate) fn valid_url(url: &str) -> bool {
    let Ok(u) = reqwest::Url::parse(url) else {
        return false;
    };
    url.len() <= 2000
        && matches!(u.scheme(), "http" | "https")
        && u.host_str().is_some_and(|h| !h.is_empty())
        && u.username().is_empty()
        && u.password().is_none()
        && u.fragment().is_none()
}

/// The webhook settings a request sets, checked; problems go into `err`.
#[derive(Default)]
struct HookFields {
    name: Option<String>,
    url: Option<String>,
    events: Option<Vec<String>>,
    media_kinds: Option<Vec<String>>,
}

fn check_hook_fields(
    name: Option<&str>,
    url: Option<&str>,
    events: Option<&[String]>,
    media_kinds: Option<&[String]>,
    err: &mut ApiError,
) -> HookFields {
    let mut out = HookFields::default();
    if let Some(n) = name {
        out.name = name_of(n, err);
    }
    if let Some(u) = url {
        let u = u.trim();
        if valid_url(u) {
            out.url = Some(u.to_owned());
        } else {
            *err = err.clone().field("url", "webhook.url_invalid");
        }
    }
    if let Some(kinds) = events {
        if kinds.is_empty() {
            *err = err.clone().field("events", "webhook.events_required");
        } else if kinds.iter().any(|k| !EVENT_KINDS.contains(&k.as_str())) {
            *err = err.clone().field("events", "value.invalid");
        } else {
            // In the order they are listed everywhere.
            out.events = Some(
                EVENT_KINDS
                    .iter()
                    .filter(|k| kinds.iter().any(|x| x == *k))
                    .map(|k| (*k).to_owned())
                    .collect(),
            );
        }
    }
    if let Some(m) = media_kinds {
        if m.iter().any(|k| k != "photo" && k != "video") {
            *err = err.clone().field("mediaKinds", "value.invalid");
        } else {
            let mut kinds: Vec<String> = ["photo", "video"]
                .iter()
                .filter(|k| m.iter().any(|x| x == *k))
                .map(|k| (*k).to_owned())
                .collect();
            // Both is the same as none: every asset event.
            if kinds.len() == 2 {
                kinds.clear();
            }
            out.media_kinds = Some(kinds);
        }
    }
    out
}

fn filter_of(media_kinds: &[String]) -> Value {
    if media_kinds.is_empty() {
        json!({})
    } else {
        json!({ "media_kinds": media_kinds })
    }
}

/// A new webhook.
#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct NewWebhookRequest {
    pub name: String,
    /// `http://` or `https://`; addresses in the local network are fine.
    pub url: String,
    /// The kinds to deliver, at least one.
    pub events: Vec<String>,
    /// At least one; each an iCloud account the administrator can see.
    pub accounts: Vec<String>,
    /// `photo`, `video`; empty: both.
    #[serde(default)]
    pub media_kinds: Vec<String>,
    /// Only run and account events, not one per photo.
    #[serde(default)]
    pub batch: bool,
}

/// A webhook just made: the only time its signing secret is shown.
#[derive(Debug, Serialize, ToSchema)]
pub struct CreatedWebhook {
    pub webhook: WebhookView,
    /// `whsec_` and base64: the key of the requests' signatures.
    pub secret: String,
}

/// Adds a webhook (administrators). It starts after the newest event.
/// Audited (`integration.create`).
#[utoipa::path(post, path = "/api/v1/webhooks", tag = "integrations",
    request_body = NewWebhookRequest,
    responses((status = 201, body = CreatedWebhook),
        (status = 403, body = Problem, description = "`auth.forbidden`, `integration.account_not_visible`"),
        (status = 404, body = Problem, description = "An unknown account"),
        (status = 422, body = Problem, description = "`validation.failed`: `name.required`, `webhook.url_invalid`, `webhook.events_required`, `integration.accounts_required`")),
    extensions(("x-while-impersonating" = json!("unavailable"))),
    security(("session" = []), ("csrf" = [])))]
pub async fn create_webhook(
    State(state): State<AppState>,
    Admin(s): Admin,
    ApiJson(req): ApiJson<NewWebhookRequest>,
) -> ApiResult<Response> {
    let mut err = invalid();
    let f = check_hook_fields(
        Some(&req.name),
        Some(&req.url),
        Some(&req.events),
        Some(&req.media_kinds),
        &mut err,
    );
    if req.accounts.is_empty() {
        err = err.field("accounts", "integration.accounts_required");
    }
    let (Some(name), Some(url), Some(events), Some(media)) =
        (f.name, f.url, f.events, f.media_kinds)
    else {
        return Err(err);
    };
    if !err.fields.is_empty() {
        return Err(err);
    }
    let accounts = visible_accounts(&state, s.user.id, &req.accounts).await?;
    let secret = crate::webhooks::new_secret();
    let keys = state.keys().clone();
    let placeholder = keys.seal("integration/new", b"");
    let plain = secret.clone();
    let (actor, now, batch) = (s.actor(), state.now_ms(), req.batch);
    let id = state
        .db(move |c| {
            let mut w = c.writer()?;
            let id = w.create_integration(
                &actor,
                &NewIntegration {
                    name: &name,
                    url: &url,
                    sealed_secret: &placeholder.blob,
                    key_id: &placeholder.key_id,
                    event_kinds: &events,
                    filter: filter_of(&media),
                    batch,
                    accounts: &accounts,
                },
                now,
            )?;
            let sealed = keys.seal(&crate::webhooks::context(id), plain.as_bytes());
            w.set_integration_secret(id, &sealed.blob, &sealed.key_id)?;
            Ok(id)
        })
        .await?;
    let webhook = webhook_by_id(&state, id).await?;
    Ok((
        StatusCode::CREATED,
        Json(CreatedWebhook {
            webhook,
            secret: secret.to_string(),
        }),
    )
        .into_response())
}

/// Changes to a webhook; fields left out stay.
#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct WebhookUpdate {
    pub name: Option<String>,
    pub url: Option<String>,
    pub events: Option<Vec<String>>,
    pub accounts: Option<Vec<String>>,
    pub media_kinds: Option<Vec<String>>,
    pub batch: Option<bool>,
    /// Turned on again, it starts after the newest event.
    pub enabled: Option<bool>,
}

/// Changes a webhook (administrators). A new address or new accounts need
/// every account to be visible to the administrator changing it, who then
/// becomes the one whose reach bounds it (`createdBy`). Audited
/// (`integration.update`, `integration.enable`, `integration.disable`).
#[utoipa::path(patch, path = "/api/v1/webhooks/{id}", tag = "integrations",
    params(("id" = String, Path)), request_body = WebhookUpdate,
    responses((status = 200, body = WebhookView), (status = 403, body = Problem),
        (status = 404, body = Problem), (status = 422, body = Problem)),
    extensions(("x-while-impersonating" = json!("unavailable"))),
    security(("session" = []), ("csrf" = [])))]
pub async fn update_webhook(
    State(state): State<AppState>,
    Admin(s): Admin,
    ApiPath(id): ApiPath<String>,
    ApiJson(req): ApiJson<WebhookUpdate>,
) -> ApiResult<Json<WebhookView>> {
    let id = IntegrationId::new(id_of("id", &id)?);
    let hook = state
        .db(move |c| c.reader()?.integration(id))
        .await?
        .ok_or_else(ApiError::not_found)?;
    let mut err = invalid();
    let f = check_hook_fields(
        req.name.as_deref(),
        req.url.as_deref(),
        req.events.as_deref(),
        req.media_kinds.as_deref(),
        &mut err,
    );
    if req.accounts.as_ref().is_some_and(Vec::is_empty) {
        err = err.field("accounts", "integration.accounts_required");
    }
    if !err.fields.is_empty() {
        return Err(err);
    }
    let accounts = match &req.accounts {
        Some(a) => Some(visible_accounts(&state, s.user.id, a).await?),
        None => None,
    };
    // A new address keeps the accounts, which must then be visible to the
    // one who changes it.
    let url_changed = f.url.as_deref().is_some_and(|u| u != hook.url);
    if url_changed && accounts.is_none() {
        let current: Vec<String> = hook.accounts.iter().map(ToString::to_string).collect();
        visible_accounts(&state, s.user.id, &current).await?;
    }
    let (actor, now) = (s.actor(), state.now_ms());
    let url = f.url.filter(|_| url_changed);
    let batch = req.batch;
    let enabled = req.enabled;
    state
        .db(move |c| {
            c.writer()?.update_integration(
                &actor,
                id,
                &IntegrationChange {
                    name: f.name.as_deref(),
                    url: url.as_deref(),
                    event_kinds: f.events.as_deref(),
                    filter: f.media_kinds.as_deref().map(filter_of),
                    batch,
                    accounts: accounts.as_deref(),
                    enabled,
                },
                now,
            )
        })
        .await?;
    Ok(Json(webhook_by_id(&state, id).await?))
}

/// Removes a webhook and its delivery log (administrators). Audited
/// (`integration.delete`).
#[utoipa::path(delete, path = "/api/v1/webhooks/{id}", tag = "integrations",
    params(("id" = String, Path)),
    responses((status = 204), (status = 403, body = Problem), (status = 404, body = Problem)),
    extensions(("x-while-impersonating" = json!("unavailable"))),
    security(("session" = []), ("csrf" = [])))]
pub async fn delete_webhook(
    State(state): State<AppState>,
    Admin(s): Admin,
    ApiPath(id): ApiPath<String>,
) -> ApiResult<StatusCode> {
    let id = IntegrationId::new(id_of("id", &id)?);
    let (actor, now) = (s.actor(), state.now_ms());
    state
        .db(move |c| c.writer()?.delete_integration(&actor, id, now))
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

/// One try at sending an event to a webhook, or the latest of several.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct WebhookDeliveryView {
    pub id: String,
    /// The event's unique id (the `webhook-id` header).
    pub event_id: String,
    /// An event kind, or `webhook.test`.
    pub event_kind: String,
    /// `pending`, `delivering`, `delivered` or `failed`.
    pub state: String,
    /// Tries so far; 0 before the first.
    pub attempts: i64,
    /// While pending after a failure: when it is tried again.
    pub next_attempt_at: Option<String>,
    /// The HTTP status of the latest try.
    pub last_status: Option<i64>,
    /// No answer: `timeout`, `connect`, `tls`, `request`; `withheld` when
    /// the account or the photo is no longer the webhook's to receive.
    pub last_error: Option<String>,
    /// The first characters of the latest answer.
    pub response_excerpt: Option<String>,
    pub duration_ms: Option<i64>,
    pub created_at: String,
    pub delivered_at: Option<String>,
}

impl From<&Delivery> for WebhookDeliveryView {
    fn from(d: &Delivery) -> Self {
        Self {
            id: d.id.to_string(),
            event_id: d.event_uid.clone(),
            event_kind: d.event_kind.clone(),
            state: d.state.clone(),
            attempts: d.attempts,
            next_attempt_at: if d.state == "pending" && d.attempts > 0 {
                rfc3339_opt(d.next_attempt_at)
            } else {
                None
            },
            last_status: d.last_status,
            last_error: d.last_error.clone(),
            response_excerpt: d.response_excerpt.clone(),
            duration_ms: d.duration_ms,
            created_at: rfc3339(d.created_at),
            delivered_at: rfc3339_opt(d.delivered_at),
        }
    }
}

#[derive(Debug, Serialize, ToSchema)]
pub struct WebhookDeliveryList {
    pub items: Vec<WebhookDeliveryView>,
    /// Pass as `before` for older ones; null at the end.
    pub next: Option<String>,
}

#[derive(Debug, Deserialize, IntoParams)]
#[serde(deny_unknown_fields)]
#[into_params(parameter_in = Query)]
pub struct DeliveryQuery {
    /// Deliveries older than this one (`next` of the previous page).
    pub before: Option<String>,
    /// 1 to 200, default 50.
    pub limit: Option<usize>,
}

/// A webhook's delivery log, newest first (administrators).
#[utoipa::path(get, path = "/api/v1/webhooks/{id}/deliveries", tag = "integrations",
    params(("id" = String, Path), DeliveryQuery),
    responses((status = 200, body = WebhookDeliveryList), (status = 403, body = Problem),
        (status = 404, body = Problem)),
    security(("session" = [])))]
pub async fn list_webhook_deliveries(
    State(state): State<AppState>,
    _admin: Admin,
    ApiPath(id): ApiPath<String>,
    ApiQuery(q): ApiQuery<DeliveryQuery>,
) -> ApiResult<Json<WebhookDeliveryList>> {
    let id = IntegrationId::new(id_of("id", &id)?);
    let before = match q.before.as_deref() {
        Some(b) => Some(DeliveryId::new(crate::extract::parse_id("before", b)?)),
        None => None,
    };
    let limit = q.limit.unwrap_or(50).clamp(1, 200);
    let (hook, rows) = state
        .db(move |c| {
            let r = c.reader()?;
            Ok((r.integration(id)?, r.deliveries(id, before, limit)?))
        })
        .await?;
    if hook.is_none() {
        return Err(ApiError::not_found());
    }
    let next = (rows.len() == limit)
        .then(|| rows.last().map(|d| d.id.to_string()))
        .flatten();
    Ok(Json(WebhookDeliveryList {
        items: rows.iter().map(WebhookDeliveryView::from).collect(),
        next,
    }))
}

async fn delivery_view(
    state: &AppState,
    id: IntegrationId,
    delivery: DeliveryId,
) -> ApiResult<WebhookDeliveryView> {
    let d = state
        .db(move |c| c.reader()?.delivery(id, delivery))
        .await?
        .ok_or_else(ApiError::not_found)?;
    Ok(WebhookDeliveryView::from(&d))
}

/// Queues a test event (`webhook.test`) for this webhook only, also one
/// that is off, and sends it at once; it is tried once (administrators).
#[utoipa::path(post, path = "/api/v1/webhooks/{id}/test", tag = "integrations",
    params(("id" = String, Path)),
    responses((status = 202, body = WebhookDeliveryView), (status = 403, body = Problem),
        (status = 404, body = Problem)),
    extensions(("x-while-impersonating" = json!("unavailable"))),
    security(("session" = []), ("csrf" = [])))]
pub async fn test_webhook(
    State(state): State<AppState>,
    Admin(s): Admin,
    ApiPath(id): ApiPath<String>,
) -> ApiResult<Response> {
    let id = IntegrationId::new(id_of("id", &id)?);
    let (actor, now) = (s.actor(), state.now_ms());
    let delivery = state
        .db(move |c| c.writer()?.queue_test_delivery(&actor, id, now))
        .await?;
    let view = delivery_view(&state, id, delivery).await?;
    state.inner.webhook_wake.notify_one();
    Ok((StatusCode::ACCEPTED, Json(view)).into_response())
}

/// Sends a delivery's event again: the same delivery, its tries counted
/// from 0, sent at once (administrators). Whether the webhook may still
/// receive it is checked when it is sent.
#[utoipa::path(post, path = "/api/v1/webhooks/{id}/deliveries/{deliveryId}/resend", tag = "integrations",
    params(("id" = String, Path), ("deliveryId" = String, Path)),
    responses((status = 202, body = WebhookDeliveryView), (status = 403, body = Problem),
        (status = 404, body = Problem)),
    extensions(("x-while-impersonating" = json!("unavailable"))),
    security(("session" = []), ("csrf" = [])))]
pub async fn resend_delivery(
    State(state): State<AppState>,
    Admin(s): Admin,
    ApiPath((id, delivery)): ApiPath<(String, String)>,
) -> ApiResult<Response> {
    let id = IntegrationId::new(id_of("id", &id)?);
    let delivery = DeliveryId::new(id_of("deliveryId", &delivery)?);
    let (actor, now) = (s.actor(), state.now_ms());
    state
        .db(move |c| c.writer()?.redeliver(&actor, id, delivery, now))
        .await?;
    let view = delivery_view(&state, id, delivery).await?;
    state.inner.webhook_wake.notify_one();
    Ok((StatusCode::ACCEPTED, Json(view)).into_response())
}

// ---------------------------------------------------------------------------
// Pulling events

#[derive(Debug, Deserialize, IntoParams)]
#[serde(deny_unknown_fields)]
#[into_params(parameter_in = Query)]
pub struct EventQuery {
    /// The `next` of the previous answer (or an event's `cursor`): only
    /// newer events. Left out: from the oldest event kept (30 days). `now`:
    /// none, only the cursor to start from now.
    pub after: Option<String>,
    /// 1 to 1000, default 100.
    pub limit: Option<usize>,
}

/// A page of events.
#[derive(Debug, Serialize, ToSchema)]
pub struct EventPage {
    /// Oldest first, in the form webhooks send them.
    #[schema(value_type = Vec<Object>)]
    pub items: Vec<Value>,
    /// Pass as `after` next time. When fewer than `limit` came, there is
    /// nothing newer yet.
    pub next: String,
}

/// The events of the caller's iCloud accounts after a cursor, for services
/// that cannot receive webhooks (`catalog:read`; sessions see their own
/// accounts). Events about hidden photos are left out.
#[utoipa::path(get, path = "/api/v1/integrations/events", tag = "integrations",
    params(EventQuery),
    responses((status = 200, body = EventPage), (status = 403, body = Problem),
        (status = 422, body = Problem)),
    security(("session" = []), ("bearer" = [])))]
pub async fn pull_events(
    State(state): State<AppState>,
    caller: Caller,
    ApiQuery(q): ApiQuery<EventQuery>,
) -> ApiResult<Json<EventPage>> {
    let viewer = caller
        .viewer()
        .cloned()
        .ok_or_else(ApiError::unauthenticated)?;
    let limit = q.limit.unwrap_or(100).clamp(1, 1000);
    let after = match q.after.as_deref().map(str::trim) {
        None | Some("") => Some(0),
        Some("now") => None,
        Some(t) => Some(
            t.parse::<i64>()
                .ok()
                .filter(|n| *n >= 0)
                .ok_or_else(|| ApiError::validation("after", "value.invalid"))?,
        ),
    };
    let (latest, items) = state
        .db(move |c| {
            let r = c.reader()?;
            // The newest id first: whatever is committed after it comes in
            // the read below, so no event is skipped.
            let latest = r.latest_event_id()?.map_or(0, icv_catalog::EventId::get);
            let items = match after {
                Some(a) => r.events(&viewer, Some(icv_catalog::EventId::new(a)), limit)?,
                None => {
                    // Still checks that the caller may read events.
                    r.events(&viewer, Some(icv_catalog::EventId::new(i64::MAX)), 1)?;
                    Vec::new()
                }
            };
            Ok((latest, items))
        })
        .await?;
    let from = after.unwrap_or(latest);
    let last = items.last().map_or(from, |e| e.id.get());
    let next = if items.len() == limit {
        last
    } else {
        last.max(latest).max(from)
    };
    Ok(Json(EventPage {
        items: items.iter().map(crate::webhooks::envelope).collect(),
        next: next.to_string(),
    }))
}

// ---------------------------------------------------------------------------
// Annotations

/// What an integration wrote about an item.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AnnotationItem {
    pub id: String,
    pub asset_id: String,
    pub namespace: String,
    /// The JSON as written.
    #[schema(value_type = Object)]
    pub body: Value,
    pub created_at: String,
    pub updated_at: String,
    /// The name of the token that wrote it (the namespace when unknown).
    pub source: String,
}

fn annotation_item(a: &Annotation, source: Option<String>) -> AnnotationItem {
    AnnotationItem {
        id: a.id.to_string(),
        asset_id: a.asset.to_string(),
        namespace: a.namespace.clone(),
        body: a.body.clone(),
        created_at: rfc3339(a.created_at),
        updated_at: rfc3339(a.updated_at),
        source: source.unwrap_or_else(|| a.namespace.clone()),
    }
}

fn asset_of(id: &str) -> ApiResult<AssetId> {
    Ok(AssetId::new(id_of("id", id)?))
}

/// The token behind a write of annotations: only API tokens write them,
/// with `annotations:write`, in their own namespace.
async fn writer_token(
    state: &AppState,
    caller: &Caller,
    namespace: &str,
) -> ApiResult<(std::sync::Arc<TokenAuth>, ApiToken)> {
    let Caller::Token(t) = caller else {
        return Err(ApiError::new(
            StatusCode::FORBIDDEN,
            "annotation.token_required",
        ));
    };
    let token = token_by_id(state, t.token)
        .await?
        .ok_or_else(ApiError::unauthenticated)?;
    if !token.scopes.contains(&TokenScope::AnnotationsWrite) {
        return Err(ApiError::new(StatusCode::FORBIDDEN, "token.scope_missing")
            .arg("scope", TokenScope::AnnotationsWrite.as_str()));
    }
    let own = token.namespace.clone().unwrap_or_default();
    if own != namespace {
        return Err(
            ApiError::new(StatusCode::FORBIDDEN, "annotation.namespace_forbidden")
                .arg("namespace", own),
        );
    }
    Ok((t.clone(), token))
}

/// Most items in one of the agreed lists.
const MAX_LIST: usize = 1000;
/// Longest label, face name or object label, in characters.
const MAX_LABEL: usize = 200;
/// Longest description, in characters.
const MAX_DESCRIPTION: usize = 20_000;

/// A box of a face or object: fractions (0 to 1) of the photo as shown,
/// from its top left.
fn check_box(v: &Value) -> Result<(), &'static str> {
    let Some(o) = v.as_object() else {
        return Err("box must be an object of x, y, width and height");
    };
    let n = |k: &str| o.get(k).and_then(Value::as_f64);
    let (Some(x), Some(y), Some(w), Some(h)) = (n("x"), n("y"), n("width"), n("height")) else {
        return Err("box needs the numbers x, y, width and height");
    };
    let unit = |f: f64| (0.0..=1.0).contains(&f);
    if !(unit(x) && unit(y) && unit(w) && unit(h)) || w <= 0.0 || h <= 0.0 {
        return Err("box values are fractions of the photo, from 0 to 1");
    }
    if x + w > 1.000_001 || y + h > 1.000_001 {
        return Err("a box must stay inside the photo");
    }
    Ok(())
}

fn short_text(v: &Value, max: usize) -> bool {
    v.as_str()
        .is_some_and(|s| !s.trim().is_empty() && s.chars().count() <= max)
}

/// Checks the agreed keys of an annotation (`labels`, `description`,
/// `faces`, `objects`); anything else is kept as it is. Returns the key
/// and why.
pub(crate) fn check_shapes(body: &Value) -> Result<(), (&'static str, &'static str)> {
    let Some(map) = body.as_object() else {
        return Err(("body", "an annotation is a JSON object"));
    };
    if let Some(v) = map.get("labels") {
        let ok = v
            .as_array()
            .is_some_and(|a| a.len() <= MAX_LIST && a.iter().all(|l| short_text(l, MAX_LABEL)));
        if !ok {
            return Err((
                "labels",
                "labels is a list of at most 1000 texts of 1 to 200 characters",
            ));
        }
    }
    if let Some(v) = map.get("description") {
        let ok = v
            .as_str()
            .is_some_and(|s| s.chars().count() <= MAX_DESCRIPTION);
        if !ok {
            return Err((
                "description",
                "description is a text of at most 20000 characters",
            ));
        }
    }
    if let Some(v) = map.get("faces") {
        let Some(faces) = v.as_array().filter(|a| a.len() <= MAX_LIST) else {
            return Err(("faces", "faces is a list of at most 1000 faces"));
        };
        for f in faces {
            let Some(o) = f.as_object() else {
                return Err(("faces", "each face is an object with a box"));
            };
            check_box(o.get("box").unwrap_or(&Value::Null)).map_err(|e| ("faces", e))?;
            if let Some(name) = o.get("name")
                && !name.is_null()
                && !short_text(name, MAX_LABEL)
            {
                return Err(("faces", "a face's name is a text of 1 to 200 characters"));
            }
        }
    }
    if let Some(v) = map.get("objects") {
        let Some(objects) = v.as_array().filter(|a| a.len() <= MAX_LIST) else {
            return Err(("objects", "objects is a list of at most 1000 objects"));
        };
        for f in objects {
            let Some(o) = f.as_object() else {
                return Err(("objects", "each object has a label and a box"));
            };
            if !o.get("label").is_some_and(|l| short_text(l, MAX_LABEL)) {
                return Err((
                    "objects",
                    "an object's label is a text of 1 to 200 characters",
                ));
            }
            check_box(o.get("box").unwrap_or(&Value::Null)).map_err(|e| ("objects", e))?;
            if let Some(c) = o.get("confidence")
                && !c.is_null()
                && !c.as_f64().is_some_and(|c| (0.0..=1.0).contains(&c))
            {
                return Err(("objects", "confidence is a number from 0 to 1"));
            }
        }
    }
    Ok(())
}

/// Writes (or replaces) the annotation of an item in the token's
/// namespace. Only API tokens with `annotations:write`, only in their own
/// namespace, only on items they can see (others, hidden ones included,
/// are `404`). The text goes into the search index; `annotation.changed`
/// is sent. The body is the annotation itself: a JSON object of at most
/// 256 KiB whose agreed keys (`labels`, `description`, `faces`, `objects`)
/// must have their shapes; other keys are kept as written.
#[utoipa::path(put, path = "/api/v1/assets/{id}/annotations/{namespace}", tag = "integrations",
    params(("id" = String, Path), ("namespace" = String, Path)),
    request_body(content = Object, description = "The annotation"),
    responses((status = 200, body = AnnotationItem),
        (status = 403, body = Problem, description = "`annotation.token_required`, `token.scope_missing`, `annotation.namespace_forbidden`"),
        (status = 404, body = Problem),
        (status = 422, body = Problem, description = "`validation.failed`: `body` `annotation.not_object` or `annotation.too_large`; `annotation.shape_invalid` on the key")),
    security(("bearer" = [])))]
pub async fn put_annotation(
    State(state): State<AppState>,
    caller: Caller,
    ApiPath((id, namespace)): ApiPath<(String, String)>,
    ApiJson(body): ApiJson<Value>,
) -> ApiResult<Json<AnnotationItem>> {
    let (t, token) = writer_token(&state, &caller, &namespace).await?;
    let asset = asset_of(&id)?;
    if !body.is_object() {
        return Err(ApiError::validation("body", "annotation.not_object"));
    }
    if body.to_string().len() > MAX_ANNOTATION_BYTES {
        return Err(
            ApiError::new(StatusCode::UNPROCESSABLE_ENTITY, "validation.failed").field_message(
                "body",
                "annotation.too_large",
                crate::messages::Message::new(crate::messages::ANNOTATION_TOO_LARGE)
                    .arg("max", MAX_ANNOTATION_BYTES),
            ),
        );
    }
    if let Err((key, why)) = check_shapes(&body) {
        return Err(
            ApiError::new(StatusCode::UNPROCESSABLE_ENTITY, "validation.failed")
                .field_message(
                    key,
                    "annotation.shape_invalid",
                    crate::messages::Message::new(crate::messages::ANNOTATION_SHAPE_INVALID)
                        .arg("key", key),
                )
                .detail(why),
        );
    }
    let viewer = t.viewer.clone();
    let now = state.now_ms();
    let ns = namespace.clone();
    let written = state
        .db(move |c| {
            c.writer()?
                .put_annotation(&viewer, asset, &ns, &body, now)?;
            c.reader()?.annotation(&viewer, asset, &ns)
        })
        .await?
        .ok_or_else(ApiError::not_found)?;
    Ok(Json(annotation_item(&written, Some(token.name))))
}

/// The annotation of an item in a namespace (`catalog:read`).
#[utoipa::path(get, path = "/api/v1/assets/{id}/annotations/{namespace}", tag = "integrations",
    params(("id" = String, Path), ("namespace" = String, Path)),
    responses((status = 200, body = AnnotationItem), (status = 404, body = Problem)),
    security(("session" = []), ("bearer" = [])))]
pub async fn get_annotation(
    State(state): State<AppState>,
    caller: Caller,
    ApiPath((id, namespace)): ApiPath<(String, String)>,
) -> ApiResult<Json<AnnotationItem>> {
    let asset = asset_of(&id)?;
    let viewer = caller
        .viewer()
        .cloned()
        .ok_or_else(ApiError::unauthenticated)?;
    let (found, tokens) = state
        .db(move |c| {
            let r = c.reader()?;
            Ok((r.annotation(&viewer, asset, &namespace)?, r.api_tokens()?))
        })
        .await?;
    let a = found.ok_or_else(ApiError::not_found)?;
    let source = a
        .token
        .and_then(|id| tokens.iter().find(|t| t.id == id))
        .map(|t| t.name.clone());
    Ok(Json(annotation_item(&a, source)))
}

/// Deletes the annotation of an item in the token's namespace, under the
/// same rules as writing it; `404` when there is none.
#[utoipa::path(delete, path = "/api/v1/assets/{id}/annotations/{namespace}", tag = "integrations",
    params(("id" = String, Path), ("namespace" = String, Path)),
    responses((status = 204), (status = 403, body = Problem), (status = 404, body = Problem)),
    security(("bearer" = [])))]
pub async fn delete_annotation(
    State(state): State<AppState>,
    caller: Caller,
    ApiPath((id, namespace)): ApiPath<(String, String)>,
) -> ApiResult<StatusCode> {
    let (t, _) = writer_token(&state, &caller, &namespace).await?;
    let asset = asset_of(&id)?;
    let viewer = t.viewer.clone();
    let now = state.now_ms();
    let deleted = state
        .db(move |c| {
            c.writer()?
                .delete_annotation(&viewer, asset, &namespace, now)
        })
        .await?;
    if deleted {
        Ok(StatusCode::NO_CONTENT)
    } else {
        Err(ApiError::not_found())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn agreed_shapes() {
        let box_ = json!({"x": 0.1, "y": 0.2, "width": 0.3, "height": 0.4});
        assert!(check_shapes(&json!({})).is_ok());
        assert!(
            check_shapes(&json!({
                "labels": ["boat", "sea"],
                "description": "A boat at sea.",
                "faces": [{"box": box_, "name": "Alex"}, {"box": box_, "name": null}],
                "objects": [{"label": "boat", "box": box_, "confidence": 0.93}],
                "model": {"name": "anything", "version": 3}
            }))
            .is_ok()
        );
        for (bad, key) in [
            (json!([1, 2]), "body"),
            (json!({"labels": "boat"}), "labels"),
            (json!({"labels": ["", "x"]}), "labels"),
            (json!({"labels": [1]}), "labels"),
            (json!({"description": 3}), "description"),
            (json!({"faces": [{"name": "Alex"}]}), "faces"),
            (
                json!({"faces": [{"box": {"x": 0.9, "y": 0, "width": 0.2, "height": 0.1}}]}),
                "faces",
            ),
            (
                json!({"faces": [{"box": {"x": -0.1, "y": 0, "width": 0.2, "height": 0.1}}]}),
                "faces",
            ),
            (json!({"objects": [{"box": box_}]}), "objects"),
            (
                json!({"objects": [{"label": "x", "box": box_, "confidence": 2}]}),
                "objects",
            ),
        ] {
            assert_eq!(check_shapes(&bad).map_err(|e| e.0), Err(key), "{bad}");
        }
    }
}
