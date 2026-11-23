//! Signing in and out, throttling and locks, the second factor, recovery
//! codes, confirming the password, sessions, CSRF.

mod common;

use std::time::Duration;

use common::*;
use icv_server::totp;
use reqwest::Method;
use serde_json::json;

fn code(secret: &[u8], offset: i64) -> String {
    let step = totp::step_at(icv_catalog::time::now_ms()) + offset;
    format!("{:06}", totp::code_at(secret, step))
}

/// Sets up a second factor for the signed-in client; returns the secret
/// and the recovery codes.
async fn enrol(c: &Client, password: &str) -> (Vec<u8>, Vec<String>) {
    let r = c
        .post("/api/v1/me/totp", json!({"password": password}))
        .await;
    assert_eq!(r.status, 200, "{}", r.text);
    let secret = totp::decode_secret(r.body["secret"].as_str().unwrap()).unwrap();
    assert!(
        r.body["otpauth_uri"]
            .as_str()
            .unwrap()
            .starts_with("otpauth://totp/")
    );
    let r = c
        .post("/api/v1/me/totp/confirm", json!({"code": code(&secret, 0)}))
        .await;
    assert_eq!(r.status, 200, "{}", r.text);
    let codes: Vec<String> = r.body["codes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap().to_owned())
        .collect();
    assert_eq!(codes.len(), 10);
    (secret, codes)
}

#[tokio::test]
async fn wrong_passwords_lock_the_user_and_unknown_names_look_the_same() {
    let t = TestServer::start_with(|o| {
        o.sign_in.lock_after = 3;
        o.sign_in.lock_for = Duration::from_secs(2);
    })
    .await;
    let root = t.setup().await;
    let (_, _) = t.user(&root, "ann", "user").await;
    let c = t.client();
    let wrong = |name: &'static str| {
        let c = c.clone();
        async move {
            c.post(
                "/api/v1/session",
                json!({"username": name, "password": "not the password"}),
            )
            .await
        }
    };
    let r = wrong("ann").await;
    assert_eq!((r.status, r.code()), (401, "invalid_credentials"));
    let unknown = wrong("nobody").await;
    assert_eq!(
        (unknown.status, unknown.code()),
        (401, "invalid_credentials")
    );
    assert_eq!(wrong("ann").await.status, 401);
    let r = wrong("ann").await;
    assert_eq!((r.status, r.code()), (429, "account_locked"));
    assert!(r.header("retry-after").is_some());
    // Locked: even the right password waits.
    let r = c
        .post(
            "/api/v1/session",
            json!({"username": "ann", "password": PASSWORD}),
        )
        .await;
    assert_eq!((r.status, r.code()), (429, "account_locked"));
    // Unknown names lock the same way.
    assert_eq!(wrong("nobody").await.status, 401);
    assert_eq!(wrong("nobody").await.code(), "account_locked");
    tokio::time::sleep(Duration::from_millis(2100)).await;
    c.sign_in("ann", PASSWORD).await;
    // The audit log has the failures and the lock, with the address.
    let r = root.get("/api/v1/audit?action=auth.locked").await;
    let items = r.body["items"].as_array().unwrap();
    assert_eq!(items.len(), 1);
    assert_eq!(items[0]["ip"], "127.0.0.1");
    let r = root.get("/api/v1/audit?action=auth.sign_in_failed").await;
    assert!(r.body["items"].as_array().unwrap().len() >= 3);
}

#[tokio::test]
async fn too_many_attempts_from_one_address_are_refused() {
    let t = TestServer::start_with(|o| {
        o.sign_in.per_ip = 4;
        o.sign_in.lock_after = 100;
    })
    .await;
    let _root = t.setup().await;
    let c = t.client();
    let mut codes = Vec::new();
    for i in 0..5 {
        let r = c
            .post(
                "/api/v1/session",
                json!({"username": format!("u{i}"), "password": "x"}),
            )
            .await;
        codes.push(r.status);
    }
    assert_eq!(codes, vec![401, 401, 401, 429, 429]);
}

