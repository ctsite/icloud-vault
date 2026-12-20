//! The HTTP plumbing: problem documents, request ids, security headers and
//! the content security policy, compression, the website's files, the
//! OpenAPI description, the event stream, the health check, settings, and
//! secrets never showing up in logs or answers.

mod common;

use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use common::*;
use futures_util::StreamExt;
use icv_server::web::MemoryAssets;
use reqwest::Method;
use serde_json::{Value, json};

/// The policy the website is built and tested against (its `csp.ts`).
const WEBSITE_CSP: &str = "default-src 'self'; script-src 'self'; style-src 'self'; style-src-elem 'self' 'unsafe-inline'; style-src-attr 'none'; img-src 'self' blob:; font-src 'self'; connect-src 'self'; worker-src 'self'; manifest-src 'self'; media-src 'self' blob:; object-src 'none'; base-uri 'self'; form-action 'self'; frame-ancestors 'none'";

#[tokio::test]
async fn errors_are_problem_documents_with_stable_codes() {
    let t = TestServer::start_with(|o| o.max_body = 4096).await;
    let root = t.setup().await;
    let c = t.client();
    c.refresh().await;
    let r = c.get("/api/v1/nothing-here").await;
    assert_eq!(r.status, 404);
    assert_eq!(r.header("content-type"), Some("application/problem+json"));
    assert_eq!(r.body["type"], "about:blank");
    assert_eq!(r.body["code"], "not_found");
    assert_eq!(r.body["status"], 404);
    assert_eq!(r.body["message"], "That item wasn't found.");
    assert_eq!(r.body["title"], r.body["message"]);
    assert!(r.body["args"].is_object());
    let id = r.body["requestId"].as_str().unwrap().to_owned();
    assert_eq!(r.header("x-request-id"), Some(id.as_str()));
    let r = c.send(Method::PUT, "/api/v1/health", None).await;
    assert_eq!((r.status, r.code()), (405, "request.method_not_allowed"));
    let r = c
        .raw(
            c.request(Method::POST, "/api/v1/session")
                .header("content-type", "application/json")
                .body("{not json"),
        )
        .await;
    assert_eq!((r.status, r.code()), (400, "request.invalid_json"));
    let r = c
        .post("/api/v1/session", json!({"username": 5, "password": "x"}))
        .await;
    assert_eq!((r.status, r.code()), (422, "validation.failed"));
    let r = c
        .post(
            "/api/v1/session",
            json!({"username": "a", "password": "x", "extra": 1}),
        )
        .await;
    assert_eq!((r.status, r.code()), (422, "validation.failed"));
    let r = c
        .post(
            "/api/v1/password/strength",
            json!({"password": "x".repeat(10_000)}),
        )
        .await;
    assert_eq!((r.status, r.code()), (413, "request.too_large"));
    // Ids that do not parse name nothing.
    assert_eq!(root.get("/api/v1/users/abc").await.code(), "not_found");
    assert_eq!(
        root.get("/api/v1/audit?limit=x").await.code(),
        "validation.failed"
    );
    assert_eq!(
        root.get("/api/v1/notifications?filter=odd").await.body["fields"]["filter"]["code"],
        "value.invalid"
    );
    // Request ids: one per request, or the caller's.
    let a = c.get("/api/v1/health").await;
    let b = c.get("/api/v1/health").await;
    assert_ne!(a.header("x-request-id"), b.header("x-request-id"));
    let r = c
        .raw(
            c.request(Method::GET, "/api/v1/health")
                .header("x-request-id", "trace-me-123"),
        )
        .await;
    assert_eq!(r.header("x-request-id"), Some("trace-me-123"));
}

