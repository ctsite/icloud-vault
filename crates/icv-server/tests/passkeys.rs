//! Passkeys through the real routes, with a software authenticator for
//! each algorithm: adding, signing in without a user name, confirming it's
//! you, managing them, the administrators' part, the challenges (bound,
//! used once, five minutes), every check an answer must pass, the limits,
//! and how passkeys and the password's sign-in lock leave each other
//! alone.

mod common;

use std::time::Duration;

use common::*;
use icv_server::totp;
use icv_testkit::webauthn::{Alg, Authenticator, Tweak, b64url};
use serde_json::{Value, json};

/// An authenticator for the site at `c`'s address.
fn authenticator(c: &Client) -> Authenticator {
    Authenticator::new(&c.base)
}

/// Adds a passkey of `alg` as `c` (its sign-in being recent).
async fn add(c: &Client, a: &mut Authenticator, alg: Alg, name: &str) -> Resp {
    let r = c.post_empty("/api/v1/me/passkeys/options").await;
    assert_eq!(r.status, 200, "{}", r.text);
    let credential = a.create(&r.body, alg);
    c.post(
        "/api/v1/me/passkeys",
        json!({"name": name, "credential": credential}),
    )
    .await
}

/// Signs `c` in with the authenticator's passkey at `index`.
async fn sign_in(c: &Client, a: &mut Authenticator, index: usize, t: &Tweak) -> Resp {
    let r = c.post_empty("/api/v1/session/passkey/options").await;
    assert_eq!(r.status, 200, "{}", r.text);
    let credential = a.get_with(&r.body, index, t);
    c.post("/api/v1/session/passkey", json!({"credential": credential}))
        .await
}

/// A passkey answer to a confirmation challenge.
async fn proof(c: &Client, a: &mut Authenticator, index: usize) -> Value {
    let r = c.post_empty("/api/v1/session/elevate/options").await;
    assert_eq!(r.status, 200, "{}", r.text);
    a.get(&r.body, index)
}

async fn audit_actions(root: &Client, action: &str) -> Vec<Value> {
    root.get(&format!("/api/v1/audit?action={action}&limit=500"))
        .await
        .body["items"]
        .as_array()
        .unwrap()
        .clone()
}

/// A signed-in localhost client for a new user.
async fn localhost_user(t: &TestServer, root: &Client, name: &str, role: &str) -> (Client, i64) {
    let (_, id) = t.user(root, name, role).await;
    let c = t.localhost_client();
    c.sign_in(name, PASSWORD).await;
    (c, id)
}

