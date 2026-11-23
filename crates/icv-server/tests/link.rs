//! Linking an Apple ID from the website and signing in to Apple again,
//! against the stand-in for Apple's sign-in service and iCloud
//! (`icv-testkit`): every outcome of a sign-in, the code (wrong, expired,
//! sent again), the flow's lifetime, the limits on sign-ins (also after a
//! restart), the password kept or not, signing in again by the owner, an
//! administrator, or the service itself.

mod common;

use std::time::Duration;

use common::*;
use icv_catalog::AccountId;
use icv_testkit::{AppleAccount, AuthFault, AuthStep, Fake};
use serde_json::{Value, json};

const APPLE_ID: &str = "meiling@example.invalid";
const APPLE_PASSWORD: &str = "apple password 1";

fn fake_with(f: impl FnOnce(&mut AppleAccount)) -> Fake {
    let fake = Fake::start();
    fake.add_photos(0, 3);
    let mut a = AppleAccount::new(APPLE_ID, APPLE_PASSWORD);
    f(&mut a);
    fake.add_apple_account(a);
    fake
}

async fn start(c: &Client, body: Value) -> Resp {
    c.post("/api/v1/accounts/link", body).await
}

fn link_body() -> Value {
    json!({"appleId": APPLE_ID, "password": APPLE_PASSWORD})
}

/// Starts linking and enters the code: the flow is signed in.
async fn signed_in(t: &TestServer, fake: &Fake, c: &Client) -> String {
    let r = start(c, link_body()).await;
    assert_eq!(r.status, 201, "{}", r.text);
    assert_eq!(r.body["state"], "code_required", "{}", r.text);
    let flow = r.body["id"].as_str().unwrap().to_owned();
    let code = fake.device_code(APPLE_ID).unwrap();
    let r = c
        .post(
            &format!("/api/v1/accounts/link/{flow}/code"),
            json!({"code": code}),
        )
        .await;
    assert_eq!(r.status, 200, "{}", r.text);
    assert_eq!(r.body["state"], "authenticated");
    let _ = t;
    flow
}

async fn complete(t: &TestServer, c: &Client, flow: &str, extra: Value) -> Resp {
    let mut body = json!({
        "name": "Meiling's iCloud",
        "backupFolder": t.photos().join("meiling").display().to_string(),
    });
    if let (Value::Object(b), Value::Object(e)) = (&mut body, extra) {
        b.extend(e);
    }
    c.post(&format!("/api/v1/accounts/link/{flow}/complete"), body)
        .await
}

