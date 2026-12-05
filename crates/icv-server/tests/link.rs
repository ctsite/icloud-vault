//! Linking an Apple ID from the website and signing in to Apple again,
//! against the stand-in for Apple's sign-in service and iCloud
//! (`icv-testkit`): every outcome of a sign-in, the code (wrong, expired,
//! sent again), the session's lifetime, the limits on sign-ins (also after
//! a restart), the password kept or not, signing in again by the owner, an
//! administrator, or the service itself.

mod common;

use std::time::Duration;

use common::*;
use icv_catalog::{AccountId, AccountStatus};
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
    c.post("/api/v1/apple/sessions", body).await
}

fn link_body() -> Value {
    json!({"appleId": APPLE_ID, "password": APPLE_PASSWORD})
}

fn session_path(id: &str) -> String {
    format!("/api/v1/apple/sessions/{id}")
}

async fn verify(c: &Client, id: &str, code: &str) -> Resp {
    c.post(
        &format!("/api/v1/apple/sessions/{id}/verify"),
        json!({"code": code}),
    )
    .await
}

async fn another_code(c: &Client, id: &str) -> Resp {
    c.post_empty(&format!("/api/v1/apple/sessions/{id}/code"))
        .await
}

/// The request making Meiling's account from a verified session.
async fn new_account(t: &TestServer, c: &Client, session: &str, extra: Value) -> Resp {
    let mut body = json!({
        "session": session,
        "name": "Meiling's iCloud",
        "ownerId": my_id(c).await,
        "accountFolder": t.photos().join("meiling").display().to_string(),
    });
    if let (Value::Object(b), Value::Object(e)) = (&mut body, extra) {
        b.extend(e);
    }
    c.post("/api/v1/accounts", body).await
}

/// A six-digit code that is not the one the stand-in's devices show now.
fn wrong_code(fake: &icv_testkit::Fake) -> String {
    let now = fake.device_code(APPLE_ID);
    ["000000", "999999"]
        .into_iter()
        .find(|c| now.as_deref() != Some(*c))
        .unwrap()
        .to_owned()
}

