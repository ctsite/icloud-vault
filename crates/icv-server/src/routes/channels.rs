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
use crate::util::rfc3339;

fn channel_id(id: &str) -> ApiResult<ChannelId> {
    parse_id("id", id)
        .map(ChannelId::new)
        .map_err(|_| ApiError::not_found())
}

/// A channel's settings as administrators see them: secrets never, only
/// whether one is set.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ChannelSettingsView {
    /// `ntfy`.
    pub kind: String,
    pub server_url: String,
    /// The topic for everyone who chose none of their own.
    pub topic: String,
    pub token_set: bool,
}

/// What the last message through a channel did.
#[derive(Debug, Serialize, ToSchema)]
pub struct LastDelivery {
    pub at: String,
    pub ok: bool,
    #[schema(value_type = Option<Object>)]
    pub error: Option<serde_json::Value>,
}

/// A channel, as administrators see it.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ChannelConfig {
    pub id: String,
    pub kind: String,
    pub name: String,
    pub enabled: bool,
    pub settings: ChannelSettingsView,
    /// Users who receive it (chose it on Me, or take the shared topic).
    pub recipients: usize,
    pub last_delivery: Option<LastDelivery>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct ChannelConfigList {
    pub items: Vec<ChannelConfig>,
}

fn problem(code: &str, key: crate::messages::Key) -> serde_json::Value {
    serde_json::json!({ "code": code, "message": key.text(), "args": {} })
}

async fn view(state: &AppState, c: &Channel) -> ApiResult<ChannelConfig> {
    let cfg = channels::open(state.keys(), c)?;
    let id = c.id;
    let (subs, users, last) = state
        .db(move |db| {
            let r = db.reader()?;
            Ok((
                r.channel_subscribers(id)?,
                r.users()?,
                r.channel_deliveries(id, 1)?.into_iter().next(),
            ))
        })
        .await?;
    let recipients = users
        .iter()
        .filter(|u| !u.disabled)
        .filter(|u| crate::notify::topic_for(&cfg, subs.iter().find(|s| s.user == u.id)).is_some())
        .count();
    Ok(ChannelConfig {
        id: c.id.to_string(),
        kind: c.kind.clone(),
        name: c.name.clone(),
        enabled: c.enabled,
        settings: ChannelSettingsView {
            kind: c.kind.clone(),
            server_url: cfg.server.clone(),
            topic: cfg.topic.clone().unwrap_or_default(),
            token_set: cfg.token.as_deref().is_some_and(|t| !t.is_empty()),
        },
        recipients,
        last_delivery: last.map(|d| {
            let ok = d.status == "sent";
            LastDelivery {
                at: rfc3339(d.created_at),
                ok,
                error: (!ok)
                    .then(|| problem("channel.send_failed", crate::messages::CHANNEL_SEND_FAILED)),
            }
        }),
    })
}

/// The notification channels administrators set up.
#[utoipa::path(get, path = "/api/v1/settings/notification-channels", tag = "settings",
    responses((status = 200, body = ChannelConfigList), (status = 403, body = Problem)),
    security(("session" = [])))]
pub async fn list_channels(
    State(state): State<AppState>,
    _admin: Admin,
) -> ApiResult<Json<ChannelConfigList>> {
    let rows = state.db(|c| c.reader()?.channels()).await?;
    let mut items = Vec::new();
    for c in &rows {
        items.push(view(&state, c).await?);
    }
    Ok(Json(ChannelConfigList { items }))
}

/// A channel's settings as sent: the kind and its fields, the secret as a
/// plain value.
#[derive(Deserialize, ToSchema)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct ChannelSettingsInput {
    /// `ntfy` (the only kind so far).
    pub kind: String,
    pub server_url: Option<String>,
    pub topic: Option<String>,
    /// Left out: kept; null: cleared.
    #[serde(default, deserialize_with = "double_option")]
    #[schema(value_type = Option<String>)]
    pub token: Option<Option<String>>,
}

impl std::fmt::Debug for ChannelSettingsInput {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ChannelSettingsInput")
            .field("kind", &self.kind)
            .finish_non_exhaustive()
    }
}

/// A new channel.
#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct NewChannel {
    pub name: String,
    #[serde(default = "yes")]
    pub enabled: bool,
    pub settings: ChannelSettingsInput,
}

fn yes() -> bool {
    true
}

fn invalid() -> ApiError {
    ApiError::new(StatusCode::UNPROCESSABLE_ENTITY, "validation.failed")
}

/// Applies settings to a configuration; the problems go into `err`.
fn apply(cfg: &mut NtfyConfig, kind: &str, s: ChannelSettingsInput, err: &mut ApiError) {
    if s.kind != kind {
        *err = err
            .clone()
            .field("settings.kind", "channel.kind_unsupported");
        return;
    }
    if let Some(u) = s.server_url {
        cfg.server = u.trim().trim_end_matches('/').to_owned();
    }
    if let Some(t) = s.topic {
        cfg.topic = Some(t.trim().to_owned()).filter(|t| !t.is_empty());
    }
    if let Some(t) = s.token {
        cfg.token = t.filter(|t| !t.is_empty());
    }
    if cfg.server.is_empty() {
        *err = err.clone().field("settings.serverUrl", "channel.required");
    } else if !channels::valid_server(&cfg.server) {
        *err = err
            .clone()
            .field("settings.serverUrl", "channel.url_invalid");
    }
    match cfg.topic.as_deref() {
        None => *err = err.clone().field("settings.topic", "channel.required"),
        Some(t) if !channels::valid_topic(t) => {
            *err = err.clone().field("settings.topic", "channel.topic_invalid");
        }
        Some(_) => {}
    }
    if cfg
        .token
        .as_deref()
        .is_some_and(|t| t.len() > 512 || t.chars().any(char::is_control))
    {
        *err = err.clone().field("settings.token", "value.invalid");
    }
}

