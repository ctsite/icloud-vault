//! External notification channels: administrators set them up (ntfy,
//! email, Telegram, Discord, a generic webhook); each user chooses whether
//! to receive them and, where the kind allows, where (their own ntfy
//! topic, email address or Telegram chat), and can send themself a test.

use axum::Json;
use axum::extract::State;
use axum::response::{IntoResponse, Response};
use http::StatusCode;
use icv_catalog::{Channel, ChannelId, Subscription, UserId};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::auth::{Admin, SignedIn};
use crate::channels::{self, Config};
use crate::error::{ApiError, ApiResult, Problem};
use crate::extract::{ApiJson, ApiPath, parse_id};
use crate::messages::{self as m, Message};
use crate::routes::views::double_option;
use crate::state::AppState;
use crate::util::rfc3339;

fn channel_id(id: &str) -> ApiResult<ChannelId> {
    parse_id("id", id)
        .map(ChannelId::new)
        .map_err(|_| ApiError::not_found())
}

/// ntfy's settings as administrators see them.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct NtfySettingsView {
    /// `ntfy`.
    pub kind: String,
    pub server_url: String,
    /// The topic for everyone who chose none of their own.
    pub topic: String,
    pub token_set: bool,
}

/// Email's settings as administrators see them.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct EmailSettingsView {
    /// `email`.
    pub kind: String,
    pub host: String,
    pub port: u16,
    /// `starttls`, `tls` or `none`.
    pub security: String,
    pub username: Option<String>,
    pub password_set: bool,
    /// The sender's address.
    pub from: String,
}

/// Telegram's settings as administrators see them.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct TelegramSettingsView {
    /// `telegram`.
    pub kind: String,
    /// The chat for everyone who chose none of their own.
    pub chat_id: String,
    pub bot_token_set: bool,
}

/// Discord's settings: only whether its webhook address (its secret) is
/// set.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct DiscordSettingsView {
    /// `discord`.
    pub kind: String,
    pub webhook_url_set: bool,
}

/// A generic webhook's settings.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct WebhookSettingsView {
    /// `webhook`.
    pub kind: String,
    pub url: String,
    pub secret_set: bool,
}

/// A channel's settings as administrators see them: secrets never, only
/// whether one is set.
#[derive(Debug, Serialize, ToSchema)]
#[serde(untagged)]
pub enum ChannelSettingsView {
    Ntfy(NtfySettingsView),
    Email(EmailSettingsView),
    Telegram(TelegramSettingsView),
    Discord(DiscordSettingsView),
    Webhook(WebhookSettingsView),
}

fn is_set(s: Option<&String>) -> bool {
    s.is_some_and(|t| !t.is_empty())
}

