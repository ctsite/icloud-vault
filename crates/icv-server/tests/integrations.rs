//! Integrations: API tokens (made once, kept as a hash, bounded by their
//! creator), annotations written back with them, webhooks and their
//! deliveries, and the events an analysis service can pull.

mod common;

use std::time::Duration;

use icv_testkit::Capture;

use common::*;
use reqwest::Method;
use serde_json::{Value, json};

/// Sends a request with a bearer token.
async fn bearer(c: &Client, method: Method, path: &str, token: &str, body: Option<Value>) -> Resp {
    let mut req = c.request(method, path).bearer_auth(token);
    if let Some(b) = body {
        req = req.json(&b);
    }
    c.raw(req).await
}

#[tokio::test]
async fn api_tokens_are_shown_once_bounded_and_revoked() {
    let t = TestServer::start().await;
    let root = t.setup().await;
    let (ada, _) = t.user(&root, "ada", "admin").await;
    let (_, ann_id) = t.user(&root, "ann", "user").await;
    let acc = t.account(ann_id, "family");

    // What a request must hold, all at once.
    let r = root
        .post(
            "/api/v1/tokens",
            json!({"name": " ", "scopes": ["annotations:write"], "accounts": [],
                   "namespace": "a b", "expiresAt": "2001-01-01T00:00:00Z"}),
        )
        .await;
    assert_eq!(
        (r.status, r.code()),
        (422, "validation.failed"),
        "{}",
        r.text
    );
    let f = &r.body["fields"];
    assert_eq!(f["name"]["code"], "name.required");
    assert_eq!(f["accounts"]["code"], "integration.accounts_required");
    assert_eq!(f["namespace"]["code"], "token.namespace_invalid");
    assert_eq!(f["expiresAt"]["code"], "token.expiry_past");
    let r = root
        .post(
            "/api/v1/tokens",
            json!({"name": "x", "scopes": [], "accounts": [acc.to_string()]}),
        )
        .await;
    assert_eq!(r.body["fields"]["scopes"]["code"], "token.scopes_required");
    let r = root
        .post(
            "/api/v1/tokens",
            json!({"name": "x", "scopes": ["annotations:write"], "accounts": [acc.to_string()]}),
        )
        .await;
    assert_eq!(
        r.body["fields"]["namespace"]["code"],
        "token.namespace_required"
    );
    // An unknown account, then one the administrator cannot see.
    let r = root
        .post(
            "/api/v1/tokens",
            json!({"name": "x", "scopes": ["catalog:read"], "accounts": ["987654"]}),
        )
        .await;
    assert_eq!((r.status, r.code()), (404, "not_found"));
    let r = ada
        .post(
            "/api/v1/tokens",
            json!({"name": "x", "scopes": ["catalog:read"], "accounts": [acc.to_string()]}),
        )
        .await;
    assert_eq!(
        (r.status, r.code()),
        (403, "integration.account_not_visible")
    );

    // So is the super administrator, until Ann shares it with them.
    let r = root
        .post(
            "/api/v1/tokens",
            json!({"name": "x", "scopes": ["catalog:read"], "accounts": [acc.to_string()]}),
        )
        .await;
    assert_eq!(
        (r.status, r.code()),
        (403, "integration.account_not_visible")
    );
    let root_id: i64 = my_id(&root).await.parse().unwrap();
    t.catalog
        .writer()
        .unwrap()
        .grant_access(
            &icv_catalog::Actor::user(icv_catalog::UserId::new(ann_id)),
            icv_catalog::AccountId::new(acc),
            icv_catalog::UserId::new(root_id),
            icv_catalog::AccessRole::Viewer,
            0,
        )
        .unwrap();
    let r = root
        .post(
            "/api/v1/tokens",
            json!({"name": "Scene tagger", "scopes": ["catalog:read", "annotations:write"],
                   "accounts": [acc.to_string()], "namespace": "scene-tags"}),
        )
        .await;
    assert_eq!(r.status, 201, "{}", r.text);
    let secret = r.body["secret"].as_str().unwrap().to_owned();
    assert!(secret.starts_with("icv_") && secret.len() == 36, "{secret}");
    assert!(secret[4..].bytes().all(|b| b.is_ascii_alphanumeric()));
    let token = &r.body["token"];
    let id = token["id"].as_str().unwrap().to_owned();
    assert_eq!(token["hint"], secret[..8]);
    assert_eq!(token["namespace"], "scene-tags");
    assert_eq!(
        token["scopes"],
        json!(["catalog:read", "annotations:write"])
    );
    assert_eq!(token["accounts"], json!([acc.to_string()]));
    assert_eq!(token["createdBy"], my_id(&root).await);
    assert!(token["expiresAt"].is_null() && token["lastUsedAt"].is_null());
    // The list never has the token itself.
    let list = root.get("/api/v1/tokens").await;
    assert_eq!(list.body["items"].as_array().unwrap().len(), 1);
    assert!(!list.text.contains(&secret[4..]));
    assert!(!list.text.contains("secret"));

    // It works, and its use is stamped.
    let c = t.client();
    let r = bearer(&c, Method::GET, "/api/v1/whoami", &secret, None).await;
    assert_eq!(r.status, 200, "{}", r.text);
    assert_eq!(r.body["token"]["name"], "Scene tagger");
    assert!(
        eventually(PATIENCE, || async {
            !root.get("/api/v1/tokens").await.body["items"][0]["lastUsedAt"].is_null()
        })
        .await
    );

    // A token that expires stays listed, and stops working.
    let soon = icv_server::util::rfc3339(t.clock().now_ms() + 60_000);
    let r = root
        .post(
            "/api/v1/tokens",
            json!({"name": "Short", "scopes": ["catalog:read"], "accounts": [acc.to_string()],
                   "expiresAt": soon}),
        )
        .await;
    assert_eq!(r.status, 201, "{}", r.text);
    let short = r.body["secret"].as_str().unwrap().to_owned();
    assert_eq!(
        bearer(&c, Method::GET, "/api/v1/whoami", &short, None)
            .await
            .status,
        200
    );
    t.advance(Duration::from_secs(120));
    let r = bearer(&c, Method::GET, "/api/v1/whoami", &short, None).await;
    assert_eq!((r.status, r.code()), (401, "auth.token_invalid"));
    assert_eq!(
        root.get("/api/v1/tokens").await.body["items"]
            .as_array()
            .unwrap()
            .len(),
        2
    );

    // Revoked: gone from the list, refused, and not revoked twice.
    let r = root.delete(&format!("/api/v1/tokens/{id}")).await;
    assert_eq!(r.status, 204, "{}", r.text);
    let r = bearer(&c, Method::GET, "/api/v1/whoami", &secret, None).await;
    assert_eq!((r.status, r.code()), (401, "auth.token_invalid"));
    let r = root.delete(&format!("/api/v1/tokens/{id}")).await;
    assert_eq!((r.status, r.code()), (404, "not_found"));
    let items = root.get("/api/v1/tokens").await.body["items"].clone();
    assert_eq!(items.as_array().unwrap().len(), 1);
    assert_eq!(items[0]["name"], "Short");

    // The audit log says who made and revoked it.
    let audit = root.get("/api/v1/audit?action=token.create").await;
    assert_eq!(
        audit.body["items"][0]["message"],
        "{actor} created an API token."
    );
    assert_eq!(audit.body["items"][0]["detail"]["namespace"], json!(null));
    let audit = root.get("/api/v1/audit?action=token.revoke").await;
    assert_eq!(
        audit.body["items"][0]["message"],
        "{actor} revoked an API token."
    );
}