fn channel_name(n: &str, err: &mut ApiError) -> Option<String> {
    let v = crate::routes::views::display_name(n);
    if v.is_none() {
        *err = err.clone().field("name", "channel.name_required");
    }
    v
}

/// Adds a channel (administrators). Its settings are sealed. Audited.
#[utoipa::path(post, path = "/api/v1/settings/notification-channels", tag = "settings",
    request_body = NewChannel,
    responses((status = 201, body = ChannelConfig), (status = 403, body = Problem), (status = 422, body = Problem)),
    security(("session" = []), ("csrf" = [])))]
pub async fn create_channel(
    State(state): State<AppState>,
    Admin(s): Admin,
    ApiJson(req): ApiJson<NewChannel>,
) -> ApiResult<Response> {
    let mut err = invalid();
    let name = channel_name(&req.name, &mut err);
    let kind = req.settings.kind.clone();
    if !channels::KINDS.contains(&kind.as_str()) {
        return Err(ApiError::validation(
            "settings.kind",
            "channel.kind_unsupported",
        ));
    }
    let mut cfg = NtfyConfig::default();
    apply(&mut cfg, &kind, req.settings, &mut err);
    let Some(name) = name.filter(|_| err.fields.is_empty()) else {
        return Err(err);
    };
    let actor = s.actor();
    let now = state.now_ms();
    let keys = state.keys().clone();
    let enabled = req.enabled;
    // Made with a placeholder, then sealed under its id.
    let placeholder = channels::seal(&keys, "channel/new", &NtfyConfig::default());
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
                &icv_catalog::Actor::system(),
                id,
                None,
                Some((&sealed.0, &sealed.1)),
                None,
                Some(enabled),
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
#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct ChannelChange {
    pub name: Option<String>,
    pub enabled: Option<bool>,
    /// The kind cannot change; a secret left out is kept, null clears it.
    pub settings: Option<ChannelSettingsInput>,
}

/// Changes a channel (administrators). Audited.
#[utoipa::path(patch, path = "/api/v1/settings/notification-channels/{id}", tag = "settings",
    params(("id" = String, Path)), request_body = ChannelChange,
    responses((status = 200, body = ChannelConfig), (status = 403, body = Problem),
              (status = 404, body = Problem), (status = 422, body = Problem)),
    security(("session" = []), ("csrf" = [])))]
pub async fn update_channel(
    State(state): State<AppState>,
    Admin(s): Admin,
    ApiPath(id): ApiPath<String>,
    ApiJson(req): ApiJson<ChannelChange>,
) -> ApiResult<Json<ChannelConfig>> {
    let id = channel_id(&id)?;
    let c = state
        .db(move |c| c.reader()?.channel(id))
        .await?
        .ok_or_else(ApiError::not_found)?;
    let mut cfg = channels::open(state.keys(), &c)?;
    let mut err = invalid();
    let name = req.name.as_deref().and_then(|n| channel_name(n, &mut err));
    let sealed = match req.settings {
        Some(set) => {
            apply(&mut cfg, &c.kind, set, &mut err);
            Some(channels::seal(state.keys(), &channels::context(id), &cfg))
        }
        None => None,
    };
    if !err.fields.is_empty() {
        return Err(err);
    }
    let (actor, now, enabled) = (s.actor(), state.now_ms(), req.enabled);
    state
        .db(move |c| {
            c.writer()?.update_channel(
                &actor,
                id,
                name.as_deref(),
                sealed.as_ref().map(|x| (&x.0[..], &x.1[..])),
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

/// Removes a channel (administrators). Audited.
#[utoipa::path(delete, path = "/api/v1/settings/notification-channels/{id}", tag = "settings",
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
    let (actor, now) = (s.actor(), state.now_ms());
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

/// What was sent through a channel lately, newest first (administrators;
/// addition).
#[utoipa::path(get, path = "/api/v1/settings/notification-channels/{id}/deliveries", tag = "settings",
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
    let now = state.now_ms();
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

/// What an administrator's test did.
#[derive(Debug, Serialize, ToSchema)]
pub struct ChannelTest {
    pub ok: bool,
    #[schema(value_type = Option<Object>)]
    pub error: Option<serde_json::Value>,
}

/// Sends a test message through a channel now (to its shared topic, or
/// the administrator's own), also one that is turned off, and records it
/// as the last delivery. A failure is `ok: false`; the reason goes to the
/// log and the deliveries.
#[utoipa::path(post, path = "/api/v1/settings/notification-channels/{id}/test", tag = "settings",
    params(("id" = String, Path)),
    responses((status = 200, body = ChannelTest), (status = 403, body = Problem),
              (status = 404, body = Problem)),
    security(("session" = []), ("csrf" = [])))]
pub async fn test_channel(
    State(state): State<AppState>,
    Admin(s): Admin,
    ApiPath(id): ApiPath<String>,
) -> ApiResult<Json<ChannelTest>> {
    let id = channel_id(&id)?;
    match crate::notify::send_test(&state, id, s.user.id).await {
        Ok(()) => Ok(Json(ChannelTest {
            ok: true,
            error: None,
        })),
        Err(e) if e == "no such channel" || e == "not_found" => Err(ApiError::not_found()),
        Err(e) => {
            tracing::info!(channel = id.get(), error = %e, "a channel's test message failed");
            Ok(Json(ChannelTest {
                ok: false,
                error: Some(problem(
                    "channel.test_failed",
                    crate::messages::CHANNEL_TEST_FAILED,
                )),
            }))
        }
    }
}