fn settings_view(cfg: &Config) -> ChannelSettingsView {
    let kind = cfg.kind().to_owned();
    match cfg {
        Config::Ntfy(c) => ChannelSettingsView::Ntfy(NtfySettingsView {
            kind,
            server_url: c.server.clone(),
            topic: c.topic.clone().unwrap_or_default(),
            token_set: is_set(c.token.as_ref()),
        }),
        Config::Email(c) => ChannelSettingsView::Email(EmailSettingsView {
            kind,
            host: c.host.clone(),
            port: c.port,
            security: c.security.clone(),
            username: c.username.clone(),
            password_set: is_set(c.password.as_ref()),
            from: c.from.clone(),
        }),
        Config::Telegram(c) => ChannelSettingsView::Telegram(TelegramSettingsView {
            kind,
            chat_id: c.chat_id.clone().unwrap_or_default(),
            bot_token_set: is_set(c.bot_token.as_ref()),
        }),
        Config::Discord(c) => ChannelSettingsView::Discord(DiscordSettingsView {
            kind,
            webhook_url_set: is_set(c.webhook_url.as_ref()),
        }),
        Config::Webhook(c) => ChannelSettingsView::Webhook(WebhookSettingsView {
            kind,
            url: c.url.clone(),
            secret_set: is_set(c.secret.as_ref()),
        }),
    }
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
    /// `ntfy`, `email`, `telegram`, `discord` or `webhook`.
    pub kind: String,
    pub name: String,
    pub enabled: bool,
    pub settings: ChannelSettingsView,
    /// Enabled users who receive it (at their own address or the shared
    /// one).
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
        .filter(|u| channels::address_for(&cfg, subs.iter().find(|s| s.user == u.id)).is_some())
        .count();
    Ok(ChannelConfig {
        id: c.id.to_string(),
        kind: c.kind.clone(),
        name: c.name.clone(),
        enabled: c.enabled,
        settings: settings_view(&cfg),
        recipients,
        last_delivery: last.map(|d| {
            let ok = d.status == "sent";
            LastDelivery {
                at: rfc3339(d.created_at),
                ok,
                error: (!ok).then(|| problem("channel.send_failed", m::CHANNEL_SEND_FAILED)),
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

/// A channel's settings as sent: the kind and its fields. A secret given
/// as a string is set, as null is cleared, and left out is kept.
///
/// * `ntfy`: `serverUrl`, `topic`, `token` (secret);
/// * `email`: `host`, `port` (587 when new), `security` (`starttls` when
///   new, `tls`, `none`), `username` (null clears it), `password` (secret),
///   `from`;
/// * `telegram`: `chatId`, `botToken` (secret);
/// * `discord`: `webhookUrl` (secret: the address is the key);
/// * `webhook`: `url`, `secret` (signs the requests as integration
///   webhooks are signed; none: unsigned).
#[derive(Deserialize, ToSchema)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct ChannelSettingsInput {
    pub kind: String,
    pub server_url: Option<String>,
    pub topic: Option<String>,
    #[serde(default, deserialize_with = "double_option")]
    #[schema(value_type = Option<String>)]
    pub token: Option<Option<String>>,
    pub host: Option<String>,
    pub port: Option<i64>,
    pub security: Option<String>,
    #[serde(default, deserialize_with = "double_option")]
    #[schema(value_type = Option<String>)]
    pub username: Option<Option<String>>,
    #[serde(default, deserialize_with = "double_option")]
    #[schema(value_type = Option<String>)]
    pub password: Option<Option<String>>,
    pub from: Option<String>,
    pub chat_id: Option<String>,
    #[serde(default, deserialize_with = "double_option")]
    #[schema(value_type = Option<String>)]
    pub bot_token: Option<Option<String>>,
    #[serde(default, deserialize_with = "double_option")]
    #[schema(value_type = Option<String>)]
    pub webhook_url: Option<Option<String>>,
    pub url: Option<String>,
    #[serde(default, deserialize_with = "double_option")]
    #[schema(value_type = Option<String>)]
    pub secret: Option<Option<String>>,
}

impl std::fmt::Debug for ChannelSettingsInput {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ChannelSettingsInput")
            .field("kind", &self.kind)
            .finish_non_exhaustive()
    }
}

impl ChannelSettingsInput {
    /// The fields given, by their names in the request.
    fn given(&self) -> Vec<&'static str> {
        let mut out = Vec::new();
        let mut add = |name, set: bool| {
            if set {
                out.push(name);
            }
        };
        add("serverUrl", self.server_url.is_some());
        add("topic", self.topic.is_some());
        add("token", self.token.is_some());
        add("host", self.host.is_some());
        add("port", self.port.is_some());
        add("security", self.security.is_some());
        add("username", self.username.is_some());
        add("password", self.password.is_some());
        add("from", self.from.is_some());
        add("chatId", self.chat_id.is_some());
        add("botToken", self.bot_token.is_some());
        add("webhookUrl", self.webhook_url.is_some());
        add("url", self.url.is_some());
        add("secret", self.secret.is_some());
        out
    }
}

/// The fields each kind takes.
fn fields_of(kind: &str) -> &'static [&'static str] {
    match kind {
        "ntfy" => &["serverUrl", "topic", "token"],
        "email" => &["host", "port", "security", "username", "password", "from"],
        "telegram" => &["chatId", "botToken"],
        "discord" => &["webhookUrl"],
        "webhook" => &["url", "secret"],
        _ => &[],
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

/// A secret as given: a string sets it (`None` when empty), null clears.
fn secret_of(v: Option<String>) -> Option<String> {
    v.filter(|t| !t.is_empty())
}

/// Whether a secret or a short setting can be stored: at most 512
/// characters, no control characters.
fn plain(v: Option<&String>) -> bool {
    v.is_none_or(|t| t.len() <= 512 && !t.chars().any(char::is_control))
}

fn text(v: Option<String>) -> Option<String> {
    v.map(|t| t.trim().to_owned()).filter(|t| !t.is_empty())
}

/// Applies settings to a channel's configuration; the problems go into
/// `err`.
fn apply(cfg: &mut Config, s: ChannelSettingsInput, err: &mut ApiError) {
    let kind = cfg.kind();
    if s.kind != kind {
        *err = err
            .clone()
            .field("settings.kind", "channel.kind_unsupported");
        return;
    }
    for f in s.given() {
        if !fields_of(kind).contains(&f) {
            *err = err.clone().field(&format!("settings.{f}"), "value.invalid");
        }
    }
    let mut field = |name: &str, code: &str| {
        *err = err.clone().field(&format!("settings.{name}"), code);
    };
    match cfg {
        Config::Ntfy(c) => {
            if let Some(u) = s.server_url {
                c.server = u.trim().trim_end_matches('/').to_owned();
            }
            if let Some(t) = s.topic {
                c.topic = text(Some(t));
            }
            if let Some(t) = s.token {
                c.token = secret_of(t);
            }
            if c.server.is_empty() {
                field("serverUrl", "channel.required");
            } else if !channels::valid_server(&c.server) {
                field("serverUrl", "channel.url_invalid");
            }
            match c.topic.as_deref() {
                None => field("topic", "channel.required"),
                Some(t) if !channels::valid_topic(t) => field("topic", "channel.topic_invalid"),
                Some(_) => {}
            }
            if !plain(c.token.as_ref()) {
                field("token", "value.invalid");
            }
        }
        Config::Email(c) => {
            if let Some(h) = s.host {
                c.host = h.trim().to_owned();
            }
            if let Some(p) = s.port {
                match u16::try_from(p) {
                    Ok(p) if p > 0 => c.port = p,
                    _ => field("port", "network.port_invalid"),
                }
            }
            if let Some(sec) = s.security {
                if crate::smtp::Security::parse(&sec).is_some() {
                    c.security = sec;
                } else {
                    field("security", "value.invalid");
                }
            }
            if let Some(u) = s.username {
                c.username = text(u);
            }
            if let Some(p) = s.password {
                c.password = secret_of(p);
            }
            if let Some(f) = s.from {
                c.from = f.trim().to_owned();
            }
            if c.host.is_empty() {
                field("host", "channel.required");
            } else if !crate::smtp::valid_host(&c.host) {
                field("host", "value.invalid");
            }
            if c.from.is_empty() {
                field("from", "channel.required");
            } else if !crate::smtp::valid_address(&c.from) {
                field("from", "channel.email_invalid");
            }
            if !plain(c.username.as_ref()) {
                field("username", "value.invalid");
            }
            if !plain(c.password.as_ref()) {
                field("password", "value.invalid");
            }
        }
        Config::Telegram(c) => {
            if let Some(chat) = s.chat_id {
                c.chat_id = text(Some(chat));
            }
            if let Some(t) = s.bot_token {
                c.bot_token = secret_of(t).map(|t| t.trim().to_owned());
            }
            match c.bot_token.as_deref() {
                None => field("botToken", "channel.required"),
                Some(t) if !channels::valid_bot_token(t) => field("botToken", "value.invalid"),
                Some(_) => {}
            }
            match c.chat_id.as_deref() {
                None => field("chatId", "channel.required"),
                Some(chat) if !channels::valid_chat(chat) => {
                    field("chatId", "channel.chat_invalid")
                }
                Some(_) => {}
            }
        }
        Config::Discord(c) => {
            if let Some(u) = s.webhook_url {
                c.webhook_url = secret_of(u).map(|u| u.trim().to_owned());
            }
            match c.webhook_url.as_deref() {
                None => field("webhookUrl", "channel.required"),
                Some(u) if !channels::valid_url(u) => field("webhookUrl", "channel.url_invalid"),
                Some(_) => {}
            }
        }
        Config::Webhook(c) => {
            if let Some(u) = s.url {
                c.url = u.trim().to_owned();
            }
            if let Some(sec) = s.secret {
                c.secret = secret_of(sec);
            }
            if c.url.is_empty() {
                field("url", "channel.required");
            } else if !channels::valid_url(&c.url) {
                field("url", "channel.url_invalid");
            }
            if !plain(c.secret.as_ref()) {
                field("secret", "value.invalid");
            }
        }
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
    let Some(mut cfg) = Config::empty(&kind) else {
        return Err(ApiError::validation(
            "settings.kind",
            "channel.kind_unsupported",
        ));
    };
    apply(&mut cfg, req.settings, &mut err);
    let Some(name) = name.filter(|_| err.fields.is_empty()) else {
        return Err(err);
    };
    let actor = s.actor();
    let now = state.now_ms();
    let keys = state.keys().clone();
    let enabled = req.enabled;
    // Made with a placeholder, then sealed under its id.
    let placeholder = channels::seal(&keys, "channel/new", &Config::Ntfy(Default::default()));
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
            apply(&mut cfg, set, &mut err);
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
pub struct ChannelDeliveryView {
    pub id: String,
    pub notification_id: Option<String>,
    pub user_id: Option<String>,
    pub test: bool,
    /// `sent` or `failed`.
    pub status: String,
    /// Why it failed (technical English, never a secret).
    pub error: Option<String>,
    pub created_at: String,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct ChannelDeliveryList {
    pub items: Vec<ChannelDeliveryView>,
}

/// What was sent through a channel lately, newest first (administrators;
/// addition).
#[utoipa::path(get, path = "/api/v1/settings/notification-channels/{id}/deliveries", tag = "settings",
    params(("id" = String, Path)),
    responses((status = 200, body = ChannelDeliveryList), (status = 403, body = Problem), (status = 404, body = Problem)),
    security(("session" = [])))]
pub async fn list_deliveries(
    State(state): State<AppState>,
    _admin: Admin,
    ApiPath(id): ApiPath<String>,
) -> ApiResult<Json<ChannelDeliveryList>> {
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
    Ok(Json(ChannelDeliveryList {
        items: rows
            .into_iter()
            .map(|d| ChannelDeliveryView {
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

/// A channel and whether this user receives it (nobody does before turning
/// it on).
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct MyChannel {
    pub id: String,
    /// `ntfy`, `email`, `telegram`, `discord` or `webhook`.
    pub kind: String,
    pub name: String,
    /// The user's own address (ntfy topic, email address, Telegram chat);
    /// null when they use the shared one. Discord and webhooks have none.
    pub address: Option<String>,
    /// The shared address (ntfy's topic, Telegram's chat), if any.
    pub default_address: Option<String>,
    /// Whether the user may give an address of their own.
    pub takes_address: bool,
    pub enabled: bool,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct MyChannelList {
    pub items: Vec<MyChannel>,
}

fn my_view(c: &Channel, cfg: &Config, sub: Option<&Subscription>) -> MyChannel {
    MyChannel {
        id: c.id.to_string(),
        kind: c.kind.clone(),
        name: c.name.clone(),
        address: sub.and_then(|s| s.address.clone()),
        default_address: cfg.default_address().filter(|a| !a.is_empty()),
        takes_address: cfg.takes_addresses(),
        enabled: c.enabled && channels::address_for(cfg, sub).is_some(),
    }
}

async fn mine(
    state: &AppState,
    user: UserId,
) -> ApiResult<Vec<(Channel, Config, Option<Subscription>)>> {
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
    /// The user's own address (ntfy topic, email address, Telegram chat);
    /// null to use the shared one.
    #[serde(default, deserialize_with = "double_option")]
    #[schema(value_type = Option<String>)]
    pub address: Option<Option<String>>,
}

/// The code of an address that does not fit the channel's kind.
fn address_invalid(cfg: &Config) -> &'static str {
    match cfg {
        Config::Ntfy(_) => "channel.topic_invalid",
        Config::Email(_) => "channel.email_invalid",
        Config::Telegram(_) => "channel.chat_invalid",
        Config::Discord(_) | Config::Webhook(_) => "value.invalid",
    }
}

/// `409 channel.no_address`, worded for the kind.
fn no_address(cfg: &Config) -> ApiError {
    let e = ApiError::new(StatusCode::CONFLICT, "channel.no_address");
    match cfg {
        Config::Email(_) => e.with_message(Message::new(m::CHANNEL_NO_ADDRESS_EMAIL)),
        Config::Telegram(_) => e.with_message(Message::new(m::CHANNEL_NO_ADDRESS_CHAT)),
        _ => e,
    }
}

/// Receives a channel or not, and where.
#[utoipa::path(patch, path = "/api/v1/me/notification-channels/{id}", tag = "me",
    params(("id" = String, Path)), request_body = MyChannelChange,
    responses((status = 200, body = MyChannel), (status = 404, body = Problem),
              (status = 409, body = Problem, description = "`channel.no_address`: turning on a channel without an address of one's own and without a shared one"),
              (status = 422, body = Problem, description = "`address`: `channel.topic_invalid`, `channel.email_invalid`, `channel.chat_invalid`, or `value.invalid` for a kind that takes none")),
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
        Some(Some(a)) if !a.trim().is_empty() => {
            let a = a.trim().to_owned();
            if !cfg.valid_address(&a) {
                return Err(ApiError::validation("address", address_invalid(&cfg)));
            }
            Some(a)
        }
        Some(_) => None,
        None => sub.as_ref().and_then(|s| s.address.clone()),
    };
    // Left out: as it was, or on when an address of one's own is given.
    let gave_address = address.is_some() && address != sub.as_ref().and_then(|s| s.address.clone());
    let enabled = req
        .enabled
        .unwrap_or(sub.as_ref().is_some_and(|s| s.enabled) || gave_address);
    if enabled && address.is_none() && cfg.default_address().is_none() {
        return Err(no_address(&cfg));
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

/// Sends this user a test message through a channel (to their address,
/// or the shared one), and records it.
#[utoipa::path(post, path = "/api/v1/me/notification-channels/{id}/test", tag = "me",
    params(("id" = String, Path)),
    responses((status = 200, body = TestResult), (status = 404, body = Problem),
              (status = 409, body = Problem), (status = 502, body = Problem)),
    extensions(("x-while-impersonating" = json!("unavailable"))),
    security(("session" = []), ("csrf" = [])))]
pub async fn test_my_channel(
    State(state): State<AppState>,
    SignedIn(s): SignedIn,
    ApiPath(id): ApiPath<String>,
) -> ApiResult<Json<TestResult>> {
    let id = channel_id(&id)?;
    let Some((_, cfg, _)) = mine(&state, s.user.id)
        .await?
        .into_iter()
        .find(|(c, _, _)| c.id == id)
    else {
        return Err(ApiError::not_found());
    };
    match crate::notify::send_test(&state, id, s.user.id, false).await {
        Ok(()) => Ok(Json(TestResult { sent: true })),
        Err(e) if e == "no address" => Err(no_address(&cfg)),
        Err(e) if e == "no such channel" || e == "not_found" => Err(ApiError::not_found()),
        Err(e) => Err(ApiError::new(StatusCode::BAD_GATEWAY, "channel.send_failed").detail(e)),
    }
}

/// What an administrator's test did.
#[derive(Debug, Serialize, ToSchema)]
pub struct ChannelTest {
    pub ok: bool,
    #[schema(value_type = Option<Object>)]
    pub error: Option<serde_json::Value>,
}

/// Sends a test message through a channel now (to its shared address, or
/// the administrator's own; email without either goes to its sender
/// address), also one that is turned off, and records it as the last
/// delivery. A failure is `ok: false`; the reason goes to the log and the
/// deliveries.
#[utoipa::path(post, path = "/api/v1/settings/notification-channels/{id}/test", tag = "settings",
    params(("id" = String, Path)),
    responses((status = 200, body = ChannelTest), (status = 403, body = Problem),
              (status = 404, body = Problem)),
    extensions(("x-while-impersonating" = json!("unavailable"))),
    security(("session" = []), ("csrf" = [])))]
pub async fn test_channel(
    State(state): State<AppState>,
    Admin(s): Admin,
    ApiPath(id): ApiPath<String>,
) -> ApiResult<Json<ChannelTest>> {
    let id = channel_id(&id)?;
    match crate::notify::send_test(&state, id, s.user.id, true).await {
        Ok(()) => Ok(Json(ChannelTest {
            ok: true,
            error: None,
        })),
        Err(e) if e == "no such channel" || e == "not_found" => Err(ApiError::not_found()),
        Err(e) => {
            tracing::info!(channel = id.get(), error = %e, "a channel's test message failed");
            Ok(Json(ChannelTest {
                ok: false,
                error: Some(problem("channel.test_failed", m::CHANNEL_TEST_FAILED)),
            }))
        }
    }
}