/// Starts a sync, waiting for one that runs to end first.
async fn sync_now(c: &Client, account: &str) {
    for _ in 0..200 {
        let r = c
            .post_empty(&format!("/api/v1/accounts/{account}/sync"))
            .await;
        if r.status == 202 {
            return;
        }
        assert_eq!(r.code(), "sync.already_running", "{}", r.text);
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("no sync could start");
}

async fn wait_status(c: &Client, account: &str, want: &str) -> Value {
    let mut last = Value::Null;
    for _ in 0..200 {
        let r = c.get(&format!("/api/v1/accounts/{account}")).await;
        last = r.body;
        if last["status"] == want && last["sync"].is_null() {
            return last;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("the account never became {want}: {last}");
}

#[tokio::test]
async fn linking_signs_in_with_the_code_and_makes_the_account() {
    let fake = fake_with(|_| {});
    let t = TestServer::with_fake(&fake, |_| {}).await;
    let root = t.setup().await;
    let (ann, ann_id) = t.user(&root, "ann", "user").await;
    let r = start(&ann, link_body()).await;
    assert_eq!(r.status, 201, "{}", r.text);
    let flow = r.body["id"].as_str().unwrap().to_owned();
    assert_eq!(r.body["state"], "code_required");
    assert_eq!(r.body["kind"], "link");
    assert_eq!(r.body["owner"]["id"], ann_id.to_string());
    assert_eq!(r.body["code"]["length"], 6);
    assert_eq!(r.body["code"]["attemptsLeft"], 3);
    assert!(!r.text.contains(APPLE_PASSWORD));
    assert_eq!(fake.apple_stats(APPLE_ID).codes_sent, 1);
    // A wrong code: the tries left.
    let r = ann
        .post(
            &format!("/api/v1/accounts/link/{flow}/code"),
            json!({"code": "000000"}),
        )
        .await;
    assert_eq!(r.status, 422, "{}", r.text);
    assert_eq!(r.body["fields"]["code"]["code"], "apple.code_incorrect");
    assert_eq!(r.body["fields"]["code"]["args"]["attemptsLeft"], 2);
    let r = ann
        .post(
            &format!("/api/v1/accounts/link/{flow}/code"),
            json!({"code": "12ab56"}),
        )
        .await;
    assert_eq!(r.body["fields"]["code"]["code"], "apple.code_format");
    // The flow says where it is.
    let r = ann.get(&format!("/api/v1/accounts/link/{flow}")).await;
    assert_eq!(r.body["state"], "code_required");
    assert_eq!(r.body["code"]["attemptsLeft"], 2);
    // Another browser of the same user does not see it.
    let other = t.client();
    other.sign_in("ann", PASSWORD).await;
    assert_eq!(
        other
            .get(&format!("/api/v1/accounts/link/{flow}"))
            .await
            .status,
        404
    );
    // The right code: signed in, trusted.
    let code = fake.device_code(APPLE_ID).unwrap();
    let r = ann
        .post(
            &format!("/api/v1/accounts/link/{flow}/code"),
            json!({"code": code}),
        )
        .await;
    assert_eq!(r.status, 200, "{}", r.text);
    assert_eq!(r.body["state"], "authenticated");
    let s = fake.apple_stats(APPLE_ID);
    assert_eq!((s.sign_ins, s.trusts, s.account_logins), (1, 1, 1));
    // Options that do not fit are refused field by field.
    let r = complete(
        &t,
        &ann,
        &flow,
        json!({"backupFolder": "/etc/x", "schedule": {"enabled": true, "everyMinutes": 1, "cron": null, "windows": []}}),
    )
    .await;
    assert_eq!(r.status, 422, "{}", r.text);
    assert_eq!(
        r.body["fields"]["backupFolder"]["code"],
        "backup.outside_roots"
    );
    let r = complete(
        &t,
        &ann,
        &flow,
        json!({"schedule": {"enabled": true, "everyMinutes": 1, "cron": null, "windows": []}, "template": "{yyyy}"}),
    )
    .await;
    assert_eq!(r.status, 422, "{}", r.text);
    assert_eq!(r.body["fields"]["schedule"]["code"], "schedule.invalid");
    assert_eq!(r.body["fields"]["template"]["code"], "layout.invalid");
    // Mirror mode needs its confirmation.
    let r = complete(
        &t,
        &ann,
        &flow,
        json!({"policy": {"mode": "mirror", "mirrorAfterDays": 7, "trashDays": 30}}),
    )
    .await;
    assert_eq!(
        (r.status, r.code()),
        (409, "account.mirror_confirmation_required")
    );
    let r = complete(&t, &ann, &flow, json!({"viewers": [ann_id.to_string()]})).await;
    assert_eq!(r.status, 201, "{}", r.text);
    let account = r.body["id"].as_str().unwrap().to_owned();
    assert_eq!(r.body["access"], "owner");
    assert_eq!(r.body["signIn"]["passwordStored"], true);
    assert!(r.body["signIn"]["trustExpiresAt"].is_string());
    assert_eq!(r.body["schedule"]["everyMinutes"], 1440);
    assert!(!r.text.contains(APPLE_PASSWORD));
    // The flow is done and forgets its secrets.
    let r = ann.get(&format!("/api/v1/accounts/link/{flow}")).await;
    assert_eq!(r.body["state"], "done");
    assert_eq!(r.body["accountId"], account);
    // The session and the password are sealed in the catalog.
    let id = AccountId::new(account.parse().unwrap());
    let reader = t.catalog.reader().unwrap();
    let session = reader
        .account_secret(id, "icloud_session")
        .unwrap()
        .unwrap();
    let password = reader.account_secret(id, "password").unwrap().unwrap();
    assert!(
        !password
            .ciphertext
            .windows(APPLE_PASSWORD.len())
            .any(|w| w == APPLE_PASSWORD.as_bytes())
    );
    assert!(!session.ciphertext.windows(12).any(|w| w == b"WEBAUTH-TOKE"));
    drop(reader);
    // The first sync ran with the new session (the stand-in checks it).
    let d = wait_status(&ann, &account, "ok").await;
    assert_eq!(d["itemCount"], 3);
    assert!(fake.apple_stats(APPLE_ID).validations >= 1);
    // Linking the same Apple ID again is refused before Apple is asked.
    let before = fake.apple_stats(APPLE_ID).sign_ins;
    let r = start(&root, link_body()).await;
    assert_eq!((r.status, r.code()), (409, "account.apple_id_taken"));
    assert_eq!(fake.apple_stats(APPLE_ID).sign_ins, before);
}

#[tokio::test]
async fn sign_in_outcomes_each_have_their_answer() {
    // A wrong password: the flow ends; nothing is kept.
    let fake = fake_with(|_| {});
    let t = TestServer::with_fake(&fake, |_| {}).await;
    let root = t.setup().await;
    let r = start(
        &root,
        json!({"appleId": APPLE_ID, "password": "not it at all"}),
    )
    .await;
    assert_eq!(r.status, 422, "{}", r.text);
    assert_eq!(
        r.body["fields"]["password"]["code"],
        "apple.password_incorrect"
    );
    assert_eq!(t.server().state().flows_len(), 0);
    // Locked, throttled.
    fake.apple(|i| i.account_mut(APPLE_ID).unwrap().locked = true);
    let r = start(&root, link_body()).await;
    assert_eq!((r.status, r.code()), (409, "apple.account_locked"));
    // A locked Apple ID is not tried again for a while.
    fake.apple(|i| i.account_mut(APPLE_ID).unwrap().locked = false);
    let before = fake.apple_stats(APPLE_ID).sign_ins;
    let r = start(&root, link_body()).await;
    assert_eq!((r.status, r.code()), (409, "apple.account_locked"));
    assert_eq!(fake.apple_stats(APPLE_ID).sign_ins, before);

    let others = [
        ("throttled@example.invalid", "apple.throttled", 429u16),
        ("key@example.invalid", "apple.security_key", 409),
        ("sms@example.invalid", "apple.sms_only", 409),
        ("adp@example.invalid", "apple.adp", 409),
        ("noweb@example.invalid", "apple.web_access_off", 409),
        ("terms@example.invalid", "apple.repair_needed", 409),
    ];
    for (id, _, _) in &others {
        let mut a = AppleAccount::new(id, APPLE_PASSWORD);
        match *id {
            "key@example.invalid" => a.security_keys = true,
            "sms@example.invalid" => a.trusted_devices = 0,
            "adp@example.invalid" => a.adp = true,
            "noweb@example.invalid" => a.web_access = false,
            "terms@example.invalid" => a.repair_needed = true,
            _ => {}
        }
        fake.add_apple_account(a);
    }
    fake.apple(|i| i.fail_next(AuthStep::SignInInit, AuthFault::Throttled(120)));
    for (id, code, status) in others {
        let r = start(&root, json!({"appleId": id, "password": APPLE_PASSWORD})).await;
        let r = if r.status == 201 {
            // These show only after the code, at the account login.
            let flow = r.body["id"].as_str().unwrap().to_owned();
            let c = fake.device_code(id).unwrap();
            root.post(
                &format!("/api/v1/accounts/link/{flow}/code"),
                json!({"code": c}),
            )
            .await
        } else {
            r
        };
        assert_eq!((r.status, r.code()), (status, code), "{id}: {}", r.text);
        if code == "apple.throttled" {
            assert_eq!(r.header("retry-after"), Some("120"));
        }
    }
    // Escrow after the code: the password proof again, then signed in.
    let mut a = AppleAccount::new("escrow@example.invalid", APPLE_PASSWORD);
    a.escrow_after_code = true;
    fake.add_apple_account(a);
    let r = start(
        &root,
        json!({"appleId": "escrow@example.invalid", "password": APPLE_PASSWORD}),
    )
    .await;
    let flow = r.body["id"].as_str().unwrap().to_owned();
    let c = fake.device_code("escrow@example.invalid").unwrap();
    let r = root
        .post(
            &format!("/api/v1/accounts/link/{flow}/code"),
            json!({"code": c}),
        )
        .await;
    assert_eq!(r.body["state"], "authenticated", "{}", r.text);
    assert_eq!(fake.apple_stats("escrow@example.invalid").escrows, 1);
    // Leaving a flow forgets it.
    assert_eq!(
        root.delete(&format!("/api/v1/accounts/link/{flow}"))
            .await
            .status,
        204
    );
    assert_eq!(
        root.get(&format!("/api/v1/accounts/link/{flow}"))
            .await
            .status,
        404
    );
}

#[tokio::test]
async fn codes_expire_and_can_be_sent_again_within_limits() {
    let fake = fake_with(|_| {});
    let t = TestServer::with_fake(&fake, |o| {
        o.apple_limits.code_lifetime = Duration::from_millis(600);
        o.apple_limits.resend_after = Duration::from_millis(300);
        o.apple_limits.resends = 2;
    })
    .await;
    let root = t.setup().await;
    let r = start(&root, link_body()).await;
    let flow = r.body["id"].as_str().unwrap().to_owned();
    let first = fake.device_code(APPLE_ID).unwrap();
    // Too soon for another.
    let r = root
        .post_empty(&format!("/api/v1/accounts/link/{flow}/resend"))
        .await;
    assert_eq!((r.status, r.code()), (429, "link.resend_too_soon"));
    tokio::time::sleep(Duration::from_millis(700)).await;
    // Too old: not even sent to Apple.
    let submitted = fake.apple_stats(APPLE_ID).codes_submitted;
    let r = root
        .post(
            &format!("/api/v1/accounts/link/{flow}/code"),
            json!({"code": first}),
        )
        .await;
    assert_eq!((r.status, r.code()), (409, "apple.code_expired"));
    assert_eq!(fake.apple_stats(APPLE_ID).codes_submitted, submitted);
    // A new code; the old one stops working.
    let r = root
        .post_empty(&format!("/api/v1/accounts/link/{flow}/resend"))
        .await;
    assert_eq!(r.status, 200, "{}", r.text);
    assert_eq!(r.body["code"]["resendsLeft"], 1);
    let second = fake.device_code(APPLE_ID).unwrap();
    if second != first {
        let r = root
            .post(
                &format!("/api/v1/accounts/link/{flow}/code"),
                json!({"code": first}),
            )
            .await;
        assert_eq!(r.status, 422, "{}", r.text);
    }
    // Three wrong codes: a new one is needed.
    for _ in 0..3 {
        root.post(
            &format!("/api/v1/accounts/link/{flow}/code"),
            json!({"code": "999999"}),
        )
        .await;
    }
    let r = root
        .post(
            &format!("/api/v1/accounts/link/{flow}/code"),
            json!({"code": second}),
        )
        .await;
    assert_eq!((r.status, r.code()), (409, "apple.code_attempts"));
    tokio::time::sleep(Duration::from_millis(350)).await;
    let r = root
        .post_empty(&format!("/api/v1/accounts/link/{flow}/resend"))
        .await;
    assert_eq!(r.status, 200, "{}", r.text);
    let third = fake.device_code(APPLE_ID).unwrap();
    tokio::time::sleep(Duration::from_millis(350)).await;
    // No more codes for this flow.
    let r = root
        .post_empty(&format!("/api/v1/accounts/link/{flow}/resend"))
        .await;
    assert_eq!((r.status, r.code()), (429, "link.resend_limit"));
    let r = root
        .post(
            &format!("/api/v1/accounts/link/{flow}/code"),
            json!({"code": third}),
        )
        .await;
    assert_eq!(r.body["state"], "authenticated", "{}", r.text);
}

#[tokio::test]
async fn flows_expire_one_per_apple_id_and_users_may_be_kept_from_linking() {
    let fake = fake_with(|_| {});
    let t = TestServer::with_fake(&fake, |o| {
        o.apple_limits.flow_lifetime = Duration::from_millis(500);
        o.apple_limits.code_lifetime = Duration::from_millis(500);
    })
    .await;
    let root = t.setup().await;
    let (ann, _) = t.user(&root, "ann", "user").await;
    let (bob, bob_id) = t.user(&root, "bob", "user").await;
    let r = start(&ann, link_body()).await;
    let flow = r.body["id"].as_str().unwrap().to_owned();
    // Someone else cannot start on the same Apple ID meanwhile.
    let r = start(&bob, link_body()).await;
    assert_eq!((r.status, r.code()), (409, "link.in_progress"));
    // A user links only their own.
    let r = start(
        &ann,
        json!({"appleId": "x@example.invalid", "password": "x", "ownerId": bob_id.to_string()}),
    )
    .await;
    assert_eq!((r.status, r.code()), (403, "auth.forbidden"));
    tokio::time::sleep(Duration::from_millis(700)).await;
    let r = ann.get(&format!("/api/v1/accounts/link/{flow}")).await;
    assert_eq!((r.status, r.code()), (410, "link.expired"));
    assert_eq!(
        ann.get(&format!("/api/v1/accounts/link/{flow}"))
            .await
            .status,
        404
    );
    assert_eq!(t.server().state().flows_len(), 0);
    // The instance can keep users from linking; administrators still can.
    root.patch("/api/v1/settings", json!({"usersMayLinkAccounts": false}))
        .await;
    let r = start(&ann, link_body()).await;
    assert_eq!((r.status, r.code()), (403, "link.disabled"));
    let r = start(
        &root,
        json!({"appleId": APPLE_ID, "password": APPLE_PASSWORD, "ownerId": bob_id.to_string()}),
    )
    .await;
    assert_eq!(r.status, 201, "{}", r.text);
    assert_eq!(r.body["owner"]["username"], "bob");
}

#[tokio::test]
async fn sign_ins_are_limited_also_across_restarts() {
    let fake = fake_with(|_| {});
    let t = TestServer::with_fake(&fake, |o| o.apple_limits.per_apple_id = 3).await;
    let root = t.setup().await;
    // Two wrong passwords: no third try for a day.
    for _ in 0..2 {
        let r = start(
            &root,
            json!({"appleId": APPLE_ID, "password": "wrong password"}),
        )
        .await;
        assert_eq!(
            r.body["fields"]["password"]["code"],
            "apple.password_incorrect"
        );
    }
    let r = start(&root, link_body()).await;
    assert_eq!(
        (r.status, r.code()),
        (429, "apple.password_limit"),
        "{}",
        r.text
    );
    assert!(r.header("retry-after").is_some());
    assert_eq!(fake.apple_stats(APPLE_ID).sign_ins, 2);
    // The Apple ID counts in any case of letters.
    let r = start(
        &root,
        json!({"appleId": APPLE_ID.to_uppercase(), "password": APPLE_PASSWORD}),
    )
    .await;
    assert_eq!(r.code(), "apple.password_limit");
    // After a restart the record is still there.
    let mut t = t;
    t.stop().await;
    let t = t.restart(&fake, |o| o.apple_limits.per_apple_id = 3).await;
    let root = t.client();
    root.sign_in("root", ROOT_PASSWORD).await;
    let r = start(&root, link_body()).await;
    assert_eq!(r.code(), "apple.password_limit");
    assert_eq!(fake.apple_stats(APPLE_ID).sign_ins, 2);
    // Another Apple ID: three sign-ins, then the window is full.
    let other = "other@example.invalid";
    fake.add_apple_account(AppleAccount::new(other, APPLE_PASSWORD));
    for _ in 0..3 {
        let r = start(&root, json!({"appleId": other, "password": APPLE_PASSWORD})).await;
        assert_eq!(r.status, 201, "{}", r.text);
        let flow = r.body["id"].as_str().unwrap().to_owned();
        root.delete(&format!("/api/v1/accounts/link/{flow}")).await;
    }
    let r = start(&root, json!({"appleId": other, "password": APPLE_PASSWORD})).await;
    assert_eq!((r.status, r.code()), (429, "apple.sign_in_limit"));
    assert_eq!(fake.apple_stats(other).sign_ins, 3);
}

#[tokio::test]
async fn without_a_stored_password_signing_in_again_asks_for_it() {
    let fake = fake_with(|_| {});
    let t = TestServer::with_fake(&fake, |_| {}).await;
    let root = t.setup().await;
    let (ann, _) = t.user(&root, "ann", "user").await;
    let r = start(
        &ann,
        json!({"appleId": APPLE_ID, "password": APPLE_PASSWORD, "storePassword": false}),
    )
    .await;
    let flow = r.body["id"].as_str().unwrap().to_owned();
    let code = fake.device_code(APPLE_ID).unwrap();
    ann.post(
        &format!("/api/v1/accounts/link/{flow}/code"),
        json!({"code": code}),
    )
    .await;
    let r = complete(&t, &ann, &flow, json!({})).await;
    assert_eq!(r.status, 201, "{}", r.text);
    assert_eq!(r.body["signIn"]["passwordStored"], false);
    let account = r.body["id"].as_str().unwrap().to_owned();
    let id = AccountId::new(account.parse().unwrap());
    assert!(
        t.catalog
            .reader()
            .unwrap()
            .account_secret(id, "password")
            .unwrap()
            .is_none()
    );
    wait_status(&ann, &account, "ok").await;
    // The session ends (as after a long time): the next sync says so and
    // the owner and the administrators are told.
    fake.apple(|i| i.expire_web_sessions(APPLE_ID));
    sync_now(&ann, &account).await;
    let d = wait_status(&ann, &account, "needs_reauth").await;
    assert_eq!(d["statusDetail"]["code"], "account.session_expired");
    assert_eq!(d["signIn"]["state"], "expired");
    assert!(d["statusDetail"]["args"]["owner"].is_string());
    let sign_ins = fake.apple_stats(APPLE_ID).sign_ins;
    let n = ann.get("/api/v1/notifications").await;
    assert_eq!(
        n.body["items"][0]["code"], "account.needs_reauth",
        "{}",
        n.text
    );
    assert!(
        !n.text.contains("sign in again"),
        "no English sentence is stored: {}",
        n.text
    );
    // Syncing waits for a person.
    let r = ann
        .post_empty(&format!("/api/v1/accounts/{account}/sync"))
        .await;
    assert_eq!((r.status, r.code()), (409, "account.needs_reauth"));
    // Without a stored password, signing in again needs it.
    let r = ann
        .post_empty(&format!("/api/v1/accounts/{account}/reauth"))
        .await;
    assert_eq!(r.status, 422, "{}", r.text);
    assert_eq!(
        r.body["fields"]["password"]["code"],
        "apple.password_required"
    );
    // With it, the trust token spares the code.
    let r = ann
        .post(
            &format!("/api/v1/accounts/{account}/reauth"),
            json!({"password": APPLE_PASSWORD}),
        )
        .await;
    assert_eq!(r.status, 201, "{}", r.text);
    assert_eq!(r.body["state"], "done", "{}", r.text);
    assert_eq!(fake.apple_stats(APPLE_ID).sign_ins, sign_ins + 1);
    assert_eq!(
        fake.apple_stats(APPLE_ID).codes_sent,
        1,
        "no new code was needed"
    );
    wait_status(&ann, &account, "ok").await;
}

#[tokio::test]
async fn signing_in_again_by_the_owner_an_administrator_or_the_service() {
    let fake = fake_with(|_| {});
    let t = TestServer::with_fake(&fake, |o| {
        o.apple_limits.unattended_every = Duration::from_millis(200);
    })
    .await;
    let root = t.setup().await;
    let (admin, _) = t.user(&root, "ada", "admin").await;
    let (ann, _) = t.user(&root, "ann", "user").await;
    let (bob, bob_id) = t.user(&root, "bob", "user").await;
    let (cat, _) = t.user(&root, "cat", "user").await;
    let flow = signed_in(&t, &fake, &ann).await;
    let r = complete(
        &t,
        &ann,
        &flow,
        json!({"viewers": [bob_id.to_string()], "start": "none"}),
    )
    .await;
    let account = r.body["id"].as_str().unwrap().to_owned();
    // The session ends but the trust lasts: the service signs in again by
    // itself with the stored password, once, without a code.
    fake.apple(|i| i.expire_web_sessions(APPLE_ID));
    let codes = fake.apple_stats(APPLE_ID).codes_sent;
    sync_now(&ann, &account).await;
    let mut ok = false;
    for _ in 0..200 {
        let d = ann.get(&format!("/api/v1/accounts/{account}")).await.body;
        if fake.apple_stats(APPLE_ID).sign_ins == 2
            && d["status"] != "needs_reauth"
            && d["sync"].is_null()
        {
            ok = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(ok, "the service did not sign in again by itself");
    assert_eq!(fake.apple_stats(APPLE_ID).codes_sent, codes);
    // Trust gone too: it tries once, asks for no code, and leaves it to a
    // person.
    tokio::time::sleep(Duration::from_millis(250)).await;
    fake.apple(|i| {
        i.expire_web_sessions(APPLE_ID);
        i.expire_trust(APPLE_ID);
    });
    sync_now(&ann, &account).await;
    wait_status(&ann, &account, "needs_reauth").await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(
        fake.apple_stats(APPLE_ID).codes_sent,
        codes,
        "nobody was there for a code"
    );
    // A viewer may not; someone unrelated does not even see it.
    let r = bob
        .post_empty(&format!("/api/v1/accounts/{account}/reauth"))
        .await;
    assert_eq!((r.status, r.code()), (403, "auth.forbidden"));
    let r = cat
        .post_empty(&format!("/api/v1/accounts/{account}/reauth"))
        .await;
    assert_eq!(r.status, 404);
    // An administrator for the owner: the stored password, then the code
    // (on the owner's devices).
    let r = admin
        .post_empty(&format!("/api/v1/accounts/{account}/reauth"))
        .await;
    assert_eq!(r.status, 201, "{}", r.text);
    assert_eq!(r.body["state"], "code_required");
    assert_eq!(r.body["kind"], "reauth");
    assert_eq!(r.body["owner"]["username"], "ann");
    let flow = r.body["id"].as_str().unwrap().to_owned();
    let code = fake.device_code(APPLE_ID).unwrap();
    let r = admin
        .post(
            &format!("/api/v1/accounts/link/{flow}/code"),
            json!({"code": code}),
        )
        .await;
    assert_eq!(r.body["state"], "done", "{}", r.text);
    let d = wait_status(&ann, &account, "ok").await;
    assert!(d["statusDetail"].is_null());
    // The audit log names who signed in.
    let audit = root.get("/api/v1/audit?action=account.sign_in").await;
    assert!(
        audit.body["items"].as_array().unwrap().len() >= 2,
        "{}",
        audit.text
    );
}