#[tokio::test]
async fn csrf_tokens_and_cross_site_requests() {
    let t = TestServer::start().await;
    let root = t.setup().await;
    let token = root.csrf().unwrap();
    // Without the header.
    root.set_csrf(None);
    let r = root.patch("/api/v1/me", json!({"display_name": "R"})).await;
    assert_eq!((r.status, r.code()), (403, "csrf_failed"));
    // With a wrong one.
    root.set_csrf(Some("x".repeat(43)));
    let r = root.patch("/api/v1/me", json!({"display_name": "R"})).await;
    assert_eq!((r.status, r.code()), (403, "csrf_failed"));
    root.set_csrf(Some(token.clone()));
    let r = root.patch("/api/v1/me", json!({"display_name": "R"})).await;
    assert_eq!(r.status, 200, "{}", r.text);
    // From another site, even with the token.
    let r = root
        .raw(
            root.request(Method::PATCH, "/api/v1/me")
                .header("origin", "http://evil.example")
                .json(&json!({"display_name": "Evil"})),
        )
        .await;
    assert_eq!((r.status, r.code()), (403, "csrf_failed"));
    let r = root
        .raw(
            root.request(Method::POST, "/api/v1/session")
                .header("sec-fetch-site", "cross-site")
                .json(&json!({"username": "root", "password": ROOT_PASSWORD})),
        )
        .await;
    assert_eq!((r.status, r.code()), (403, "csrf_failed"));
    // A plain form post is not JSON.
    let r = root
        .raw(
            root.request(Method::POST, "/api/v1/session")
                .header("content-type", "application/x-www-form-urlencoded")
                .body("username=root&password=x"),
        )
        .await;
    assert_eq!((r.status, r.code()), (415, "unsupported_media_type"));
    // Reads need no token.
    root.set_csrf(None);
    assert_eq!(root.get("/api/v1/me").await.status, 200);
    // The token belongs to the session: another session's is refused.
    let other = t.client();
    other.sign_in("root", ROOT_PASSWORD).await;
    other.set_csrf(Some(token));
    let r = other
        .patch("/api/v1/me", json!({"display_name": "R"}))
        .await;
    assert_eq!((r.status, r.code()), (403, "csrf_failed"));
}

#[tokio::test]
async fn the_second_factor_from_setup_to_sign_in() {
    let t = TestServer::start().await;
    let root = t.setup().await;
    let (ann, ann_id) = t.user(&root, "ann", "user").await;
    // Setting up needs the password.
    let r = ann
        .post("/api/v1/me/totp", json!({"password": "wrong password"}))
        .await;
    assert_eq!((r.status, r.code()), (403, "wrong_password"));
    let (secret, recovery) = enrol(&ann, PASSWORD).await;
    // It cannot be replaced by starting over.
    let r = ann
        .post("/api/v1/me/totp", json!({"password": PASSWORD}))
        .await;
    assert_eq!((r.status, r.code()), (409, "totp_already_enabled"));
    // The secret is stored sealed, never in clear.
    let stored = t
        .catalog
        .reader()
        .unwrap()
        .totp_secret(icv_catalog::UserId::new(ann_id))
        .unwrap()
        .unwrap();
    assert!(
        !stored
            .secret
            .windows(secret.len())
            .any(|w| w == secret.as_slice())
    );
    assert!(stored.confirmed);

    // A new browser: password, then the code.
    let c = t.client();
    let r = c
        .post(
            "/api/v1/session",
            json!({"username": "ann", "password": PASSWORD}),
        )
        .await;
    assert_eq!(r.status, 200);
    assert_eq!(r.body["state"], "mfa_required");
    assert!(r.body["user"].is_null());
    let pending_cookie = r.header("set-cookie").unwrap().to_owned();
    // Nothing is readable while the code is due.
    let me = c.get("/api/v1/me").await;
    assert_eq!((me.status, me.code()), (401, "mfa_required"));
    // The code just used during setup is a replay.
    let r = c
        .post("/api/v1/session/mfa", json!({"code": code(&secret, 0)}))
        .await;
    assert_eq!((r.status, r.code()), (401, "invalid_code"));
    let r = c
        .post("/api/v1/session/mfa", json!({"code": "000000"}))
        .await;
    assert_eq!(r.status, 401);
    let r = c
        .post("/api/v1/session/mfa", json!({"code": code(&secret, 1)}))
        .await;
    assert_eq!(r.status, 200, "{}", r.text);
    assert_eq!(r.body["state"], "signed_in");
    let new_cookie = r.header("set-cookie").unwrap().to_owned();
    assert_ne!(cookie_token(&pending_cookie), cookie_token(&new_cookie));
    assert_eq!(c.get("/api/v1/me").await.status, 200);
    // The cookie from before the second factor is worth nothing now.
    let stale = raw_cookie_client(&t.base, cookie_token(&pending_cookie));
    assert_eq!(stale.get("/api/v1/me").await.status, 401);

    // A recovery code works once.
    let d = t.client();
    let r = d
        .post(
            "/api/v1/session",
            json!({"username": "ann", "password": PASSWORD}),
        )
        .await;
    assert_eq!(r.body["state"], "mfa_required");
    let r = d
        .post(
            "/api/v1/session/mfa",
            json!({"recovery_code": recovery[0].to_lowercase()}),
        )
        .await;
    assert_eq!(r.status, 200, "{}", r.text);
    let e = t.client();
    e.post(
        "/api/v1/session",
        json!({"username": "ann", "password": PASSWORD}),
    )
    .await;
    let r = e
        .post("/api/v1/session/mfa", json!({"recovery_code": recovery[0]}))
        .await;
    assert_eq!((r.status, r.code()), (401, "invalid_code"));

    // New recovery codes replace the old ones.
    let r = ann
        .post(
            "/api/v1/me/totp/recovery-codes",
            json!({"password": PASSWORD}),
        )
        .await;
    assert_eq!(r.status, 200);
    let r = e
        .post("/api/v1/session/mfa", json!({"recovery_code": recovery[1]}))
        .await;
    assert_eq!(r.code(), "invalid_code");

    // Removing it needs the password; then signing in needs no code.
    let r = ann
        .post(
            "/api/v1/me/totp/disable",
            json!({"password": "nope nope nope"}),
        )
        .await;
    assert_eq!(r.code(), "wrong_password");
    let r = ann
        .post("/api/v1/me/totp/disable", json!({"password": PASSWORD}))
        .await;
    assert_eq!(r.status, 204, "{}", r.text);
    let f = t.client();
    let r = f.sign_in("ann", PASSWORD).await;
    assert_eq!(r.body["state"], "signed_in");
}

