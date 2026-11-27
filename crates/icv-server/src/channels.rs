//! External notification channels: ntfy, email (SMTP), Telegram, Discord
//! and a generic webhook.
//!
//! An administrator sets a channel up; each person chooses whether to
//! receive it (nobody does before turning it on, administrators neither)
//! and, where the kind allows, at an address of their own (an ntfy topic,
//! an email address, a Telegram chat). ntfy and Telegram also have a shared
//! address for those who chose none of their own; Discord and the webhook
//! post to one place; email goes only to people who gave their address.
//! Notices about a person's own sign-in go only to their own addresses. The settings are sealed with the master
//! key (they hold secrets: tokens, passwords, the Discord address); the
//! API never returns a secret, only whether one is set.
//!
//! Errors are technical English for the delivery record. They never
//! contain a secret: not a token, not a password, and not the address of a
//! Discord webhook or of the Telegram API (both carry their secret).

use std::sync::{Arc, OnceLock};
use std::time::Duration;

use icv_catalog::{Channel, ChannelId, Subscription};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use zeroize::Zeroize;

use crate::error::ApiError;
use crate::secrets::KeyRing;

/// The kinds of channel the server can send through.
pub const KINDS: &[&str] = &["ntfy", "email", "telegram", "discord", "webhook"];

/// Telegram's Bot API.
pub const TELEGRAM_API: &str = "https://api.telegram.org";

fn zero(s: &mut Option<String>) {
    if let Some(t) = s.as_mut() {
        t.zeroize();
    }
}

fn set(s: &Option<String>) -> Option<&'static str> {
    s.as_ref().map(|_| "<set>")
}

/// ntfy: a message is an HTTP `POST` of its text to `<server>/<topic>`,
/// with the title in a header and, when the server needs one, an access
/// token.
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct NtfyConfig {
    /// `https://ntfy.sh`, or a server of one's own.
    pub server: String,
    /// The topic for those who chose none of their own.
    #[serde(default)]
    pub topic: Option<String>,
    /// An access token, for servers that need one.
    #[serde(default)]
    pub token: Option<String>,
}

/// Email through an SMTP server.
#[derive(Clone, Serialize, Deserialize)]
pub struct EmailConfig {
    pub host: String,
    pub port: u16,
    /// `starttls`, `tls` or `none`.
    pub security: String,
    #[serde(default)]
    pub username: Option<String>,
    #[serde(default)]
    pub password: Option<String>,
    /// The sender's address.
    pub from: String,
}

impl Default for EmailConfig {
    fn default() -> Self {
        Self {
            host: String::new(),
            port: 587,
            security: "starttls".into(),
            username: None,
            password: None,
            from: String::new(),
        }
    }
}

/// A Telegram bot: messages go to a chat through the Bot API.
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct TelegramConfig {
    #[serde(default)]
    pub bot_token: Option<String>,
    /// The chat for those who chose none of their own.
    #[serde(default)]
    pub chat_id: Option<String>,
}

/// A Discord webhook: its address is its secret.
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct DiscordConfig {
    #[serde(default)]
    pub webhook_url: Option<String>,
}

/// A generic webhook: JSON posted to an address, signed as integration
/// webhooks are when a secret is set.
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct WebhookConfig {
    pub url: String,
    #[serde(default)]
    pub secret: Option<String>,
}

macro_rules! secret_safe {
    ($t:ty, [$($secret:ident),*], [$($plain:ident),*]) => {
        impl Drop for $t {
            fn drop(&mut self) {
                $(zero(&mut self.$secret);)*
            }
        }
        impl std::fmt::Debug for $t {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.debug_struct(stringify!($t))
                    $(.field(stringify!($plain), &self.$plain))*
                    $(.field(stringify!($secret), &set(&self.$secret)))*
                    .finish()
            }
        }
    };
}

secret_safe!(NtfyConfig, [token], [server, topic]);
secret_safe!(
    EmailConfig,
    [password],
    [host, port, security, username, from]
);
secret_safe!(TelegramConfig, [bot_token], [chat_id]);
secret_safe!(DiscordConfig, [webhook_url], []);
secret_safe!(WebhookConfig, [secret], [url]);

/// A channel's settings, by kind.
#[derive(Debug, Clone)]
pub enum Config {
    Ntfy(NtfyConfig),
    Email(EmailConfig),
    Telegram(TelegramConfig),
    Discord(DiscordConfig),
    Webhook(WebhookConfig),
}