#[tokio::test]
async fn passkeys_are_added_signed_in_with_and_managed() {
    let t = TestServer::start().await;
    let root = t.setup().await;
    let (ann, ann_id) = localhost_user(&t, &root, "ann", "user").await;
    let mut a = authenticator(&ann);
    // Every algorithm.
    for (alg, name) in [
        (Alg::Es256, "Mac (Chrome)"),
        (Alg::EdDsa, "Key"),
        (Alg::Rs256, "  Windows Hello  "),
    ] {
        let r = add(&ann, &mut a, alg, name).await;
        assert_eq!(r.status, 201, "{alg:?}: {}", r.text);
        assert_eq!(r.body["name"], name.trim());
        assert_eq!(r.body["rpId"], "localhost");
        assert_eq!(r.body["transports"], json!(["internal", "hybrid"]));
        assert_eq!(r.body["backupEligible"], false);
        assert!(r.body["lastUsedAt"].is_null());
    }
    // The options: this site, this user's handle, the three algorithms,
    // what is asked of the authenticator, and the passkeys it has.
    let o = ann.post_empty("/api/v1/me/passkeys/options").await.body;
    assert_eq!(
        o["rp"],
        json!({"id": "localhost", "name": "Vault for iCloud"})
    );
    assert_eq!(o["user"]["name"], "ann");
    assert_eq!(
        icv_testkit::webauthn::b64url_decode(o["user"]["id"].as_str().unwrap()).len(),
        32
    );
    assert_ne!(
        o["user"]["id"],
        json!(b64url(ann_id.to_string().as_bytes()))
    );
    assert_eq!(
        o["pubKeyCredParams"],
        json!([
            {"type": "public-key", "alg": -7},
            {"type": "public-key", "alg": -8},
            {"type": "public-key", "alg": -257}
        ])
    );
    assert_eq!(
        o["authenticatorSelection"],
        json!({"residentKey": "required", "requireResidentKey": true, "userVerification": "required"})
    );
    assert_eq!(
        (o["attestation"].clone(), o["timeout"].clone()),
        (json!("none"), json!(300_000))
    );
    assert_eq!(o["excludeCredentials"].as_array().unwrap().len(), 3);
    assert_eq!(o["extensions"], json!({"credProps": true}));
    // Listed newest first.
    let list = ann.get("/api/v1/me/passkeys").await.body["items"].clone();
    let names: Vec<&str> = list
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["Windows Hello", "Key", "Mac (Chrome)"]);

    // Signing in with each, without a user name, in another browser.
    for index in 0..3 {
        let c = t.localhost_client();
        c.refresh().await;
        let r = sign_in(&c, &mut a, index, &Tweak::default()).await;
        assert_eq!(r.status, 200, "{index}: {}", r.text);
        assert_eq!(r.body["state"], "authenticated");
        assert_eq!(r.body["user"]["username"], "ann");
        assert!(r.header("set-cookie").unwrap().contains("icv_session="));
        assert_eq!(c.get("/api/v1/me").await.status, 200);
    }
    let list = ann.get("/api/v1/me/passkeys").await.body["items"].clone();
    assert!(
        list.as_array()
            .unwrap()
            .iter()
            .all(|p| p["lastUsedAt"].is_string())
    );
    // The sessions say how they were signed in.
    let sessions = ann.get("/api/v1/me/sessions").await.body["items"].clone();
    let methods: Vec<&str> = sessions
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["signInMethod"].as_str().unwrap_or(""))
        .collect();
    assert_eq!(methods.iter().filter(|m| **m == "passkey").count(), 3);
    assert!(methods.contains(&"password"));

    // Renaming (only one's own), removing.
    let id = list[0]["id"].as_str().unwrap().to_owned();
    let r = ann
        .patch(
            &format!("/api/v1/me/passkeys/{id}"),
            json!({"name": "Laptop"}),
        )
        .await;
    assert_eq!((r.status, r.body["name"].clone()), (200, json!("Laptop")));
    for bad in ["", "   ", &"x".repeat(65)] {
        let r = ann
            .patch(&format!("/api/v1/me/passkeys/{id}"), json!({"name": bad}))
            .await;
        assert_eq!(r.status, 422, "{bad:?}");
        assert_eq!(r.body["fields"]["name"]["code"], "passkey.name_invalid");
        assert_eq!(
            r.body["fields"]["name"]["message"],
            "Give the passkey a name of 1 to 64 characters."
        );
    }
    let (bob, _) = localhost_user(&t, &root, "bob", "user").await;
    for path in [
        format!("/api/v1/me/passkeys/{id}"),
        "/api/v1/me/passkeys/AAAA".into(),
    ] {
        let r = bob.patch(&path, json!({"name": "Mine"})).await;
        assert_eq!((r.status, r.code()), (404, "not_found"));
        assert_eq!(bob.delete(&path).await.status, 404);
    }
    assert_eq!(
        ann.delete(&format!("/api/v1/me/passkeys/{id}"))
            .await
            .status,
        204
    );
    assert_eq!(
        ann.delete(&format!("/api/v1/me/passkeys/{id}"))
            .await
            .status,
        404
    );
    // A removed passkey: not registered (the website tells the browser).
    let c = t.localhost_client();
    c.refresh().await;
    let r = sign_in(&c, &mut a, 2, &Tweak::default()).await;
    assert_eq!((r.status, r.code()), (401, "passkey.not_registered"));
    assert_eq!(
        r.body["message"],
        "This passkey isn't registered here. It may have been removed; use your password instead."
    );
    // The audit log.
    let added = audit_actions(&root, "passkey.add").await;
    assert_eq!(added.len(), 3);
    assert_eq!(added[0]["message"], "{actor} added a passkey.");
    assert_eq!(added[0]["detail"]["rpId"], "localhost");
    let removed = audit_actions(&root, "passkey.remove").await;
    assert_eq!(removed[0]["detail"]["name"], "Laptop");
    let signed: Vec<Value> = audit_actions(&root, "auth.sign_in")
        .await
        .into_iter()
        .filter(|e| e["detail"]["method"] == "passkey")
        .collect();
    assert_eq!(signed.len(), 3);
    assert_eq!(signed[0]["message"], "{actor} signed in.");
}

#[tokio::test]
async fn a_passkey_is_a_complete_sign_in_and_a_recent_proof() {
    let t = TestServer::start().await;
    let root = t.setup().await;
    let (ann, _) = localhost_user(&t, &root, "ann", "user").await;
    let mut a = authenticator(&ann);
    add(&ann, &mut a, Alg::Es256, "Phone").await;
    // Ann sets up two-step verification; a passkey still needs no code.
    let r = ann.post_empty("/api/v1/me/totp/setup").await;
    let secret = totp::decode_secret(r.body["secret"].as_str().unwrap()).unwrap();
    let code = format!(
        "{:06}",
        totp::code_at(&secret, totp::step_at(t.clock().now_ms()))
    );
    let r = ann
        .post("/api/v1/me/totp/enable", json!({"code": code}))
        .await;
    assert_eq!(r.status, 200, "{}", r.text);
    let later = t.localhost_client();
    later.refresh().await;
    let r = sign_in(&later, &mut a, 0, &Tweak::default()).await;
    assert_eq!(r.body["state"], "authenticated", "{}", r.text);
    // Recent for 15 minutes: adding another passkey asks nothing more.
    assert_eq!(
        later.post_empty("/api/v1/me/passkeys/options").await.status,
        200
    );
    t.advance(Duration::from_secs(16 * 60));
    let r = later.post_empty("/api/v1/me/passkeys/options").await;
    assert_eq!((r.status, r.code()), (403, "auth.reauth_required"));
    // A password, or a passkey, in the body then.
    let r = later
        .post(
            "/api/v1/me/passkeys/options",
            json!({"password": "wrong one"}),
        )
        .await;
    assert_eq!(
        r.body["fields"]["password"]["code"],
        "auth.password_incorrect"
    );
    let p = proof(&later, &mut a, 0).await;
    let r = later
        .post("/api/v1/me/passkeys/options", json!({"passkey": p}))
        .await;
    assert_eq!(r.status, 200, "{}", r.text);
    let r = later
        .post("/api/v1/me/passkeys/options", json!({"password": PASSWORD}))
        .await;
    assert_eq!(r.status, 200, "{}", r.text);
    let r = later.post("/api/v1/me/passkeys/options", json!({})).await;
    assert_eq!(r.body["fields"]["password"]["code"], "password.required");
    // A restriction applies as after a password: a new password is due.
    let ann_id = my_id(&ann).await;
    root.post(
        &format!("/api/v1/users/{ann_id}/password"),
        json!({"password": PASSWORD}),
    )
    .await;
    let c = t.localhost_client();
    c.refresh().await;
    let r = sign_in(&c, &mut a, 0, &Tweak::default()).await;
    assert_eq!(
        r.body["restriction"], "auth.password_change_required",
        "{}",
        r.text
    );
    let r = c.get("/api/v1/me/passkeys").await;
    assert_eq!((r.status, r.code()), (403, "auth.password_change_required"));
}