const PW: &str = "apple password 1";

/// Ann and Bob each link the same synthetic library of the fake and sync
/// it; root is the super administrator.
struct Synced {
    fake: icv_testkit::Fake,
    t: TestServer,
    root: Client,
    ann: Client,
    bob: Client,
    a: String,
    b: String,
}

async fn synced(n: usize, f: impl FnOnce(&mut icv_server::ServerOptions)) -> Synced {
    let s = linked(n, f).await;
    sync_both(&s).await;
    s
}

async fn sync_both(s: &Synced) {
    for (c, acc) in [(&s.ann, &s.a), (&s.bob, &s.b)] {
        sync_now(c, acc).await;
        settled(c, acc, "ok").await;
    }
}

/// Ann and Bob share their accounts with the super administrator, who sets
/// up the integrations (only for what they see, like anyone).
async fn share_with_root(s: &Synced) {
    let root_id = my_id(&s.root).await;
    for (c, acc) in [(&s.ann, &s.a), (&s.bob, &s.b)] {
        let r = c
            .put(
                &format!("/api/v1/accounts/{acc}/viewers/{root_id}"),
                json!({}),
            )
            .await;
        assert!(r.status < 300, "{}", r.text);
    }
}

/// [`synced`] before the first sync.
async fn linked(n: usize, f: impl FnOnce(&mut icv_server::ServerOptions)) -> Synced {
    let fake = icv_testkit::Fake::start();
    icv_testkit::library::populate(&fake, 0, n);
    fake.add_apple_account(icv_testkit::AppleAccount::new("ann@example.invalid", PW));
    fake.add_apple_account(icv_testkit::AppleAccount::new("bobby@example.invalid", PW));
    let t = TestServer::with_fake(&fake, f).await;
    let root = t.setup().await;
    let (ann, _) = t.user(&root, "ann", "user").await;
    let (bob, _) = t.user(&root, "bob", "user").await;
    let a = link_account(
        &t,
        &fake,
        &ann,
        "ann@example.invalid",
        PW,
        json!({"firstRun": "none"}),
    )
    .await;
    let b = link_account(
        &t,
        &fake,
        &bob,
        "bobby@example.invalid",
        PW,
        json!({"firstRun": "none"}),
    )
    .await;
    Synced {
        fake,
        t,
        root,
        ann,
        bob,
        a,
        b,
    }
}