impl Config {
    /// Empty settings of a kind (`None` for a kind the server lacks).
    pub fn empty(kind: &str) -> Option<Self> {
        Some(match kind {
            "ntfy" => Self::Ntfy(NtfyConfig::default()),
            "email" => Self::Email(EmailConfig::default()),
            "telegram" => Self::Telegram(TelegramConfig::default()),
            "discord" => Self::Discord(DiscordConfig::default()),
            "webhook" => Self::Webhook(WebhookConfig::default()),
            _ => return None,
        })
    }

    pub fn kind(&self) -> &'static str {
        match self {
            Self::Ntfy(_) => "ntfy",
            Self::Email(_) => "email",
            Self::Telegram(_) => "telegram",
            Self::Discord(_) => "discord",
            Self::Webhook(_) => "webhook",
        }
    }

    /// The address of those who chose none of their own.
    pub fn default_address(&self) -> Option<String> {
        match self {
            Self::Ntfy(c) => c.topic.clone(),
            Self::Telegram(c) => c.chat_id.clone(),
            Self::Email(_) => None,
            // One place for everyone.
            Self::Discord(_) | Self::Webhook(_) => Some(String::new()),
        }
    }

    /// Whether people may give an address of their own.
    pub fn takes_addresses(&self) -> bool {
        matches!(self, Self::Ntfy(_) | Self::Email(_) | Self::Telegram(_))
    }

    /// Whether `a` is an address of this kind.
    pub fn valid_address(&self, a: &str) -> bool {
        match self {
            Self::Ntfy(_) => valid_topic(a),
            Self::Email(_) => crate::smtp::valid_address(a),
            Self::Telegram(_) => valid_chat(a),
            Self::Discord(_) | Self::Webhook(_) => false,
        }
    }

    fn to_json(&self) -> Vec<u8> {
        match self {
            Self::Ntfy(c) => serde_json::to_vec(c),
            Self::Email(c) => serde_json::to_vec(c),
            Self::Telegram(c) => serde_json::to_vec(c),
            Self::Discord(c) => serde_json::to_vec(c),
            Self::Webhook(c) => serde_json::to_vec(c),
        }
        .unwrap_or_default()
    }

    fn from_json(kind: &str, json: &[u8]) -> Result<Self, serde_json::Error> {
        Ok(match kind {
            "email" => Self::Email(serde_json::from_slice(json)?),
            "telegram" => Self::Telegram(serde_json::from_slice(json)?),
            "discord" => Self::Discord(serde_json::from_slice(json)?),
            "webhook" => Self::Webhook(serde_json::from_slice(json)?),
            // Channels made before the other kinds were ntfy.
            _ => Self::Ntfy(serde_json::from_slice(json)?),
        })
    }
}

/// The context a channel's settings are sealed for.
pub fn context(id: ChannelId) -> String {
    format!("channel/{id}")
}

/// Opens a channel's settings (of the kind the channel says).
pub fn open(keys: &KeyRing, c: &Channel) -> Result<Config, ApiError> {
    let plain = keys
        .open(&context(c.id), &c.config, &c.key_id)
        .map_err(ApiError::internal)?;
    Config::from_json(&c.kind, &plain).map_err(ApiError::internal)
}

/// Seals settings for a channel.
pub fn seal(keys: &KeyRing, ctx: &str, cfg: &Config) -> (Vec<u8>, String) {
    let plain = zeroize::Zeroizing::new(cfg.to_json());
    let s = keys.seal(ctx, &plain);
    (s.blob, s.key_id)
}

/// The address a person gets a channel at: their own, or the shared one,
/// once they turned the channel on. Nobody gets a channel before choosing
/// to (administrators neither). `None`: they do not get it.
pub fn address_for(cfg: &Config, sub: Option<&Subscription>) -> Option<String> {
    let s = sub.filter(|s| s.enabled)?;
    s.address.clone().or_else(|| cfg.default_address())
}

/// Where a person gets notices about their own sign-in: only an address
/// of their own (an ntfy topic, a Telegram chat, an email address) on a
/// channel they turned on; never a shared one, so never Discord or a
/// webhook.
pub fn own_address(cfg: &Config, sub: Option<&Subscription>) -> Option<String> {
    if !cfg.takes_addresses() {
        return None;
    }
    sub.filter(|s| s.enabled)?.address.clone()
}

