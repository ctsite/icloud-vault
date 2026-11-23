//! Who may call what: every route of the API against nobody, a plain
//! user, an administrator without grants, the super administrator, an API
//! token, and a session still waiting for its second factor. The table
//! must name every route of the OpenAPI description, so a new route cannot
//! be added without saying who may call it.
//!
//! Also: what principals see of each other (accounts, notifications,
//! sessions).

mod common;

use std::collections::BTreeSet;

use common::*;
use icv_catalog::{AccountId, Actor, NewApiToken, TokenScope, UserId};
use reqwest::Method;
use serde_json::{Value, json};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Who {
    /// Anyone, signed in or not.
    Public,
    /// The browser waiting for its second factor (signed-in users get a
    /// conflict; nobody and tokens are refused).
    Pending,
    /// Any signed-in user.
    User,
    /// Administrators (and the super administrator).
    Admin,
    /// The super administrator.
    SuperAdmin,
    /// Signed-in users and API tokens.
    UserOrToken,
}

struct Route {
    method: Method,
    path: &'static str,
    who: Who,
    /// A request body that changes nothing important when allowed.
    body: Option<Value>,
}

fn route(method: Method, path: &'static str, who: Who, body: Option<Value>) -> Route {
    Route {
        method,
        path,
        who,
        body,
    }
}

fn table() -> Vec<Route> {
    use Who::*;
    let pw = || Some(json!({"password": "not the password"}));
    vec![
        route(Method::GET, "/api/v1/session", Public, None),
        route(
            Method::POST,
            "/api/v1/session",
            Public,
            Some(json!({"username": "nobody", "password": "x"})),
        ),
        route(Method::DELETE, "/api/v1/session", Public, None),
        route(
            Method::POST,
            "/api/v1/session/mfa",
            Pending,
            Some(json!({"code": "000000"})),
        ),
        route(Method::POST, "/api/v1/session/elevate", User, pw()),
        route(Method::GET, "/api/v1/setup", Public, None),
        route(
            Method::POST,
            "/api/v1/setup",
            Public,
            Some(json!({"code": "x", "username": "x", "display_name": "x", "password": "x"})),
        ),
        route(
            Method::POST,
            "/api/v1/setup/verify",
            Public,
            Some(json!({"code": "x"})),
        ),
        route(Method::GET, "/api/v1/me", User, None),
        route(Method::PATCH, "/api/v1/me", User, Some(json!({}))),
        route(
            Method::POST,
            "/api/v1/me/password",
            User,
            Some(json!({"current_password": "not it", "new_password": "x"})),
        ),
        route(Method::GET, "/api/v1/me/sessions", User, None),
        route(Method::DELETE, "/api/v1/me/sessions", User, None),
        route(Method::DELETE, "/api/v1/me/sessions/{id}", User, None),
        route(Method::POST, "/api/v1/me/totp", User, pw()),
        route(
            Method::POST,
            "/api/v1/me/totp/confirm",
            User,
            Some(json!({"code": "000000"})),
        ),
        route(Method::POST, "/api/v1/me/totp/disable", User, pw()),
        route(Method::POST, "/api/v1/me/totp/recovery-codes", User, pw()),
        route(Method::GET, "/api/v1/users", Admin, None),
        route(
            Method::POST,
            "/api/v1/users",
            Admin,
            Some(json!({"username": "", "display_name": "x", "role": "user"})),
        ),
        route(Method::GET, "/api/v1/users/{id}", Admin, None),
        route(Method::PATCH, "/api/v1/users/{id}", Admin, Some(json!({}))),
        route(Method::DELETE, "/api/v1/users/{id}", Admin, None),
        route(
            Method::POST,
            "/api/v1/users/{id}/password",
            Admin,
            Some(json!({"password": "short"})),
        ),
        route(Method::DELETE, "/api/v1/users/{id}/totp", Admin, None),
        route(Method::DELETE, "/api/v1/users/{id}/sessions", Admin, None),
        route(Method::GET, "/api/v1/super-admin", User, None),
        route(
            Method::POST,
            "/api/v1/super-admin/transfer",
            SuperAdmin,
            Some(json!({"user_id": 999_999, "password": "not the password"})),
        ),
        route(Method::GET, "/api/v1/settings", Admin, None),
        route(Method::PATCH, "/api/v1/settings", Admin, Some(json!({}))),
        route(Method::GET, "/api/v1/instance", Public, None),
        route(Method::GET, "/api/v1/settings/network", Admin, None),
        route(
            Method::PUT,
            "/api/v1/settings/network",
            Admin,
            Some(json!({"http_port": 0, "redirect_http_to_https": true})),
        ),
        route(
            Method::POST,
            "/api/v1/settings/network/validate",
            Admin,
            Some(json!({"certificate_path": "/nonexistent", "private_key_path": "/nonexistent"})),
        ),
        route(Method::GET, "/api/v1/audit", Admin, None),
        route(Method::GET, "/api/v1/notifications", User, None),
        route(
            Method::POST,
            "/api/v1/notifications/read",
            User,
            Some(json!({"ids": [999_999]})),
        ),
        route(Method::GET, "/api/v1/stream", User, None),
        route(Method::GET, "/api/v1/health", Public, None),
        route(Method::GET, "/api/v1/openapi.json", Public, None),
        route(Method::GET, "/api/v1/whoami", UserOrToken, None),
        route(
            Method::POST,
            "/api/v1/password/strength",
            Public,
            Some(json!({"password": "x"})),
        ),
    ]
}