async fn wait_status(c: &Client, account: &str, want: &str) -> Value {
    let mut last = Value::Null;
    let end = tokio::time::Instant::now() + PATIENCE;
    while tokio::time::Instant::now() < end {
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
    // What the flow needs first.
    let r = ann.get("/api/v1/link").await;
    assert_eq!(r.status, 200, "{}", r.text);
    assert_eq!(r.body["allowed"], true);
    assert_eq!(r.body["canChooseOwner"], false);
    assert_eq!(r.body["people"], json!([]));
    assert_eq!(r.body["roots"][0]["path"], t.photos().display().to_string());
    assert!(r.body["roots"][0]["totalBytes"].as_u64().unwrap() > 0);
    assert_eq!(
        r.body["defaults"]["template"],
        "{yyyy}/{mm}/{dd}/{filename}"
    );
    assert_eq!(r.body["defaults"]["policy"]["mirrorAfterDays"], 7);
    assert_eq!(
        r.body["defaults"]["schedule"]["windows"][0]["start"],
        "02:00"
    );
    let admin_view = root.get("/api/v1/link").await;
    assert_eq!(admin_view.body["canChooseOwner"], true);
    assert!(admin_view.body["people"].as_array().unwrap().len() >= 2);
    // The sign-in: a code on the trusted devices.
    let r = start(&ann, link_body()).await;
    assert_eq!(r.status, 201, "{}", r.text);
    let id = r.body["id"].as_str().unwrap().to_owned();
    assert_eq!(r.body["state"], "code_sent");
    assert_eq!(r.body["purpose"], "link");
    assert!(r.body["accountId"].is_null());
    assert_eq!(r.body["appleId"], APPLE_ID);
    assert_eq!(r.body["realm"], "global");
    assert_eq!(r.body["keepPassword"], true);
    assert_eq!(r.body["codeLength"], 6);
    assert_eq!(r.body["attemptsLeft"], 5);
    assert!(r.body["codeSentAt"].is_string() && r.body["resendAt"].is_string());
    assert!(r.body["expiresAt"].is_string());
    assert!(!r.text.contains(APPLE_PASSWORD));
    assert_eq!(fake.apple_stats(APPLE_ID).codes_sent, 1);
    // A wrong code: the tries left go down. Not a code at all: the same
    // answer, nothing sent to Apple.
    let r = verify(&ann, &id, &wrong_code(&fake)).await;
    assert_eq!(r.status, 422, "{}", r.text);
    assert_eq!(r.body["fields"]["code"]["code"], "apple.code_wrong");
    assert_eq!(
        r.body["fields"]["code"]["message"],
        "That code is not right. Check the digits shown on the device and enter them again."
    );
    let submitted = fake.apple_stats(APPLE_ID).codes_submitted;
    let r = verify(&ann, &id, "12ab56").await;
    assert_eq!(r.body["fields"]["code"]["code"], "apple.code_wrong");
    assert_eq!(fake.apple_stats(APPLE_ID).codes_submitted, submitted);
    let r = ann.get(&session_path(&id)).await;
    assert_eq!(r.body["state"], "code_sent");
    assert_eq!(r.body["attemptsLeft"], 4);
    // Another browser of the same user does not see it.
    let other = t.client();
    other.sign_in("ann", PASSWORD).await;
    let r = other.get(&session_path(&id)).await;
    assert_eq!((r.status, r.code()), (410, "link.session_expired"));
    // No account before the code.
    let r = new_account(&t, &ann, &id, json!({})).await;
    assert_eq!((r.status, r.code()), (409, "link.session_not_verified"));
    // The right code: verified, trusted.
    let code = fake.device_code(APPLE_ID).unwrap();
    let r = verify(&ann, &id, &code).await;
    assert_eq!(r.status, 200, "{}", r.text);
    assert_eq!(r.body["state"], "verified");
    assert!(r.body["firstName"].is_null() || r.body["firstName"].is_string());
    let s = fake.apple_stats(APPLE_ID);
    assert_eq!((s.sign_ins, s.trusts, s.account_logins), (1, 1, 1));
    // The same code again answers the session again.
    let r = verify(&ann, &id, &code).await;
    assert_eq!(r.body["state"], "verified", "{}", r.text);
    // Options that do not fit are refused field by field.
    let r = new_account(
        &t,
        &ann,
        &id,
        json!({
            "name": " ",
            "ownerId": "999",
            "accountFolder": "/etc/x",
            "schedule": {"enabled": true, "everyMinutes": 1, "cron": null, "windows": []},
            "template": "{yyyy}",
            "policy": {"mode": "vault", "mirrorAfterDays": 900},
        }),
    )
    .await;
    assert_eq!(r.status, 422, "{}", r.text);
    let f = &r.body["fields"];
    assert_eq!(f["name"]["code"], "account.name_required");
    assert_eq!(f["ownerId"]["code"], "owner.required");
    assert_eq!(f["accountFolder"]["code"], "folder.outside_roots");
    assert_eq!(
        f["schedule.everyMinutes"]["code"],
        "schedule.interval_invalid"
    );
    assert_eq!(f["template"]["code"], "template.invalid");
    assert_eq!(f["policy.mirrorAfterDays"]["code"], "policy.days_invalid");
    let r = new_account(
        &t,
        &ann,
        &id,
        json!({"accountFolder": format!("{}/../x", t.photos().display())}),
    )
    .await;
    assert_eq!(
        r.body["fields"]["accountFolder"]["code"], "folder.name_invalid",
        "{}",
        r.text
    );
    // Viewers who do not exist: nothing is made.
    let r = new_account(&t, &ann, &id, json!({"viewerIds": ["999"]})).await;
    assert_eq!(
        r.body["fields"]["viewerIds"]["code"], "value.invalid",
        "{}",
        r.text
    );
    let list = ann.get("/api/v1/accounts").await;
    assert!(
        list.body["items"].as_array().unwrap().is_empty(),
        "{}",
        list.text
    );
    // Made: the folder too.
    let r = new_account(
        &t,
        &ann,
        &id,
        json!({"viewerIds": [ann_id.to_string()], "policy": {"mode": "mirror", "mirrorAfterDays": 3}}),
    )
    .await;
    assert_eq!(r.status, 201, "{}", r.text);
    let account = r.body["id"].as_str().unwrap().to_owned();
    assert_eq!(r.body["access"], "owner");
    assert_eq!(r.body["mode"], "mirror");
    assert_eq!(r.body["policy"]["mirrorAfterDays"], 3);
    assert_eq!(r.body["signIn"]["passwordStored"], true);
    assert!(r.body["signIn"]["trustExpiresAt"].is_string());
    // Linked with the code from a trusted device: verified now (also in
    // the list).
    let verified = r.body["signIn"]["lastVerifiedAt"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(verified.ends_with('Z'), "{verified}");
    let list = ann.get("/api/v1/accounts").await;
    assert_eq!(list.body["items"][0]["lastVerifiedAt"], verified.as_str());
    assert_eq!(r.body["schedule"]["everyMinutes"], 1440);
    assert!(!r.text.contains(APPLE_PASSWORD));
    assert!(t.photos().join("meiling").is_dir());
    // The session is over and forgot its secrets.
    let r = ann.get(&session_path(&id)).await;
    assert_eq!((r.status, r.code()), (410, "link.session_expired"));
    assert_eq!(t.server().state().flows_len(), 0);
    // The session and the password are sealed in the catalog.
    let aid = AccountId::new(account.parse().unwrap());
    let reader = t.catalog.reader().unwrap();
    let session = reader
        .account_secret(aid, "icloud_session")
        .unwrap()
        .unwrap();
    let password = reader.account_secret(aid, "password").unwrap().unwrap();
    assert!(
        !password
            .ciphertext
            .windows(APPLE_PASSWORD.len())
            .any(|w| w == APPLE_PASSWORD.as_bytes())
    );
    assert!(!session.ciphertext.windows(12).any(|w| w == b"WEBAUTH-TOKE"));
    drop(reader);
    let audit = root.get("/api/v1/audit?action=account.create").await;
    assert_eq!(
        audit.body["items"].as_array().unwrap().len(),
        1,
        "{}",
        audit.text
    );
    // The first sync ran with the new session (the stand-in checks it).
    let d = wait_status(&ann, &account, "ok").await;
    assert_eq!(d["itemCount"], 3);
    assert!(fake.apple_stats(APPLE_ID).validations >= 1);
    // Linking the same Apple ID again is refused before Apple is asked:
    // naming the account to someone who sees it.
    let before = fake.apple_stats(APPLE_ID).sign_ins;
    let r = start(&root, link_body()).await;
    assert_eq!((r.status, r.code()), (409, "apple.already_linked"));
    assert_eq!(
        r.body["message"],
        "This Apple ID is already linked as {account}."
    );
    assert_eq!(r.body["args"]["account"], "Meiling's iCloud");
    let (bob, _) = t.user(&root, "bob", "user").await;
    let r = start(&bob, link_body()).await;
    assert_eq!((r.status, r.code()), (409, "apple.already_linked"));
    assert_eq!(
        r.body["message"],
        "This Apple ID is already linked to Vault for iCloud. Ask an administrator about it."
    );
    assert_eq!(fake.apple_stats(APPLE_ID).sign_ins, before);
    // Another account's folder may not overlap this one.
    fake.add_apple_account(AppleAccount::new("two@example.invalid", APPLE_PASSWORD));
    let two = verified_session(
        &fake,
        &root,
        "two@example.invalid",
        APPLE_PASSWORD,
        json!({}),
    )
    .await;
    let inner = t.photos().join("meiling").join("inner");
    let r = new_account(
        &t,
        &root,
        &two,
        json!({"accountFolder": inner.display().to_string()}),
    )
    .await;
    assert_eq!(
        r.body["fields"]["accountFolder"]["code"], "folder.in_use",
        "{}",
        r.text
    );
}

#[tokio::test]
async fn sign_in_outcomes_each_have_their_answer() {
    // A wrong password: the session ends; nothing is kept.
    let fake = fake_with(|_| {});
    let t = TestServer::with_fake(&fake, |_| {}).await;
    let root = t.setup().await;
    let r = start(
        &root,
        json!({"appleId": APPLE_ID, "password": "not it at all"}),
    )
    .await;
    assert_eq!(r.status, 422, "{}", r.text);
    assert_eq!(r.body["fields"]["password"]["code"], "apple.wrong_password");
    assert_eq!(t.server().state().flows_len(), 0);
    // What is not an Apple ID never reaches Apple.
    for (body, code) in [
        (
            json!({"appleId": " ", "password": "x"}),
            "apple_id.required",
        ),
        (
            json!({"appleId": "not an id", "password": "x"}),
            "apple_id.invalid",
        ),
    ] {
        let r = start(&root, body).await;
        assert_eq!(r.body["fields"]["appleId"]["code"], code, "{}", r.text);
    }
    let r = start(&root, json!({"appleId": APPLE_ID, "password": ""})).await;
    assert_eq!(
        r.body["fields"]["password"]["code"],
        "apple.password_required"
    );
    // Locked.
    fake.apple(|i| i.account_mut(APPLE_ID).unwrap().locked = true);
    let r = start(&root, link_body()).await;
    assert_eq!((r.status, r.code()), (409, "apple.account_locked"));
    // A locked Apple ID is not tried again for a day (the same answer).
    fake.apple(|i| i.account_mut(APPLE_ID).unwrap().locked = false);
    let before = fake.apple_stats(APPLE_ID).sign_ins;
    let r = start(&root, link_body()).await;
    assert_eq!(
        (r.status, r.code()),
        (409, "apple.account_locked"),
        "{}",
        r.text
    );
    assert!(r.header("retry-after").is_some());
    assert_eq!(fake.apple_stats(APPLE_ID).sign_ins, before);

    let others = [
        ("throttled@example.invalid", "apple.throttled", 429u16),
        ("key@example.invalid", "apple.security_key", 409),
        ("sms@example.invalid", "apple.sms_only", 409),
        ("adp@example.invalid", "apple.adp", 409),
        ("noweb@example.invalid", "apple.web_access_off", 409),
        ("terms@example.invalid", "apple.repair_needed", 409),
        ("china@example.invalid", "apple.wrong_region", 409),
    ];
    for (id, _, _) in &others {
        let mut a = AppleAccount::new(id, APPLE_PASSWORD);
        match *id {
            "key@example.invalid" => a.security_keys = true,
            "sms@example.invalid" => a.trusted_devices = 0,
            "adp@example.invalid" => a.adp = true,
            "noweb@example.invalid" => a.web_access = false,
            "terms@example.invalid" => a.repair_needed = true,
            "china@example.invalid" => a.other_realm = true,
            _ => {}
        }
        fake.add_apple_account(a);
    }
    fake.apple(|i| i.fail_next(AuthStep::SignInInit, AuthFault::Throttled(120)));
    for (id, code, status) in others {
        let r = start(&root, json!({"appleId": id, "password": APPLE_PASSWORD})).await;
        let r = if r.status == 201 {
            // These show only after the code, at the account login.
            let session = r.body["id"].as_str().unwrap().to_owned();
            let c = fake.device_code(id).unwrap();
            let r = verify(&root, &session, &c).await;
            // The session ended with it.
            assert_eq!(root.get(&session_path(&session)).await.status, 410);
            r
        } else {
            r
        };
        assert_eq!((r.status, r.code()), (status, code), "{id}: {}", r.text);
        match code {
            "apple.throttled" => {
                assert_eq!(r.header("retry-after"), Some("120"));
                assert_eq!(r.body["args"]["minutes"], 2);
            }
            "apple.wrong_region" => assert_eq!(
                r.body["message"],
                "This Apple ID uses iCloud in China mainland. Choose China mainland as the region and sign in again."
            ),
            _ => {}
        }
    }
    // Escrow after the code: the password proof again, then verified.
    let mut a = AppleAccount::new("escrow@example.invalid", APPLE_PASSWORD);
    a.escrow_after_code = true;
    fake.add_apple_account(a);
    let r = start(
        &root,
        json!({"appleId": "escrow@example.invalid", "password": APPLE_PASSWORD}),
    )
    .await;
    let session = r.body["id"].as_str().unwrap().to_owned();
    let c = fake.device_code("escrow@example.invalid").unwrap();
    let r = verify(&root, &session, &c).await;
    assert_eq!(r.body["state"], "verified", "{}", r.text);
    assert_eq!(fake.apple_stats("escrow@example.invalid").escrows, 1);
    // Dropping a session forgets it; dropping it again is fine.
    assert_eq!(root.delete(&session_path(&session)).await.status, 204);
    let r = root.get(&session_path(&session)).await;
    assert_eq!((r.status, r.code()), (410, "link.session_expired"));
    assert_eq!(root.delete(&session_path(&session)).await.status, 204);
}

#[tokio::test]
async fn codes_expire_and_can_be_sent_again_within_limits() {
    let fake = fake_with(|_| {});
    let t = TestServer::with_fake(&fake, |o| o.apple_limits.resends = 2).await;
    let root = t.setup().await;
    let r = start(&root, link_body()).await;
    let id = r.body["id"].as_str().unwrap().to_owned();
    let first = fake.device_code(APPLE_ID).unwrap();
    // Too soon for another.
    let r = another_code(&root, &id).await;
    assert_eq!((r.status, r.code()), (429, "apple.code_too_soon"));
    assert!(r.body["args"]["seconds"].as_u64().unwrap() >= 1);
    // A code is accepted for five minutes.
    t.advance(Duration::from_secs(5 * 60 + 1));
    // Too old: not even sent to Apple.
    let submitted = fake.apple_stats(APPLE_ID).codes_submitted;
    let r = verify(&root, &id, &first).await;
    assert_eq!(r.body["fields"]["code"]["code"], "apple.code_wrong");
    assert_eq!(fake.apple_stats(APPLE_ID).codes_submitted, submitted);
    // A new code; the old one stops working.
    let r = another_code(&root, &id).await;
    assert_eq!(r.status, 200, "{}", r.text);
    assert_eq!(r.body["resendsLeft"], 1);
    let second = fake.device_code(APPLE_ID).unwrap();
    if second != first {
        let r = verify(&root, &id, &first).await;
        assert_eq!(r.status, 422, "{}", r.text);
    }
    // Another code after 30 seconds.
    t.advance(Duration::from_secs(31));
    let r = another_code(&root, &id).await;
    assert_eq!(r.status, 200, "{}", r.text);
    let third = fake.device_code(APPLE_ID).unwrap();
    t.advance(Duration::from_secs(31));
    // No more codes for this session.
    let r = another_code(&root, &id).await;
    assert_eq!((r.status, r.code()), (429, "link.resend_limit"));
    let r = verify(&root, &id, &third).await;
    assert_eq!(r.body["state"], "verified", "{}", r.text);
    root.delete(&session_path(&id)).await;
    // Five wrong codes end the session.
    let r = start(&root, link_body()).await;
    let id = r.body["id"].as_str().unwrap().to_owned();
    for i in 0..5 {
        let r = verify(&root, &id, &wrong_code(&fake)).await;
        if i < 4 {
            assert_eq!(r.status, 422, "{}", r.text);
        } else {
            assert_eq!((r.status, r.code()), (409, "apple.too_many_codes"));
        }
    }
    let r = root.get(&session_path(&id)).await;
    assert_eq!((r.status, r.code()), (410, "link.session_expired"));
}

#[tokio::test]
async fn sessions_expire_one_per_apple_id_and_users_may_be_kept_from_linking() {
    let fake = fake_with(|_| {});
    fake.add_apple_account(AppleAccount::new("x@example.invalid", APPLE_PASSWORD));
    let t = TestServer::with_fake(&fake, |_| {}).await;
    let root = t.setup().await;
    let (ann, _) = t.user(&root, "ann", "user").await;
    let (bob, bob_id) = t.user(&root, "bob", "user").await;
    let r = start(&ann, link_body()).await;
    let id = r.body["id"].as_str().unwrap().to_owned();
    // Someone else cannot start on the same Apple ID meanwhile.
    let r = start(&bob, link_body()).await;
    assert_eq!((r.status, r.code()), (409, "link.in_progress"));
    // Ten minutes after the last code, the sign-in is dropped.
    t.advance(Duration::from_secs(10 * 60 + 1));
    let r = ann.get(&session_path(&id)).await;
    assert_eq!((r.status, r.code()), (410, "link.session_expired"));
    assert_eq!(t.server().state().flows_len(), 0);
    // A user links only for themselves.
    let session =
        verified_session(&fake, &ann, "x@example.invalid", APPLE_PASSWORD, json!({})).await;
    let r = ann
        .post(
            "/api/v1/accounts",
            json!({
                "session": session, "name": "X", "ownerId": bob_id.to_string(),
                "accountFolder": t.photos().join("x").display().to_string(),
            }),
        )
        .await;
    assert_eq!((r.status, r.code()), (403, "auth.forbidden"));
    ann.delete(&session_path(&session)).await;
    // The instance can keep users from linking; administrators still can,
    // for anyone.
    root.patch("/api/v1/settings", json!({"usersMayLinkAccounts": false}))
        .await;
    let r = ann.get("/api/v1/link").await;
    assert_eq!(r.body["allowed"], false);
    assert_eq!(r.body["reason"]["code"], "link.not_allowed");
    assert_eq!(r.body["roots"], json!([]));
    let r = start(&ann, link_body()).await;
    assert_eq!((r.status, r.code()), (403, "link.not_allowed"));
    let session = verified_session(&fake, &root, APPLE_ID, APPLE_PASSWORD, json!({})).await;
    // Not with themself among the viewers of someone else's account.
    let root_id = my_id(&root).await;
    let r = root
        .post(
            "/api/v1/accounts",
            json!({
                "session": session, "name": "Meiling", "ownerId": bob_id.to_string(),
                "accountFolder": t.photos().join("meiling").display().to_string(),
                "viewerIds": [root_id],
            }),
        )
        .await;
    assert_eq!(
        r.body["fields"]["viewerIds"]["code"], "access.self_grant_forbidden",
        "{}",
        r.text
    );
    let r = root
        .post(
            "/api/v1/accounts",
            json!({
                "session": session, "name": "Meiling", "ownerId": bob_id.to_string(),
                "accountFolder": t.photos().join("meiling").display().to_string(),
                "firstRun": "dry_run",
            }),
        )
        .await;
    assert_eq!(r.status, 201, "{}", r.text);
    let account = r.body["id"].as_str().unwrap().to_owned();
    assert_eq!(r.body["owner"]["username"], "bob");
    // A dry run first: the account stays new.
    wait_status(&bob, &account, "new").await;
    let runs = bob.get(&format!("/api/v1/accounts/{account}/runs")).await;
    assert_eq!(runs.body["items"][0]["kind"], "dry_run", "{}", runs.text);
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
        assert_eq!(r.body["fields"]["password"]["code"], "apple.wrong_password");
    }
    let r = start(&root, link_body()).await;
    // This service pauses, not Apple; it says so, why and until when.
    assert_eq!((r.status, r.code()), (429, "link.paused"), "{}", r.text);
    assert!(r.header("retry-after").is_some());
    assert_eq!(r.body["args"]["reason"], "refused_sign_ins");
    assert_eq!(r.body["args"]["count"], 2);
    assert!(r.body["args"]["minutes"].as_u64().unwrap() > 60);
    assert!(r.body["args"]["retryAt"].as_str().unwrap().ends_with('Z'));
    // A day's wait is said in hours, not as 1,440 minutes.
    assert_eq!(r.body["args"]["hours"], 24, "{}", r.text);
    assert_eq!(
        r.body["message"],
        "Vault for iCloud paused signing in to this Apple ID after Apple refused {count} sign-ins to it in the last 24 hours. Check the password by signing in at icloud.com, then try again in {hours} hours. The wait keeps Apple from locking the Apple ID."
    );
    assert_eq!(fake.apple_stats(APPLE_ID).sign_ins, 2);
    // The Apple ID counts in any case of letters.
    let r = start(
        &root,
        json!({"appleId": APPLE_ID.to_uppercase(), "password": APPLE_PASSWORD}),
    )
    .await;
    assert_eq!(r.code(), "link.paused");
    // After a restart the record is still there.
    let mut t = t;
    t.stop().await;
    let t = t.restart(&fake, |o| o.apple_limits.per_apple_id = 3).await;
    let root = t.client();
    root.sign_in("root", ROOT_PASSWORD).await;
    let r = start(&root, link_body()).await;
    assert_eq!(r.code(), "link.paused");
    assert_eq!(fake.apple_stats(APPLE_ID).sign_ins, 2);
    // Another Apple ID: three sign-ins, then the window is full.
    let other = "other@example.invalid";
    fake.add_apple_account(AppleAccount::new(other, APPLE_PASSWORD));
    for _ in 0..3 {
        let r = start(&root, json!({"appleId": other, "password": APPLE_PASSWORD})).await;
        assert_eq!(r.status, 201, "{}", r.text);
        let id = r.body["id"].as_str().unwrap().to_owned();
        root.delete(&session_path(&id)).await;
    }
    let r = start(&root, json!({"appleId": other, "password": APPLE_PASSWORD})).await;
    assert_eq!((r.status, r.code()), (429, "link.paused"), "{}", r.text);
    assert_eq!(r.body["args"]["reason"], "apple_id_sign_ins");
    assert_eq!(r.body["args"]["count"], 3);
    assert_eq!(fake.apple_stats(other).sign_ins, 3);
}

#[tokio::test]
async fn the_whole_host_pauses_after_too_many_sign_ins() {
    let fake = fake_with(|_| {});
    let t = TestServer::with_fake(&fake, |o| o.apple_limits.per_instance = 2).await;
    let root = t.setup().await;
    for id in ["one@example.invalid", "two@example.invalid"] {
        fake.add_apple_account(AppleAccount::new(id, APPLE_PASSWORD));
        let r = start(&root, json!({"appleId": id, "password": APPLE_PASSWORD})).await;
        assert_eq!(r.status, 201, "{}", r.text);
        let session = r.body["id"].as_str().unwrap().to_owned();
        root.delete(&session_path(&session)).await;
    }
    let r = start(&root, link_body()).await;
    assert_eq!((r.status, r.code()), (429, "link.paused"), "{}", r.text);
    assert_eq!(r.body["args"]["reason"], "host_sign_ins");
    assert_eq!(r.body["args"]["count"], 2);
    assert_eq!(
        r.body["message"],
        "Vault for iCloud paused signing in to Apple after {count} sign-ins in the last hour, for all Apple IDs together. Try again in {minutes} minutes. The wait keeps Apple from limiting sign-ins from here."
    );
    assert_eq!(fake.apple_stats(APPLE_ID).sign_ins, 0);
}

#[tokio::test]
async fn apples_refusals_are_read_from_its_answer() {
    let fake = fake_with(|_| {});
    let t = TestServer::with_fake(&fake, |_| {}).await;
    let root = t.setup().await;
    let refuse = |status: u16, code: Option<&str>| {
        fake.apple(|i| {
            i.fail_next(
                AuthStep::SignInComplete,
                match code {
                    Some(c) => AuthFault::ServiceError(status, c.into()),
                    None => AuthFault::Status(status),
                },
            );
        });
    };
    // An unknown code: the answer carries it (not Apple's message), and it
    // counts as a wrong password does, since Apple's code for one may be
    // this. After two, the next is paused here without asking Apple.
    for _ in 0..2 {
        refuse(401, Some("-20999"));
        let r = start(&root, link_body()).await;
        assert_eq!((r.status, r.code()), (409, "apple.refused"), "{}", r.text);
        assert_eq!(r.body["args"]["appleCode"], "-20999");
        assert!(!r.text.contains("made-up"), "{}", r.text);
    }
    let r = start(&root, link_body()).await;
    assert_eq!((r.status, r.code()), (429, "link.paused"), "{}", r.text);
    assert_eq!(r.body["args"]["reason"], "refused_sign_ins");
    assert_eq!(r.body["args"]["count"], 2);
    assert_eq!(
        r.body["message"],
        "Vault for iCloud paused signing in to this Apple ID after Apple refused {count} sign-ins to it in the last 24 hours. Check the password by signing in at icloud.com, then try again in {hours} hours. The wait keeps Apple from locking the Apple ID."
    );
    assert_eq!(fake.apple_stats(APPLE_ID).sign_ins, 2);

    // One unknown code and one 401 without a reason: paused too.
    let mixed = "mixed@example.invalid";
    fake.add_apple_account(AppleAccount::new(mixed, APPLE_PASSWORD));
    let body = json!({"appleId": mixed, "password": APPLE_PASSWORD});
    refuse(401, Some("-20999"));
    let r = start(&root, body.clone()).await;
    assert_eq!(r.code(), "apple.refused", "{}", r.text);
    refuse(401, None);
    let r = start(&root, body.clone()).await;
    assert_eq!(
        r.body["fields"]["password"]["code"], "apple.wrong_password",
        "{}",
        r.text
    );
    let r = start(&root, body).await;
    assert_eq!((r.status, r.code()), (429, "link.paused"), "{}", r.text);
    assert_eq!(fake.apple_stats(mixed).sign_ins, 2);

    // Apple's -20101 and a 401 without a reason: wrong passwords, paused.
    let third = "third@example.invalid";
    fake.add_apple_account(AppleAccount::new(third, APPLE_PASSWORD));
    let body = json!({"appleId": third, "password": APPLE_PASSWORD});
    refuse(401, Some("-20101"));
    let r = start(&root, body.clone()).await;
    assert_eq!(
        r.body["fields"]["password"]["code"], "apple.wrong_password",
        "{}",
        r.text
    );
    refuse(401, None);
    let r = start(&root, body.clone()).await;
    assert_eq!(
        r.body["fields"]["password"]["code"], "apple.wrong_password",
        "{}",
        r.text
    );
    let r = start(&root, body).await;
    assert_eq!((r.status, r.code()), (429, "link.paused"), "{}", r.text);
    assert_eq!(fake.apple_stats(third).sign_ins, 2);

    // A 401 saying locked is locked, and Apple is not asked again for a day.
    let other = "other@example.invalid";
    fake.add_apple_account(AppleAccount::new(other, APPLE_PASSWORD));
    let body = json!({"appleId": other, "password": APPLE_PASSWORD});
    refuse(401, Some("-20209"));
    let r = start(&root, body.clone()).await;
    assert_eq!(
        (r.status, r.code()),
        (409, "apple.account_locked"),
        "{}",
        r.text
    );
    let r = start(&root, body).await;
    assert_eq!(
        (r.status, r.code()),
        (409, "apple.account_locked"),
        "{}",
        r.text
    );
    assert!(r.header("retry-after").is_some());
    assert_eq!(fake.apple_stats(other).sign_ins, 1);
}

#[tokio::test]
async fn without_a_stored_password_signing_in_again_asks_for_it() {
    let fake = fake_with(|_| {});
    let t = TestServer::with_fake(&fake, |_| {}).await;
    let root = t.setup().await;
    let (ann, _) = t.user(&root, "ann", "user").await;
    let account = link_account(
        &t,
        &fake,
        &ann,
        APPLE_ID,
        APPLE_PASSWORD,
        json!({"keepPassword": false}),
    )
    .await;
    let id = AccountId::new(account.parse().unwrap());
    assert!(
        t.catalog
            .reader()
            .unwrap()
            .account_secret(id, "password")
            .unwrap()
            .is_none()
    );
    let d = wait_status(&ann, &account, "ok").await;
    assert_eq!(d["signIn"]["passwordStored"], false);
    // The session ends (as after a long time): the next sync says so and
    // the owner and the administrators are told.
    fake.apple(|i| i.expire_web_sessions(APPLE_ID));
    sync_now(&ann, &account).await;
    let d = wait_status(&ann, &account, "needs_reauth").await;
    assert_eq!(d["statusDetail"]["code"], "account.session_expired");
    assert_eq!(d["signIn"]["state"], "expired");
    assert!(d["statusDetail"]["args"]["owner"].is_string());
    // The run that stopped says the same, with its arguments filled in.
    let runs = ann.get(&format!("/api/v1/accounts/{account}/runs")).await;
    let error = &runs.body["items"][0]["error"];
    assert_eq!(error["code"], "account.session_expired", "{}", runs.text);
    assert_eq!(error["args"]["owner"], "ann");
    assert!(
        error["args"]["expiredAt"].as_str().unwrap().ends_with('Z'),
        "{}",
        runs.text
    );
    let sign_ins = fake.apple_stats(APPLE_ID).sign_ins;
    let n = ann.get("/api/v1/notifications").await;
    assert_eq!(
        n.body["items"][0]["code"], "account.needs_reauth",
        "{}",
        n.text
    );
    assert_eq!(n.body["needsActionCount"], 1, "{}", n.text);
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
    let path = format!("/api/v1/accounts/{account}/sign-in");
    let r = ann.post_empty(&path).await;
    assert_eq!(r.status, 422, "{}", r.text);
    assert_eq!(
        r.body["fields"]["password"]["code"],
        "apple.password_required"
    );
    assert_eq!(fake.apple_stats(APPLE_ID).sign_ins, sign_ins);
    let linked = d["signIn"]["lastVerifiedAt"].clone();
    assert!(linked.is_string());
    t.advance(Duration::from_secs(60));
    // With it, the trust token spares the code; the password is kept now.
    let mut events = Events::open(&ann, None).await;
    let r = ann
        .post(
            &path,
            json!({"password": APPLE_PASSWORD, "keepPassword": true}),
        )
        .await;
    assert_eq!(r.status, 201, "{}", r.text);
    assert_eq!(r.body["state"], "verified", "{}", r.text);
    assert_eq!(r.body["purpose"], "sign_in_again");
    assert_eq!(r.body["accountId"], account);
    assert_eq!(fake.apple_stats(APPLE_ID).sign_ins, sign_ins + 1);
    assert_eq!(
        fake.apple_stats(APPLE_ID).codes_sent,
        1,
        "no new code was needed"
    );
    let d = wait_status(&ann, &account, "ok").await;
    assert_eq!(d["signIn"]["passwordStored"], true);
    // No code: the last verification is still the one of linking.
    assert_eq!(d["signIn"]["lastVerifiedAt"], linked);
    // Its notification no longer asks for anything.
    let n = ann.get("/api/v1/notifications").await;
    assert_eq!(n.body["needsActionCount"], 0, "{}", n.text);
    assert!(events.until("event: notification", PATIENCE).await);
}

#[tokio::test]
async fn signing_in_again_by_the_owner_an_administrator_or_the_service() {
    let fake = fake_with(|_| {});
    let t = TestServer::with_fake(&fake, |_| {}).await;
    let root = t.setup().await;
    let (admin, _) = t.user(&root, "ada", "admin").await;
    let (ann, _) = t.user(&root, "ann", "user").await;
    let (bob, bob_id) = t.user(&root, "bob", "user").await;
    let (cat, _) = t.user(&root, "cat", "user").await;
    let account = link_account(
        &t,
        &fake,
        &ann,
        APPLE_ID,
        APPLE_PASSWORD,
        json!({"viewerIds": [bob_id.to_string()], "firstRun": "none"}),
    )
    .await;
    let id = AccountId::new(account.parse().unwrap());
    let path = format!("/api/v1/accounts/{account}/sign-in");
    let last_verified = |c: &Client| {
        let c = c.clone();
        let account = account.clone();
        async move {
            c.get(&format!("/api/v1/accounts/{account}")).await.body["signIn"]["lastVerifiedAt"]
                .as_str()
                .unwrap()
                .to_owned()
        }
    };
    // Linked with a code: verified then. Signing in again without a code
    // (the web session or the trust token) leaves that as it was.
    let linked = last_verified(&ann).await;
    t.advance(Duration::from_secs(60));
    // Marked as needing a sign-in while its web session still works: no
    // sign-in at all, verified at once.
    t.catalog
        .writer()
        .unwrap()
        .set_account_state(
            id,
            AccountStatus::NeedsReauth,
            Some("account.session_expired"),
            &json!({}),
            None,
            1,
        )
        .unwrap();
    let sign_ins = fake.apple_stats(APPLE_ID).sign_ins;
    let r = ann.post_empty(&path).await;
    assert_eq!(r.status, 201, "{}", r.text);
    assert_eq!(r.body["state"], "verified");
    assert_eq!(fake.apple_stats(APPLE_ID).sign_ins, sign_ins);
    wait_status(&ann, &account, "ok").await;
    // The session ends but the trust lasts: the service signs in again by
    // itself with the stored password, once, without a code.
    fake.apple(|i| i.expire_web_sessions(APPLE_ID));
    let codes = fake.apple_stats(APPLE_ID).codes_sent;
    sync_now(&ann, &account).await;
    let mut ok = false;
    let end = tokio::time::Instant::now() + PATIENCE;
    while tokio::time::Instant::now() < end {
        let d = ann.get(&format!("/api/v1/accounts/{account}")).await.body;
        if fake.apple_stats(APPLE_ID).sign_ins == sign_ins + 1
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
    assert_eq!(last_verified(&ann).await, linked);
    // Trust gone too: it tries once (it may again 12 hours after the last
    // time), asks for no code, and leaves it to a person.
    t.advance(Duration::from_secs(12 * 3600 + 60));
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
    let r = bob.post_empty(&path).await;
    assert_eq!((r.status, r.code()), (403, "auth.forbidden"));
    let r = cat.post_empty(&path).await;
    assert_eq!(r.status, 404);
    // An administrator for the owner: the stored password, then the code
    // (on the owner's devices).
    let r = admin.post_empty(&path).await;
    assert_eq!(r.status, 201, "{}", r.text);
    assert_eq!(r.body["state"], "code_sent");
    assert_eq!(r.body["purpose"], "sign_in_again");
    assert_eq!(r.body["accountId"], account);
    let session = r.body["id"].as_str().unwrap().to_owned();
    // Only the one who started it continues it.
    let r = ann.get(&session_path(&session)).await;
    assert_eq!(r.status, 410);
    let code = fake.device_code(APPLE_ID).unwrap();
    let r = verify(&admin, &session, &code).await;
    assert_eq!(r.body["state"], "verified", "{}", r.text);
    // Signing in again ends the session.
    assert_eq!(admin.get(&session_path(&session)).await.status, 410);
    let d = wait_status(&ann, &account, "ok").await;
    assert!(d["statusDetail"].is_null());
    assert!(d["signIn"]["trustExpiresAt"].is_string());
    // Through the code: verified again, now.
    let again = d["signIn"]["lastVerifiedAt"].as_str().unwrap().to_owned();
    assert!(again > linked, "{again} after {linked}");
    // The audit log names who signed in.
    let audit = root.get("/api/v1/audit?action=account.sign_in").await;
    assert!(
        audit.body["items"].as_array().unwrap().len() >= 3,
        "{}",
        audit.text
    );
}
