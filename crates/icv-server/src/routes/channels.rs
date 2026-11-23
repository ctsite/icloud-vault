//! External notification channels: administrators set them up; each user
//! chooses whether to receive them and where (their own ntfy topic), and
//! can send themself a test.

use axum::Json;
use axum::extract::State;
use axum::response::{IntoResponse, Response};
use http::StatusCode;
use icv_catalog::{Channel, ChannelId, Subscription, UserId};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::auth::{Admin, SignedIn};
use crate::channels::{self, NtfyConfig};
use crate::error::{ApiError, ApiResult, Problem};
use crate::extract::{ApiJson, ApiPath, parse_id};
use crate::routes::views::double_option;
use crate::state::AppState;
use crate::util::{now_ms, rfc3339};

fn channel_id(id: &str) -> ApiResult<ChannelId> {
    parse_id("id", id)
        .map(ChannelId::new)
        .map_err(|_| ApiError::not_found())
}

/// A channel, as administrators see it (never its token).
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ChannelView {
    pub id: String,
    /// `ntfy`.
    pub kind: String,
    pub name: String,
    pub enabled: bool,
    /// The ntfy server.
    pub server: String,
    /// The topic for those who chose none of their own.
    pub topic: Option<String>,
    /// Whether an access token is kept (it is never shown).
    pub has_token: bool,
    /// Users who receive it.
    pub subscribers: usize,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct ChannelList {
    pub items: Vec<ChannelView>,
}

async fn view(state: &AppState, c: &Channel) -> ApiResult<ChannelView> {
    let cfg = channels::open(state.keys(), c)?;
    let id = c.id;
    let subs = state
        .db(move |db| db.reader()?.channel_subscribers(id))
        .await?;
    let users = state.db(|db| db.reader()?.users()).await?;
    let receiving = users
        .iter()
        .filter(|u| !u.disabled)
        .filter(|u| crate::notify::topic_for(&cfg, subs.iter().find(|s| s.user == u.id)).is_some())
        .count();
    Ok(ChannelView {
        id: c.id.to_string(),
        kind: c.kind.clone(),
        name: c.name.clone(),
        enabled: c.enabled,
        server: cfg.server.clone(),
        topic: cfg.topic.clone(),
        has_token: cfg.token.as_deref().is_some_and(|t| !t.is_empty()),
        subscribers: receiving,
    })
}

/// The external notification channels.
#[utoipa::path(get, path = "/api/v1/notification-channels", tag = "notifications",
    responses((status = 200, body = ChannelList), (status = 403, body = Problem)),
    security(("session" = [])))]
pub async fn list_channels(
    State(state): State<AppState>,
    _admin: Admin,
) -> ApiResult<Json<ChannelList>> {
    let rows = state.db(|c| c.reader()?.channels()).await?;
    let mut items = Vec::new();
    for c in &rows {
        items.push(view(&state, c).await?);
    }
    Ok(Json(ChannelList { items }))
}

/// A new channel.
#[derive(Deserialize, ToSchema)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct NewChannel {
    /// `ntfy`.
    pub kind: String,
    pub name: String,
    /// The ntfy server, such as `https://ntfy.sh`.
    pub server: String,
    /// A topic for everyone who chooses none of their own.
    pub topic: Option<String>,
    /// An access token, for servers that need one (never shown again).
    pub token: Option<String>,
}

impl std::fmt::Debug for NewChannel {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("NewChannel")
            .field("kind", &self.kind)
            .field("name", &self.name)
            .finish_non_exhaustive()
    }
}

fn check_config(server: &str, topic: Option<&str>, token: Option<&str>) -> ApiResult<()> {
    if !channels::valid_server(server) {
        return Err(ApiError::validation("server", "channel.url_invalid"));
    }
    if topic.is_some_and(|t| !channels::valid_topic(t)) {
        return Err(ApiError::validation("topic", "channel.topic_invalid"));
    }
    if token.is_some_and(|t| t.len() > 512 || t.chars().any(char::is_control)) {
        return Err(ApiError::validation("token", "value.invalid"));
    }
    Ok(())
}

/// Adds a channel (administrators). Its settings are sealed.
#[utoipa::path(post, path = "/api/v1/notification-channels", tag = "notifications",
    request_body = NewChannel,
    responses((status = 201, body = ChannelView), (status = 403, body = Problem), (status = 422, body = Problem)),
    security(("session" = []), ("csrf" = [])))]
