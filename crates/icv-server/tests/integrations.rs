//! Integrations: API tokens (made once, kept as a hash, bounded by their
//! creator), annotations written back with them, webhooks and their
//! deliveries, and the events an analysis service can pull.

mod common;

use std::time::Duration;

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

    // The super administrator sees every account and may give one.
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