#[tokio::test]
async fn security_headers_on_everything() {
    let t = TestServer::start().await;
    let c = t.client();
    for path in ["/", "/api/v1/health", "/api/v1/nothing", "/photos"] {
        let r = c.get(path).await;
        assert_eq!(
            r.header("content-security-policy"),
            Some(WEBSITE_CSP),
            "{path}"
        );
        assert_eq!(r.header("x-content-type-options"), Some("nosniff"));
        assert_eq!(r.header("x-frame-options"), Some("DENY"));
        assert_eq!(r.header("referrer-policy"), Some("same-origin"));
        assert_eq!(r.header("cross-origin-opener-policy"), Some("same-origin"));
        // The health check also answers the website at another port (a
        // port change through the QNAP package).
        let resource = if path == "/api/v1/health" {
            "cross-origin"
        } else {
            "same-origin"
        };
        assert_eq!(
            r.header("cross-origin-resource-policy"),
            Some(resource),
            "{path}"
        );
        assert!(
            r.header("permissions-policy")
                .unwrap()
                .contains("camera=()")
        );
        assert!(r.header("strict-transport-security").is_none());
        assert!(r.header("access-control-allow-origin").is_none());
    }
    let r = c.get("/api/v1/instance").await;
    assert_eq!(r.header("cache-control"), Some("no-store"));
    // Large answers are compressed when asked.
    let r = c
        .raw(
            c.request(Method::GET, "/api/v1/openapi.json")
                .header("accept-encoding", "gzip"),
        )
        .await;
    assert_eq!(r.header("content-encoding"), Some("gzip"));
}

#[tokio::test]
async fn the_website_files_and_its_routes() {
    let assets = MemoryAssets::new([
        ("index.html", b"<!doctype html><title>app</title>".to_vec()),
        ("assets/index-D2X38d1W.js", b"console.log(1)".to_vec()),
        ("theme-init.js", b"init()".to_vec()),
        ("manifest.webmanifest", b"{}".to_vec()),
    ]);
    let t = TestServer::start_with(|o| o.assets = Some(Arc::new(assets))).await;
    t.setup().await;
    let c = t.client();
    let r = c.get("/").await;
    assert_eq!(r.status, 200);
    assert_eq!(r.text, "<!doctype html><title>app</title>");
    assert_eq!(r.header("content-type"), Some("text/html; charset=utf-8"));
    assert_eq!(r.header("cache-control"), Some("no-cache"));
    let etag = r.header("etag").unwrap().to_owned();
    // The application's routes get its page.
    for route in [
        "/photos",
        "/photos/2024/11",
        "/settings/network/",
        "/albums/%E7%9B%B8",
    ] {
        let r = c.get(route).await;
        assert_eq!(
            (r.status, r.text.as_str()),
            (200, "<!doctype html><title>app</title>"),
            "{route}"
        );
    }
    let r = c.get("/assets/index-D2X38d1W.js").await;
    assert_eq!(r.status, 200);
    assert_eq!(
        r.header("content-type"),
        Some("text/javascript; charset=utf-8")
    );
    assert_eq!(
        r.header("cache-control"),
        Some("public, max-age=31536000, immutable")
    );
    assert_eq!(
        c.get("/theme-init.js").await.header("cache-control"),
        Some("no-cache")
    );
    assert_eq!(
        c.get("/manifest.webmanifest").await.header("content-type"),
        Some("application/manifest+json")
    );
    // Missing files are missing; API paths never get the page.
    assert_eq!(c.get("/assets/gone-123.js").await.status, 404);
    assert_eq!(c.get("/favicon.ico").await.status, 404);
    let r = c.get("/api/v1/whatever").await;
    assert_eq!((r.status, r.code()), (404, "not_found"));
    assert_eq!(c.get("/api").await.status, 404);
    // Revalidation. A 304 has no content, so nothing to compress: over
    // HTTP/2 a compressed empty body would follow it as a DATA frame, which
    // browsers take for a protocol error.
    let r = c
        .raw(c.request(Method::GET, "/").header("if-none-match", &etag))
        .await;
    assert_eq!(r.status, 304);
    let r = c
        .raw(
            c.request(Method::GET, "/")
                .header("if-none-match", &etag)
                .header("accept-encoding", "gzip, deflate, br"),
        )
        .await;
    assert_eq!(r.status, 304);
    assert!(r.header("content-encoding").is_none());
    assert!(r.text.is_empty());
    // Nothing outside the website's files can be reached.
    for evil in [
        "/../Cargo.toml",
        "/%2e%2e/Cargo.toml",
        "/assets/..%2f..%2fCargo.toml",
        "/.env",
        "/assets/%5c..%5cCargo.toml",
        "/%00",
    ] {
        let r = c.get(evil).await;
        assert!(
            r.status == 404 || r.status == 400 || r.text.contains("<title>app</title>"),
            "{evil}: {}",
            r.status
        );
        assert!(!r.text.contains("[package]"), "{evil}");
    }
    // Only GET and HEAD.
    let r = c.send(Method::POST, "/photos", Some(json!({}))).await;
    assert_eq!(r.status, 405);
    let r = c.raw(c.request(Method::HEAD, "/")).await;
    assert_eq!(r.status, 200);
    assert!(r.text.is_empty());
}