#[tokio::test]
async fn confirming_with_a_passkey_works_wherever_the_password_does() {
    let t = TestServer::start().await;
    let root = t.setup().await;
    // The super administrator, on localhost.
    let r = root.get("/api/v1/me").await;
    let root_name = r.body["username"].as_str().unwrap().to_owned();
    let boss = t.localhost_client();
    boss.sign_in(&root_name, ROOT_PASSWORD).await;
    let mut a = authenticator(&boss);
    // No passkey yet: nothing to ask the browser for.
    let r = boss.post_empty("/api/v1/session/elevate/options").await;
    assert_eq!((r.status, r.code()), (409, "passkey.none"));
    assert_eq!(r.body["message"], "You have no passkeys here yet.");
    add(&boss, &mut a, Alg::EdDsa, "Laptop").await;
    let o = boss
        .post_empty("/api/v1/session/elevate/options")
        .await
        .body;
    assert_eq!(
        o["allowCredentials"][0]["id"],
        json!(b64url(&a.credentials[0].id))
    );
    assert_eq!(o["userVerification"], "required");
    // The hidden area.
    let p = a.get(&o, 0);
    let r = boss
        .post("/api/v1/session/elevate", json!({"passkey": p}))
        .await;
    assert_eq!(r.status, 200, "{}", r.text);
    assert!(r.body["elevatedUntil"].is_string());
    // Two-step verification: set up, new recovery codes, turned off.
    t.advance(Duration::from_secs(16 * 60));
    let r = boss.post_empty("/api/v1/me/totp/setup").await;
    assert_eq!(r.code(), "auth.reauth_required");
    let p = proof(&boss, &mut a, 0).await;
    let r = boss
        .post("/api/v1/me/totp/setup", json!({"passkey": p}))
        .await;
    assert_eq!(r.status, 200, "{}", r.text);
    let secret = totp::decode_secret(r.body["secret"].as_str().unwrap()).unwrap();
    let code = format!(
        "{:06}",
        totp::code_at(&secret, totp::step_at(t.clock().now_ms()))
    );
    assert_eq!(
        boss.post("/api/v1/me/totp/enable", json!({"code": code}))
            .await
            .status,
        200
    );
    let p = proof(&boss, &mut a, 0).await;
    let r = boss
        .post("/api/v1/me/totp/recovery-codes", json!({"passkey": p}))
        .await;
    assert_eq!(
        r.body["recoveryCodes"].as_array().unwrap().len(),
        8,
        "{}",
        r.text
    );
    let p = proof(&boss, &mut a, 0).await;
    let r = boss
        .post("/api/v1/me/totp/disable", json!({"passkey": p}))
        .await;
    assert_eq!(r.status, 204, "{}", r.text);
    // Both, or neither: refused.
    let p = proof(&boss, &mut a, 0).await;
    let r = boss
        .post(
            "/api/v1/session/elevate",
            json!({"passkey": p, "password": ROOT_PASSWORD}),
        )
        .await;
    assert_eq!(r.status, 422);
    let r = boss.post("/api/v1/session/elevate", json!({})).await;
    assert_eq!(r.body["fields"]["password"]["code"], "password.required");
    // Someone else's passkey, a used or missing challenge: refused, and
    // nobody is signed out.
    let (ann, _) = localhost_user(&t, &root, "ann", "user").await;
    let mut ann_key = authenticator(&ann);
    add(&ann, &mut ann_key, Alg::Es256, "Ann's").await;
    let o = boss
        .post_empty("/api/v1/session/elevate/options")
        .await
        .body;
    let foreign = ann_key.get(&o, 0);
    let r = boss
        .post("/api/v1/session/elevate", json!({"passkey": foreign}))
        .await;
    assert_eq!((r.status, r.code()), (401, "passkey.not_registered"));
    let r = boss
        .post("/api/v1/session/elevate", json!({"passkey": foreign}))
        .await;
    assert_eq!((r.status, r.code()), (409, "passkey.challenge_expired"));
    assert_eq!(
        r.body["message"],
        "The passkey request timed out. Try again."
    );
    assert_eq!(boss.get("/api/v1/me").await.status, 200);
    // The super administrator's role moves with a passkey too.
    let ann_id = my_id(&ann).await;
    let p = proof(&boss, &mut a, 0).await;
    let r = boss
        .post(
            "/api/v1/super-admin/transfer",
            json!({"userId": ann_id, "passkey": p}),
        )
        .await;
    assert_eq!(r.status, 200, "{}", r.text);
    assert_eq!(ann.get("/api/v1/me").await.body["role"], "super_admin");
    // Audited, in its own words.
    let elevated: Vec<Value> = audit_actions(&root, "auth.elevate")
        .await
        .into_iter()
        .filter(|e| e["detail"]["method"] == "passkey")
        .collect();
    assert!(elevated.len() >= 5);
    assert_eq!(
        elevated[0]["message"],
        "{actor} confirmed it's them with a passkey."
    );
}