pub async fn create_channel(
    State(state): State<AppState>,
    Admin(s): Admin,
    ApiJson(req): ApiJson<NewChannel>,
) -> ApiResult<Response> {
    if !channels::KINDS.contains(&req.kind.as_str()) {
        return Err(ApiError::validation("kind", "channel.kind_unsupported"));
    }
    let name = crate::routes::views::display_name(&req.name)
        .ok_or_else(|| ApiError::validation("name", "name.invalid"))?;
    let topic = req.topic.filter(|t| !t.is_empty());
    let token = req.token.filter(|t| !t.is_empty());
    check_config(&req.server, topic.as_deref(), token.as_deref())?;
    let cfg = NtfyConfig {
        server: req.server.trim().trim_end_matches('/').to_owned(),
        topic,
        token,
    };
    let actor = s.actor();
    let now = now_ms();
    let keys = state.keys().clone();
    // Made with a placeholder, then sealed under its id.
    let placeholder = channels::seal(&keys, "channel/new", &NtfyConfig::default());
    let kind = req.kind.clone();
    let id = state
        .db(move |c| {
            let mut w = c.writer()?;
            let id = w.create_channel(
                &actor,
                &kind,
                &name,
                &placeholder.0,
                &placeholder.1,
                &[],
                now,
            )?;
            let sealed = channels::seal(&keys, &channels::context(id), &cfg);
            w.update_channel(
                &actor,
                id,
                None,
                Some((&sealed.0, &sealed.1)),
                None,
                None,
                now,
            )?;
            Ok(id)
        })
        .await?;
    let c = state
        .db(move |c| c.reader()?.channel(id))
        .await?
        .ok_or_else(ApiError::not_found)?;
    Ok((StatusCode::CREATED, Json(view(&state, &c).await?)).into_response())
}

/// Changes to a channel; missing fields stay.
#[derive(Deserialize, ToSchema)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct ChannelChange {
    pub name: Option<String>,
    pub enabled: Option<bool>,
    pub server: Option<String>,
    /// null: no shared topic.
    #[serde(default, deserialize_with = "double_option")]
    #[schema(value_type = Option<String>)]
    pub topic: Option<Option<String>>,
    /// null: forget the token.
    #[serde(default, deserialize_with = "double_option")]
    #[schema(value_type = Option<String>)]
    pub token: Option<Option<String>>,
}

impl std::fmt::Debug for ChannelChange {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ChannelChange").finish_non_exhaustive()
    }
}

/// Changes a channel (administrators).
#[utoipa::path(patch, path = "/api/v1/notification-channels/{id}", tag = "notifications",
    params(("id" = String, Path)), request_body = ChannelChange,
    responses((status = 200, body = ChannelView), (status = 403, body = Problem),
              (status = 404, body = Problem), (status = 422, body = Problem)),
    security(("session" = []), ("csrf" = [])))]
pub async fn update_channel(
    State(state): State<AppState>,
    Admin(s): Admin,
    ApiPath(id): ApiPath<String>,
    ApiJson(req): ApiJson<ChannelChange>,
) -> ApiResult<Json<ChannelView>> {
    let id = channel_id(&id)?;
    let c = state
        .db(move |c| c.reader()?.channel(id))
        .await?
        .ok_or_else(ApiError::not_found)?;
    let mut cfg = channels::open(state.keys(), &c)?;
    let name = match &req.name {
        Some(n) => Some(
            crate::routes::views::display_name(n)
                .ok_or_else(|| ApiError::validation("name", "name.invalid"))?,
        ),
        None => None,
    };
    if let Some(sv) = &req.server {
        cfg.server = sv.trim().trim_end_matches('/').to_owned();
    }
    if let Some(t) = req.topic {
        cfg.topic = t.filter(|t| !t.is_empty());
    }
    if let Some(t) = req.token {
        cfg.token = t.filter(|t| !t.is_empty());
    }
    check_config(&cfg.server, cfg.topic.as_deref(), cfg.token.as_deref())?;
    let sealed = channels::seal(state.keys(), &channels::context(id), &cfg);
    let (actor, now, enabled) = (s.actor(), now_ms(), req.enabled);
    state
        .db(move |c| {
            c.writer()?.update_channel(
                &actor,
                id,
                name.as_deref(),
                Some((&sealed.0, &sealed.1)),
                None,
                enabled,
                now,
            )
        })
        .await?;
    let c = state
        .db(move |c| c.reader()?.channel(id))
        .await?
        .ok_or_else(ApiError::not_found)?;
    Ok(Json(view(&state, &c).await?))
}