#[tokio::test]
async fn wrong_codes_end_the_waiting_session() {
    let t = TestServer::start_with(|o| o.sign_in.lock_after = 50).await;
    let root = t.setup().await;
    let (ann, _) = t.user(&root, "ann", "user").await;
    enrol(&ann, PASSWORD).await;
    let c = t.client();
    c.post(
        "/api/v1/session",
        json!({"username": "ann", "password": PASSWORD}),
    )
    .await;
    for _ in 0..5 {
        let r = c
            .post("/api/v1/session/mfa", json!({"code": "111111"}))
            .await;
        assert_eq!(r.status, 401);
    }
    // The waiting session is gone.
    let r = c.get("/api/v1/session").await;
    assert_eq!(r.body["state"], "anonymous");
}

#[tokio::test]
async fn confirming_the_password_opens_the_hidden_area_for_a_while() {
    let t = TestServer::start_with(|o| o.sessions.elevation = Duration::from_secs(1)).await;
    let root = t.setup().await;
    let before = root.get("/api/v1/session").await;
    assert!(before.body["elevated_until"].is_null());
    let r = root
        .post(
            "/api/v1/session/elevate",
            json!({"password": "wrong wrong wrong"}),
        )
        .await;
    assert_eq!((r.status, r.code()), (403, "wrong_password"));
    let old_csrf = root.csrf().unwrap();
    let r = root
        .post(
            "/api/v1/session/elevate",
            json!({"password": ROOT_PASSWORD}),
        )
        .await;
    assert_eq!(r.status, 200, "{}", r.text);
    assert!(r.body["elevated_until"].is_string());
    // The session got a new token (and CSRF token).
    assert_ne!(root.csrf().unwrap(), old_csrf);
    let s = root.get("/api/v1/session").await;
    assert!(s.body["elevated_until"].is_string());
    tokio::time::sleep(Duration::from_millis(1200)).await;
    let s = root.get("/api/v1/session").await;
    assert!(s.body["elevated_until"].is_null());
}

#[tokio::test]
async fn sessions_end_when_idle_or_old() {
    let t = TestServer::start_with(|o| {
        o.sessions.idle = Duration::from_secs(1);
        o.sessions.absolute = Duration::from_secs(60);
    })
    .await;
    let root = t.setup().await;
    assert_eq!(root.get("/api/v1/me").await.status, 200);
    tokio::time::sleep(Duration::from_millis(1300)).await;
    let r = root.get("/api/v1/me").await;
    assert_eq!((r.status, r.code()), (401, "unauthenticated"));

    let t = TestServer::start_with(|o| {
        o.sessions.idle = Duration::from_secs(60);
        o.sessions.absolute = Duration::from_secs(1);
    })
    .await;
    let root = t.setup().await;
    assert_eq!(root.get("/api/v1/me").await.status, 200);
    tokio::time::sleep(Duration::from_millis(1300)).await;
    assert_eq!(root.get("/api/v1/me").await.status, 401);
}

