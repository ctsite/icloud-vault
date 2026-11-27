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
    for (c, acc) in [(&ann, &a), (&bob, &b)] {
        sync_now(c, acc).await;
        settled(c, acc, "ok").await;
    }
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

    // Deleted: gone from search; not deleted twice.
    let r = bearer(&c, Method::DELETE, &path, &tagger, None).await;
    assert_eq!(r.status, 204, "{}", r.text);
    assert!(list_ids(ann, "q=lantern").await.is_empty());
    let r = bearer(&c, Method::DELETE, &path, &tagger, None).await;
    assert_eq!(r.status, 404);
    drop(s.fake);
}
