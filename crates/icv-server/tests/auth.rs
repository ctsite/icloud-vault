//! Signing in and out, throttling and locks, the second factor, recovery
//! codes, confirming the password, sessions, CSRF.

mod common;

use std::time::Duration;

use common::*;
use icv_server::totp;
use reqwest::Method;
use serde_json::{Value, json};

/// The code `offset` steps from now on the server's clock.
fn code(t: &TestServer, secret: &[u8], offset: i64) -> String {
    let step = totp::step_at(t.clock().now_ms()) + offset;
    format!("{:06}", totp::code_at(secret, step))
}

/// A code that no step near now accepts (not a random guess that could
/// be right).
fn wrong_code(t: &TestServer, secret: &[u8]) -> String {
    let near: Vec<String> = (-3..=3).map(|o| code(t, secret, o)).collect();
    (0..1_000_000)
        .map(|n| format!("{n:06}"))
        .find(|c| !near.contains(c))
        .unwrap()
}

/// Sets up a second factor for the signed-in client (just signed in, so no
/// password is asked); returns the secret, the recovery codes and the code
/// used to turn it on.
async fn enrol(t: &TestServer, c: &Client) -> (Vec<u8>, Vec<String>, String) {
    let r = c.post_empty("/api/v1/me/totp/setup").await;
    assert_eq!(r.status, 200, "{}", r.text);
    let secret = totp::decode_secret(r.body["secret"].as_str().unwrap()).unwrap();
    assert!(
        r.body["otpauthUri"]
            .as_str()
            .unwrap()
            .starts_with("otpauth://totp/")
    );
    let used = code(t, &secret, 0);
    let r = c
        .post("/api/v1/me/totp/enable", json!({"code": used}))
        .await;
    assert_eq!(r.status, 200, "{}", r.text);
    let codes: Vec<String> = r.body["recoveryCodes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap().to_owned())
        .collect();
    assert_eq!(codes.len(), 8);
    (secret, codes, used)
}

/// A body without what differs per request.
fn comparable(mut v: Value) -> Value {
    if let Some(o) = v.as_object_mut() {
        o.remove("requestId");
    }
    v
}

#[tokio::test]
async fn wrong_passwords_lock_the_user_and_unknown_names_look_the_same() {
    let t = TestServer::start_with(|o| o.sign_in.lock_after = 3).await;
    let root = t.setup().await;
    t.user(&root, "ann", "user").await;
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
    let known = wrong("ann").await;
    assert_eq!(
        (known.status, known.code()),
        (401, "auth.invalid_credentials")
    );
    assert_eq!(known.body["args"]["remainingAttempts"], 2);
    assert_eq!(known.body["args"]["lockMinutes"], 15);
    assert_eq!(
        known.body["message"],
        "The user name or password is not right. {remainingAttempts} more failed tries lock sign-in for {lockMinutes} minutes."
    );
    // An unknown name gets exactly the same answer.
    let unknown = wrong("nobody").await;
    assert_eq!(
        comparable(known.body.clone()),
        comparable(unknown.body.clone())
    );
    let last = wrong("ann").await;
    assert_eq!(last.body["args"]["remainingAttempts"], 1);
    assert_eq!(
        last.body["message"],
        "The user name or password is not right. One more failed try locks sign-in for {lockMinutes} minutes."
    );
    let r = wrong("ann").await;
    assert_eq!((r.status, r.code()), (429, "auth.locked"));
    assert!(r.header("retry-after").is_some());
    assert!(r.body["args"]["retryAfterSeconds"].as_u64().unwrap() >= 1);
    assert_eq!(r.body["args"]["minutes"], 15);
    assert!(r.body["message"].as_str().unwrap().contains("{minutes}"));
    // Locked: even the right password waits.
    let r = c
        .post(
            "/api/v1/session",
            json!({"username": "ann", "password": PASSWORD}),
        )
        .await;
    assert_eq!((r.status, r.code()), (429, "auth.locked"));
    // Unknown names lock the same way.
    assert_eq!(wrong("nobody").await.status, 401);
    assert_eq!(wrong("nobody").await.code(), "auth.locked");
    // Still locked just before the end; free after it.
    t.advance(Duration::from_secs(14 * 60));
    assert_eq!(wrong("ann").await.code(), "auth.locked");
    assert_eq!(wrong("nobody").await.code(), "auth.locked");
    t.advance(Duration::from_secs(61));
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
async fn a_new_password_unlocks_and_a_lock_that_ran_out_starts_again() {
    let t = TestServer::start_with(|o| o.sign_in.lock_after = 3).await;
    let root = t.setup().await;
    let (_, ann_id) = t.user(&root, "ann", "user").await;
    t.user(&root, "bob", "user").await;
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
    for _ in 0..3 {
        wrong("ann").await;
    }
    assert_eq!(wrong("ann").await.code(), "auth.locked");
    // An administrator sets a new password: the lock is gone at once.
    let r = root
        .post(
            &format!("/api/v1/users/{ann_id}/password"),
            json!({"password": PASSWORD}),
        )
        .await;
    assert_eq!(r.status, 200, "{}", r.text);
    assert_eq!(t.client().sign_in("ann", PASSWORD).await.status, 200);

    // A known and an unknown name, both locked; after the lock, one more
    // failure is the first of a new count, answered alike.
    for _ in 0..3 {
        wrong("bob").await;
        wrong("ghost").await;
    }
    assert_eq!(wrong("bob").await.code(), "auth.locked");
    assert_eq!(wrong("ghost").await.code(), "auth.locked");
    t.advance(Duration::from_secs(15 * 60 + 1));
    let known = wrong("bob").await;
    let unknown = wrong("ghost").await;
    assert_eq!(known.code(), "auth.invalid_credentials");
    assert_eq!(known.body["args"]["remainingAttempts"], 2);
    assert_eq!(comparable(known.body), comparable(unknown.body));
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
        codes.push((r.status, r.code().to_owned()));
    }
    assert_eq!(codes[2].0, 401);
    assert_eq!(codes[3], (429, "rate_limited".to_owned()));
    assert_eq!(codes[4].0, 429);
}

async fn patch(c: &Client) -> Resp {
    c.raw(
        c.request(Method::PATCH, "/api/v1/me")
            .json(&json!({"displayName": "R"})),
    )
    .await
}

#[tokio::test]
async fn csrf_tokens_and_cross_site_requests() {
    let t = TestServer::start().await;
    // Before signing in: the pre-session's token is needed too.
    let anon = t.client();
    let r = anon
        .raw(
            anon.request(Method::POST, "/api/v1/session")
                .json(&json!({"username": "root", "password": ROOT_PASSWORD})),
        )
        .await;
    assert_eq!((r.status, r.code()), (403, "csrf.invalid"));
    assert_eq!(
        r.body["message"],
        "This page has expired. Reload it and try again."
    );
    let root = t.setup().await;
    let token = root.csrf().unwrap();

    // Without the header.
    root.set_csrf(None);
    let r = patch(&root).await;
    assert_eq!((r.status, r.code()), (403, "csrf.invalid"));
    // With a wrong one.
    root.set_csrf(Some("x".repeat(43)));
    let r = patch(&root).await;
    assert_eq!((r.status, r.code()), (403, "csrf.invalid"));
    root.set_csrf(Some(token.clone()));
    let r = patch(&root).await;
    assert_eq!(r.status, 200, "{}", r.text);
    // The website's way: a stale token is refreshed once and retried.
    root.set_csrf(Some("y".repeat(43)));
    let r = root
        .patch("/api/v1/me", json!({"displayName": "Root"}))
        .await;
    assert_eq!(r.status, 200, "{}", r.text);
    // From another site, even with the token.
    let r = root
        .raw(
            root.request(Method::PATCH, "/api/v1/me")
                .header("origin", "http://evil.example")
                .json(&json!({"displayName": "Evil"})),
        )
        .await;
    assert_eq!((r.status, r.code()), (403, "csrf.invalid"));
    let r = root
        .raw(
            root.request(Method::POST, "/api/v1/session")
                .header("sec-fetch-site", "cross-site")
                .json(&json!({"username": "root", "password": ROOT_PASSWORD})),
        )
        .await;
    assert_eq!((r.status, r.code()), (403, "csrf.invalid"));
    // A plain form post is not JSON.
    let r = root
        .raw(
            root.request(Method::POST, "/api/v1/session")
                .header("content-type", "application/x-www-form-urlencoded")
                .body("username=root&password=x"),
        )
        .await;
    assert_eq!(
        (r.status, r.code()),
        (415, "request.unsupported_media_type")
    );
    // Reads need no token.
    root.set_csrf(None);
    assert_eq!(root.get("/api/v1/me").await.status, 200);
    // The token belongs to the session: another session's is refused.
    let other = t.client();
    other.sign_in("root", ROOT_PASSWORD).await;
    other.set_csrf(Some(token));
    let r = patch(&other).await;
    assert_eq!((r.status, r.code()), (403, "csrf.invalid"));
}

#[tokio::test]
async fn the_second_factor_from_setup_to_sign_in() {
    let t = TestServer::start().await;
    let root = t.setup().await;
    let (ann, ann_id) = t.user(&root, "ann", "user").await;
    let (secret, recovery, used) = enrol(&t, &ann).await;
    let me = ann.get("/api/v1/me").await;
    assert_eq!(me.body["totp"]["enabled"], true);
    assert_eq!(me.body["totp"]["recoveryCodesRemaining"], 8);
    // It cannot be replaced by starting over.
    let r = ann.post_empty("/api/v1/me/totp/setup").await;
    assert_eq!((r.status, r.code()), (409, "totp.already_enabled"));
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
    assert_eq!(r.body["state"], "totp_required");
    assert_eq!(r.body["pendingUsername"], "ann");
    assert!(r.body["user"].is_null());
    let pending_cookie = session_cookie(&r);
    // Nothing is readable while the code is due.
    let me = c.get("/api/v1/me").await;
    assert_eq!((me.status, me.code()), (401, "auth.unauthenticated"));
    // The code just used during setup is a replay (refused whether its
    // step is still current or not).
    let r = c.post("/api/v1/session/totp", json!({"code": used})).await;
    assert_eq!((r.status, r.code()), (401, "auth.totp_invalid"));
    let r = c
        .post(
            "/api/v1/session/totp",
            json!({"code": wrong_code(&t, &secret)}),
        )
        .await;
    assert_eq!(r.status, 401);
    // The next step's code is new (and within the accepted drift).
    let r = c
        .post(
            "/api/v1/session/totp",
            json!({"code": code(&t, &secret, 1)}),
        )
        .await;
    assert_eq!(r.status, 200, "{}", r.text);
    assert_eq!(r.body["state"], "authenticated");
    let new_cookie = session_cookie(&r);
    assert_ne!(pending_cookie, new_cookie);
    assert_eq!(c.get("/api/v1/me").await.status, 200);
    // The cookie from before the second factor is worth nothing now.
    let stale = raw_cookie_client(&t.base, pending_cookie);
    assert_eq!(stale.get("/api/v1/me").await.status, 401);

    // A recovery code works once.
    let d = t.client();
    let r = d
        .post(
            "/api/v1/session",
            json!({"username": "ann", "password": PASSWORD}),
        )
        .await;
    assert_eq!(r.body["state"], "totp_required");
    let r = d
        .post(
            "/api/v1/session/totp",
            json!({"recoveryCode": recovery[0].to_lowercase()}),
        )
        .await;
    assert_eq!(r.status, 200, "{}", r.text);
    assert_eq!(
        ann.get("/api/v1/me").await.body["totp"]["recoveryCodesRemaining"],
        7
    );
    let e = t.client();
    e.post(
        "/api/v1/session",
        json!({"username": "ann", "password": PASSWORD}),
    )
    .await;
    let r = e
        .post("/api/v1/session/totp", json!({"recoveryCode": recovery[0]}))
        .await;
    assert_eq!((r.status, r.code()), (401, "auth.recovery_code_invalid"));

    // New recovery codes replace the old ones.
    let r = ann
        .post(
            "/api/v1/me/totp/recovery-codes",
            json!({"password": PASSWORD}),
        )
        .await;
    assert_eq!(r.status, 200);
    assert_eq!(r.body["recoveryCodes"].as_array().unwrap().len(), 8);
    let r = e
        .post("/api/v1/session/totp", json!({"recoveryCode": recovery[1]}))
        .await;
    assert_eq!(r.code(), "auth.recovery_code_invalid");

    // Turning it off needs the password; then signing in needs no code.
    let r = ann
        .post(
            "/api/v1/me/totp/disable",
            json!({"password": "nope nope nope"}),
        )
        .await;
    assert_eq!((r.status, r.code()), (422, "validation.failed"));
    assert_eq!(
        r.body["fields"]["password"]["code"],
        "auth.password_incorrect"
    );
    let r = ann
        .post("/api/v1/me/totp/disable", json!({"password": PASSWORD}))
        .await;
    assert_eq!(r.status, 204, "{}", r.text);
    let f = t.client();
    let r = f.sign_in("ann", PASSWORD).await;
    assert_eq!(r.body["state"], "authenticated");
}

#[tokio::test]
async fn setting_up_the_second_factor_later_needs_the_password() {
    let t = TestServer::start().await;
    let root = t.setup().await;
    let (ann, _) = t.user(&root, "ann", "user").await;
    // Fourteen minutes after signing in, the sign-in is recent; after 15 not.
    t.advance(Duration::from_secs(14 * 60));
    let (fresh, _) = t.user(&root, "fresh", "user").await;
    t.advance(Duration::from_secs(61));
    let r = ann.post_empty("/api/v1/me/totp/setup").await;
    assert_eq!((r.status, r.code()), (403, "auth.reauth_required"));
    let r = ann
        .post(
            "/api/v1/me/totp/setup",
            json!({"password": "wrong wrong wrong"}),
        )
        .await;
    assert_eq!(
        r.body["fields"]["password"]["code"],
        "auth.password_incorrect"
    );
    let r = ann
        .post("/api/v1/me/totp/setup", json!({"password": PASSWORD}))
        .await;
    assert_eq!(r.status, 200, "{}", r.text);
    assert_eq!(fresh.post_empty("/api/v1/me/totp/setup").await.status, 200);
    // Or confirm the password first.
    let (bob, _) = t.user(&root, "bob", "user").await;
    t.advance(Duration::from_secs(16 * 60));
    assert_eq!(
        bob.post_empty("/api/v1/me/totp/setup").await.code(),
        "auth.reauth_required"
    );
    let r = bob
        .post("/api/v1/session/elevate", json!({"password": PASSWORD}))
        .await;
    assert_eq!(r.status, 200);
    assert_eq!(bob.post_empty("/api/v1/me/totp/setup").await.status, 200);
    // Enabling without a set-up started says so.
    let (eve, _) = t.user(&root, "eve", "user").await;
    let r = eve
        .post("/api/v1/me/totp/enable", json!({"code": "123456"}))
        .await;
    assert_eq!((r.status, r.code()), (409, "totp.setup_expired"));
}

#[tokio::test]
async fn wrong_codes_end_the_waiting_session() {
    let t = TestServer::start_with(|o| o.sign_in.lock_after = 50).await;
    let root = t.setup().await;
    let (ann, _) = t.user(&root, "ann", "user").await;
    let (secret, _, _) = enrol(&t, &ann).await;
    let c = t.client();
    c.post(
        "/api/v1/session",
        json!({"username": "ann", "password": PASSWORD}),
    )
    .await;
    for _ in 0..5 {
        let r = c
            .post(
                "/api/v1/session/totp",
                json!({"code": wrong_code(&t, &secret)}),
            )
            .await;
        assert_eq!(r.status, 401);
    }
    // The waiting session is gone.
    let r = c.refresh().await;
    assert_eq!(r.body["state"], "anonymous");
}

#[tokio::test]
async fn confirming_the_password_opens_the_hidden_area_for_a_while() {
    let t = TestServer::start().await;
    let root = t.setup().await;
    let before = root.refresh().await;
    assert!(before.body["elevatedUntil"].is_null());
    let r = root
        .post(
            "/api/v1/session/elevate",
            json!({"password": "wrong wrong wrong"}),
        )
        .await;
    assert_eq!((r.status, r.code()), (422, "validation.failed"));
    assert_eq!(
        r.body["fields"]["password"]["code"],
        "auth.password_incorrect"
    );
    let old = root.csrf().unwrap();
    let r = root
        .post(
            "/api/v1/session/elevate",
            json!({"password": ROOT_PASSWORD}),
        )
        .await;
    assert_eq!(r.status, 200, "{}", r.text);
    assert!(r.body["elevatedUntil"].is_string());
    // The session got a new token: the old CSRF token no longer works.
    assert_ne!(r.body["csrfToken"].as_str().unwrap(), old);
    let s = root.refresh().await;
    assert!(s.body["elevatedUntil"].is_string());
    root.set_csrf(Some(old));
    let r = root
        .raw(
            root.request(Method::PATCH, "/api/v1/me")
                .json(&json!({"displayName": "R"})),
        )
        .await;
    assert_eq!(r.code(), "csrf.invalid");
    // Open for 15 minutes.
    t.advance(Duration::from_secs(14 * 60));
    assert!(root.refresh().await.body["elevatedUntil"].is_string());
    t.advance(Duration::from_secs(61));
    let s = root.refresh().await;
    assert!(s.body["elevatedUntil"].is_null());
}

#[tokio::test]
async fn sessions_end_when_idle_or_old() {
    const DAY: Duration = Duration::from_secs(24 * 3600);
    let t = TestServer::start().await;
    let root = t.setup().await;
    let (ann, ann_id) = t.user(&root, "ann", "user").await;
    assert_eq!(ann.get("/api/v1/me").await.status, 200);
    // Seven days without a request end it.
    t.advance(7 * DAY + Duration::from_secs(60));
    let r = ann.get("/api/v1/me").await;
    assert_eq!((r.status, r.code()), (401, "auth.unauthenticated"));

    // Used every six days, it still ends 30 days after signing in.
    let bob = t.client();
    bob.sign_in("ann", PASSWORD).await;
    let session_ends = || {
        t.catalog
            .reader()
            .unwrap()
            .sessions(icv_catalog::UserId::new(ann_id))
            .unwrap()
            .iter()
            .map(|s| s.expires_at)
            .max()
            .unwrap()
    };
    for _ in 0..4 {
        t.advance(6 * DAY);
        let before = session_ends();
        assert_eq!(bob.get("/api/v1/me").await.status, 200);
        // The use is written in the background; wait for it.
        assert!(eventually(PATIENCE, || async { session_ends() > before }).await);
    }
    t.advance(6 * DAY + Duration::from_secs(60));
    assert_eq!(bob.get("/api/v1/me").await.status, 401);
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
    let items = list.body["items"].as_array().unwrap();
    assert_eq!(items.len(), 2);
    assert_eq!(items.iter().filter(|s| s["current"] == true).count(), 1);
    let phone_session = items.iter().find(|s| s["userAgent"] == "Phone").unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    // Someone else's session cannot be named.
    let root_sessions = root.get("/api/v1/me/sessions").await;
    let root_session = root_sessions.body["items"][0]["id"]
        .as_str()
        .unwrap()
        .to_owned();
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
    let cookies: Vec<&str> = r
        .headers
        .get_all("set-cookie")
        .iter()
        .map(|v| v.to_str().unwrap())
        .collect();
    assert!(
        cookies
            .iter()
            .any(|c| c.starts_with("icv_session=;") && c.contains("Max-Age=0"))
    );
    assert!(cookies.iter().any(|c| c.starts_with("icv_anon=")));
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
    let new = "violet harbour thunder ninety";
    let r = ann
        .post(
            "/api/v1/me/password",
            json!({"currentPassword": "wrong one here", "newPassword": new}),
        )
        .await;
    assert_eq!(
        r.body["fields"]["currentPassword"]["code"],
        "auth.password_incorrect"
    );
    let r = ann
        .post(
            "/api/v1/me/password",
            json!({"currentPassword": PASSWORD, "newPassword": ""}),
        )
        .await;
    assert_eq!(r.body["fields"]["newPassword"]["code"], "password.required");
    let r = ann
        .post(
            "/api/v1/me/password",
            json!({"currentPassword": PASSWORD, "newPassword": PASSWORD}),
        )
        .await;
    assert_eq!(
        r.body["fields"]["newPassword"]["code"],
        "password.same_as_current"
    );
    let r = ann
        .post(
            "/api/v1/me/password",
            json!({"currentPassword": PASSWORD, "newPassword": new}),
        )
        .await;
    assert_eq!(r.status, 200, "{}", r.text);
    assert_eq!(r.body["passkeys"], 0);
    assert!(r.header("set-cookie").unwrap().starts_with("icv_session="));
    // This browser goes on (its next change refreshes the CSRF token).
    assert_eq!(ann.get("/api/v1/me").await.status, 200);
    let r = ann
        .patch("/api/v1/me/preferences", json!({"theme": "dark"}))
        .await;
    assert_eq!(r.status, 200, "{}", r.text);
    assert_eq!(other.get("/api/v1/me").await.status, 401);
    let again = t.client();
    again.sign_in("ann", new).await;
}

#[tokio::test]
async fn new_users_change_their_password_first_and_a_required_second_factor_comes_next() {
    let t = TestServer::start().await;
    let root = t.setup().await;
    let r = root
        .post(
            "/api/v1/users",
            json!({"username": "bob", "displayName": "Bob", "role": "user"}),
        )
        .await;
    assert_eq!(r.status, 201, "{}", r.text);
    let made = r.body["generatedPassword"].as_str().unwrap().to_owned();
    assert_eq!(r.body["user"]["mustChangePassword"], true);
    let bob = t.client();
    let r = bob.sign_in("bob", &made).await;
    assert_eq!(r.body["restriction"], "auth.password_change_required");
    assert_eq!(r.body["user"]["mustChangePassword"], true);
    let r = bob.get("/api/v1/notifications").await;
    assert_eq!((r.status, r.code()), (403, "auth.password_change_required"));
    assert_eq!(bob.get("/api/v1/me").await.status, 200);
    let r = bob
        .post(
            "/api/v1/me/password",
            json!({"currentPassword": made, "newPassword": PASSWORD}),
        )
        .await;
    assert_eq!(r.status, 200, "{}", r.text);
    assert!(bob.refresh().await.body["restriction"].is_null());
    assert_eq!(bob.get("/api/v1/notifications").await.status, 200);

    // Now a second factor becomes required for everyone.
    let r = root
        .patch("/api/v1/settings", json!({"requireTotp": true}))
        .await;
    assert_eq!(r.status, 200, "{}", r.text);
    let r = bob.get("/api/v1/notifications").await;
    assert_eq!((r.status, r.code()), (403, "auth.totp_enrollment_required"));
    let s = bob.refresh().await;
    assert_eq!(s.body["restriction"], "auth.totp_enrollment_required");
    // Bob's session is not recent any more only after 15 minutes: set up now.
    enrol(&t, &bob).await;
    assert_eq!(bob.get("/api/v1/notifications").await.status, 200);
}

/// The session token in a response's `Set-Cookie`.
fn session_cookie(r: &Resp) -> String {
    r.headers
        .get_all("set-cookie")
        .iter()
        .map(|v| v.to_str().unwrap())
        .find(|c| c.starts_with("icv_session="))
        .unwrap()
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
