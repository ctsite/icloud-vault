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
use icv_catalog::{AccountId, ApiToken, NewApiToken, TokenId, TokenScope, UserId};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::auth::Admin;
use crate::error::{ApiError, ApiResult, Problem};
use crate::extract::{ApiJson, ApiPath};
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