#[tokio::test]
async fn challenges_are_bound_used_once_and_run_out() {
    let t = TestServer::start().await;
    let root = t.setup().await;
    let (ann, _) = localhost_user(&t, &root, "ann", "user").await;
    let mut a = authenticator(&ann);
    add(&ann, &mut a, Alg::Es256, "Phone").await;
    // A sign-in answer used twice: the second finds no challenge.
    let c = t.localhost_client();
    c.refresh().await;
    let o = c.post_empty("/api/v1/session/passkey/options").await.body;
    assert_eq!(o["rpId"], "localhost");
    assert!(o.get("allowCredentials").is_none());
    let answer = a.get(&o, 0);
    let r = c
        .post("/api/v1/session/passkey", json!({"credential": answer}))
        .await;
    assert_eq!(r.status, 200, "{}", r.text);
    let other = t.localhost_client();
    other.refresh().await;
    let r = other
        .post("/api/v1/session/passkey", json!({"credential": answer}))
        .await;
    assert_eq!((r.status, r.code()), (409, "passkey.challenge_expired"));
    // Another browser's challenge does not serve this one.
    let d = t.localhost_client();
    d.refresh().await;
    let o = d.post_empty("/api/v1/session/passkey/options").await.body;
    let e = t.localhost_client();
    e.refresh().await;
    let r = e
        .post(
            "/api/v1/session/passkey",
            json!({"credential": a.get(&o, 0)}),
        )
        .await;
    assert_eq!(r.code(), "passkey.challenge_expired");
    // A newer challenge replaces the older one.
    let first = d.post_empty("/api/v1/session/passkey/options").await.body;
    let second = d.post_empty("/api/v1/session/passkey/options").await.body;
    let r = d
        .post(
            "/api/v1/session/passkey",
            json!({"credential": a.get(&first, 0)}),
        )
        .await;
    assert_eq!(r.code(), "passkey.invalid", "{}", r.text);
    let r = d
        .post(
            "/api/v1/session/passkey",
            json!({"credential": a.get(&second, 0)}),
        )
        .await;
    assert_eq!(r.code(), "passkey.challenge_expired");
    // Five minutes.
    let o = d.post_empty("/api/v1/session/passkey/options").await.body;
    t.advance(Duration::from_secs(5 * 60 + 1));
    let r = d
        .post(
            "/api/v1/session/passkey",
            json!({"credential": a.get(&o, 0)}),
        )
        .await;
    assert_eq!(r.code(), "passkey.challenge_expired");
    // A registration challenge ends with the session that asked for it.
    let o = ann.post_empty("/api/v1/me/passkeys/options").await;
    let o = if o.status == 200 {
        o.body
    } else {
        ann.post("/api/v1/me/passkeys/options", json!({"password": PASSWORD}))
            .await
            .body
    };
    let made = a.create(&o, Alg::Es256);
    ann.sign_in("ann", PASSWORD).await;
    let r = ann
        .post(
            "/api/v1/me/passkeys",
            json!({"name": "x", "credential": made}),
        )
        .await;
    assert_eq!((r.status, r.code()), (409, "passkey.challenge_expired"));
}