/// The ids of a list.
async fn list_ids(c: &Client, query: &str) -> Vec<String> {
    let r = c
        .get(&format!("/api/v1/library/assets?limit=500&{query}"))
        .await;
    assert_eq!(r.status, 200, "{query}: {}", r.text);
    r.body["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["id"].as_str().unwrap().to_owned())
        .collect()
}

/// Makes a token as `admin`; returns the secret.
async fn token(
    admin: &Client,
    name: &str,
    scopes: &[&str],
    accounts: &[&str],
    ns: Option<&str>,
) -> String {
    let r = admin
        .post(
            "/api/v1/tokens",
            json!({"name": name, "scopes": scopes, "accounts": accounts, "namespace": ns}),
        )
        .await;
    assert_eq!(r.status, 201, "{}", r.text);
    r.body["secret"].as_str().unwrap().to_owned()
}

#[tokio::test]
async fn annotations_are_written_back_found_and_kept_to_their_token() {
    let s = synced(12, |_| {}).await;
    share_with_root(&s).await;
    let (root, ann, bob) = (&s.root, &s.ann, &s.bob);
    let tagger = token(
        root,
        "Scene tagger",
        &["catalog:read", "annotations:write"],
        &[&s.a],
        Some("scene-tags"),
    )
    .await;
    let reader = token(root, "Reader", &["catalog:read"], &[&s.a], None).await;
    let ann_items = list_ids(ann, &format!("accounts={}", s.a)).await;
    let bob_items = list_ids(bob, &format!("accounts={}", s.b)).await;
    let item = ann_items[0].clone();
    let path = format!("/api/v1/assets/{item}/annotations/scene-tags");
    let c = s.t.client();

    // Written with the token, found by search, shown on the item.
    let body = json!({
        "labels": ["lighthouse", "harbour"],
        "description": "A red lighthouse at dusk.",
        "objects": [{"label": "boat", "box": {"x": 0.1, "y": 0.5, "width": 0.2, "height": 0.2},
                     "confidence": 0.8}],
        "model": {"name": "tiny", "version": 2}
    });
    let r = bearer(&c, Method::PUT, &path, &tagger, Some(body.clone())).await;
    assert_eq!(r.status, 200, "{}", r.text);
    assert_eq!(r.body["namespace"], "scene-tags");
    assert_eq!(r.body["source"], "Scene tagger");
    assert_eq!(r.body["assetId"], item);
    assert_eq!(r.body["body"], body);
    assert_eq!(list_ids(ann, "q=lighthouse").await, vec![item.clone()]);
    assert_eq!(list_ids(ann, "q=dusk").await, vec![item.clone()]);
    assert_eq!(
        list_ids(ann, "annotationSource=scene-tags").await,
        vec![item.clone()]
    );
    assert!(list_ids(bob, "q=lighthouse").await.is_empty());
    let d = ann.get(&format!("/api/v1/assets/{item}")).await;
    let notes = d.body["annotations"].as_array().unwrap();
    assert_eq!(notes.len(), 1);
    assert_eq!(notes[0]["source"], "Scene tagger");
    assert_eq!(notes[0]["body"]["labels"], json!(["lighthouse", "harbour"]));
    let sug = ann.get("/api/v1/search/suggestions?q=light").await;
    assert_eq!(sug.status, 200, "{}", sug.text);
    assert_eq!(sug.body["labels"][0]["name"], "lighthouse");
    assert_eq!(sug.body["labels"][0]["source"]["namespace"], "scene-tags");
    // Read back by the token and by a session that sees the item.
    let r = bearer(&c, Method::GET, &path, &reader, None).await;
    assert_eq!(
        (r.status, r.body["source"].clone()),
        (200, json!("Scene tagger"))
    );
    assert_eq!(ann.get(&path).await.status, 200);
    assert_eq!(bob.get(&path).await.status, 404);
    // Written again: replaced.
    let r = bearer(
        &c,
        Method::PUT,
        &path,
        &tagger,
        Some(json!({"labels": ["lantern"]})),
    )
    .await;
    assert_eq!(r.status, 200, "{}", r.text);
    assert!(list_ids(ann, "q=lighthouse").await.is_empty());
    assert_eq!(list_ids(ann, "q=lantern").await, vec![item.clone()]);

    // Who may not write: a web session, a token without the permission, a
    // token in another namespace.
    let r = ann.put(&path, json!({"labels": ["x"]})).await;
    assert_eq!((r.status, r.code()), (403, "annotation.token_required"));
    let r = bearer(&c, Method::PUT, &path, &reader, Some(json!({}))).await;
    assert_eq!((r.status, r.code()), (403, "token.scope_missing"));
    assert_eq!(r.body["args"]["scope"], "annotations:write");
    let other = format!("/api/v1/assets/{item}/annotations/faces");
    let r = bearer(&c, Method::PUT, &other, &tagger, Some(json!({}))).await;
    assert_eq!(
        (r.status, r.code()),
        (403, "annotation.namespace_forbidden")
    );
    assert_eq!(r.body["args"]["namespace"], "scene-tags");
    // What may not be written.
    let r = bearer(&c, Method::PUT, &path, &tagger, Some(json!(["x"]))).await;
    assert_eq!(r.body["fields"]["body"]["code"], "annotation.not_object");
    let r = bearer(
        &c,
        Method::PUT,
        &path,
        &tagger,
        Some(json!({"labels": "x"})),
    )
    .await;
    assert_eq!(r.status, 422);
    assert_eq!(
        r.body["fields"]["labels"]["code"],
        "annotation.shape_invalid"
    );
    assert_eq!(r.body["fields"]["labels"]["args"]["key"], "labels");
    let big = json!({"blob": "x".repeat(300 * 1024)});
    let r = bearer(&c, Method::PUT, &path, &tagger, Some(big)).await;
    assert_eq!(r.body["fields"]["body"]["code"], "annotation.too_large");

    // Items the token cannot see answer as missing ones do: another
    // account's, a hidden one, one that does not exist.
    let missing = bearer(
        &c,
        Method::PUT,
        "/api/v1/assets/999999/annotations/scene-tags",
        &tagger,
        Some(json!({})),
    )
    .await;
    assert_eq!((missing.status, missing.code()), (404, "not_found"));
    let r = bearer(
        &c,
        Method::PUT,
        &format!("/api/v1/assets/{}/annotations/scene-tags", bob_items[0]),
        &tagger,
        Some(json!({})),
    )
    .await;
    assert_eq!((r.status, r.code()), (404, "not_found"));
    let r = ann
        .post("/api/v1/session/elevate", json!({"password": PASSWORD}))
        .await;
    assert_eq!(r.status, 200, "{}", r.text);
    let hidden = list_ids(ann, &format!("accounts={}&area=hidden", s.a)).await;
    assert!(!hidden.is_empty());
    let r = bearer(
        &c,
        Method::PUT,
        &format!("/api/v1/assets/{}/annotations/scene-tags", hidden[0]),
        &tagger,
        Some(json!({"labels": ["secret"]})),
    )
    .await;
    assert_eq!((r.status, r.code()), (404, "not_found"));

    // A token whose creator loses the account writes no more.
    let (ada, ada_id) = s.t.user(root, "ada", "admin").await;
    let r = ann
        .put(
            &format!("/api/v1/accounts/{}/viewers/{ada_id}", s.a),
            json!({}),
        )
        .await;
    assert!(r.status < 300, "{}", r.text);
    let ada_token = token(
        &ada,
        "Ada's",
        &["catalog:read", "annotations:write"],
        &[&s.a],
        Some("ada"),
    )
    .await;
    let ada_path = format!("/api/v1/assets/{item}/annotations/ada");
    let r = bearer(
        &c,
        Method::PUT,
        &ada_path,
        &ada_token,
        Some(json!({"labels": ["x"]})),
    )
    .await;
    assert_eq!(r.status, 200, "{}", r.text);
    ann.delete(&format!("/api/v1/accounts/{}/viewers/{ada_id}", s.a))
        .await;
    let r = bearer(
        &c,
        Method::PUT,
        &ada_path,
        &ada_token,
        Some(json!({"labels": ["y"]})),
    )
    .await;
    assert_eq!((r.status, r.code()), (404, "not_found"));
    // The super administrator's alike: made while Ann shared the account,
    // it reaches nothing once she stops.
    let root_id = my_id(root).await;
    let viewer = format!("/api/v1/accounts/{}/viewers/{root_id}", s.a);
    let r = ann.put(&viewer, json!({})).await;
    assert!(r.status < 300, "{}", r.text);
    let root_token = token(
        root,
        "Root's",
        &["catalog:read", "annotations:write"],
        &[&s.a],
        Some("root"),
    )
    .await;
    let root_path = format!("/api/v1/assets/{item}/annotations/root");
    let r = bearer(
        &c,
        Method::PUT,
        &root_path,
        &root_token,
        Some(json!({"labels": ["x"]})),
    )
    .await;
    assert_eq!(r.status, 200, "{}", r.text);
    ann.delete(&viewer).await;
    let r = bearer(
        &c,
        Method::PUT,
        &root_path,
        &root_token,
        Some(json!({"labels": ["y"]})),
    )
    .await;
    assert_eq!((r.status, r.code()), (404, "not_found"));
    // Shared again: the tagger, root's too, reaches it again.
    let r = ann.put(&viewer, json!({})).await;
    assert!(r.status < 300, "{}", r.text);

    // Deleted: gone from search; not deleted twice.
    let r = bearer(&c, Method::DELETE, &path, &tagger, None).await;
    assert_eq!(r.status, 204, "{}", r.text);
    assert!(list_ids(ann, "q=lantern").await.is_empty());
    let r = bearer(&c, Method::DELETE, &path, &tagger, None).await;
    assert_eq!(r.status, 404);
    drop(s.fake);
}

/// Checks a request's Standard Webhooks signature against `secret`.
fn signed_by(req: &icv_testkit::Captured, secret: &str) -> bool {
    use base64::Engine as _;
    use hmac::Mac as _;
    let (Some(id), Some(ts), Some(sig)) = (
        req.header("webhook-id"),
        req.header("webhook-timestamp"),
        req.header("webhook-signature"),
    ) else {
        return false;
    };
    let key = base64::engine::general_purpose::STANDARD
        .decode(secret.strip_prefix("whsec_").unwrap())
        .unwrap();
    let mut mac = hmac::Hmac::<sha2::Sha256>::new_from_slice(&key).unwrap();
    mac.update(format!("{id}.{ts}.{}", req.body).as_bytes());
    let want = format!(
        "v1,{}",
        base64::engine::general_purpose::STANDARD.encode(mac.finalize().into_bytes())
    );
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs();
    let fresh = ts.parse::<u64>().is_ok_and(|t| now.abs_diff(t) < 300);
    sig == want && fresh
}

fn bodies(c: &Capture) -> Vec<Value> {
    c.requests()
        .iter()
        .map(|r| serde_json::from_str(&r.body).unwrap())
        .collect()
}

fn of_type(c: &Capture, kind: &str) -> Vec<Value> {
    bodies(c)
        .into_iter()
        .filter(|b| b["type"] == kind)
        .collect()
}

async fn deliveries(c: &Client, hook: &str) -> Vec<Value> {
    let r = c.get(&format!("/api/v1/webhooks/{hook}/deliveries")).await;
    assert_eq!(r.status, 200, "{}", r.text);
    r.body["items"].as_array().unwrap().clone()
}

/// The log once it has `n` deliveries and none is still on its way. A
/// receiver can act on a request (record it, write labels) before its
/// answer reaches the service and the delivery is marked.
async fn settled_deliveries(c: &Client, hook: &str, n: usize) -> Vec<Value> {
    let settled = || async {
        let log = deliveries(c, hook).await;
        let done = log.len() == n
            && log
                .iter()
                .all(|d| d["state"] != "pending" && d["state"] != "delivering");
        done.then_some(log)
    };
    assert!(
        eventually(PATIENCE, || async { settled().await.is_some() }).await,
        "{:?}",
        deliveries(c, hook).await
    );
    settled().await.unwrap()
}

async fn hook_status(c: &Client, hook: &str) -> String {
    let r = c.get("/api/v1/webhooks").await;
    r.body["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|h| h["id"] == hook)
        .map(|h| h["status"].as_str().unwrap().to_owned())
        .unwrap()
}

#[tokio::test]
async fn webhooks_are_signed_scoped_retried_and_logged() {
    let s = linked(8, |o| {
        o.webhook_retry = icv_catalog::RetryPolicy {
            max_attempts: 3,
            base_delay_ms: 60_000,
            max_delay_ms: 600_000,
        };
    })
    .await;
    let root = &s.root;
    let receiver = Capture::start();
    let batch_receiver = Capture::start();
    let url = format!("{}/hook", receiver.base());
    // The super administrator, like anyone, chooses only accounts shared
    // with them: Ann and Bob share theirs.
    let r = root
        .post(
            "/api/v1/webhooks",
            json!({"name": "x", "url": url, "accounts": [s.a], "events": ["asset.added"]}),
        )
        .await;
    assert_eq!(
        (r.status, r.code()),
        (403, "integration.account_not_visible"),
        "{}",
        r.text
    );
    share_with_root(&s).await;

    // What a request must hold.
    let r = root
        .post(
            "/api/v1/webhooks",
            json!({"name": "", "url": "ftp://x", "events": [], "accounts": []}),
        )
        .await;
    assert_eq!(r.status, 422);
    let f = &r.body["fields"];
    assert_eq!(f["name"]["code"], "name.required");
    assert_eq!(f["url"]["code"], "webhook.url_invalid");
    assert_eq!(f["events"]["code"], "webhook.events_required");
    assert_eq!(f["accounts"]["code"], "integration.accounts_required");
    let r = root
        .post(
            "/api/v1/webhooks",
            json!({"name": "x", "url": "https://user:pw@example.invalid/", "events": ["nope"],
                   "accounts": [s.a]}),
        )
        .await;
    assert_eq!(r.body["fields"]["url"]["code"], "webhook.url_invalid");
    assert_eq!(r.body["fields"]["events"]["code"], "value.invalid");

    // One webhook per photo for Ann's account, one batch webhook for both.
    let r = root
        .post(
            "/api/v1/webhooks",
            json!({"name": "Tagger", "url": url, "accounts": [s.a],
                   "events": ["sync.completed", "asset.added"], "mediaKinds": ["photo"]}),
        )
        .await;
    assert_eq!(r.status, 201, "{}", r.text);
    let secret = r.body["secret"].as_str().unwrap().to_owned();
    assert!(secret.starts_with("whsec_"));
    let hook = r.body["webhook"]["id"].as_str().unwrap().to_owned();
    assert_eq!(r.body["webhook"]["status"], "idle");
    assert_eq!(
        r.body["webhook"]["events"],
        json!(["asset.added", "sync.completed"])
    );
    assert_eq!(r.body["webhook"]["mediaKinds"], json!(["photo"]));
    assert_eq!(r.body["webhook"]["createdBy"], my_id(root).await);
    let r = root
        .post(
            "/api/v1/webhooks",
            json!({"name": "Nightly", "url": format!("{}/batch", batch_receiver.base()),
                   "accounts": [s.a, s.b], "events": ["asset.added", "sync.completed"],
                   "batch": true}),
        )
        .await;
    assert_eq!(r.status, 201, "{}", r.text);
    let batch_secret = r.body["secret"].as_str().unwrap().to_owned();
    assert!(
        !root
            .get("/api/v1/webhooks")
            .await
            .text
            .contains(&secret[6..])
    );

    sync_both(&s).await;
    // Ann's photos (not her videos, not hidden ones, not Bob's), then the
    // run.
    let ann_photos: Vec<String> = {
        let r = s
            .ann
            .get(&format!(
                "/api/v1/library/assets?accounts={}&kind=photo&limit=500",
                s.a
            ))
            .await;
        r.body["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|i| i["id"].as_str().unwrap().to_owned())
            .collect()
    };
    assert!(!ann_photos.is_empty());
    assert!(
        eventually(PATIENCE, || async {
            of_type(&receiver, "sync.completed").len() == 1
                && of_type(&receiver, "asset.added").len() == ann_photos.len()
        })
        .await,
        "{:?}",
        bodies(&receiver)
    );
    let mut added: Vec<String> = of_type(&receiver, "asset.added")
        .iter()
        .map(|b| {
            assert_eq!(b["accountId"], s.a);
            assert_eq!(b["data"]["asset"]["kind"], "photo");
            assert_eq!(b["data"]["asset"]["accountId"], s.a);
            assert!(b["data"]["asset"]["files"][0]["path"].is_string());
            b["data"]["asset"]["id"].as_str().unwrap().to_owned()
        })
        .collect();
    added.sort();
    let mut want = ann_photos.clone();
    want.sort();
    assert_eq!(added, want);
    for req in receiver.requests() {
        assert_eq!(req.method, "POST");
        assert_eq!(req.path, "/hook");
        assert_eq!(req.header("content-type"), Some("application/json"));
        assert!(signed_by(&req, &secret), "{req:?}");
        assert!(!signed_by(&req, &batch_secret));
        let b: Value = serde_json::from_str(&req.body).unwrap();
        assert_eq!(req.header("webhook-id"), b["id"].as_str());
    }
    // The batch webhook hears of the runs only, each with what it added.
    assert!(
        eventually(PATIENCE, || async {
            of_type(&batch_receiver, "sync.completed").len() == 2
        })
        .await
    );
    assert!(of_type(&batch_receiver, "asset.added").is_empty());
    let run = of_type(&batch_receiver, "sync.completed")
        .into_iter()
        .find(|b| b["accountId"] == s.a)
        .unwrap();
    assert!(!run["data"]["addedAssets"].as_array().unwrap().is_empty());
    assert!(
        batch_receiver
            .requests()
            .iter()
            .all(|r| signed_by(r, &batch_secret))
    );

    // The log and the status.
    let log = settled_deliveries(root, &hook, ann_photos.len() + 1).await;
    assert!(
        log.iter().all(|d| d["state"] == "delivered"
            && d["attempts"] == 1
            && d["lastStatus"] == 200
            && d["durationMs"].is_number()),
        "{log:?}"
    );
    assert_eq!(hook_status(root, &hook).await, "ok");

    // A failing receiver: the test is tried once; a real event again
    // after the wait.
    receiver.answer(500);
    let r = root
        .post_empty(&format!("/api/v1/webhooks/{hook}/test"))
        .await;
    assert_eq!(r.status, 202, "{}", r.text);
    assert_eq!(r.body["eventKind"], "webhook.test");
    let test_id = r.body["id"].as_str().unwrap().to_owned();
    assert!(
        eventually(PATIENCE, || async {
            deliveries(root, &hook).await[0]["state"] == "failed"
        })
        .await
    );
    let d = &deliveries(root, &hook).await[0];
    assert_eq!(
        (d["id"].as_str(), d["attempts"].as_i64()),
        (Some(test_id.as_str()), Some(1))
    );
    assert_eq!(d["lastStatus"], 500);
    assert_eq!(d["responseExcerpt"], "{}");
    assert_eq!(hook_status(root, &hook).await, "failing");
    let test_body = of_type(&receiver, "webhook.test");
    assert_eq!(test_body.len(), 1);
    assert_eq!(test_body[0]["data"]["webhookId"], hook);
    assert!(of_type(&batch_receiver, "webhook.test").is_empty());
    // A new run fails once, waits, and goes through.
    sync_now(&s.ann, &s.a).await;
    settled(&s.ann, &s.a, "ok").await;
    assert!(
        eventually(PATIENCE, || async {
            let d = &deliveries(root, &hook).await[0];
            d["eventKind"] == "sync.completed" && d["state"] == "pending" && d["attempts"] == 1
        })
        .await
    );
    let d = &deliveries(root, &hook).await[0];
    assert!(d["nextAttemptAt"].is_string(), "{d}");
    receiver.answer(200);
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(deliveries(root, &hook).await[0]["state"], "pending");
    s.t.advance(Duration::from_secs(61));
    assert!(
        eventually(PATIENCE, || async {
            let d = &deliveries(root, &hook).await[0];
            d["state"] == "delivered" && d["attempts"] == 2
        })
        .await
    );
    let runs = of_type(&receiver, "sync.completed");
    assert_eq!(runs.len(), 3);
    assert_eq!(runs[1]["id"], runs[2]["id"], "a retry is the same event");
    assert_eq!(hook_status(root, &hook).await, "ok");

    // Resent: the same delivery and event, from 0 tries.
    let first = deliveries(root, &hook).await.last().unwrap().clone();
    let r = root
        .post_empty(&format!(
            "/api/v1/webhooks/{hook}/deliveries/{}/resend",
            first["id"].as_str().unwrap()
        ))
        .await;
    assert_eq!(r.status, 202, "{}", r.text);
    assert_eq!(r.body["id"], first["id"]);
    assert!(
        eventually(PATIENCE, || async {
            receiver
                .requests()
                .iter()
                .filter(|q| q.header("webhook-id") == first["eventId"].as_str())
                .count()
                == 2
        })
        .await
    );
    let r = root
        .post_empty(&format!("/api/v1/webhooks/{hook}/deliveries/999999/resend"))
        .await;
    assert_eq!(r.status, 404);

    // Changes: another administrator without the account may rename it,
    // not point it elsewhere or widen it.
    let (ada, _) = s.t.user(root, "ada", "admin").await;
    let r = ada
        .patch(
            &format!("/api/v1/webhooks/{hook}"),
            json!({"name": "Renamed"}),
        )
        .await;
    assert_eq!(
        (r.status, r.body["name"].clone()),
        (200, json!("Renamed")),
        "{}",
        r.text
    );
    let r = ada
        .patch(
            &format!("/api/v1/webhooks/{hook}"),
            json!({"url": "http://198.51.100.7/elsewhere"}),
        )
        .await;
    assert_eq!(
        (r.status, r.code()),
        (403, "integration.account_not_visible")
    );
    let r = ada
        .patch(
            &format!("/api/v1/webhooks/{hook}"),
            json!({"accounts": [s.a, s.b]}),
        )
        .await;
    assert_eq!(
        (r.status, r.code()),
        (403, "integration.account_not_visible")
    );
    let r = root
        .patch(
            &format!("/api/v1/webhooks/{hook}"),
            json!({"enabled": false}),
        )
        .await;
    assert_eq!(r.body["status"], "disabled");
    let r = root
        .patch(
            &format!("/api/v1/webhooks/{hook}"),
            json!({"enabled": true, "events": ["asset.added"], "mediaKinds": []}),
        )
        .await;
    assert_eq!(r.body["events"], json!(["asset.added"]));
    assert_eq!(r.body["mediaKinds"], json!([]));
    assert_ne!(r.body["status"], "disabled");
    // Who may set webhooks up at all.
    assert_eq!(s.ann.get("/api/v1/webhooks").await.status, 403);

    // The audit log words every change.
    let audit = root.get("/api/v1/audit?action=integration.update").await;
    assert_eq!(
        audit.body["items"][0]["message"],
        "{actor} changed a webhook."
    );
    let audit = root.get("/api/v1/audit?action=integration.disable").await;
    assert_eq!(
        audit.body["items"][0]["message"],
        "{actor} turned off a webhook."
    );

    // Removed with its log.
    let r = root.delete(&format!("/api/v1/webhooks/{hook}")).await;
    assert_eq!(r.status, 204);
    let r = root
        .get(&format!("/api/v1/webhooks/{hook}/deliveries"))
        .await;
    assert_eq!(r.status, 404);
    let r = root.delete(&format!("/api/v1/webhooks/{hook}")).await;
    assert_eq!(r.status, 404);
    let audit = root.get("/api/v1/audit?action=integration.delete").await;
    assert_eq!(
        audit.body["items"][0]["message"],
        "{actor} removed a webhook."
    );
    drop(s.fake);
}

#[tokio::test]
async fn events_are_pulled_after_a_cursor_within_the_callers_reach() {
    let s = linked(10, |_| {}).await;
    share_with_root(&s).await;
    let root = &s.root;
    let reader = token(root, "Puller", &["catalog:read"], &[&s.a], None).await;
    let files_only = token(root, "Files", &["files:read"], &[&s.a], None).await;
    let c = s.t.client();
    // Starting from now: nothing yet, a cursor to go on from.
    let r = bearer(
        &c,
        Method::GET,
        "/api/v1/integrations/events?after=now",
        &reader,
        None,
    )
    .await;
    assert_eq!(r.status, 200, "{}", r.text);
    assert!(r.body["items"].as_array().unwrap().is_empty());
    let start = r.body["next"].as_str().unwrap().to_owned();
    sync_both(&s).await;

    // In pages of three, oldest first, every one of Ann's account.
    let mut seen: Vec<Value> = Vec::new();
    let mut after = start.clone();
    loop {
        let r = bearer(
            &c,
            Method::GET,
            &format!("/api/v1/integrations/events?after={after}&limit=3"),
            &reader,
            None,
        )
        .await;
        assert_eq!(r.status, 200, "{}", r.text);
        let items = r.body["items"].as_array().unwrap().clone();
        after = r.body["next"].as_str().unwrap().to_owned();
        let done = items.len() < 3;
        seen.extend(items);
        if done {
            break;
        }
    }
    assert!(seen.iter().all(|e| e["accountId"] == s.a));
    let cursors: Vec<i64> = seen
        .iter()
        .map(|e| e["cursor"].as_str().unwrap().parse().unwrap())
        .collect();
    assert!(cursors.windows(2).all(|w| w[0] < w[1]));
    let ann_visible = list_ids(&s.ann, &format!("accounts={}", s.a)).await;
    let added: Vec<&Value> = seen.iter().filter(|e| e["type"] == "asset.added").collect();
    assert_eq!(added.len(), ann_visible.len(), "hidden photos are left out");
    assert_eq!(seen.last().unwrap()["type"], "sync.completed");
    // Nothing newer: the same cursor comes back.
    let r = bearer(
        &c,
        Method::GET,
        &format!("/api/v1/integrations/events?after={after}"),
        &reader,
        None,
    )
    .await;
    assert!(r.body["items"].as_array().unwrap().is_empty());
    assert_eq!(r.body["next"], after);
    // The same events as a webhook would get, ids and all.
    let first = &seen[0];
    assert!(first["id"].as_str().unwrap().starts_with("evt_"));
    assert!(first["createdAt"].is_string());

    // A session pulls its own accounts' events; Bob never sees Ann's.
    let r = s
        .bob
        .get(&format!(
            "/api/v1/integrations/events?after={start}&limit=1000"
        ))
        .await;
    assert_eq!(r.status, 200, "{}", r.text);
    let bobs = r.body["items"].as_array().unwrap();
    assert!(!bobs.is_empty());
    assert!(bobs.iter().all(|e| e["accountId"] == s.b));
    // Without catalog:read, nothing; a bad cursor is refused.
    let r = bearer(
        &c,
        Method::GET,
        "/api/v1/integrations/events",
        &files_only,
        None,
    )
    .await;
    assert_eq!(r.status, 403, "{}", r.text);
    let r = bearer(
        &c,
        Method::GET,
        "/api/v1/integrations/events?after=x",
        &reader,
        None,
    )
    .await;
    assert_eq!(r.status, 422);
    drop(s.fake);
}

/// The whole round trip with the example tagger: photos backed up from
/// (the stand-in for) iCloud go out as webhooks, the tagger reads each one
/// with its token and writes labels back, and the album site's search
/// finds them; a photo added later takes the same way.
#[tokio::test]
async fn new_photos_reach_the_example_tagger_and_its_labels_are_searchable() {
    let s = linked(8, |_| {}).await;
    share_with_root(&s).await;
    let root = &s.root;
    let secret_token = token(
        root,
        "Example tagger",
        &["catalog:read", "annotations:write"],
        &[&s.a],
        Some("example-tagger"),
    )
    .await;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let r = root
        .post(
            "/api/v1/webhooks",
            json!({"name": "Example tagger",
                   "url": format!("http://{}/webhook", listener.local_addr().unwrap()),
                   "events": ["asset.added"], "accounts": [s.a]}),
        )
        .await;
    assert_eq!(r.status, 201, "{}", r.text);
    let hook = r.body["webhook"]["id"].as_str().unwrap().to_owned();
    let tagger = icv_example_tagger::Tagger::new(icv_example_tagger::Config {
        vault_url: s.t.base.clone(),
        token: secret_token,
        secret: r.body["secret"].as_str().unwrap().to_owned(),
        namespace: "example-tagger".into(),
    });
    tokio::spawn(async move {
        axum::serve(listener, icv_example_tagger::router(tagger))
            .await
            .unwrap();
    });

    sync_both(&s).await;
    let mut ann_items = list_ids(&s.ann, &format!("accounts={}", s.a)).await;
    ann_items.sort();
    assert!(!ann_items.is_empty());
    let tagged = || async {
        let mut v = list_ids(&s.ann, "annotationSource=example-tagger").await;
        v.sort();
        v
    };
    assert!(
        eventually(PATIENCE, || async { tagged().await == ann_items }).await,
        "tagged {:?} of {ann_items:?}",
        tagged().await
    );
    // The labels are on the items and in the search.
    let d = s.ann.get(&format!("/api/v1/assets/{}", ann_items[0])).await;
    let note = d.body["annotations"]
        .as_array()
        .unwrap()
        .iter()
        .find(|n| n["namespace"] == "example-tagger")
        .unwrap()
        .clone();
    assert_eq!(note["source"], "Example tagger");
    let labels: Vec<String> = note["body"]["labels"]
        .as_array()
        .unwrap()
        .iter()
        .map(|l| l.as_str().unwrap().to_owned())
        .collect();
    assert!(labels.contains(&"2024".to_owned()), "{labels:?}");
    let found = list_ids(&s.ann, "q=2024").await;
    assert_eq!(found.len(), ann_items.len());
    // Only Ann's account was given to the tagger.
    assert!(
        list_ids(&s.bob, "annotationSource=example-tagger")
            .await
            .is_empty()
    );
    assert!(list_ids(&s.bob, "q=2024").await.is_empty());

    // A photo taken in 2020 arrives: tagged, and found by its year.
    s.fake.add(500, icv_testkit::NewItem::photo(500));
    assert!(list_ids(&s.ann, "q=2020").await.is_empty());
    sync_now(&s.ann, &s.a).await;
    settled(&s.ann, &s.a, "ok").await;
    assert!(
        eventually(PATIENCE, || async {
            list_ids(&s.ann, "q=2020").await.len() == 1
        })
        .await
    );
    let new = list_ids(&s.ann, "q=2020").await.remove(0);
    assert!(!ann_items.contains(&new));
    let sug = s.ann.get("/api/v1/search/suggestions?q=2020").await;
    assert_eq!(sug.body["labels"][0]["name"], "2020", "{}", sug.text);
    // Every delivery went through once (the tagger writes its labels
    // before it answers: the last may still be on its way).
    let log = settled_deliveries(root, &hook, ann_items.len() + 1).await;
    assert!(
        log.iter()
            .all(|d| d["state"] == "delivered" && d["attempts"] == 1),
        "{log:?}"
    );
}