#[tokio::test]
async fn without_a_built_website_a_placeholder_page() {
    let t = TestServer::start().await;
    let r = t.client().get("/").await;
    assert_eq!(r.status, 200);
    assert!(r.text.contains("Vault for iCloud"));
    assert!(!r.text.contains("<script") && !r.text.contains("style="));
    assert_eq!(t.client().get("/photos").await.status, 200);
}

/// Every `$ref` in `v`.
fn refs(v: &Value, out: &mut Vec<String>) {
    match v {
        Value::Object(m) => {
            for (k, x) in m {
                if k == "$ref" {
                    out.push(x.as_str().unwrap().to_owned());
                } else {
                    refs(x, out);
                }
            }
        }
        Value::Array(a) => a.iter().for_each(|x| refs(x, out)),
        _ => {}
    }
}

#[tokio::test]
async fn the_openapi_description_is_complete_and_consistent() {
    let t = TestServer::start().await;
    let r = t.client().get("/api/v1/openapi.json").await;
    assert_eq!(r.status, 200);
    assert_eq!(r.header("content-type"), Some("application/json"));
    let doc = r.body;
    assert!(doc["openapi"].as_str().unwrap().starts_with("3.1"));
    assert_eq!(doc["info"]["license"]["name"], "MIT OR Apache-2.0");
    let schemes = doc["components"]["securitySchemes"].as_object().unwrap();
    for s in ["session", "csrf", "bearer"] {
        assert!(schemes.contains_key(s), "{s}");
    }
    let schemas = doc["components"]["schemas"].as_object().unwrap();
    let problem = &schemas["Problem"]["properties"];
    for k in ["code", "message", "args", "fields", "requestId"] {
        assert!(problem.get(k).is_some(), "Problem.{k}");
    }
    let mut all = Vec::new();
    refs(&doc, &mut all);
    assert!(!all.is_empty());
    for r in &all {
        let name = r
            .strip_prefix("#/components/schemas/")
            .unwrap_or_else(|| panic!("odd ref {r}"));
        assert!(schemas.contains_key(name), "{r} does not resolve");
    }
    // Two types under one name would leave only one of them described: the
    // deliveries of notification channels and of webhooks have their own.
    for gone in ["DeliveryList", "DeliveryView"] {
        assert!(!schemas.contains_key(gone), "{gone}");
    }
    for (path, list, item, field) in [
        (
            "/api/v1/settings/notification-channels/{id}/deliveries",
            "ChannelDeliveryList",
            "ChannelDeliveryView",
            "status",
        ),
        (
            "/api/v1/webhooks/{id}/deliveries",
            "WebhookDeliveryList",
            "WebhookDeliveryView",
            "state",
        ),
    ] {
        let ok = &doc["paths"][path]["get"]["responses"]["200"]["content"]["application/json"];
        assert_eq!(
            ok["schema"]["$ref"],
            format!("#/components/schemas/{list}"),
            "{path}"
        );
        assert_eq!(
            schemas[list]["properties"]["items"]["items"]["$ref"],
            format!("#/components/schemas/{item}"),
            "{list}"
        );
        assert!(
            schemas[item]["properties"].get(field).is_some(),
            "{item}.{field}"
        );
    }
    let mut ids = std::collections::HashSet::new();
    let paths = doc["paths"].as_object().unwrap();
    assert!(paths.len() >= 30);
    for (path, ops) in paths {
        assert!(path.starts_with("/api/v1/"), "{path}");
        for (method, op) in ops.as_object().unwrap() {
            let id = op["operationId"]
                .as_str()
                .unwrap_or_else(|| panic!("{method} {path}: no operationId"));
            assert!(ids.insert(id.to_owned()), "duplicate operationId {id}");
            let responses = op["responses"].as_object().unwrap();
            assert!(!responses.is_empty(), "{method} {path}");
            assert!(
                op["tags"].as_array().is_some_and(|t| !t.is_empty()),
                "{method} {path}: no tag"
            );
            for p in path.split('/').filter(|s| s.starts_with('{')) {
                let name = p.trim_matches(['{', '}']);
                assert!(
                    op["parameters"].as_array().is_some_and(|ps| ps
                        .iter()
                        .any(|x| x["name"] == name && x["in"] == "path")),
                    "{method} {path}: {name} undocumented"
                );
            }
        }
    }
    for p in [
        "/api/v1/session",
        "/api/v1/session/totp",
        "/api/v1/setup/code",
        "/api/v1/setup/admin",
        "/api/v1/me/preferences",
        "/api/v1/users/{id}",
        "/api/v1/settings/network",
        "/api/v1/notifications/{id}/read",
        "/api/v1/attention",
        "/api/v1/events",
        "/api/v1/whoami",
    ] {
        assert!(paths.contains_key(p), "{p}");
    }
    // What the command line writes is the same description.
    let printed: Value = serde_json::from_str(&icv_server::openapi_json()).unwrap();
    assert_eq!(printed["paths"], doc["paths"]);
}

