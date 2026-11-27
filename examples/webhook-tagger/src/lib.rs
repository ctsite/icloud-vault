//! An example analysis service for Vault for iCloud.
//!
//! It shows the whole round trip a third party makes, in the smallest
//! form that still does it properly:
//!
//! 1. Vault for iCloud sends a webhook when a photo has been backed up
//!    (`asset.added`). The request is signed (Standard Webhooks): the
//!    service checks the signature and the timestamp before it believes
//!    anything in the body, and drops an event it has already handled
//!    (deliveries are "at least once": a retry repeats the same event id).
//! 2. It reads the item with its API token (`catalog:read`) from the
//!    address the event gives.
//! 3. It works out a few labels and writes them back as an annotation in
//!    its token's namespace (`annotations:write`). Vault for iCloud puts
//!    their text into its search index, so the album site finds the photo
//!    by them, and shows them in the photo's info.
//!
//! The "analysis" here only looks at what Vault for iCloud already knows
//! (the kind of item, its shape, its capture time, its flags); a real
//! service would download the photo (`files:read`) and run a model on it.
//!
//! In Vault for iCloud, under Administration › Integrations:
//!
//! * make an API token with `catalog:read` and `annotations:write`, a
//!   namespace (for example `example-tagger`) and the iCloud accounts to
//!   label;
//! * add a webhook to this service's `/webhook` for `asset.added` on the
//!   same accounts, and keep its signing secret (`whsec_…`).
//!
//! Then run the service (see `main.rs` for the environment variables).

use std::collections::{HashSet, VecDeque};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::Router;
use axum::body::Bytes;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::routing::post;
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use hmac::{Hmac, Mac};
use serde_json::{Value, json};
use sha2::Sha256;

/// How far a request's timestamp may be from this machine's clock.
pub const TOLERANCE: Duration = Duration::from_secs(5 * 60);
/// Event ids remembered to drop repeats.
const REMEMBERED: usize = 10_000;

/// What the service needs to know.
#[derive(Clone)]
pub struct Config {
    /// Where Vault for iCloud is, for example `http://nas.local:8484`.
    pub vault_url: String,
    /// The API token (`icv_…`).
    pub token: String,
    /// The webhook's signing secret (`whsec_…`).
    pub secret: String,
    /// The token's namespace.
    pub namespace: String,
}

/// Why a request was not believed.
#[derive(Debug, PartialEq, Eq)]
pub enum Refused {
    /// A `webhook-*` header is missing.
    Unsigned,
    /// The timestamp is too far from now (an old request played again).
    Stale,
    /// No signature matches.
    BadSignature,
}

/// Checks a request signed the Standard Webhooks way: `webhook-signature`
/// holds one or more `v1,<base64>` values, each the HMAC-SHA256 of
/// `<webhook-id>.<webhook-timestamp>.<body>` with the key that the base64
/// after `whsec_` stands for. `now` is the time in Unix seconds.
pub fn verify(secret: &str, headers: &HeaderMap, body: &[u8], now: u64) -> Result<(), Refused> {
    let header = |name: &str| headers.get(name).and_then(|v| v.to_str().ok());
    let (Some(id), Some(ts), Some(signatures)) = (
        header("webhook-id"),
        header("webhook-timestamp"),
        header("webhook-signature"),
    ) else {
        return Err(Refused::Unsigned);
    };
    let ts: u64 = ts.parse().map_err(|_| Refused::Stale)?;
    if now.abs_diff(ts) > TOLERANCE.as_secs() {
        return Err(Refused::Stale);
    }
    let key = secret
        .strip_prefix("whsec_")
        .and_then(|b64| STANDARD.decode(b64).ok())
        .unwrap_or_else(|| secret.as_bytes().to_vec());
    for sig in signatures.split(' ') {
        let Some(given) = sig
            .strip_prefix("v1,")
            .and_then(|b| STANDARD.decode(b).ok())
        else {
            continue;
        };
        let mut mac = Hmac::<Sha256>::new_from_slice(&key).expect("HMAC takes keys of any length");
        mac.update(id.as_bytes());
        mac.update(b".");
        mac.update(ts.to_string().as_bytes());
        mac.update(b".");
        mac.update(body);
        // Compared in constant time.
        if mac.verify_slice(&given).is_ok() {
            return Ok(());
        }
    }
    Err(Refused::BadSignature)
}