#[tokio::test]
async fn every_check_of_an_answer_holds_through_the_routes() {
    let t = TestServer::start_with(|o| o.sign_in.per_ip = 1000).await;
    let root = t.setup().await;
    let (ann, _) = localhost_user(&t, &root, "ann", "user").await;
    let mut a = authenticator(&ann);
    add(&ann, &mut a, Alg::Es256, "Phone").await;
    let tweaks: Vec<(&str, Tweak)> = vec![
        (
            "another origin",
            Tweak {
                origin: Some("https://evil.example".into()),
                ..Tweak::default()
            },
        ),
        (
            "another RP ID",
            Tweak {
                rp_id: Some("evil.example".into()),
                ..Tweak::default()
            },
        ),
        (
            "no user verification",
            Tweak {
                flags_clear: 0x04,
                ..Tweak::default()
            },
        ),
        (
            "the creation's type",
            Tweak {
                ceremony: Some("webauthn.create".into()),
                ..Tweak::default()
            },
        ),
        (
            "another challenge",
            Tweak {
                challenge: Some(vec![1; 32]),
                ..Tweak::default()
            },
        ),
        (
            "a bad signature",
            Tweak {
                bad_signature: true,
                ..Tweak::default()
            },
        ),
        (
            "a counter that went back",
            Tweak {
                counter: Some(0),
                ..Tweak::default()
            },
        ),
    ];
    // One good sign-in first, so the stored counter is above 0.
    let c = t.localhost_client();
    c.refresh().await;
    assert_eq!(sign_in(&c, &mut a, 0, &Tweak::default()).await.status, 200);
    for (what, tweak) in &tweaks {
        let c = t.localhost_client();
        c.refresh().await;
        let r = sign_in(&c, &mut a, 0, tweak).await;
        assert_eq!((r.status, r.code()), (401, "passkey.invalid"), "{what}");
        assert_eq!(c.refresh().await.body["state"], "anonymous", "{what}");
    }
    let failed = audit_actions(&root, "auth.passkey_failed").await;
    assert_eq!(failed.len(), tweaks.len());
    assert_eq!(
        failed[0]["message"],
        "A passkey sign-in as {target} failed."
    );
    assert_eq!(failed[0]["args"]["target"], "ann");
    // Another user handle: not this passkey's.
    let c = t.localhost_client();
    c.refresh().await;
    let t2 = Tweak {
        user_handle: Some(Some(vec![9; 32])),
        ..Tweak::default()
    };
    assert_eq!(
        sign_in(&c, &mut a, 0, &t2).await.code(),
        "passkey.not_registered"
    );
    // None at all is fine (some authenticators leave it out).
    let t3 = Tweak {
        user_handle: Some(None),
        ..Tweak::default()
    };
    assert_eq!(sign_in(&c, &mut a, 0, &t3).await.status, 200);
    // A credential that is not even well formed.
    let c = t.localhost_client();
    c.refresh().await;
    c.post_empty("/api/v1/session/passkey/options").await;
    let r = c
        .post(
            "/api/v1/session/passkey",
            json!({"credential": {"id": "%%", "type": "public-key",
                "response": {"clientDataJSON": "", "authenticatorData": "", "signature": ""}}}),
        )
        .await;
    assert_eq!(r.code(), "passkey.not_registered");

    // Adding: the same checks, and the algorithms.
    let bad_adds: Vec<(Tweak, &str)> = vec![
        (
            Tweak {
                origin: Some("http://localhost:1".into()),
                ..Tweak::default()
            },
            "passkey.invalid",
        ),
        (
            Tweak {
                flags_clear: 0x04,
                ..Tweak::default()
            },
            "passkey.invalid",
        ),
        (
            Tweak {
                cose_key: Some(es384_key()),
                ..Tweak::default()
            },
            "passkey.algorithm",
        ),
        (
            Tweak {
                cose_key: Some(vec![0xa1]),
                ..Tweak::default()
            },
            "passkey.invalid",
        ),
    ];
    for (tweak, code) in bad_adds {
        let o = ann
            .post("/api/v1/me/passkeys/options", json!({"password": PASSWORD}))
            .await
            .body;
        let made = a.create_with(&o, Alg::Es256, &tweak);
        let r = ann
            .post(
                "/api/v1/me/passkeys",
                json!({"name": "x", "credential": made}),
            )
            .await;
        assert_eq!((r.status, r.code()), (422, code), "{tweak:?}: {}", r.text);
    }
    // An id that is not the attested one.
    let o = ann
        .post("/api/v1/me/passkeys/options", json!({"password": PASSWORD}))
        .await
        .body;
    let mut made = a.create(&o, Alg::Es256);
    made["id"] = json!(b64url(&[1, 2, 3]));
    let r = ann
        .post(
            "/api/v1/me/passkeys",
            json!({"name": "x", "credential": made}),
        )
        .await;
    assert_eq!(r.code(), "passkey.invalid");
    // The same credential again, also for someone else: refused.
    let (bob, _) = localhost_user(&t, &root, "bob", "user").await;
    for c in [&ann, &bob] {
        let o = c
            .post("/api/v1/me/passkeys/options", json!({"password": PASSWORD}))
            .await
            .body;
        let again = a.create_again(&o, 0);
        let r = c
            .post(
                "/api/v1/me/passkeys",
                json!({"name": "x", "credential": again}),
            )
            .await;
        assert_eq!((r.status, r.code()), (409, "passkey.already_registered"));
        assert_eq!(r.body["message"], "This passkey is already added.");
    }
}

/// A well-formed COSE key of an algorithm not accepted here: ES384.
fn es384_key() -> Vec<u8> {
    let mut k = vec![
        0xa5, 0x01, 0x02, 0x03, 0x38, 0x22, 0x20, 0x02, 0x21, 0x58, 0x30,
    ];
    k.extend([1u8; 48]);
    k.extend([0x22, 0x58, 0x30]);
    k.extend([2u8; 48]);
    k
}

#[tokio::test]
async fn passkeys_and_the_password_lock_leave_each_other_alone() {
    let t = TestServer::start_with(|o| o.sign_in.lock_after = 3).await;
    let root = t.setup().await;
    let (ann, ann_id) = localhost_user(&t, &root, "ann", "user").await;
    let mut a = authenticator(&ann);
    add(&ann, &mut a, Alg::Es256, "Phone").await;
    // Failed passkeys do not count towards the lock.
    for _ in 0..5 {
        let c = t.localhost_client();
        c.refresh().await;
        let bad = Tweak {
            bad_signature: true,
            ..Tweak::default()
        };
        assert_eq!(sign_in(&c, &mut a, 0, &bad).await.code(), "passkey.invalid");
    }
    let c = t.localhost_client();
    let r = c
        .post(
            "/api/v1/session",
            json!({"username": "ann", "password": "wrong"}),
        )
        .await;
    assert_eq!(r.body["args"]["remainingAttempts"], 2, "{}", r.text);
    // Locked by wrong passwords: a passkey still signs in...
    for _ in 0..2 {
        c.post(
            "/api/v1/session",
            json!({"username": "ann", "password": "wrong"}),
        )
        .await;
    }
    let r = c
        .post(
            "/api/v1/session",
            json!({"username": "ann", "password": PASSWORD}),
        )
        .await;
    assert_eq!(r.code(), "auth.locked");
    let p = t.localhost_client();
    p.refresh().await;
    let r = sign_in(&p, &mut a, 0, &Tweak::default()).await;
    assert_eq!(r.body["state"], "authenticated", "{}", r.text);
    // ...and confirms (the password does not, while locked)...
    let r = p
        .post("/api/v1/session/elevate", json!({"password": PASSWORD}))
        .await;
    assert_eq!(r.code(), "auth.locked");
    let pf = proof(&p, &mut a, 0).await;
    let r = p
        .post("/api/v1/session/elevate", json!({"passkey": pf}))
        .await;
    assert_eq!(r.status, 200, "{}", r.text);
    // ...but neither lifts the lock nor resets the count.
    let creds = t
        .catalog
        .reader()
        .unwrap()
        .user_credentials("ann")
        .unwrap()
        .unwrap();
    assert!(creds.locked_until.is_some());
    assert_eq!(creds.failed_logins, 3);
    let _ = ann_id;
}