async fn read_until<S>(seen: &mut String, body: &mut S, what: &str) -> bool
where
    S: futures_util::Stream<Item = reqwest::Result<bytes::Bytes>> + Unpin,
{
    tokio::time::timeout(PATIENCE, async {
        while !seen.contains(what) {
            match body.next().await {
                Some(Ok(chunk)) => seen.push_str(&String::from_utf8_lossy(&chunk)),
                _ => return false,
            }
        }
        true
    })
    .await
    .unwrap_or(false)
}

#[tokio::test]
async fn the_event_stream() {
    let t = TestServer::start_with(|o| o.streams_per_user = 2).await;
    let root = t.setup().await;
    assert_eq!(t.client().get("/api/v1/events").await.status, 401);
    let res = root
        .request(Method::GET, "/api/v1/events")
        .send()
        .await
        .unwrap();
    assert_eq!(res.status(), 200);
    assert_eq!(
        res.headers()["content-type"].to_str().unwrap(),
        "text/event-stream"
    );
    let mut body = res.bytes_stream();
    let mut seen = String::new();
    assert!(read_until(&mut seen, &mut body, "event: ready").await);
    assert!(read_until(&mut seen, &mut body, ": ping").await);
    // The user it is for, camelCase like the rest of the API.
    let me = root.get("/api/v1/me").await.body["id"].clone();
    assert!(
        seen.contains(&format!("data: {{\"userId\":{me}}}")),
        "{seen}"
    );
    // Events for this user arrive, with ids; others' do not.
    let state = t.server().state().clone();
    state.publish(icv_server::ServerEvent {
        audience: icv_server::Audience::User(icv_catalog::UserId::new(999)),
        event: "not-mine".into(),
        data: json!({}),
    });
    state.publish(icv_server::ServerEvent {
        audience: icv_server::Audience::Administrators,
        event: "notification".into(),
        data: json!({"kind": "test"}),
    });
    assert!(read_until(&mut seen, &mut body, "event: notification").await);
    assert!(!seen.contains("not-mine"));
    // Ids grow (from the start time on, so they also grow across
    // restarts).
    let ids: Vec<u64> = seen
        .lines()
        .filter_map(|l| l.strip_prefix("id: "))
        .map(|v| v.parse().unwrap())
        .collect();
    assert!(
        ids.len() >= 2 && ids.windows(2).all(|w| w[0] < w[1]),
        "{seen}"
    );
    assert!(ids[0] > 1_700_000_000_000_000, "{seen}");
    // Reconnecting with the last id is accepted.
    let again = root
        .request(
            Method::GET,
            &format!("/api/v1/events?lastEventId={}", ids[ids.len() - 1]),
        )
        .send()
        .await
        .unwrap();
    assert_eq!(again.status(), 200);
    // A bounded number per user.
    let third = root
        .request(Method::GET, "/api/v1/events")
        .send()
        .await
        .unwrap();
    assert_eq!(third.status(), 429);
    let v: Value = third.json().await.unwrap();
    assert_eq!(v["code"], "events.too_many_streams");
    drop(again);
    // Signing out ends the stream.
    assert_eq!(root.delete("/api/v1/session").await.status, 204);
    let ended = tokio::time::timeout(PATIENCE, async {
        while let Some(Ok(_)) = body.next().await {}
    })
    .await;
    assert!(ended.is_ok(), "the stream did not end after signing out");
}