#[tokio::test]
async fn signing_out_and_listing_and_revoking_sessions() {
    let t = TestServer::start().await;
    let root = t.setup().await;
    let (ann, ann_id) = t.user(&root, "ann", "user").await;
    let mut phone = t.client();
    phone.user_agent = Some("Phone".into());
    phone.sign_in("ann", PASSWORD).await;
    let list = ann.get("/api/v1/me/sessions").await;
    let items = list.body.as_array().unwrap();
    assert_eq!(items.len(), 2);
    assert_eq!(items.iter().filter(|s| s["current"] == true).count(), 1);
    let phone_session = items.iter().find(|s| s["user_agent"] == "Phone").unwrap()["id"]
        .as_i64()
        .unwrap();
    // Someone else's session cannot be named.
    let root_sessions = root.get("/api/v1/me/sessions").await;
    let root_session = root_sessions.body[0]["id"].as_i64().unwrap();
    let r = ann
        .delete(&format!("/api/v1/me/sessions/{root_session}"))
        .await;
    assert_eq!(r.status, 404);
    assert_eq!(root.get("/api/v1/me").await.status, 200);
    // One's own can.
    let r = ann
        .delete(&format!("/api/v1/me/sessions/{phone_session}"))
        .await;
    assert_eq!(r.status, 204);
    assert_eq!(phone.get("/api/v1/me").await.status, 401);
    // Signing out removes the cookie and the session.
    let r = ann.delete("/api/v1/session").await;
    assert_eq!(r.status, 204);
    assert!(r.header("set-cookie").unwrap().contains("Max-Age=0"));
    assert_eq!(ann.get("/api/v1/me").await.status, 401);
    let left = t
        .catalog
        .reader()
        .unwrap()
        .sessions(icv_catalog::UserId::new(ann_id))
        .unwrap();
    assert!(left.is_empty());
}

#[tokio::test]
async fn changing_the_password_signs_out_the_other_sessions() {
    let t = TestServer::start().await;
    let root = t.setup().await;
    let (ann, _) = t.user(&root, "ann", "user").await;
    let other = t.client();
    other.sign_in("ann", PASSWORD).await;
    let r = ann
        .post(
            "/api/v1/me/password",
            json!({"current_password": "wrong one here", "new_password": "violet harbour thunder ninety"}),
        )
        .await;
    assert_eq!(r.code(), "wrong_password");
    let r = ann
        .post(
            "/api/v1/me/password",
            json!({"current_password": PASSWORD, "new_password": "short"}),
        )
        .await;
    assert_eq!(r.code(), "weak_password");
    let r = ann
        .post(
            "/api/v1/me/password",
            json!({"current_password": PASSWORD, "new_password": "violet harbour thunder ninety"}),
        )
        .await;
    assert_eq!(r.status, 200, "{}", r.text);
    assert_eq!(ann.get("/api/v1/me").await.status, 200);
    assert_eq!(other.get("/api/v1/me").await.status, 401);
    let again = t.client();
    again.sign_in("ann", "violet harbour thunder ninety").await;
}

#[tokio::test]
async fn new_users_change_their_password_first_and_a_required_second_factor_comes_next() {
    let t = TestServer::start().await;
    let root = t.setup().await;
    let r = root
        .post(
            "/api/v1/users",
            json!({"username": "bob", "display_name": "Bob", "role": "user"}),
        )
        .await;
    assert_eq!(r.status, 201, "{}", r.text);
    let made = r.body["generated_password"].as_str().unwrap().to_owned();
    assert_eq!(r.body["user"]["must_change_password"], true);
    let bob = t.client();
    let r = bob.sign_in("bob", &made).await;
    assert_eq!(r.body["restriction"], "password_change_required");
    let r = bob.get("/api/v1/notifications").await;
    assert_eq!((r.status, r.code()), (403, "password_change_required"));
    assert_eq!(bob.get("/api/v1/me").await.status, 200);
    let r = bob
        .post(
            "/api/v1/me/password",
            json!({"current_password": made, "new_password": PASSWORD}),
        )
        .await;
    assert_eq!(r.status, 200, "{}", r.text);
    assert!(r.body["restriction"].is_null());
    assert_eq!(bob.get("/api/v1/notifications").await.status, 200);

    // Now a second factor becomes required for everyone.
    let r = root
        .patch("/api/v1/settings", json!({"require_totp": true}))
        .await;
    assert_eq!(r.status, 200, "{}", r.text);
    let r = bob.get("/api/v1/notifications").await;
    assert_eq!((r.status, r.code()), (403, "totp_enrollment_required"));
    let s = bob.get("/api/v1/session").await;
    assert_eq!(s.body["restriction"], "totp_enrollment_required");
    enrol(&bob, PASSWORD).await;
    assert_eq!(bob.get("/api/v1/notifications").await.status, 200);
}

/// The value of a `Set-Cookie` header.
fn cookie_token(set_cookie: &str) -> String {
    set_cookie
        .split(';')
        .next()
        .unwrap()
        .split_once('=')
        .unwrap()
        .1
        .to_owned()
}

/// A client that sends exactly this session cookie.
fn raw_cookie_client(base: &str, token: String) -> Client {
    let mut headers = reqwest::header::HeaderMap::new();
    headers.insert("cookie", format!("icv_session={token}").parse().unwrap());
    Client {
        http: reqwest::Client::builder()
            .default_headers(headers)
            .build()
            .unwrap(),
        base: base.to_owned(),
        csrf: Default::default(),
        user_agent: None,
    }
}