#[tokio::test]
async fn disabled_users_and_other_hosts_are_refused() {
    let t = TestServer::start().await;
    let root = t.setup().await;
    let (ann, ann_id) = localhost_user(&t, &root, "ann", "user").await;
    let mut a = authenticator(&ann);
    add(&ann, &mut a, Alg::Rs256, "Phone").await;
    let r = root
        .patch(
            &format!("/api/v1/users/{ann_id}"),
            json!({"disabled": true}),
        )
        .await;
    assert_eq!(r.status, 200, "{}", r.text);
    let c = t.localhost_client();
    c.refresh().await;
    let r = sign_in(&c, &mut a, 0, &Tweak::default()).await;
    assert_eq!((r.status, r.code()), (403, "auth.account_disabled"));
    let refused = audit_actions(&root, "auth.sign_in_refused").await;
    assert_eq!(refused[0]["detail"]["method"], "passkey");
    root.patch(
        &format!("/api/v1/users/{ann_id}"),
        json!({"disabled": false}),
    )
    .await;
    // An IP address is no place for passkeys (browsers refuse too).
    let ip = t.client();
    ip.sign_in("ann", PASSWORD).await;
    for path in [
        "/api/v1/me/passkeys/options",
        "/api/v1/session/elevate/options",
    ] {
        let r = ip.post_empty(path).await;
        assert_eq!((r.status, r.code()), (409, "passkey.unavailable"), "{path}");
    }
    let anon = t.client();
    anon.refresh().await;
    let r = anon.post_empty("/api/v1/session/passkey/options").await;
    assert_eq!(r.code(), "passkey.unavailable");
    // Nor plain HTTP at another host name: a trusted proxy's host counts,
    // and without HTTPS it is no place for passkeys either.
    let r = root
        .put(
            "/api/v1/settings/network",
            json!({"httpPort": 0, "trustedProxies": ["127.0.0.1"]}),
        )
        .await;
    assert_eq!(r.status, 200, "{}", r.text);
    let plain = t.client();
    plain.refresh().await;
    let r = plain
        .raw(
            plain
                .request(reqwest::Method::POST, "/api/v1/session/passkey/options")
                .header("x-forwarded-host", "nas.example.test"),
        )
        .await;
    assert_eq!(r.code(), "passkey.unavailable");
    // Over HTTPS at a host name: that site. A passkey made there works
    // only there.
    let host = "photos.example.test";
    let (cert, key, _) = certificate(t.dir.path(), "photos", &[host], 90);
    let port = t.reserve_port();
    let r = root
        .put(
            "/api/v1/settings/network",
            json!({"httpPort": 0, "httpsEnabled": true, "httpsPort": port,
                   "certificatePath": cert, "privateKeyPath": key,
                   "redirectHttpToHttps": false, "trustedProxies": []}),
        )
        .await;
    assert_eq!(r.status, 200, "{}", r.text);
    let secure = Client::resolving(
        &format!("https://{host}:{port}"),
        host,
        t.server().https_addr().unwrap(),
    );
    secure.sign_in("ann", PASSWORD).await;
    let o = secure.post_empty("/api/v1/me/passkeys/options").await;
    assert_eq!(o.body["rp"]["id"], host, "{}", o.text);
    let mut there = Authenticator::new(&secure.base);
    let made = there.create(&o.body, Alg::Es256);
    let r = secure
        .post(
            "/api/v1/me/passkeys",
            json!({"name": "There", "credential": made}),
        )
        .await;
    assert_eq!(r.status, 201, "{}", r.text);
    assert_eq!(r.body["rpId"], host);
    let s = Client::resolving(&secure.base, host, t.server().https_addr().unwrap());
    s.refresh().await;
    let r = sign_in(&s, &mut there, 0, &Tweak::default()).await;
    assert_eq!(r.body["state"], "authenticated", "{}", r.text);
    // At localhost it is not registered.
    let c = t.localhost_client();
    c.refresh().await;
    let o = c.post_empty("/api/v1/session/passkey/options").await.body;
    there.origin = c.base.clone();
    let answer = there.get(&o, 0);
    let r = c
        .post("/api/v1/session/passkey", json!({"credential": answer}))
        .await;
    assert_eq!(r.code(), "passkey.not_registered");
    // The administrators see how many there are, per host.
    let s = root.get("/api/v1/settings/passkeys").await.body;
    assert_eq!(s["count"], 2);
    assert_eq!(s["users"], 1);
    let hosts = s["hosts"].as_array().unwrap();
    assert_eq!(hosts.len(), 2);
    assert!(hosts.contains(&json!({"rpId": "localhost", "count": 1})));
}