#[tokio::test]
async fn health_and_instance() {
    let t = TestServer::start().await;
    let c = t.client();
    let r = c.get("/api/v1/health").await;
    assert_eq!(r.status, 200);
    assert_eq!(r.body["status"], "ok");
    let r = c.get("/api/v1/instance").await;
    assert_eq!(r.body["name"], "Vault for iCloud");
    assert_eq!(r.body["setupRequired"], true);
    let root = t.setup().await;
    let r = root
        .patch(
            "/api/v1/settings",
            json!({"name": "Family photos", "defaultLanguage": "zh-TW"}),
        )
        .await;
    assert_eq!(r.status, 200, "{}", r.text);
    let r = c.get("/api/v1/instance").await;
    assert_eq!(
        (r.body["name"].as_str(), r.body["defaultLanguage"].as_str()),
        (Some("Family photos"), Some("zh-TW"))
    );
    assert_eq!(r.body["setupRequired"], false);
}

#[tokio::test]
async fn settings_and_preferences() {
    let t = TestServer::start().await;
    let root = t.setup().await;
    let r = root.get("/api/v1/settings").await;
    assert_eq!(r.body["usersMayLinkAccounts"], true);
    assert_eq!(r.body["requireTotp"], false);
    assert_eq!(r.body["updateCheck"]["automatic"], true);
    let r = root
        .patch(
            "/api/v1/settings",
            json!({"usersMayLinkAccounts": false,
                   "updateCheck": {"automatic": false, "includePrereleases": true}}),
        )
        .await;
    assert_eq!(r.body["usersMayLinkAccounts"], false);
    assert_eq!(r.body["updateCheck"]["includePrereleases"], true);
    let r = root
        .patch("/api/v1/settings", json!({"defaultLanguage": "not a tag"}))
        .await;
    assert_eq!(
        r.body["fields"]["defaultLanguage"]["code"],
        "language.invalid"
    );
    let r = root.patch("/api/v1/settings", json!({"name": ""})).await;
    assert_eq!(r.body["fields"]["name"]["code"], "name.invalid");
    let r = root
        .patch("/api/v1/settings", json!({"defaultLanguage": null}))
        .await;
    assert!(r.body["defaultLanguage"].is_null());
    let r = root.get("/api/v1/audit?action=settings.update").await;
    let items = r.body["items"].as_array().unwrap();
    assert!(items.len() >= 3);
    assert_eq!(
        items[0]["message"],
        "{actor} changed the setting {setting}."
    );

    // Personal settings.
    let r = root.get("/api/v1/me").await;
    assert_eq!(r.body["preferences"]["theme"], "system");
    assert!(r.body["preferences"]["language"].is_null());
    assert_eq!(
        r.body["preferences"]["notifications"]["accountProblems"],
        true
    );
    let r = root
        .patch(
            "/api/v1/me/preferences",
            json!({"language": "en", "theme": "dark", "notifications": {"syncReports": true}}),
        )
        .await;
    assert_eq!(r.status, 200, "{}", r.text);
    assert_eq!(r.body["language"], "en");
    assert_eq!(r.body["theme"], "dark");
    assert_eq!(r.body["notifications"]["syncReports"], true);
    assert_eq!(r.body["notifications"]["accountProblems"], true);
    let r = root
        .patch("/api/v1/me/preferences", json!({"theme": "light"}))
        .await;
    assert_eq!(
        (r.body["language"].as_str(), r.body["theme"].as_str()),
        (Some("en"), Some("light"))
    );
    let r = root
        .patch("/api/v1/me/preferences", json!({"language": null}))
        .await;
    assert!(r.body["language"].is_null());
    let r = root
        .patch("/api/v1/me/preferences", json!({"theme": "neon"}))
        .await;
    assert_eq!(r.status, 422);
    let r = root
        .patch("/api/v1/me/preferences", json!({"language": "x!"}))
        .await;
    assert_eq!(r.body["fields"]["language"]["code"], "language.invalid");
    // Any language tag is kept: the website knows which it can show.
    let r = root
        .patch("/api/v1/me/preferences", json!({"language": "fr"}))
        .await;
    assert_eq!(r.body["language"], "fr");
    let r = root
        .patch("/api/v1/me", json!({"displayName": "The Root"}))
        .await;
    assert_eq!(r.body["displayName"], "The Root");
    // The estimate is advice; any password but an empty one may be used.
    for p in ["password1234", "ab"] {
        let r = root
            .post(
                "/api/v1/password/strength",
                json!({"password": p, "context": ["root"]}),
            )
            .await;
        assert_eq!(r.body["acceptable"], true);
        assert!(r.body["score"].as_u64().unwrap() <= 1);
        assert_eq!(r.body["minLength"], 1);
    }
    let r = root
        .post("/api/v1/password/strength", json!({"password": ""}))
        .await;
    assert_eq!(r.body["acceptable"], false);
}