/// Checks a server or webhook address: `http(s)://host[:port][/path]`
/// without credentials (and, for ntfy, without a query or a fragment).
pub fn valid_server(url: &str) -> bool {
    let Ok(u) = reqwest::Url::parse(url.trim()) else {
        return false;
    };
    matches!(u.scheme(), "http" | "https")
        && u.host_str().is_some_and(|h| !h.is_empty())
        && u.username().is_empty()
        && u.password().is_none()
        && u.query().is_none()
        && u.fragment().is_none()
}

/// Checks a webhook address (a query is allowed: some receivers take a
/// key there).
pub fn valid_url(url: &str) -> bool {
    crate::routes::integrations::valid_url(url.trim())
}

/// Checks a topic: 1 to 64 of `A-Z a-z 0-9 _ -`.
pub fn valid_topic(topic: &str) -> bool {
    (1..=64).contains(&topic.len())
        && topic
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

/// A Telegram chat: a number (groups are negative) or `@channelname`.
pub fn valid_chat(chat: &str) -> bool {
    let digits = chat.strip_prefix('-').unwrap_or(chat);
    (!digits.is_empty() && digits.len() <= 20 && digits.bytes().all(|b| b.is_ascii_digit()))
        || chat.strip_prefix('@').is_some_and(|n| {
            (5..=32).contains(&n.len()) && n.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
        })
}

/// A Telegram bot token: `<digits>:<letters, digits, - and _>`.
pub fn valid_bot_token(token: &str) -> bool {
    token.split_once(':').is_some_and(|(id, secret)| {
        !id.is_empty()
            && id.len() <= 20
            && id.bytes().all(|b| b.is_ascii_digit())
            && (20..=100).contains(&secret.len())
            && secret
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    })
}

/// The client for channels and webhooks: no redirects (an address that
/// moves is reported, not followed).
pub(crate) fn client() -> &'static reqwest::Client {
    static C: OnceLock<reqwest::Client> = OnceLock::new();
    C.get_or_init(|| {
        reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .user_agent(concat!("icloud-vault/", env!("CARGO_PKG_VERSION")))
            .build()
            .unwrap_or_default()
    })
}

/// One message.
pub struct Outgoing<'a> {
    pub title: &'a str,
    pub body: &'a str,
    /// ntfy's 1 (min) to 5 (max).
    pub priority: u8,
    pub tags: &'a str,
    /// A unique id: the generic webhook's `webhook-id`.
    pub id: &'a str,
    /// What the generic webhook posts (the notification, worded).
    pub data: Value,
}

/// How messages leave the server.
#[derive(Clone)]
pub struct SendContext {
    pub timeout: Duration,
    /// The instance's name, as the sender of email.
    pub instance: String,
    /// The Bot API's address (a stand-in in tests).
    pub telegram_api: String,
    pub smtp_tls: Result<Arc<rustls::ClientConfig>, String>,
}

/// TLS for mail servers with the system's roots, made once.
pub fn system_smtp_tls() -> Result<Arc<rustls::ClientConfig>, String> {
    static C: OnceLock<Result<Arc<rustls::ClientConfig>, String>> = OnceLock::new();
    C.get_or_init(crate::smtp::tls_config).clone()
}

/// Sends a message to `address` through a channel. The error is technical
/// English, never containing a secret.
pub async fn send(
    cx: &SendContext,
    cfg: &Config,
    address: &str,
    msg: &Outgoing<'_>,
) -> Result<(), String> {
    match cfg {
        Config::Ntfy(c) => send_ntfy(c, address, msg, cx.timeout).await,
        Config::Email(c) => send_email(cx, c, address, msg).await,
        Config::Telegram(c) => send_telegram(cx, c, address, msg).await,
        Config::Discord(c) => send_discord(c, msg, cx.timeout).await,
        Config::Webhook(c) => {
            let body = serde_json::to_vec(&msg.data).unwrap_or_default();
            let o = crate::webhooks::post_signed(
                &c.url,
                c.secret.as_deref().filter(|s| !s.is_empty()),
                msg.id,
                &body,
                cx.timeout,
            )
            .await;
            match (o.ok, o.status, o.error) {
                (true, _, _) => Ok(()),
                (false, Some(s), _) => Err(format!("the webhook answered HTTP {s}")),
                (false, None, Some(e)) => Err(format!("the webhook could not be reached ({e})")),
                (false, None, None) => Err("the message could not be sent".into()),
            }
        }
    }
}

fn http_failure(service: &str, e: &reqwest::Error) -> String {
    if e.is_timeout() {
        format!("{service} did not answer in time")
    } else if e.is_connect() {
        format!("{service} could not be reached")
    } else {
        "the message could not be sent".into()
    }
}

