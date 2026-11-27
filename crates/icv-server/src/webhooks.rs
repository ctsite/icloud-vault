//! Webhooks on their way: the public form of events, signing, and the
//! worker that delivers them.
//!
//! Events are written by the catalog in the same transaction as the change
//! they report (the outbox). The worker hands each new event to the
//! webhooks that want it, claims the deliveries that are due, sends them,
//! and records how each try went; a failure is tried again later with a
//! growing wait until the retry policy gives up. A delivery whose account
//! the webhook may no longer receive, or whose photo was hidden, is
//! withheld (the catalog checks again when it is claimed).
//!
//! # Signatures
//!
//! Requests follow the Standard Webhooks convention: `webhook-id` is the
//! event's unique id (the same on every try, so receivers drop
//! duplicates), `webhook-timestamp` the time of this try in Unix seconds,
//! and `webhook-signature` is `v1,` and the base64 of
//! HMAC-SHA256(key, `<id>.<timestamp>.<body>`), where the key is the
//! base64 after `whsec_` in the webhook's secret. Receivers refuse a
//! timestamp more than five minutes away from their clock, which stops a
//! recorded request from being replayed later.

use std::time::{Duration, Instant};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use hmac::{Hmac, Mac};
use icv_catalog::{DeliveryResult, DeliveryTask, Event, IntegrationId, MediaFlags};
use serde_json::{Map, Value, json};
use sha2::Sha256;
use zeroize::Zeroizing;

use crate::secrets::KeyRing;
use crate::state::AppState;
use crate::util::rfc3339;

/// The prefix of signing secrets.
pub const SECRET_PREFIX: &str = "whsec_";
/// Deliveries claimed at a time.
const CLAIM: usize = 16;
/// How long a claimed delivery is the worker's before another may take it
/// (a stopped program's claims run out by themselves).
const LEASE_MS: i64 = 120_000;
/// Events handed to each webhook at a time.
const FAN_OUT: usize = 500;
/// Most of an answer kept in the delivery log.
const EXCERPT: usize = 1000;

/// A new signing secret: `whsec_` and the base64 of 32 random bytes.
pub fn new_secret() -> Zeroizing<String> {
    Zeroizing::new(format!(
        "{SECRET_PREFIX}{}",
        STANDARD.encode(crate::util::random_bytes::<32>())
    ))
}

/// The key of a secret: the bytes the base64 after `whsec_` stands for
/// (or the text itself, for a secret someone chose without the prefix).
fn key_of(secret: &str) -> Zeroizing<Vec<u8>> {
    Zeroizing::new(match secret.strip_prefix(SECRET_PREFIX) {
        Some(b64) => STANDARD
            .decode(b64)
            .unwrap_or_else(|_| secret.as_bytes().to_vec()),
        None => secret.as_bytes().to_vec(),
    })
}

/// The `webhook-signature` value of a request.
pub fn sign(secret: &str, id: &str, timestamp: i64, body: &[u8]) -> String {
    let key = key_of(secret);
    let mut mac = Hmac::<Sha256>::new_from_slice(&key).expect("HMAC takes keys of any length");
    mac.update(id.as_bytes());
    mac.update(b".");
    mac.update(timestamp.to_string().as_bytes());
    mac.update(b".");
    mac.update(body);
    format!("v1,{}", STANDARD.encode(mac.finalize().into_bytes()))
}

/// The context a webhook's secret is sealed for.
pub fn context(id: IntegrationId) -> String {
    format!("integration/{id}")
}

/// Opens a webhook's secret.
pub fn open_secret(
    keys: &KeyRing,
    id: IntegrationId,
    sealed: &[u8],
    key_id: &str,
) -> Option<Zeroizing<String>> {
    let plain = keys.open(&context(id), sealed, key_id).ok()?;
    String::from_utf8(plain.to_vec()).ok().map(Zeroizing::new)
}

// ---------------------------------------------------------------------------
// The public form of events

fn id_text(v: &Value) -> Value {
    match v {
        Value::Number(n) => Value::String(n.to_string()),
        Value::String(s) => Value::String(s.clone()),
        _ => Value::Null,
    }
}

fn camel(key: &str) -> String {
    let mut out = String::with_capacity(key.len());
    let mut up = false;
    for c in key.chars() {
        if c == '_' {
            up = true;
        } else if up {
            out.extend(c.to_uppercase());
            up = false;
        } else {
            out.push(c);
        }
    }
    out
}