/// Codes that mean "not you".
const DENIALS: &[&str] = &[
    "unauthenticated",
    "forbidden",
    "token_not_accepted",
    "mfa_required",
    "invalid_token",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum As {
    Anonymous,
    Pending,
    User,
    Admin,
    SuperAdmin,
    Token,
}

fn allowed(who: Who, as_: As) -> bool {
    match who {
        Who::Public => true,
        // Signed-in users are told they are signed in already (409).
        Who::Pending => matches!(as_, As::Pending | As::User | As::Admin | As::SuperAdmin),
        Who::User => matches!(as_, As::User | As::Admin | As::SuperAdmin),
        Who::Admin => matches!(as_, As::Admin | As::SuperAdmin),
        Who::SuperAdmin => as_ == As::SuperAdmin,
        Who::UserOrToken => matches!(as_, As::User | As::Admin | As::SuperAdmin | As::Token),
    }
}

async fn call(c: &Client, r: &Route, id: i64, bearer: Option<&str>) -> (u16, String) {
    let path = r.path.replace("{id}", &id.to_string());
    let mut req = c.request(r.method.clone(), &path);
    if let Some(b) = &r.body {
        req = req.json(b);
    }
    if let Some(t) = bearer {
        req = req.bearer_auth(t);
    }
    if r.path == "/api/v1/stream" {
        // Only the status: the stream itself does not end.
        let res = req.send().await.unwrap();
        let status = res.status().as_u16();
        let code = if status == 200 {
            String::new()
        } else {
            let v: Value = res.json().await.unwrap_or(Value::Null);
            v["code"].as_str().unwrap_or("").to_owned()
        };
        return (status, code);
    }
    let res = c.raw(req).await;
    (res.status, res.code().to_owned())
}

#[tokio::test]
async fn every_route_against_every_kind_of_caller() {
    let t = TestServer::start().await;
    let root = t.setup().await;
    let (admin, _) = t.user(&root, "ada", "admin").await;
    let (user, user_id) = t.user(&root, "ann", "user").await;
    // A user with a second factor, signed in only half way.
    let (bob, _) = t.user(&root, "bob", "user").await;
    let r = bob
        .post("/api/v1/me/totp", json!({"password": PASSWORD}))
        .await;
    let secret = icv_server::totp::decode_secret(r.body["secret"].as_str().unwrap()).unwrap();
    let step = icv_server::totp::step_at(icv_catalog::time::now_ms());
    bob.post(
        "/api/v1/me/totp/confirm",
        json!({"code": format!("{:06}", icv_server::totp::code_at(&secret, step))}),
    )
    .await;
    let pending = t.client();
    let r = pending
        .post(
            "/api/v1/session",
            json!({"username": "bob", "password": PASSWORD}),
        )
        .await;
    assert_eq!(r.body["state"], "mfa_required");
    // An API token over one account.
    let acc = t.account(user_id, "family");
    let root_id = root.get("/api/v1/me").await.body["user"]["id"]
        .as_i64()
        .unwrap();
    let (token, hash, hint) = icv_server::auth::new_api_token();
    t.catalog
        .writer()
        .unwrap()
        .create_api_token(
            &Actor::user(UserId::new(root_id)),
            &NewApiToken {
                name: "tagger",
                token_hash: &hash,
                hint: Some(&hint),
                scopes: &[TokenScope::CatalogRead],
                accounts: &[AccountId::new(acc)],
                namespace: None,
                expires_at: None,
            },
            0,
        )
        .unwrap();
    let anonymous = t.client();
    let token_client = t.client();

    // Every route of the description is in the table, and only those.
    let doc: Value = anonymous.get("/api/v1/openapi.json").await.body;
    let mut documented = BTreeSet::new();
    for (path, ops) in doc["paths"].as_object().unwrap() {
        for method in ops.as_object().unwrap().keys() {
            if ["get", "post", "put", "patch", "delete"].contains(&method.as_str()) {
                documented.insert((method.to_uppercase(), path.clone()));
            }
        }
    }
    let routes = table();
    let tabled: BTreeSet<(String, String)> = routes
        .iter()
        .map(|r| (r.method.as_str().to_owned(), r.path.to_owned()))
        .collect();
    assert_eq!(
        documented, tabled,
        "the permission table and the API differ"
    );

    // Denials first (they change nothing), then the allowed calls. A
    // target id that does not exist keeps the allowed calls harmless.
    let callers: Vec<(As, &Client, Option<&str>)> = vec![
        (As::Anonymous, &anonymous, None),
        (As::Pending, &pending, None),
        (As::Token, &token_client, Some(token.as_str())),
        (As::User, &user, None),
        (As::Admin, &admin, None),
        (As::SuperAdmin, &root, None),
    ];
    let mut failures = Vec::new();
    for pass_allowed in [false, true] {
        for r in &routes {
            // Signing out is checked last, by itself.
            if r.method == Method::DELETE && r.path == "/api/v1/session" && pass_allowed {
                continue;
            }
            for (as_, c, bearer) in &callers {
                let ok = allowed(r.who, *as_);
                if ok != pass_allowed {
                    continue;
                }
                let (status, code) = call(c, r, 999_999, *bearer).await;
                let denied = DENIALS.contains(&code.as_str());
                if ok == denied {
                    failures.push(format!(
                        "{} {} as {as_:?}: {status} {code} (expected {})",
                        r.method,
                        r.path,
                        if ok { "allowed" } else { "denied" }
                    ));
                }
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
    for (_, c, bearer) in &callers {
        let mut req = c.request(Method::DELETE, "/api/v1/session");
        if let Some(t) = bearer {
            req = req.bearer_auth(t);
        }
        assert_eq!(c.raw(req).await.status, 204);
    }
    // A bad bearer token is refused outright, also on public routes it
    // would not need.
    let r = anonymous
        .raw(
            anonymous
                .request(Method::GET, "/api/v1/whoami")
                .bearer_auth("icv_not-a-token"),
        )
        .await;
    assert_eq!((r.status, r.code()), (401, "invalid_token"));
}

#[tokio::test]
async fn principals_see_only_their_own_accounts_and_notifications() {
    let t = TestServer::start().await;
    let root = t.setup().await;
    let root_id = root.get("/api/v1/me").await.body["user"]["id"]
        .as_i64()
        .unwrap();
    let (admin, admin_id) = t.user(&root, "ada", "admin").await;
    let (ann, ann_id) = t.user(&root, "ann", "user").await;
    let (bob, bob_id) = t.user(&root, "bob", "user").await;
    let a = t.account(ann_id, "ann-photos");
    let b = t.account(bob_id, "bob-photos");
    let accounts = |c: &Client| {
        let c = c.clone();
        async move {
            c.get("/api/v1/whoami").await.body["accounts"]
                .as_array()
                .unwrap()
                .iter()
                .map(|v| v.as_i64().unwrap())
                .collect::<Vec<_>>()
        }
    };
    assert_eq!(accounts(&ann).await, vec![a]);
    assert_eq!(accounts(&bob).await, vec![b]);
    // An administrator sees no photos without a grant of their own.
    assert_eq!(accounts(&admin).await, Vec::<i64>::new());
    // The super administrator sees all.
    assert_eq!(accounts(&root).await, vec![a, b]);
    // A token reaches no further than its creator: an administrator
    // without a grant cannot make one for ann's account at all.
    let (_, hash, _) = icv_server::auth::new_api_token();
    let refused = t.catalog.writer().unwrap().create_api_token(
        &Actor::user(UserId::new(admin_id)),
        &NewApiToken {
            name: "x",
            token_hash: &hash,
            hint: None,
            scopes: &[TokenScope::CatalogRead],
            accounts: &[AccountId::new(a)],
            namespace: None,
            expires_at: None,
        },
        0,
    );
    assert!(refused.is_err());
    let (token, hash, _) = icv_server::auth::new_api_token();
    t.catalog
        .writer()
        .unwrap()
        .create_api_token(
            &Actor::user(UserId::new(root_id)),
            &NewApiToken {
                name: "tagger",
                token_hash: &hash,
                hint: None,
                scopes: &[TokenScope::CatalogRead],
                accounts: &[AccountId::new(a)],
                namespace: None,
                expires_at: None,
            },
            0,
        )
        .unwrap();
    let tc = t.client();
    let r = tc
        .raw(
            tc.request(Method::GET, "/api/v1/whoami")
                .bearer_auth(token.as_str()),
        )
        .await;
    assert_eq!(r.body["kind"], "token");
    assert_eq!(r.body["accounts"], json!([a]));
    assert_eq!(r.body["token"]["scopes"], json!(["catalog:read"]));
    // Bearer tokens open no session routes.
    let r = tc
        .raw(
            tc.request(Method::GET, "/api/v1/me")
                .bearer_auth(token.as_str()),
        )
        .await;
    assert_eq!((r.status, r.code()), (403, "token_not_accepted"));

    // A notification about ann's account reaches ann and the
    // administrators, not bob.
    t.catalog
        .writer()
        .unwrap()
        .notify_account(
            AccountId::new(a),
            "account.needs_reauth",
            "warning",
            &json!({}),
            0,
        )
        .unwrap();
    let ids = |c: &Client| {
        let c = c.clone();
        async move {
            c.get("/api/v1/notifications").await.body["items"]
                .as_array()
                .unwrap()
                .iter()
                .map(|n| n["id"].as_i64().unwrap())
                .collect::<Vec<_>>()
        }
    };
    let anns = ids(&ann).await;
    assert_eq!(anns.len(), 1);
    assert_eq!(ids(&bob).await.len(), 0);
    assert_eq!(ids(&admin).await.len(), 1);
    // Bob cannot mark ann's as read.
    let r = bob
        .post("/api/v1/notifications/read", json!({"ids": anns}))
        .await;
    assert_eq!(r.body["count"], 0);
    assert_eq!(
        ann.get("/api/v1/notifications").await.body["unread_count"],
        1
    );
    let r = ann
        .post("/api/v1/notifications/read", json!({"ids": anns}))
        .await;
    assert_eq!(r.body["count"], 1);
    // Users cannot read other users.
    assert_eq!(
        bob.get(&format!("/api/v1/users/{ann_id}")).await.status,
        403
    );
}