/// Labels for an item, from its detail (`GET /api/v1/assets/{id}`).
pub fn labels_for(detail: &Value) -> Vec<String> {
    let s = &detail["summary"];
    let mut labels = Vec::new();
    if let Some(kind) = s["kind"].as_str() {
        labels.push(kind.to_owned());
    }
    let (w, h) = (
        s["width"].as_i64().unwrap_or(0),
        s["height"].as_i64().unwrap_or(0),
    );
    if w > 0 && h > 0 {
        labels.push(
            match w.cmp(&h) {
                std::cmp::Ordering::Greater => "landscape",
                std::cmp::Ordering::Less => "upright",
                std::cmp::Ordering::Equal => "square",
            }
            .to_owned(),
        );
    }
    // `YYYY-MM-DDTHH:mm:ss`, the local capture time.
    if let Some(t) = s["localTime"].as_str() {
        if let Some(year) = t.get(..4) {
            labels.push(year.to_owned());
        }
        if let Some(hour) = t.get(11..13).and_then(|h| h.parse::<u32>().ok()) {
            labels.push(
                match hour {
                    5..=11 => "morning",
                    12..=16 => "afternoon",
                    17..=20 => "evening",
                    _ => "night",
                }
                .to_owned(),
            );
        }
    }
    if let Some(flags) = s["flags"].as_array() {
        labels.extend(flags.iter().filter_map(Value::as_str).map(str::to_owned));
    }
    if s["favorite"].as_bool() == Some(true) {
        labels.push("favourite".into());
    }
    if let Some(model) = detail["exif"]["cameraModel"].as_str() {
        labels.push(model.to_owned());
    }
    labels
}

/// The service's state: its settings, an HTTP client, the events seen.
pub struct Tagger {
    config: Config,
    http: reqwest::Client,
    seen: Mutex<(HashSet<String>, VecDeque<String>)>,
}

impl Tagger {
    pub fn new(config: Config) -> Arc<Self> {
        Arc::new(Self {
            config,
            http: reqwest::Client::builder()
                .timeout(Duration::from_secs(30))
                .build()
                .expect("an HTTP client"),
            seen: Mutex::new(Default::default()),
        })
    }

    /// Remembers an event id; false when it was handled already.
    fn first_time(&self, id: &str) -> bool {
        let mut seen = self.seen.lock().unwrap_or_else(|e| e.into_inner());
        if seen.0.contains(id) {
            return false;
        }
        seen.0.insert(id.to_owned());
        seen.1.push_back(id.to_owned());
        if seen.1.len() > REMEMBERED
            && let Some(old) = seen.1.pop_front()
        {
            seen.0.remove(&old);
        }
        true
    }

    /// Forgets an event id, so its retry is handled.
    fn forget(&self, id: &str) {
        let mut seen = self.seen.lock().unwrap_or_else(|e| e.into_inner());
        seen.0.remove(id);
    }

    fn url(&self, path: &str) -> String {
        format!("{}{path}", self.config.vault_url.trim_end_matches('/'))
    }

    /// Labels one item and writes the labels back.
    async fn tag(&self, asset_url: &str) -> Result<(), String> {
        let detail: Value = self
            .http
            .get(self.url(asset_url))
            .bearer_auth(&self.config.token)
            .send()
            .await
            .and_then(reqwest::Response::error_for_status)
            .map_err(|e| format!("reading the item: {}", e.without_url()))?
            .json()
            .await
            .map_err(|e| format!("reading the item: {}", e.without_url()))?;
        let labels = labels_for(&detail);
        let body = json!({
            "labels": labels,
            "model": { "name": "icv-example-tagger", "version": env!("CARGO_PKG_VERSION") },
        });
        self.http
            .put(self.url(&format!(
                "{asset_url}/annotations/{}",
                self.config.namespace
            )))
            .bearer_auth(&self.config.token)
            .json(&body)
            .send()
            .await
            .and_then(reqwest::Response::error_for_status)
            .map_err(|e| format!("writing the labels: {}", e.without_url()))?;
        Ok(())
    }

