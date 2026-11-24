//! First-run setup through the API.

mod common;

use common::*;
use serde_json::json;

#[tokio::test]
async fn the_first_user_becomes_super_administrator_once() {
    let t = TestServer::start().await;
    let c = t.client();
    // Before signing in there is a session too, with a CSRF token.
    let r = c.refresh().await;
    assert_eq!(r.body["state"], "setup_required");
    assert!(r.body["csrfToken"].as_str().is_some_and(|t| !t.is_empty()));
    assert!(r.header("set-cookie").unwrap().starts_with("icv_anon="));
    assert_eq!(c.get("/api/v1/setup").await.body["step"], "code");
    // Before setup only the session, setup and a few public routes answer.
    for path in [
        "/api/v1/me",
        "/api/v1/users",
        "/api/v1/notifications",
        "/api/v1/attention",
    ] {
        let r = c.get(path).await;
        assert_eq!((r.status, r.code()), (403, "setup.code_required"), "{path}");
    }
    for path in [
        "/api/v1/health",
        "/api/v1/instance",
        "/api/v1/openapi.json",
        "/",
    ] {
        assert_eq!(c.get(path).await.status, 200, "{path}");
    }
    // Signing in before setup says what to do.
    let r = c
        .post(
            "/api/v1/session",
            json!({"username": "root", "password": ROOT_PASSWORD}),
        )
        .await;
    assert_eq!((r.status, r.code()), (403, "setup.code_required"));
    assert_eq!(r.body["message"], "Enter the setup code first.");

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

    // The administrator cannot be made before the code.
    let admin = json!({"username": "root", "displayName": "Root", "password": ROOT_PASSWORD});
    let r = c.post("/api/v1/setup/admin", admin.clone()).await;
    assert_eq!((r.status, r.code()), (403, "setup.code_required"));
    let r = c
        .post("/api/v1/setup/code", json!({"code": "AAAA-BBBB-CCCC"}))
        .await;
    assert_eq!((r.status, r.code()), (400, "setup.code_invalid"));
    let r = c
        .post(
            "/api/v1/setup/code",
            json!({"code": code.to_lowercase().replace('-', " ")}),
        )
        .await;
    assert_eq!((r.status, r.body["step"].as_str()), (200, Some("admin")));
    assert_eq!(c.get("/api/v1/setup").await.body["step"], "admin");
    // Another browser still needs the code.
    assert_eq!(t.client().get("/api/v1/setup").await.body["step"], "code");

    // Inputs are checked together, with a code and a message per field.
    let r = c
        .post(
            "/api/v1/setup/admin",
            json!({"username": "Has Space", "displayName": " ", "password": ""}),
        )
        .await;
    assert_eq!((r.status, r.code()), (422, "validation.failed"));
    assert_eq!(r.body["fields"]["username"]["code"], "username.invalid");
    assert_eq!(
        r.body["fields"]["displayName"]["code"],
        "display_name.required"
    );
    // No minimum length: only an empty password is refused.
    assert_eq!(r.body["fields"]["password"]["code"], "password.required");
    assert_eq!(r.body["fields"]["password"]["message"], "Enter a password.");
    let r = c
        .post(
            "/api/v1/setup/admin",
            json!({"username": "x", "displayName": " ", "password": "x".repeat(1025)}),
        )
        .await;
    assert_eq!(r.body["fields"]["password"]["code"], "password.too_long");
    let r = c
        .post(
            "/api/v1/setup/admin",
            json!({"username": "Has Space", "displayName": " ", "password": "ab"}),
        )
        .await;
    assert!(r.body["fields"]["password"].is_null(), "{}", r.text);

    let r = c
        .post(
            "/api/v1/setup/admin",
            json!({"username": "Root", "displayName": "Root", "password": ROOT_PASSWORD}),
        )
        .await;
    assert_eq!(r.status, 201, "{}", r.text);
    assert_eq!(r.body["state"], "authenticated");
    assert_eq!(r.body["user"]["username"], "root");
    assert_eq!(r.body["user"]["role"], "super_admin");
    assert_eq!(r.body["superAdministrator"]["displayName"], "Root");
    let cookies: Vec<&str> = r
        .headers
        .get_all("set-cookie")
        .iter()
        .map(|v| v.to_str().unwrap())
        .collect();
    assert!(
        cookies
            .iter()
            .any(|c| c.starts_with("icv_session=") && c.contains("HttpOnly"))
    );
    assert!(cookies.iter().any(|c| c.starts_with("icv_anon=;")));
    assert!(!t.dir.path().join("setup-code").exists());
    assert!(t.server().setup_code().is_none());

    // Signed in: the user's own view works.
    let me = c.get("/api/v1/me").await;
    assert_eq!(me.status, 200, "{}", me.text);
    assert_eq!(me.body["username"], "root");
    assert_eq!(me.body["totp"]["enabled"], false);
    assert!(me.body["totp"]["recoveryCodesRemaining"].is_null());

    // Afterwards setup refuses, with any code.
    let other = t.client();
    let r = other
        .post("/api/v1/setup/code", json!({"code": code}))
        .await;
    assert_eq!((r.status, r.code()), (409, "setup.already_complete"));
    let r = other.post("/api/v1/setup/admin", admin).await;
    assert_eq!((r.status, r.code()), (409, "setup.already_complete"));
    assert_eq!(other.get("/api/v1/setup").await.body["step"], "done");
    assert_eq!(other.refresh().await.body["state"], "anonymous");

    // The audit log has it.
    let r = c.get("/api/v1/audit?action=setup.complete").await;
    assert_eq!(r.status, 200, "{}", r.text);
    let items = r.body["items"].as_array().unwrap();
    assert_eq!(items.len(), 1);
    assert_eq!(
        items[0]["message"],
        "First-run setup made {target} the super administrator."
    );
    assert_eq!(items[0]["args"]["target"], "root");
}

#[tokio::test]
async fn wrong_setup_codes_are_limited() {
    let t = TestServer::start().await;
    let c = t.client();
    let mut limited = false;
    for _ in 0..12 {
        let r = c
            .post("/api/v1/setup/code", json!({"code": "WRONG-CODE-0000"}))
            .await;
        if r.status == 429 {
            assert_eq!(r.code(), "rate_limited");
            assert!(r.header("retry-after").is_some());
            assert!(r.body["args"]["retryAfterSeconds"].as_u64().unwrap() > 0);
            limited = true;
            break;
        }
        assert_eq!(r.code(), "setup.code_invalid");
    }
    assert!(limited);
    // Even the right code waits now.
    let code = t.server().setup_code().unwrap();
    let r = c.post("/api/v1/setup/code", json!({"code": code})).await;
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