#[tokio::test]
async fn limits_on_passkeys_and_their_ceremonies() {
    let t = TestServer::start_with(|o| o.sign_in.per_ip = 1000).await;
    let root = t.setup().await;
    let (ann, _) = localhost_user(&t, &root, "ann", "user").await;
    let mut a = authenticator(&ann);
    // Twenty at most.
    for i in 0..20 {
        if i > 0 && i % 9 == 0 {
            // Ten options per session in five minutes.
            t.advance(Duration::from_secs(5 * 60 + 1));
        }
        let o = ann
            .post("/api/v1/me/passkeys/options", json!({"password": PASSWORD}))
            .await;
        assert_eq!(o.status, 200, "{i}: {}", o.text);
        let made = a.create(&o.body, Alg::EdDsa);
        let r = ann
            .post(
                "/api/v1/me/passkeys",
                json!({"name": format!("Key {i}"), "credential": made}),
            )
            .await;
        assert_eq!(r.status, 201, "{i}: {}", r.text);
    }
    let r = ann
        .post("/api/v1/me/passkeys/options", json!({"password": PASSWORD}))
        .await;
    assert_eq!((r.status, r.code()), (409, "passkey.limit"));
    assert_eq!(r.body["args"]["max"], 20);
    assert_eq!(
        r.body["message"],
        "You have {max} passkeys, the most allowed. Remove one first."
    );
    // Options while signed in: ten per session in five minutes.
    let (bob, _) = localhost_user(&t, &root, "bob", "user").await;
    let mut b = authenticator(&bob);
    add(&bob, &mut b, Alg::Es256, "Phone").await;
    let mut codes = Vec::new();
    for _ in 0..11 {
        codes.push(
            bob.post_empty("/api/v1/session/elevate/options")
                .await
                .status,
        );
    }
    // One was taken by adding the passkey.
    assert_eq!(codes.iter().filter(|c| **c == 200).count(), 9, "{codes:?}");
    assert_eq!(codes.last(), Some(&429));
    let r = bob.post_empty("/api/v1/session/elevate/options").await;
    assert_eq!(r.code(), "rate_limited");
    assert!(r.body["args"]["retryAfterSeconds"].as_u64().unwrap() >= 1);
}

#[tokio::test]
async fn signing_in_counts_towards_the_addresses_limit() {
    let t = TestServer::start_with(|o| o.sign_in.per_ip = 4).await;
    let _root = t.setup().await;
    let c = t.localhost_client();
    c.refresh().await;
    let mut statuses = Vec::new();
    for _ in 0..5 {
        statuses.push(c.post_empty("/api/v1/session/passkey/options").await.status);
    }
    assert_eq!(statuses, [200, 200, 200, 429, 429]);
}

#[tokio::test]
async fn administrators_remove_a_users_passkeys_but_not_the_super_administrators() {
    let t = TestServer::start().await;
    let root = t.setup().await;
    let root_id = my_id(&root).await;
    let boss = t.localhost_client();
    boss.sign_in("root", ROOT_PASSWORD).await;
    let mut rk = authenticator(&boss);
    add(&boss, &mut rk, Alg::Es256, "Root's").await;
    let (ada, _) = localhost_user(&t, &root, "ada", "admin").await;
    let (ann, ann_id) = localhost_user(&t, &root, "ann", "user").await;
    let mut a = authenticator(&ann);
    add(&ann, &mut a, Alg::Es256, "One").await;
    add(&ann, &mut a, Alg::EdDsa, "Two").await;
    // Users see only their own.
    let r = ann.get(&format!("/api/v1/users/{ann_id}/passkeys")).await;
    assert_eq!(r.code(), "auth.forbidden");
    let r = ada.get(&format!("/api/v1/users/{ann_id}/passkeys")).await;
    assert_eq!(r.body["items"].as_array().unwrap().len(), 2);
    assert_eq!(ada.get("/api/v1/users/999999/passkeys").await.status, 404);
    // Removing a user's.
    let r = ada
        .delete(&format!("/api/v1/users/{ann_id}/passkeys"))
        .await;
    assert_eq!((r.status, r.body["count"].clone()), (200, json!(2)));
    let removed = audit_actions(&root, "passkey.remove_all").await;
    assert_eq!(
        removed[0]["message"],
        "{actor} removed the passkeys of {target}."
    );
    assert_eq!(removed[0]["args"]["target"], "ann");
    assert_eq!(removed[0]["detail"]["count"], 2);
    let c = t.localhost_client();
    c.refresh().await;
    assert_eq!(
        sign_in(&c, &mut a, 0, &Tweak::default()).await.code(),
        "passkey.not_registered"
    );
    // Not the super administrator's, except by themself.
    let r = ada
        .delete(&format!("/api/v1/users/{root_id}/passkeys"))
        .await;
    assert_eq!((r.status, r.code()), (403, "user.super_admin_protected"));
    let r = boss
        .delete(&format!("/api/v1/users/{root_id}/passkeys"))
        .await;
    assert_eq!((r.status, r.body["count"].clone()), (200, json!(1)));
}