    /// Handles one webhook request; the answer's status tells Vault for
    /// iCloud whether to try again (anything but 2xx is tried later).
    pub async fn handle(&self, headers: &HeaderMap, body: &[u8]) -> StatusCode {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        if let Err(why) = verify(&self.config.secret, headers, body, now) {
            eprintln!("refused a request: {why:?}");
            return StatusCode::UNAUTHORIZED;
        }
        let Ok(event) = serde_json::from_slice::<Value>(body) else {
            return StatusCode::BAD_REQUEST;
        };
        let id = event["id"].as_str().unwrap_or_default().to_owned();
        if !self.first_time(&id) {
            // A repeat of an event already handled.
            return StatusCode::OK;
        }
        match event["type"].as_str() {
            Some("asset.added") => {
                let Some(url) = event["data"]["asset"]["url"].as_str() else {
                    return StatusCode::OK;
                };
                match self.tag(url).await {
                    Ok(()) => StatusCode::OK,
                    Err(e) => {
                        eprintln!("event {id}: {e}");
                        self.forget(&id);
                        // Vault for iCloud tries again later.
                        StatusCode::SERVICE_UNAVAILABLE
                    }
                }
            }
            // `webhook.test` and everything else: nothing to do.
            _ => StatusCode::OK,
        }
    }
}

async fn webhook(State(t): State<Arc<Tagger>>, headers: HeaderMap, body: Bytes) -> StatusCode {
    t.handle(&headers, &body).await
}

/// The service's routes: `POST /webhook`.
pub fn router(tagger: Arc<Tagger>) -> Router {
    Router::new()
        .route("/webhook", post(webhook))
        .with_state(tagger)
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::http::HeaderValue;

    fn headers(id: &str, ts: u64, sig: &str) -> HeaderMap {
        let mut h = HeaderMap::new();
        h.insert("webhook-id", HeaderValue::from_str(id).unwrap());
        h.insert(
            "webhook-timestamp",
            HeaderValue::from_str(&ts.to_string()).unwrap(),
        );
        h.insert("webhook-signature", HeaderValue::from_str(sig).unwrap());
        h
    }

    /// The example of the Standard Webhooks specification.
    #[test]
    fn signatures_are_checked() {
        let secret = "whsec_MfKQ9r8GKYqrTwjUPD8ILPZIo2LaLaSw";
        let body = br#"{"test": 2432232314}"#;
        let ts = 1_614_265_330;
        let good = "v1,g0hM9SsE+OTPJTGt/tmIKtSyZlE3uFJELVlNIOLJ1OE=";
        let h = headers("msg_p5jXN8AQM9LWM0D4loKWxJek", ts, good);
        assert_eq!(verify(secret, &h, body, ts + 10), Ok(()));
        // Another signature first, as during a change of secret.
        let both = headers(
            "msg_p5jXN8AQM9LWM0D4loKWxJek",
            ts,
            &format!("v1,AAAA {good}"),
        );
        assert_eq!(verify(secret, &both, body, ts), Ok(()));
        assert_eq!(verify(secret, &h, b"{}", ts), Err(Refused::BadSignature));
        assert_eq!(
            verify("whsec_AAAA", &h, body, ts),
            Err(Refused::BadSignature)
        );
        assert_eq!(verify(secret, &h, body, ts + 3600), Err(Refused::Stale));
        assert_eq!(
            verify(secret, &HeaderMap::new(), body, ts),
            Err(Refused::Unsigned)
        );
    }

    #[test]
    fn labels() {
        let d = json!({"summary": {"kind": "photo", "width": 4032, "height": 3024,
            "localTime": "2024-06-01T18:30:00", "flags": ["live"], "favorite": true},
            "exif": {"cameraModel": "iPhone 15 Pro"}});
        assert_eq!(
            labels_for(&d),
            [
                "photo",
                "landscape",
                "2024",
                "evening",
                "live",
                "favourite",
                "iPhone 15 Pro"
            ]
        );
    }
}