async fn send_ntfy(
    cfg: &NtfyConfig,
    topic: &str,
    msg: &Outgoing<'_>,
    timeout: Duration,
) -> Result<(), String> {
    if !valid_topic(topic) {
        return Err("the topic is not valid".into());
    }
    let url = format!("{}/{topic}", cfg.server.trim().trim_end_matches('/'));
    // Header values must be visible ASCII; ntfy reads RFC 2047 for others.
    let title = if msg.title.is_ascii() {
        msg.title.to_owned()
    } else {
        format!(
            "=?UTF-8?B?{}?=",
            base64::Engine::encode(&base64::engine::general_purpose::STANDARD, msg.title)
        )
    };
    let mut req = client()
        .post(&url)
        .timeout(timeout)
        .header("Title", title)
        .header("Priority", msg.priority.clamp(1, 5).to_string())
        .header("Tags", msg.tags)
        .header("Content-Type", "text/plain; charset=utf-8")
        .body(msg.body.to_owned());
    if let Some(t) = cfg.token.as_deref().filter(|t| !t.is_empty()) {
        req = req.bearer_auth(t);
    }
    match req.send().await {
        Ok(r) if r.status().is_success() => Ok(()),
        Ok(r) => Err(format!(
            "the ntfy server answered HTTP {}",
            r.status().as_u16()
        )),
        Err(e) => Err(http_failure("the ntfy server", &e)),
    }
}

async fn send_email(
    cx: &SendContext,
    cfg: &EmailConfig,
    to: &str,
    msg: &Outgoing<'_>,
) -> Result<(), String> {
    let tls = cx.smtp_tls.clone()?;
    let security = crate::smtp::Security::parse(&cfg.security)
        .ok_or_else(|| "the connection security is not valid".to_owned())?;
    crate::smtp::send(
        &crate::smtp::Server {
            host: &cfg.host,
            port: cfg.port,
            security,
            username: cfg.username.as_deref(),
            password: cfg.password.as_deref(),
            from: &cfg.from,
            timeout: cx.timeout,
            tls,
        },
        &crate::smtp::Mail {
            to,
            from_name: &cx.instance,
            subject: msg.title,
            body: msg.body,
        },
    )
    .await
}

async fn send_telegram(
    cx: &SendContext,
    cfg: &TelegramConfig,
    chat: &str,
    msg: &Outgoing<'_>,
) -> Result<(), String> {
    let token = cfg
        .bot_token
        .as_deref()
        .filter(|t| !t.is_empty())
        .ok_or_else(|| "no bot token is set".to_owned())?;
    if !valid_chat(chat) {
        return Err("the chat is not valid".into());
    }
    let text = if msg.body.is_empty() {
        msg.title.to_owned()
    } else {
        format!("{}\n\n{}", msg.title, msg.body)
    };
    // The address holds the token: it never goes into an error.
    let url = format!(
        "{}/bot{token}/sendMessage",
        cx.telegram_api.trim_end_matches('/')
    );
    let res = client()
        .post(&url)
        .timeout(cx.timeout)
        .json(&json!({ "chat_id": chat, "text": text, "disable_web_page_preview": true }))
        .send()
        .await;
    match res {
        Ok(r) if r.status().is_success() => Ok(()),
        Ok(r) => Err(format!(
            "the Telegram API answered HTTP {}",
            r.status().as_u16()
        )),
        Err(e) => Err(http_failure("the Telegram API", &e)),
    }
}