/// Object keys in camelCase, all the way down.
fn camel_case(v: &Value) -> Value {
    match v {
        Value::Object(m) => Value::Object(
            m.iter()
                .map(|(k, v)| (camel(k), camel_case(v)))
                .collect::<Map<_, _>>(),
        ),
        Value::Array(a) => Value::Array(a.iter().map(camel_case).collect()),
        other => other.clone(),
    }
}

fn flag_names(bits: i64) -> Vec<&'static str> {
    crate::routes::library::FLAG_NAMES
        .iter()
        .filter(|(f, _)| MediaFlags(bits).contains(*f))
        .map(|(_, n)| *n)
        .collect()
}

/// An item as events describe it, from the catalog's summary.
fn asset_data(p: &Value) -> Value {
    let id = id_text(&p["asset"]);
    let url = id.as_str().map(|id| format!("/api/v1/assets/{id}"));
    let files: Vec<Value> = p["files"]
        .as_array()
        .map(|a| {
            a.iter()
                .map(|f| {
                    json!({
                        "kind": f["kind"],
                        "path": f["path"],
                        "size": f["size"],
                        "sha256": f["sha256"],
                        "state": f["state"],
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    json!({
        "id": id,
        "accountId": id_text(&p["account"]),
        "libraryId": id_text(&p["library"]),
        "recordName": p["record_name"],
        "kind": p["media_kind"],
        "flags": flag_names(p["flags"].as_i64().unwrap_or(0)),
        "takenAt": p["taken_at"].as_i64().map(rfc3339),
        "tzOffset": p["tz_offset"],
        "localDate": p["local_date"],
        "favorite": p["favorite"],
        "title": p["title"],
        "filename": p["filename"],
        "icloudState": p["icloud_state"],
        "area": p["area"],
        "files": files,
        "url": url,
        "originalUrl": url.as_ref().map(|u| format!("{u}/original")),
    })
}

/// A file or folder as events describe it, from the catalog's payload.
fn file_data(p: &Value) -> Value {
    let id = id_text(&p["item"]);
    let url = id.as_str().map(|id| format!("/api/v1/files/items/{id}"));
    let is_file = p["kind"].as_str() == Some("file");
    json!({
        "id": id,
        "accountId": id_text(&p["account"]),
        "kind": p["kind"],
        "name": p["name"],
        "path": p["path"],
        "size": p["size"],
        "modifiedAt": p["modified_ms"].as_i64().map(rfc3339),
        "sha256": p["sha256"],
        "icloudState": p["icloud_state"],
        "url": url,
        "contentUrl": url.as_ref().filter(|_| is_file).map(|u| format!("{u}/content")),
    })
}

fn without_files(v: &Value) -> Value {
    let mut v = v.clone();
    if let Value::Object(m) = &mut v {
        m.remove("files");
    }
    v
}

/// What an event says, by kind.
fn data_of(e: &Event) -> Value {
    let p = &e.payload;
    if icv_catalog::is_file_kind(&e.kind) {
        let mut d = json!({ "file": file_data(&p["file"]) });
        for (from, to) in [
            ("previous_path", "previousPath"),
            ("previous_sha256", "previousSha256"),
            ("reason", "reason"),
        ] {
            if let Some(v) = p.get(from) {
                d[to] = v.clone();
            }
        }
        return d;
    }
    match e.kind.as_str() {
        k if icv_catalog::ASSET_KINDS.contains(&k) && k != icv_catalog::ANNOTATION_CHANGED => {
            let mut d = json!({ "asset": asset_data(p) });
            if let Some(r) = p.get("reason") {
                d["reason"] = r.clone();
            }
            d
        }
        icv_catalog::ANNOTATION_CHANGED => {
            let asset = id_text(&p["asset"]);
            json!({
                "assetId": asset,
                "namespace": p["namespace"],
                "deleted": p["deleted"],
                "url": asset.as_str().map(|id| format!("/api/v1/assets/{id}/annotations/{}",
                    p["namespace"].as_str().unwrap_or_default())),
            })
        }
        icv_catalog::SYNC_COMPLETED | icv_catalog::SYNC_FAILED => json!({
            "runId": id_text(&p["run"]),
            "status": p["status"],
            // The files' part stays out: a webhook's reach to files is
            // decided per `file.*` event.
            "counts": camel_case(&without_files(&p["counts"])),
            "error": p["error"],
            "addedAssets": p["added_assets"]
                .as_array()
                .map(|a| a.iter().map(id_text).collect::<Vec<_>>())
                .unwrap_or_default(),
        }),
        icv_catalog::ACCOUNT_NEEDS_REAUTH => json!({ "code": p["code"] }),
        icv_catalog::WEBHOOK_TEST => json!({
            "webhookId": id_text(&p["integration"]),
            "message": "This is a test event from Vault for iCloud.",
        }),
        _ => {
            let mut v = camel_case(p);
            if let Value::Object(m) = &mut v {
                m.remove("account");
                m.remove("hidden");
            }
            v
        }
    }
}

/// The public form of an event: the same in webhook requests and pulls.
pub fn envelope(e: &Event) -> Value {
    json!({
        "id": e.uid,
        "type": e.kind,
        "createdAt": rfc3339(e.created_at),
        "cursor": e.id.to_string(),
        "accountId": e.account.map(|a| a.to_string()),
        "data": data_of(e),
    })
}

// ---------------------------------------------------------------------------
// Sending

/// How a signed request went.
#[derive(Debug, Default)]
pub struct Outcome {
    pub ok: bool,
    pub status: Option<u16>,
    /// No answer: `timeout`, `connect`, `tls`, or `request`. Never the
    /// address (which can hold a secret) or the answer.
    pub error: Option<&'static str>,
    pub excerpt: Option<String>,
    pub duration_ms: i64,
}

fn tls_failure(e: &reqwest::Error) -> bool {
    let mut source = std::error::Error::source(e);
    while let Some(s) = source {
        if s.downcast_ref::<rustls::Error>().is_some() {
            return true;
        }
        source = s.source();
    }
    false
}

/// Posts a JSON body to `url`, signed with `secret` when there is one.
pub async fn post_signed(
    url: &str,
    secret: Option<&str>,
    id: &str,
    body: &[u8],
    timeout: Duration,
) -> Outcome {
    let started = Instant::now();
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(0));
    let mut req = crate::channels::client()
        .post(url)
        .timeout(timeout)
        .header("content-type", "application/json")
        .header("webhook-id", id)
        .header("webhook-timestamp", now.to_string())
        .body(body.to_vec());
    if let Some(s) = secret {
        req = req.header("webhook-signature", sign(s, id, now, body));
    }
    let res = req.send().await;
    let mut out = Outcome::default();
    match res {
        Ok(mut r) => {
            out.status = Some(r.status().as_u16());
            out.ok = r.status().is_success();
            let mut kept = Vec::new();
            while kept.len() < EXCERPT {
                match tokio::time::timeout(timeout, r.chunk()).await {
                    Ok(Ok(Some(chunk))) => kept.extend_from_slice(&chunk),
                    _ => break,
                }
            }
            kept.truncate(EXCERPT);
            let text = String::from_utf8_lossy(&kept).into_owned();
            out.excerpt = (!text.is_empty()).then_some(text);
        }
        Err(e) if e.is_timeout() => out.error = Some("timeout"),
        Err(e) if tls_failure(&e) => out.error = Some("tls"),
        Err(e) if e.is_connect() => out.error = Some("connect"),
        Err(_) => out.error = Some("request"),
    }
    out.duration_ms = i64::try_from(started.elapsed().as_millis()).unwrap_or(i64::MAX);
    out
}

/// Sends one delivery and records how it went.
async fn deliver(state: &AppState, task: DeliveryTask) {
    let secret = open_secret(
        state.keys(),
        task.integration,
        &task.sealed_secret,
        &task.key_id,
    );
    let body = serde_json::to_vec(&envelope(&task.event)).unwrap_or_default();
    let outcome = match &secret {
        Some(s) => {
            post_signed(
                &task.url,
                Some(s.as_str()),
                &task.event.uid,
                &body,
                state.options().webhook_timeout,
            )
            .await
        }
        None => Outcome {
            error: Some("the signing secret cannot be opened"),
            ..Outcome::default()
        },
    };
    if !outcome.ok {
        tracing::info!(
            webhook = task.integration.get(),
            delivery = task.delivery.get(),
            attempt = task.attempt,
            status = outcome.status,
            error = outcome.error,
            "a webhook delivery failed"
        );
    }
    let retry = state.options().webhook_retry;
    let now = state.now_ms();
    let id = task.delivery;
    let _ = state
        .db(move |c| {
            c.writer()?.finish_delivery(
                id,
                &DeliveryResult {
                    success: outcome.ok,
                    status: outcome.status.map(i64::from),
                    error: outcome.error,
                    response_excerpt: outcome.excerpt.as_deref(),
                    duration_ms: Some(outcome.duration_ms),
                },
                &retry,
                now,
            )
        })
        .await;
}

/// One round: new events to deliveries, then the deliveries that are due.
/// Returns how many were sent.
pub(crate) async fn round(state: &AppState) -> usize {
    // Without webhooks there is nothing to write (and no reason to take
    // the catalog's writer every few seconds).
    let any = state
        .db(|c| Ok(!c.reader()?.integrations()?.is_empty()))
        .await
        .unwrap_or(true);
    if !any {
        return 0;
    }
    let now = state.now_ms();
    let claimed = state
        .db(move |c| {
            let mut w = c.writer()?;
            w.fan_out_deliveries(FAN_OUT, now)?;
            w.claim_deliveries(CLAIM, LEASE_MS, now)
        })
        .await;
    let tasks = match claimed {
        Ok(t) => t,
        Err(e) => {
            tracing::warn!(error = %e.code, "cannot read the webhook queue");
            return 0;
        }
    };
    let n = tasks.len();
    let sends: Vec<_> = tasks
        .into_iter()
        .map(|t| {
            let state = state.clone();
            tokio::spawn(async move { deliver(&state, t).await })
        })
        .collect();
    for s in sends {
        let _ = s.await;
    }
    n
}

/// Delivers webhooks until shutdown; prunes old events once an hour.
pub(crate) async fn delivery_loop(state: AppState) {
    let stop = state.inner.stop.clone();
    let mut last_prune = 0i64;
    loop {
        let sent = round(&state).await;
        let now = state.now_ms();
        if now - last_prune > 3_600_000 {
            last_prune = now;
            let keep =
                i64::try_from(state.options().event_retention.as_millis()).unwrap_or(i64::MAX);
            let before = now.saturating_sub(keep);
            let _ = state.db(move |c| c.writer()?.prune_events(before)).await;
        }
        if sent >= CLAIM {
            // More may be due right away.
            continue;
        }
        tokio::select! {
            () = tokio::time::sleep(state.options().webhook_interval) => {}
            () = state.inner.webhook_wake.notified() => {}
            () = stop.cancelled() => return,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The example of the Standard Webhooks specification.
    #[test]
    fn signatures_follow_standard_webhooks() {
        let secret = "whsec_MfKQ9r8GKYqrTwjUPD8ILPZIo2LaLaSw";
        let id = "msg_p5jXN8AQM9LWM0D4loKWxJek";
        let ts = 1_614_265_330;
        let body = br#"{"test": 2432232314}"#;
        assert_eq!(
            sign(secret, id, ts, body),
            "v1,g0hM9SsE+OTPJTGt/tmIKtSyZlE3uFJELVlNIOLJ1OE="
        );
        let s = new_secret();
        assert!(s.starts_with(SECRET_PREFIX));
        assert_eq!(key_of(&s).len(), 32);
    }

    #[test]
    fn events_in_public_form() {
        let e = Event {
            id: icv_catalog::EventId::new(42),
            uid: "evt_1".into(),
            kind: "asset.added".into(),
            account: Some(icv_catalog::AccountId::new(3)),
            asset: Some(icv_catalog::AssetId::new(7)),
            run: None,
            payload: json!({
                "asset": 7, "account": 3, "library": 4, "record_name": "R", "media_kind": "photo",
                "flags": 3, "taken_at": 1000, "tz_offset": 3600, "local_date": "1970-01-01",
                "favorite": true, "hidden": false, "title": null, "filename": "IMG_1.HEIC",
                "icloud_state": "present", "area": "library",
                "files": [{"kind": "original", "path": "1970/IMG_1.HEIC", "size": 5,
                           "sha256": "ab", "state": "verified"}]
            }),
            created_at: 0,
        };
        let v = envelope(&e);
        assert_eq!(v["id"], "evt_1");
        assert_eq!(v["type"], "asset.added");
        assert_eq!(v["cursor"], "42");
        assert_eq!(v["accountId"], "3");
        let a = &v["data"]["asset"];
        assert_eq!(a["id"], "7");
        assert_eq!(a["flags"], json!(["live", "screenshot"]));
        assert_eq!(a["takenAt"], "1970-01-01T00:00:01.000Z");
        assert_eq!(a["files"][0]["path"], "1970/IMG_1.HEIC");
        assert_eq!(a["url"], "/api/v1/assets/7");
        assert_eq!(a["originalUrl"], "/api/v1/assets/7/original");
        assert!(a.get("hidden").is_none());
        let sync = Event {
            kind: "sync.completed".into(),
            asset: None,
            payload: json!({"run": 9, "account": 3, "status": "succeeded",
                            "counts": {"apply": {"assets_new": 2}}, "error": null,
                            "added_assets": [7, 8]}),
            ..e
        };
        let d = &envelope(&sync)["data"];
        assert_eq!(d["runId"], "9");
        assert_eq!(d["counts"]["apply"]["assetsNew"], 2);
        assert_eq!(d["addedAssets"], json!(["7", "8"]));
    }
}
