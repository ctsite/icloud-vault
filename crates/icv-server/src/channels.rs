//! External notification channels. ntfy for now: a message is an HTTP
//! `POST` of its text to `<server>/<topic>`, with the title in a header
//! and, when the server needs one, an access token.
//!
//! An administrator sets a channel up (server address, an optional
//! token, an optional topic everyone shares); each person chooses whether
//! to receive it and, if they like, their own topic. The settings are
//! sealed with the master key (the token is a secret); the API never
//! returns the token.

use std::sync::OnceLock;
use std::time::Duration;

use icv_catalog::{Channel, ChannelId};
use serde::{Deserialize, Serialize};
use zeroize::Zeroize;

use crate::error::ApiError;
use crate::secrets::KeyRing;

/// The kinds of channel the server can send through.
pub const KINDS: &[&str] = &["ntfy"];

/// A channel's settings, as sealed.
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

impl Drop for NtfyConfig {
    fn drop(&mut self) {
        if let Some(t) = self.token.as_mut() {
            t.zeroize();
        }
    }
}

impl std::fmt::Debug for NtfyConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("NtfyConfig")
            .field("server", &self.server)
            .field("topic", &self.topic)
            .field("token", &self.token.as_ref().map(|_| "<set>"))
            .finish()
    }
}

/// The context a channel's settings are sealed for.
pub fn context(id: ChannelId) -> String {
    format!("channel/{id}")
}

/// Opens a channel's settings.
pub fn open(keys: &KeyRing, c: &Channel) -> Result<NtfyConfig, ApiError> {
    let plain = keys
        .open(&context(c.id), &c.config, &c.key_id)
        .map_err(ApiError::internal)?;
    serde_json::from_slice(&plain).map_err(ApiError::internal)
}

/// Seals settings for a channel.
pub fn seal(keys: &KeyRing, ctx: &str, cfg: &NtfyConfig) -> (Vec<u8>, String) {
    let plain = zeroize::Zeroizing::new(serde_json::to_vec(cfg).unwrap_or_default());
    let s = keys.seal(ctx, &plain);
    (s.blob, s.key_id)
}

/// Checks an ntfy server address: `http(s)://host[:port][/path]`.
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

/// Checks a topic: 1 to 64 of `A-Z a-z 0-9 _ -`.
pub fn valid_topic(topic: &str) -> bool {
    (1..=64).contains(&topic.len())
        && topic
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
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
}

/// Sends a message to a topic. The error is technical English (for the
/// delivery record), never containing the token.
pub async fn send(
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
        Err(e) if e.is_timeout() => Err("the ntfy server did not answer in time".into()),
        Err(e) if e.is_connect() => Err("the ntfy server could not be reached".into()),
        Err(_) => Err("the message could not be sent".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_and_topics() {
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
        let c = NtfyConfig {
            server: "https://ntfy.sh".into(),
            topic: None,
            token: Some("tk_secret".into()),
        };
        assert!(!format!("{c:?}").contains("tk_secret"));
    }
}