/// The person hears of every passkey added to their sign-in (also on their
/// outside channels, whatever they chose there), and a new password,
/// their own or one an administrator set, says how many passkeys still
/// sign in and where to remove them, to them and in the answer.
#[tokio::test]
async fn new_passkeys_are_told_and_new_passwords_say_which_stay() {
    let ntfy = icv_testkit::Capture::start();
    let t = TestServer::start().await;
    let root = t.setup().await;
    let (ada, _) = localhost_user(&t, &root, "ada", "admin").await;
    let (ann, ann_id) = localhost_user(&t, &root, "ann", "user").await;
    let r = root
        .post(
            "/api/v1/settings/notification-channels",
            json!({"name": "Phones", "settings": {"kind": "ntfy", "serverUrl": ntfy.base(),
                   "topic": "family"}}),
        )
        .await;
    assert_eq!(r.status, 201, "{}", r.text);
    let channel = r.body["id"].as_str().unwrap().to_owned();
    ann.patch(
        &format!("/api/v1/me/notification-channels/{channel}"),
        json!({"address": "ann-phone"}),
    )
    .await;
    // Ann wants no account problems outside; security notices still go.
    ann.patch(
        "/api/v1/me/preferences",
        json!({"notifications": {"accountProblems": false, "syncReports": false, "system": false}}),
    )
    .await;

    let mut a = authenticator(&ann);
    let r = add(&ann, &mut a, Alg::Es256, "Mac (Chrome)").await;
    assert_eq!(r.status, 201, "{}", r.text);
    let n = ann.get("/api/v1/notifications").await;
    let item = &n.body["items"][0];
    assert_eq!(item["code"], "security.passkey_added");
    assert_eq!(item["severity"], "warning");
    assert_eq!(item["title"], "New passkey for {user}");
    assert_eq!(
        (
            item["args"]["user"].as_str(),
            item["args"]["name"].as_str(),
            item["args"]["host"].as_str()
        ),
        (Some("ann"), Some("Mac (Chrome)"), Some("localhost"))
    );
    assert!(item["link"].is_null());
    assert!(
        eventually(PATIENCE, || async {
            ntfy.requests().iter().any(|q| q.path == "/ann-phone")
        })
        .await
    );
    let got = ntfy
        .requests()
        .into_iter()
        .find(|q| q.path == "/ann-phone")
        .unwrap();
    assert_eq!(got.header("title"), Some("New passkey for ann"));
    assert!(
        got.body.contains("Mac (Chrome)")
            && got
                .body
                .contains("Settings and administration › Sign-in and security")
    );
    // Nobody else hears of it.
    let others = root.get("/api/v1/notifications").await;
    assert!(!others.text.contains("security.passkey_added"));
    add(&ann, &mut a, Alg::EdDsa, "iPhone (Safari)").await;

    // Her own new password: the passkeys stay, the answer and a notice
    // say so.
    let r = ann
        .post(
            "/api/v1/me/password",
            json!({"currentPassword": PASSWORD, "newPassword": "a brand new password"}),
        )
        .await;
    assert_eq!(
        (r.status, r.body["passkeys"].clone()),
        (200, json!(2)),
        "{}",
        r.text
    );
    let n = ann.get("/api/v1/notifications").await;
    let item = &n.body["items"][0];
    assert_eq!(item["code"], "security.password_changed");
    assert_eq!(item["title"], "Password changed for {user}");
    assert_eq!(
        item["body"],
        "{count} passkeys still sign in as {user}. Remove any you don't recognise in Settings and administration › Sign-in and security."
    );
    assert_eq!(item["args"]["count"], 2);
    assert_eq!(
        ann.get("/api/v1/me/passkeys").await.body["items"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    // An administrator sets it: they read the count, Ann is told.
    let r = ada
        .post(&format!("/api/v1/users/{ann_id}/password"), json!({}))
        .await;
    assert_eq!(r.status, 200, "{}", r.text);
    assert_eq!(r.body["passkeys"], 2);
    assert!(r.body["generatedPassword"].is_string());
    let fresh = t.localhost_client();
    let generated = r.body["generatedPassword"].as_str().unwrap().to_owned();
    fresh.sign_in("ann", &generated).await;
    let n = fresh
        .raw(fresh.request(reqwest::Method::GET, "/api/v1/me"))
        .await;
    assert_eq!(n.status, 200);
    let rows = t
        .catalog
        .reader()
        .unwrap()
        .notifications(icv_catalog::UserId::new(ann_id), false, None, 10)
        .unwrap();
    assert_eq!(rows[0].kind, "security.password_reset");
    assert_eq!(rows[0].payload["title"], "New password for {user}");
    // Without passkeys there is nothing to remind of.
    ada.delete(&format!("/api/v1/users/{ann_id}/passkeys"))
        .await;
    let r = ada
        .post(&format!("/api/v1/users/{ann_id}/password"), json!({}))
        .await;
    assert_eq!(r.body["passkeys"], 0);
    let rows = t
        .catalog
        .reader()
        .unwrap()
        .notifications(icv_catalog::UserId::new(ann_id), false, None, 10)
        .unwrap();
    assert_eq!(rows[0].kind, "security.password_reset");
    assert_eq!(
        rows.iter()
            .filter(|n| n.kind == "security.password_reset")
            .count(),
        1
    );
    // One passkey is said in the singular.
    let kept = icv_server::notify::passkeys_kept("ann", 1, true);
    assert_eq!(
        kept.body.as_deref(),
        Some(
            "{count} passkey still signs in as {user}. If you don't recognise it, remove it in Settings and administration › Sign-in and security."
        )
    );
}