/// Text with Discord's markdown characters escaped.
fn discord_escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        if "\\*_~`|>#-[]()".contains(c) {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

async fn send_discord(
    cfg: &DiscordConfig,
    msg: &Outgoing<'_>,
    timeout: Duration,
) -> Result<(), String> {
    let url = cfg
        .webhook_url
        .as_deref()
        .filter(|u| !u.is_empty())
        .ok_or_else(|| "no Discord webhook address is set".to_owned())?;
    let mut content = format!("**{}**", discord_escape(msg.title));
    if !msg.body.is_empty() {
        content.push('\n');
        content.push_str(&discord_escape(msg.body));
    }
    let content: String = content.chars().take(2000).collect();
    let res = client()
        .post(url)
        .timeout(timeout)
        // Nobody is pinged by what a message says.
        .json(&json!({ "content": content, "allowed_mentions": { "parse": [] } }))
        .send()
        .await;
    match res {
        Ok(r) if r.status().is_success() => Ok(()),
        Ok(r) => Err(format!("Discord answered HTTP {}", r.status().as_u16())),
        Err(e) => Err(http_failure("Discord", &e)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_topics_chats_and_tokens() {
        assert!(valid_server("https://ntfy.sh"));
        assert!(valid_server("http://192.168.1.5:8080/ntfy"));
        for bad in [
            "ftp://x",
            "https://",
            "https://u:p@ntfy.sh",
            "ntfy.sh",
            "https://x/?a=1",
        ] {
            assert!(!valid_server(bad), "{bad}");
        }
        assert!(valid_topic("family-photos_1"));
        for bad in ["", "a/b", "a b", &"x".repeat(65)] {
            assert!(!valid_topic(bad), "{bad:?}");
        }
        assert!(
            valid_chat("123456789") && valid_chat("-1001234567890") && valid_chat("@family_photos")
        );
        assert!(!valid_chat("") && !valid_chat("-") && !valid_chat("@abc") && !valid_chat("12a"));
        assert!(valid_bot_token("123456:ABC-DEF1234ghIkl-zyx57W2v1u123ew11"));
        assert!(
            !valid_bot_token("123456") && !valid_bot_token(":abc") && !valid_bot_token("1:short")
        );
    }

    #[test]
    fn secrets_stay_out_of_debug_output() {
        let c = Config::Ntfy(NtfyConfig {
            server: "https://ntfy.sh".into(),
            topic: None,
            token: Some("tk_secret".into()),
        });
        assert!(!format!("{c:?}").contains("tk_secret"));
        let mut email = EmailConfig::default();
        email.password = Some("pw_secret".into());
        let e = Config::Email(email);
        assert!(!format!("{e:?}").contains("pw_secret"));
        let d = Config::Discord(DiscordConfig {
            webhook_url: Some("https://discord.com/api/webhooks/1/secret".into()),
        });
        assert!(!format!("{d:?}").contains("secret"));
    }

    #[test]
    fn stored_ntfy_settings_still_open() {
        // As sealed before the other kinds: no kind inside.
        let old = br#"{"server":"https://ntfy.sh","topic":"t","token":null}"#;
        let c = Config::from_json("ntfy", old).unwrap();
        assert_eq!(c.kind(), "ntfy");
        assert_eq!(c.default_address().as_deref(), Some("t"));
        let round = Config::from_json("email", &Config::empty("email").unwrap().to_json()).unwrap();
        assert_eq!(round.kind(), "email");
        assert!(Config::empty("pigeon").is_none());
    }

    #[test]
    fn who_gets_what_where() {
        let sub = |enabled, address: Option<&str>| Subscription {
            channel: ChannelId::new(1),
            user: icv_catalog::UserId::new(1),
            enabled,
            address: address.map(str::to_owned),
        };
        let email = Config::empty("email").unwrap();
        assert_eq!(address_for(&email, None), None);
        assert_eq!(address_for(&email, Some(&sub(true, None))), None);
        assert_eq!(
            address_for(&email, Some(&sub(true, Some("ann@example.com")))).as_deref(),
            Some("ann@example.com")
        );
        assert_eq!(
            own_address(&email, Some(&sub(true, Some("ann@example.com")))).as_deref(),
            Some("ann@example.com")
        );
        // Nobody gets a shared place before turning it on.
        let discord = Config::empty("discord").unwrap();
        assert_eq!(address_for(&discord, None), None);
        assert_eq!(address_for(&discord, Some(&sub(false, None))), None);
        assert_eq!(
            address_for(&discord, Some(&sub(true, None))).as_deref(),
            Some("")
        );
        assert_eq!(own_address(&discord, Some(&sub(true, None))), None);
        let ntfy = Config::Ntfy(NtfyConfig {
            server: "https://ntfy.sh".into(),
            topic: Some("family".into()),
            token: None,
        });
        assert_eq!(address_for(&ntfy, None), None);
        assert_eq!(
            address_for(&ntfy, Some(&sub(true, None))).as_deref(),
            Some("family")
        );
        assert_eq!(own_address(&ntfy, Some(&sub(true, None))), None);
        assert_eq!(
            own_address(&ntfy, Some(&sub(true, Some("ann-phone")))).as_deref(),
            Some("ann-phone")
        );
        assert_eq!(
            own_address(&ntfy, Some(&sub(false, Some("ann-phone")))),
            None
        );
        assert!(!discord.takes_addresses() && email.takes_addresses());
        assert_eq!(discord_escape("a*b_c"), "a\\*b\\_c");
    }
}
