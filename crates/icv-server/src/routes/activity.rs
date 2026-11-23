//! The audit log (administrators) and the notification centre (each user
//! their own).

use axum::Json;
use axum::extract::State;
use icv_catalog::{AccountId, AuditFilter, AuditId, NotificationId, UserId};
use serde::{Deserialize, Serialize};
use utoipa::{IntoParams, ToSchema};

use crate::auth::{Admin, SignedIn};
use crate::error::{ApiResult, Problem};
use crate::extract::{ApiJson, ApiQuery};
use crate::routes::views::Count;
use crate::state::AppState;
use crate::util::{now_ms, rfc3339, rfc3339_opt};

/// Which audit entries to list, newest first.
#[derive(Debug, Deserialize, IntoParams)]
#[serde(deny_unknown_fields)]
#[into_params(parameter_in = Query)]
pub struct AuditQuery {
    /// Only entries about this iCloud account.
    pub account: Option<i64>,
    /// Only this action, for example `user.create`.
    pub action: Option<String>,
    /// Only what this user did.
    pub actor: Option<i64>,
    /// Entries older than this id (the `next_before` of the previous page).
    pub before: Option<i64>,
    /// At most this many (1 to 500, default 100).
    pub limit: Option<usize>,
}

/// One audit entry.
#[derive(Debug, Serialize, ToSchema)]
pub struct AuditEntryView {
    pub id: i64,
    pub at: String,
    pub actor_user_id: Option<i64>,
    pub actor_token_id: Option<i64>,
    /// The actor's name when it was written (`system` for the service).
    pub actor_name: Option<String>,
    pub action: String,
    pub target_type: Option<String>,
    pub target_id: Option<i64>,
    pub account_id: Option<i64>,
    /// The client's address.
    pub ip: Option<String>,
    #[schema(value_type = Object)]
    pub detail: serde_json::Value,
}

/// A page of the audit log.
#[derive(Debug, Serialize, ToSchema)]
pub struct AuditPage {
    pub items: Vec<AuditEntryView>,
    /// Pass as `before` for the next page; null at the end.
    pub next_before: Option<i64>,
}

/// The audit log: administrative actions and sign-ins, newest first.
#[utoipa::path(get, path = "/api/v1/audit", tag = "audit", params(AuditQuery),
    responses((status = 200, body = AuditPage), (status = 401, body = Problem), (status = 403, body = Problem)),
    security(("session" = [])))]
pub async fn list_audit(
    State(state): State<AppState>,
    _admin: Admin,
    ApiQuery(q): ApiQuery<AuditQuery>,
) -> ApiResult<Json<AuditPage>> {
    let limit = q.limit.unwrap_or(100).clamp(1, 500);
    let rows = state
        .db(move |c| {
            c.reader()?.audit_log(&AuditFilter {
                account: q.account.map(AccountId::new),
                action: q.action.as_deref(),
                actor: q.actor.map(UserId::new),
                before: q.before.map(AuditId::new),
                limit,
            })
        })
        .await?;
    let next_before = (rows.len() == limit)
        .then(|| rows.last().map(|r| r.id.get()))
        .flatten();
    Ok(Json(AuditPage {
        items: rows
            .into_iter()
            .map(|r| AuditEntryView {
                id: r.id.get(),
                at: rfc3339(r.at),
                actor_user_id: r.actor_user.map(UserId::get),
                actor_token_id: r.actor_token.map(icv_catalog::TokenId::get),
                actor_name: r.actor_name,
                action: r.action,
                target_type: r.target_type,
                target_id: r.target_id,
                account_id: r.account.map(AccountId::get),
                ip: r.ip,
                detail: r.detail,
            })
            .collect(),
        next_before,
    }))
}

/// Which notifications to list, newest first.
#[derive(Debug, Deserialize, IntoParams)]
#[serde(deny_unknown_fields)]
#[into_params(parameter_in = Query)]
pub struct NotificationQuery {
    /// Only unread ones.
    #[serde(default)]
    pub unread: bool,
    /// Older than this id.
    pub before: Option<i64>,
    /// At most this many (1 to 200, default 50).
    pub limit: Option<usize>,
}

/// A notification.
#[derive(Debug, Serialize, ToSchema)]
pub struct NotificationView {
    pub id: i64,
    /// What it is about, for example `account.needs_reauth` or
    /// `certificate.expiring`.
    pub kind: String,
    /// `info`, `warning` or `error`.
    pub severity: String,
    pub account_id: Option<i64>,
    #[schema(value_type = Object)]
    pub payload: serde_json::Value,
    pub created_at: String,
    pub read_at: Option<String>,
}

/// A page of notifications.
#[derive(Debug, Serialize, ToSchema)]
pub struct NotificationPage {
    pub items: Vec<NotificationView>,
    /// Unread notifications in all.
    pub unread_count: i64,
    pub next_before: Option<i64>,
}

/// The own notifications.
#[utoipa::path(get, path = "/api/v1/notifications", tag = "notifications", params(NotificationQuery),
    responses((status = 200, body = NotificationPage), (status = 401, body = Problem)),
    security(("session" = [])))]
pub async fn list_notifications(
    State(state): State<AppState>,
    SignedIn(s): SignedIn,
    ApiQuery(q): ApiQuery<NotificationQuery>,
) -> ApiResult<Json<NotificationPage>> {
    let limit = q.limit.unwrap_or(50).clamp(1, 200);
    let user = s.user.id;
    let (rows, unread) = state
        .db(move |c| {
            let r = c.reader()?;
            Ok((
                r.notifications(user, q.unread, q.before.map(NotificationId::new), limit)?,
                r.unread_notifications(user)?,
            ))
        })
        .await?;
    let next_before = (rows.len() == limit)
        .then(|| rows.last().map(|r| r.id.get()))
        .flatten();
    Ok(Json(NotificationPage {
        items: rows
            .into_iter()
            .map(|n| NotificationView {
                id: n.id.get(),
                kind: n.kind,
                severity: n.severity,
                account_id: n.account.map(AccountId::get),
                payload: n.payload,
                created_at: rfc3339(n.created_at),
                read_at: rfc3339_opt(n.read_at),
            })
            .collect(),
        unread_count: unread,
        next_before,
    }))
}

/// Notifications to mark read.
#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct MarkRead {
    /// These ids; leave out to mark all.
    pub ids: Option<Vec<i64>>,
}

/// Marks own notifications read (others' ids are ignored).
#[utoipa::path(post, path = "/api/v1/notifications/read", tag = "notifications", request_body = MarkRead,
    responses((status = 200, body = Count), (status = 401, body = Problem)),
    security(("session" = []), ("csrf" = [])))]
pub async fn mark_notifications_read(
    State(state): State<AppState>,
    SignedIn(s): SignedIn,
    ApiJson(req): ApiJson<MarkRead>,
) -> ApiResult<Json<Count>> {
    let user = s.user.id;
    let ids: Option<Vec<NotificationId>> = req
        .ids
        .map(|v| v.into_iter().take(1000).map(NotificationId::new).collect());
    let now = now_ms();
    let n = state
        .db(move |c| {
            c.writer()?
                .mark_notifications_read(user, ids.as_deref(), now)
        })
        .await?;
    Ok(Json(Count { count: n as u64 }))
}
