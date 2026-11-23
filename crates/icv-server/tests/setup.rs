//! First-run setup through the API.

mod common;

use common::*;
use serde_json::json;

#[tokio::test]
async fn the_first_user_becomes_super_administrator_once() {
    let t = TestServer::start().await;
    let c = t.client();
    let r = c.get("/api/v1/setup").await;
    assert_eq!(r.body["required"], true);
    let r = c.get("/api/v1/session").await;
    assert_eq!(r.body["state"], "anonymous");
    assert_eq!(r.body["setup_required"], true);
    // Signing in before setup says so.
    let r = c
        .post(
            "/api/v1/session",
            json!({"username": "root", "password": ROOT_PASSWORD}),
        )
        .await;
    assert_eq!((r.status, r.code()), (409, "setup_required"));

    let code = t.server().setup_code().unwrap();
    // The code is in a private file for installers and the command line.
    let file = std::fs::read_to_string(t.dir.path().join("setup-code")).unwrap();
    assert_eq!(file.trim(), code);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(t.dir.path().join("setup-code"))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o600);
    }

    let r = c
        .post("/api/v1/setup/verify", json!({"code": "AAAA-BBBB-CCCC"}))
        .await;
    assert_eq!((r.status, r.code()), (403, "invalid_setup_code"));
    let r = c
        .post("/api/v1/setup/verify", json!({"code": code.to_lowercase()}))
        .await;
    assert_eq!(r.status, 204, "{}", r.text);

    // Weak passwords and odd names are refused before anything is made.
    let r = c
        .post(
            "/api/v1/setup",
            json!({"code": code, "username": "root", "display_name": "Root", "password": "short"}),
        )
        .await;
    assert_eq!((r.status, r.code()), (422, "weak_password"));
    let r = c
        .post(
            "/api/v1/setup",
            json!({"code": code, "username": "has space", "display_name": "Root",
                   "password": ROOT_PASSWORD}),
        )
        .await;
    assert_eq!((r.status, r.code()), (422, "invalid_input"));

    let r = c
        .post(
            "/api/v1/setup",
            json!({"code": code, "username": "root", "display_name": "Root",
                   "password": ROOT_PASSWORD, "locale": "en"}),
        )
        .await;
    assert_eq!(r.status, 201, "{}", r.text);
    assert_eq!(r.body["state"], "signed_in");
    assert_eq!(r.body["user"]["role"], "super_admin");
    assert_eq!(r.body["setup_required"], false);
    assert!(r.body["csrf_token"].is_string());
    let cookie = r.header("set-cookie").unwrap();
    assert!(cookie.starts_with("icv_session=") && cookie.contains("HttpOnly"));
    assert!(!t.dir.path().join("setup-code").exists());
    assert!(t.server().setup_code().is_none());

    // Signed in: the user's own view works.
    let me = c.get("/api/v1/me").await;
    assert_eq!(me.status, 200, "{}", me.text);
    assert_eq!(me.body["user"]["username"], "root");
    assert_eq!(me.body["super_admin"]["username"], "root");

    // Afterwards setup refuses, with any code.
    let other = t.client();
    for path in ["/api/v1/setup", "/api/v1/setup/verify"] {
        let r = other
            .post(
                path,
                json!({"code": code, "username": "evil", "display_name": "x", "password": ROOT_PASSWORD}),
            )
            .await;
        assert!(r.status == 409 || r.status == 422, "{path}: {}", r.text);
    }
    let r = other
        .post("/api/v1/setup/verify", json!({"code": code}))
        .await;
    assert_eq!((r.status, r.code()), (409, "setup_done"));
    assert_eq!(other.get("/api/v1/setup").await.body["required"], false);

    // The audit log has it.
    let r = c.get("/api/v1/audit?action=setup.complete").await;
    assert_eq!(r.status, 200, "{}", r.text);
    assert_eq!(r.body["items"].as_array().unwrap().len(), 1);
}

#[tokio::test]
async fn wrong_setup_codes_are_limited() {
    let t = TestServer::start().await;
    let c = t.client();
    let mut limited = false;
    for _ in 0..12 {
        let r = c
            .post("/api/v1/setup/verify", json!({"code": "WRONG-CODE-0000"}))
            .await;
        if r.status == 429 {
            assert_eq!(r.code(), "rate_limited");
            assert!(r.header("retry-after").is_some());
            limited = true;
            break;
        }
        assert_eq!(r.code(), "invalid_setup_code");
    }
    assert!(limited);
    // Even the right code waits now.
    let code = t.server().setup_code().unwrap();
    let r = c.post("/api/v1/setup/verify", json!({"code": code})).await;
    assert_eq!(r.status, 429);
}

#[tokio::test]
async fn a_restart_keeps_the_same_code_until_setup() {
    let mut t = TestServer::start().await;
    let code = t.server().setup_code().unwrap();
    t.stop().await;
    let dir = std::mem::replace(&mut t.dir, tempfile::tempdir().unwrap());
    let o = options(dir.path());
    let again = TestServer::run(dir, t.catalog.clone(), t.keys.clone(), o).await;
    assert_eq!(again.server().setup_code().unwrap(), code);
}