/// Removes a channel (administrators).
#[utoipa::path(delete, path = "/api/v1/notification-channels/{id}", tag = "notifications",
    params(("id" = String, Path)),
    responses((status = 204), (status = 403, body = Problem), (status = 404, body = Problem)),
    security(("session" = []), ("csrf" = [])))]
pub async fn delete_channel(
    State(state): State<AppState>,
    Admin(s): Admin,
    ApiPath(id): ApiPath<String>,
) -> ApiResult<StatusCode> {
    let id = channel_id(&id)?;
    if state.db(move |c| c.reader()?.channel(id)).await?.is_none() {
        return Err(ApiError::not_found());
    }
    let (actor, now) = (s.actor(), now_ms());
    state
        .db(move |c| c.writer()?.delete_channel(&actor, id, now))
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

/// A message sent (or not) through a channel.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct DeliveryView {
    pub id: String,
    pub notification_id: Option<String>,
    pub user_id: Option<String>,
    pub test: bool,
    /// `sent` or `failed`.
    pub status: String,
    /// Why it failed (technical English).
    pub error: Option<String>,
    pub created_at: String,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct DeliveryList {
    pub items: Vec<DeliveryView>,
}

/// What was sent through a channel lately, newest first (administrators).
#[utoipa::path(get, path = "/api/v1/notification-channels/{id}/deliveries", tag = "notifications",
    params(("id" = String, Path)),
    responses((status = 200, body = DeliveryList), (status = 403, body = Problem), (status = 404, body = Problem)),
    security(("session" = [])))]
pub async fn list_deliveries(
    State(state): State<AppState>,
    _admin: Admin,
    ApiPath(id): ApiPath<String>,
) -> ApiResult<Json<DeliveryList>> {
    let id = channel_id(&id)?;
    let (c, rows) = state
        .db(move |c| {
            let r = c.reader()?;
            Ok((r.channel(id)?, r.channel_deliveries(id, 100)?))
        })
        .await?;
    if c.is_none() {
        return Err(ApiError::not_found());
    }
    Ok(Json(DeliveryList {
        items: rows
            .into_iter()
            .map(|d| DeliveryView {
                id: d.id.to_string(),
                notification_id: d.notification.map(|n| n.to_string()),
                user_id: d.user.map(|u| u.to_string()),
                test: d.test,
                status: d.status,
                error: d.error,
                created_at: rfc3339(d.created_at),
            })
            .collect(),
    }))
}

/// A channel and whether this user receives it.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct MyChannel {
    pub id: String,
    /// `ntfy`, later `email`, `telegram`, `discord`, `webhook`.
    pub kind: String,
    pub name: String,
    /// The user's own topic; null when they use the shared one.
    pub address: Option<String>,
    /// The shared topic, if the channel has one.
    pub default_address: Option<String>,
    pub enabled: bool,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct MyChannelList {
    pub items: Vec<MyChannel>,
}

fn my_view(c: &Channel, cfg: &NtfyConfig, sub: Option<&Subscription>) -> MyChannel {
    MyChannel {
        id: c.id.to_string(),
        kind: c.kind.clone(),
        name: c.name.clone(),
        address: sub.and_then(|s| s.address.clone()),
        default_address: cfg.topic.clone(),
        enabled: c.enabled && crate::notify::topic_for(cfg, sub).is_some(),
    }
}

async fn mine(
    state: &AppState,
    user: UserId,
) -> ApiResult<Vec<(Channel, NtfyConfig, Option<Subscription>)>> {
    let (rows, subs) = state
        .db(move |c| {
            let r = c.reader()?;
            Ok((r.channels()?, r.channel_subscriptions(user)?))
        })
        .await?;
    let mut out = Vec::new();
    for c in rows.into_iter().filter(|c| c.enabled) {
        let cfg = channels::open(state.keys(), &c)?;
        let sub = subs.iter().find(|s| s.channel == c.id).cloned();
        out.push((c, cfg, sub));
    }
    Ok(out)
}

/// The channels an administrator set up, and whether this user receives
/// them.
#[utoipa::path(get, path = "/api/v1/me/notification-channels", tag = "me",
    responses((status = 200, body = MyChannelList), (status = 401, body = Problem)),
    security(("session" = [])))]
pub async fn my_channels(
    State(state): State<AppState>,
    SignedIn(s): SignedIn,
) -> ApiResult<Json<MyChannelList>> {
    let rows = mine(&state, s.user.id).await?;
    Ok(Json(MyChannelList {
        items: rows
            .iter()
            .map(|(c, cfg, sub)| my_view(c, cfg, sub.as_ref()))
            .collect(),
    }))
}