/// The log of this test binary.
fn log() -> &'static Arc<Mutex<Vec<u8>>> {
    static LOG: OnceLock<Arc<Mutex<Vec<u8>>>> = OnceLock::new();
    LOG.get_or_init(|| {
        let buf = Arc::new(Mutex::new(Vec::new()));
        let w = buf.clone();
        let subscriber = tracing_subscriber::fmt()
            .with_env_filter(tracing_subscriber::EnvFilter::new("trace"))
            .with_ansi(false)
            .with_writer(move || Writer(w.clone()))
            .finish();
        let _ = tracing::subscriber::set_global_default(subscriber);
        buf
    })
}

struct Writer(Arc<Mutex<Vec<u8>>>);

impl std::io::Write for Writer {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(b);
        Ok(b.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[tokio::test]
async fn secrets_never_appear_in_logs_or_answers() {
    let log = log().clone();
    let t = TestServer::start().await;
    let root = t.setup().await;
    let (ann, ann_id) = t.user(&root, "ann", "user").await;
    let r = ann.post_empty("/api/v1/me/totp/setup").await;
    let secret_b32 = r.body["secret"].as_str().unwrap().to_owned();
    let secret = icv_server::totp::decode_secret(&secret_b32).unwrap();
    let step = icv_server::totp::step_at(icv_catalog::time::now_ms());
    let r = ann
        .post(
            "/api/v1/me/totp/enable",
            json!({"code": format!("{:06}", icv_server::totp::code_at(&secret, step))}),
        )
        .await;
    let recovery: Vec<String> = r.body["recoveryCodes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c.as_str().unwrap().to_owned())
        .collect();
    let c = t.client();
    let r = c
        .post(
            "/api/v1/session",
            json!({"username": "ann", "password": PASSWORD}),
        )
        .await;
    let cookie = r
        .headers
        .get_all("set-cookie")
        .iter()
        .map(|v| v.to_str().unwrap())
        .find(|v| v.starts_with("icv_session="))
        .unwrap()
        .split(';')
        .next()
        .unwrap()
        .split('=')
        .nth(1)
        .unwrap()
        .to_owned();
    let r = c
        .post("/api/v1/session/totp", json!({"recoveryCode": recovery[0]}))
        .await;
    assert_eq!(r.status, 200);
    let csrf = c.csrf().unwrap();
    c.post("/api/v1/session/elevate", json!({"password": PASSWORD}))
        .await;
    let new_password = "violet harbour thunder ninety";
    let r = c
        .post(
            "/api/v1/me/password",
            json!({"currentPassword": PASSWORD, "newPassword": new_password}),
        )
        .await;
    assert_eq!(r.status, 200, "{}", r.text);
    assert_eq!(r.body["passkeys"], 0);
    let r = root
        .post(&format!("/api/v1/users/{ann_id}/password"), json!({}))
        .await;
    let generated = r.body["generatedPassword"].as_str().unwrap().to_owned();
    // Wrong guesses too.
    t.client()
        .post(
            "/api/v1/session",
            json!({"username": "ann", "password": "a wrong guess here"}),
        )
        .await;
    let secrets = [
        ROOT_PASSWORD.to_owned(),
        PASSWORD.to_owned(),
        new_password.to_owned(),
        generated.clone(),
        "a wrong guess here".to_owned(),
        secret_b32.clone(),
        recovery[0].clone(),
        recovery[1].clone(),
        cookie.clone(),
        csrf.clone(),
    ];
    // Answers that describe users, sessions and settings.
    let mut answers = String::new();
    for path in [
        "/api/v1/me",
        "/api/v1/users",
        &format!("/api/v1/users/{ann_id}"),
        "/api/v1/audit?limit=500",
        "/api/v1/settings",
        "/api/v1/settings/network",
        "/api/v1/me/sessions",
        "/api/v1/notifications",
    ] {
        answers.push_str(&root.get(path).await.text);
    }
    assert!(!answers.contains("$argon2"), "a password hash in an answer");
    for s in &secrets[..] {
        assert!(!answers.contains(s.as_str()), "{s:?} in an answer");
    }
    tokio::time::sleep(Duration::from_millis(100)).await;
    let text = String::from_utf8_lossy(&log.lock().unwrap()).into_owned();
    assert!(text.contains("request"), "the log was not captured");
    for s in &secrets[..] {
        assert!(!text.contains(s.as_str()), "{s:?} in the log");
    }
    assert!(!text.contains("$argon2"));
}

/// Apple ID passwords, codes, sessions and channel tokens never show up
/// in an answer or in the log either, also at the most detailed level.
#[tokio::test]
async fn apple_and_channel_secrets_never_appear_in_logs_or_answers() {
    let log = log().clone();
    let apple_password = "a distinct apple password";
    let token = "tk_a_distinct_channel_token";
    let fake = icv_testkit::Fake::start();
    fake.add_photos(0, 2);
    fake.add_apple_account(icv_testkit::AppleAccount::new(
        "leak@example.invalid",
        apple_password,
    ));
    let ntfy = icv_testkit::Capture::start();
    let t = TestServer::with_fake(&fake, |_| {}).await;
    let root = t.setup().await;
    // A wrong try first, then the right one.
    root.post(
        "/api/v1/apple/sessions",
        json!({"appleId": "leak@example.invalid", "password": "a wrong apple password"}),
    )
    .await;
    let r = root
        .post(
            "/api/v1/apple/sessions",
            json!({"appleId": "leak@example.invalid", "password": apple_password}),
        )
        .await;
    let flow = r.body["id"].as_str().unwrap().to_owned();
    let code = fake.device_code("leak@example.invalid").unwrap();
    root.post(
        &format!("/api/v1/apple/sessions/{flow}/verify"),
        json!({"code": code}),
    )
    .await;
    let flow_view = root
        .get(&format!("/api/v1/apple/sessions/{flow}"))
        .await
        .text;
    let r = root
        .post(
            "/api/v1/accounts",
            json!({
                "session": flow, "name": "Leak", "ownerId": my_id(&root).await,
                "accountFolder": t.photos().join("leak").display().to_string(),
            }),
        )
        .await;
    assert_eq!(r.status, 201, "{}", r.text);
    let account = r.body["id"].as_str().unwrap().to_owned();
    settled(&root, &account, "ok").await;
    let r = root
        .post(
            "/api/v1/settings/notification-channels",
            json!({"name": "n", "settings": {"kind": "ntfy", "serverUrl": ntfy.base(), "topic": "t", "token": token}}),
        )
        .await;
    let channel = r.body["id"].as_str().unwrap().to_owned();
    root.post_empty(&format!("/api/v1/me/notification-channels/{channel}/test"))
        .await;
    // The session the account keeps (cookies, trust token).
    let state = {
        use icv_engine::SessionStore;
        let store = icv_server::CatalogSessionStore::new(t.catalog.clone(), t.keys.clone(), None);
        store
            .load(icv_catalog::AccountId::new(account.parse().unwrap()))
            .unwrap()
            .unwrap()
    };
    let mut secrets: Vec<String> = vec![
        apple_password.into(),
        "a wrong apple password".into(),
        token.into(),
        format!("\"{code}\""),
        state.trust_token.clone().unwrap(),
        state.session_token.clone().unwrap(),
    ];
    secrets.extend(
        state
            .cookies
            .iter()
            .filter(|c| c.value.len() > 12)
            .map(|c| c.value.clone()),
    );
    let mut answers = flow_view;
    for path in [
        "/api/v1/accounts".to_owned(),
        format!("/api/v1/accounts/{account}"),
        format!("/api/v1/accounts/{account}/runs"),
        "/api/v1/settings/notification-channels".to_owned(),
        "/api/v1/me/notification-channels".to_owned(),
        format!("/api/v1/settings/notification-channels/{channel}/deliveries"),
        "/api/v1/audit?limit=500".to_owned(),
        "/api/v1/notifications".to_owned(),
    ] {
        answers.push_str(&root.get(&path).await.text);
    }
    for s in &secrets {
        assert!(!answers.contains(s.as_str()), "{s:?} in an answer");
    }
    tokio::time::sleep(Duration::from_millis(100)).await;
    let text = String::from_utf8_lossy(&log.lock().unwrap()).into_owned();
    assert!(text.contains("request"), "the log was not captured");
    for s in &secrets {
        assert!(!text.contains(s.as_str()), "{s:?} in the log");
    }
}