/// This user's choice about a channel.
#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct MyChannelChange {
    pub enabled: Option<bool>,
    /// The user's own topic; null to use the shared one.
    #[serde(default, deserialize_with = "double_option")]
    #[schema(value_type = Option<String>)]
    pub address: Option<Option<String>>,
}

/// Receives a channel or not, and where.
#[utoipa::path(patch, path = "/api/v1/me/notification-channels/{id}", tag = "me",
    params(("id" = String, Path)), request_body = MyChannelChange,
    responses((status = 200, body = MyChannel), (status = 404, body = Problem),
              (status = 409, body = Problem), (status = 422, body = Problem)),
    security(("session" = []), ("csrf" = [])))]
pub async fn update_my_channel(
    State(state): State<AppState>,
    SignedIn(s): SignedIn,
    ApiPath(id): ApiPath<String>,
    ApiJson(req): ApiJson<MyChannelChange>,
) -> ApiResult<Json<MyChannel>> {
    let id = channel_id(&id)?;
    let user = s.user.id;
    let rows = mine(&state, user).await?;
    let (c, cfg, sub) = rows
        .into_iter()
        .find(|(c, _, _)| c.id == id)
        .ok_or_else(ApiError::not_found)?;
    let address = match req.address {
        Some(Some(a)) if !a.is_empty() => {
            if !channels::valid_topic(&a) {
                return Err(ApiError::validation("address", "channel.topic_invalid"));
            }
            Some(a)
        }
        Some(_) => None,
        None => sub.as_ref().and_then(|s| s.address.clone()),
    };
    let enabled = req
        .enabled
        .unwrap_or_else(|| crate::notify::topic_for(&cfg, sub.as_ref()).is_some());
    if enabled && address.is_none() && cfg.topic.is_none() {
        return Err(ApiError::new(StatusCode::CONFLICT, "channel.no_address"));
    }
    let now = now_ms();
    let a2 = address.clone();
    state
        .db(move |c| {
            c.writer()?
                .set_channel_subscription(id, user, enabled, a2.as_deref(), now)
        })
        .await?;
    let sub = Subscription {
        channel: id,
        user,
        enabled,
        address,
    };
    Ok(Json(my_view(&c, &cfg, Some(&sub))))
}

/// What a test did.
#[derive(Debug, Serialize, ToSchema)]
pub struct TestResult {
    pub sent: bool,
}

async fn test_to(state: &AppState, id: ChannelId, user: UserId) -> ApiResult<Json<TestResult>> {
    match crate::notify::send_test(state, id, user).await {
        Ok(()) => Ok(Json(TestResult { sent: true })),
        Err(e) if e == "no topic" => Err(ApiError::new(StatusCode::CONFLICT, "channel.no_address")),
        Err(e) if e == "no such channel" || e == "not_found" => Err(ApiError::not_found()),
        Err(e) => Err(ApiError::new(StatusCode::BAD_GATEWAY, "channel.send_failed").detail(e)),
    }
}

/// Sends this user a test message through a channel (to their topic, or
/// the shared one), and records it.
#[utoipa::path(post, path = "/api/v1/me/notification-channels/{id}/test", tag = "me",
    params(("id" = String, Path)),
    responses((status = 200, body = TestResult), (status = 404, body = Problem),
              (status = 409, body = Problem), (status = 502, body = Problem)),
    security(("session" = []), ("csrf" = [])))]
pub async fn test_my_channel(
    State(state): State<AppState>,
    SignedIn(s): SignedIn,
    ApiPath(id): ApiPath<String>,
) -> ApiResult<Json<TestResult>> {
    let id = channel_id(&id)?;
    if !mine(&state, s.user.id)
        .await?
        .iter()
        .any(|(c, _, _)| c.id == id)
    {
        return Err(ApiError::not_found());
    }
    test_to(&state, id, s.user.id).await
}

/// Sends the administrator a test message through a channel (also one
/// that is turned off).
#[utoipa::path(post, path = "/api/v1/notification-channels/{id}/test", tag = "notifications",
    params(("id" = String, Path)),
    responses((status = 200, body = TestResult), (status = 403, body = Problem),
              (status = 404, body = Problem), (status = 409, body = Problem), (status = 502, body = Problem)),
    security(("session" = []), ("csrf" = [])))]
pub async fn test_channel(
    State(state): State<AppState>,
    Admin(s): Admin,
    ApiPath(id): ApiPath<String>,
) -> ApiResult<Json<TestResult>> {
    let id = channel_id(&id)?;
    test_to(&state, id, s.user.id).await
}
