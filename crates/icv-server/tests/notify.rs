//! Notifications: made from what happens to accounts, kept as message
//! keys and arguments, sent to the right people's event streams and to the
//! external channel they chose (an ntfy stand-in here), worded in each
//! recipient's language when sent; channels' secrets kept sealed; tests
//! and failed deliveries recorded.

mod common;

use std::time::Duration;

use common::*;
use icv_server::i18n::{self, Lang};
use icv_testkit::{AppleAccount, Capture, Fake};
use serde_json::{Value, json};

const PW: &str = "apple password 1";
const TOKEN: &str = "tk_secret_channel_token_1";

/// Decodes an RFC 2047 `=?UTF-8?B?...?=` header (as ntfy reads it).
fn header_text(v: &str) -> String {
    use base64::Engine as _;
    match v
        .strip_prefix("=?UTF-8?B?")
        .and_then(|r| r.strip_suffix("?="))
    {
        Some(b) => {
            String::from_utf8(base64::engine::general_purpose::STANDARD.decode(b).unwrap()).unwrap()
        }
        None => v.to_owned(),
    }
}

async fn wait_for(ntfy: &Capture, n: usize) -> Vec<icv_testkit::Captured> {
    let end = tokio::time::Instant::now() + PATIENCE;
    while tokio::time::Instant::now() < end {
        let r = ntfy.requests();
        if r.len() >= n {
            return r;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    panic!("only {} messages arrived", ntfy.requests().len());
}

#[tokio::test]
async fn account_problems_reach_their_people_in_their_language() {
    let fake = Fake::start();
    fake.add_photos(0, 2);
    fake.add_apple_account(AppleAccount::new("ann@example.invalid", PW));
    let ntfy = Capture::start();
    let t = TestServer::with_fake(&fake, |_| {}).await;
    let root = t.setup().await;
    let (ann, _) = t.user(&root, "ann", "user").await;
    let (bob, _) = t.user(&root, "bob", "user").await;
    // An administrator sets up ntfy with a shared topic and a token.
    let r = root
        .post(
            "/api/v1/settings/notification-channels",
            json!({"name": "Phones", "enabled": true,
                   "settings": {"kind": "ntfy", "serverUrl": ntfy.base(), "topic": "family", "token": TOKEN}}),
        )
        .await;
    assert_eq!(r.status, 201, "{}", r.text);
    assert_eq!(r.body["settings"]["tokenSet"], true);
    assert_eq!(r.body["settings"]["serverUrl"], ntfy.base());
    assert!(r.body["lastDelivery"].is_null());
    assert!(!r.text.contains(TOKEN));
    let channel = r.body["id"].as_str().unwrap().to_owned();
    let r = root
        .post(
            "/api/v1/settings/notification-channels",
            json!({"name": "x", "settings": {"kind": "carrier-pigeon", "serverUrl": ntfy.base()}}),
        )
        .await;
    assert_eq!(
        r.body["fields"]["settings.kind"]["code"],
        "channel.kind_unsupported"
    );
    let r = root
        .post(
            "/api/v1/settings/notification-channels",
            json!({"name": " ", "settings": {"kind": "ntfy", "serverUrl": "ftp://nope"}}),
        )
        .await;
    assert_eq!(
        r.body["fields"]["settings.serverUrl"]["code"],
        "channel.url_invalid"
    );
    assert_eq!(
        r.body["fields"]["settings.topic"]["code"],
        "channel.required"
    );
    assert_eq!(r.body["fields"]["name"]["code"], "channel.name_required");
    // The settings are sealed in the catalog.
    let sealed = t.catalog.reader().unwrap().channels().unwrap();
    assert!(
        !sealed[0]
            .config
            .windows(TOKEN.len())
            .any(|w| w == TOKEN.as_bytes())
    );
    // Ann reads Chinese and has a topic of her own.
    ann.patch("/api/v1/me/preferences", json!({"language": "zh-TW"}))
        .await;
    let r = ann
        .patch(
            &format!("/api/v1/me/notification-channels/{channel}"),
            json!({"enabled": true, "address": "ann-phone"}),
        )
        .await;
    assert_eq!(r.status, 200, "{}", r.text);
    assert_eq!(r.body["address"], "ann-phone");
    let r = ann
        .patch(
            &format!("/api/v1/me/notification-channels/{channel}"),
            json!({"address": "not a topic!"}),
        )
        .await;
    assert_eq!(r.body["fields"]["address"]["code"], "channel.topic_invalid");
    // Bob turns it off.
    let r = bob
        .patch(
            &format!("/api/v1/me/notification-channels/{channel}"),
            json!({"enabled": false}),
        )
        .await;
    assert_eq!(r.body["enabled"], false);
    let list = ann.get("/api/v1/me/notification-channels").await;
    assert_eq!(list.body["items"][0]["kind"], "ntfy");
    assert!(!list.text.contains(TOKEN));
    // A test reaches Ann's own topic, in Chinese.
    let r = ann
        .post_empty(&format!("/api/v1/me/notification-channels/{channel}/test"))
        .await;
    assert_eq!(
        (r.status, r.body["sent"].clone()),
        (200, json!(true)),
        "{}",
        r.text
    );
    let got = wait_for(&ntfy, 1).await;
    assert_eq!(got[0].path, "/ann-phone");
    assert_eq!(
        got[0].header("authorization"),
        Some(&*format!("Bearer {TOKEN}"))
    );
    let (title, _) = i18n::render(
        Lang::ZhTw,
        "Test message from {instance}",
        None,
        &serde_json::from_value(json!({"instance": "Vault for iCloud"})).unwrap(),
    );
    assert_eq!(header_text(got[0].header("title").unwrap()), title);

    // Ann's account needs signing in again: Ann, Root (and every
    // administrator) are told; Bob is not.
    let mut ann_events = Events::open(&ann, None).await;
    let account = link_account(
        &t,
        &fake,
        &ann,
        "ann@example.invalid",
        PW,
        json!({"firstRun": "none"}),
    )
    .await;
    ann.patch(
        &format!("/api/v1/accounts/{account}"),
        json!({"savePassword": false}),
    )
    .await;
    fake.apple(|i| i.expire_web_sessions("ann@example.invalid"));
    sync_now(&ann, &account).await;
    settled(&ann, &account, "needs_reauth").await;
    let got = wait_for(&ntfy, 3).await;
    let to_ann = got
        .iter()
        .find(|c| c.path == "/ann-phone" && c.body.contains("Apple"))
        .unwrap();
    let to_root = got.iter().find(|c| c.path == "/family").unwrap();
    let args: serde_json::Map<String, Value> =
        serde_json::from_value(json!({"account": "ann's iCloud", "owner": "ann"})).unwrap();
    let (zh_title, zh_body) = i18n::render(
        Lang::ZhTw,
        "{account} needs sign-in",
        Some(
            "Apple's sign-in expired and syncing is paused. The code will go to {owner}'s trusted devices.",
        ),
        &args,
    );
    assert_eq!(header_text(to_ann.header("title").unwrap()), zh_title);
    assert_eq!(to_ann.body, zh_body.unwrap());
    assert_eq!(to_root.header("title"), Some("ann's iCloud needs sign-in"));
    assert!(
        to_root
            .body
            .contains("The code will go to ann's trusted devices.")
    );
    assert!(got.iter().all(|c| !c.path.contains("bob")));
    // In the notification centre, as a key and its arguments; on the
    // event stream, at once.
    let n = ann.get("/api/v1/notifications").await;
    let item = &n.body["items"][0];
    assert_eq!(item["code"], "account.needs_reauth");
    assert_eq!(item["title"], "{account} needs sign-in");
    assert_eq!(item["args"]["owner"], "ann");
    assert!(ann_events.until("event: notification", PATIENCE).await);
    assert!(ann_events.seen.contains("account.needs_reauth"));
    assert!(
        bob.get("/api/v1/notifications").await.body["items"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    // What was sent is on record.
    let d = root
        .get(&format!(
            "/api/v1/settings/notification-channels/{channel}/deliveries"
        ))
        .await;
    let items = d.body["items"].as_array().unwrap();
    assert!(items.len() >= 3, "{}", d.text);
    assert!(items.iter().all(|i| i["status"] == "sent"));
    // A channel that cannot be reached: the failure is recorded.
    ntfy.answer(503);
    let r = ann
        .post_empty(&format!("/api/v1/me/notification-channels/{channel}/test"))
        .await;
    assert_eq!(
        (r.status, r.code()),
        (502, "channel.send_failed"),
        "{}",
        r.text
    );
    let d = root
        .get(&format!(
            "/api/v1/settings/notification-channels/{channel}/deliveries"
        ))
        .await;
    assert_eq!(d.body["items"][0]["status"], "failed");
    assert!(
        d.body["items"][0]["error"]
            .as_str()
            .unwrap()
            .contains("503")
    );
    // Only administrators manage channels.
    assert_eq!(
        ann.get("/api/v1/settings/notification-channels")
            .await
            .status,
        403
    );
    let list = root.get("/api/v1/settings/notification-channels").await;
    let item = &list.body["items"][0];
    assert_eq!(item["lastDelivery"]["ok"], false, "{}", list.text);
    assert_eq!(item["lastDelivery"]["error"]["code"], "channel.send_failed");
    assert!(!list.text.contains(TOKEN));
    // An administrator's test: ok or not, with the message to show.
    let r = root
        .post_empty(&format!(
            "/api/v1/settings/notification-channels/{channel}/test"
        ))
        .await;
    assert_eq!(
        (r.status, r.body["ok"].clone()),
        (200, json!(false)),
        "{}",
        r.text
    );
    assert_eq!(r.body["error"]["code"], "channel.test_failed");
    ntfy.answer(200);
    let r = root
        .post_empty(&format!(
            "/api/v1/settings/notification-channels/{channel}/test"
        ))
        .await;
    assert_eq!(r.body["ok"], true, "{}", r.text);
    let r = root
        .patch(
            &format!("/api/v1/settings/notification-channels/{channel}"),
            json!({"name": "Family phones", "settings": {"kind": "ntfy", "token": null}}),
        )
        .await;
    assert_eq!(r.body["settings"]["tokenSet"], false, "{}", r.text);
    assert_eq!(r.body["settings"]["topic"], "family", "the topic stays");
    // Audited with the channel's name, also after it is gone.
    assert_eq!(
        root.delete(&format!("/api/v1/settings/notification-channels/{channel}"))
            .await
            .status,
        204
    );
    let audit = root.get("/api/v1/audit?action=channel.delete").await;
    assert_eq!(
        audit.body["items"][0]["message"], "{actor} removed the notification channel {name}.",
        "{}",
        audit.text
    );
    assert_eq!(audit.body["items"][0]["args"]["name"], "Family phones");
}

#[tokio::test]
async fn finished_syncs_are_told_only_to_those_who_want_them() {
    let fake = Fake::start();
    fake.add_photos(0, 2);
    fake.add_apple_account(AppleAccount::new("ann@example.invalid", PW));
    let ntfy = Capture::start();
    let t = TestServer::with_fake(&fake, |_| {}).await;
    let root = t.setup().await;
    let (ann, _) = t.user(&root, "ann", "user").await;
    let r = root
        .post(
            "/api/v1/settings/notification-channels",
            json!({"name": "Phones", "settings": {"kind": "ntfy", "serverUrl": ntfy.base(), "topic": "family"}}),
        )
        .await;
    assert_eq!(r.status, 201, "{}", r.text);
    ann.patch(
        "/api/v1/me/preferences",
        json!({"notifications": {"accountProblems": true, "syncReports": true, "system": false}}),
    )
    .await;
    let account = link_account(&t, &fake, &ann, "ann@example.invalid", PW, json!({})).await;
    settled(&ann, &account, "ok").await;
    let n = ann.get("/api/v1/notifications").await;
    let done = n.body["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|i| i["code"] == "sync.completed")
        .cloned()
        .unwrap_or_else(|| panic!("{}", n.text));
    assert_eq!(done["args"]["added"], 2);
    assert_eq!(done["title"], "{account} finished syncing");
    // Root does not want sync reports (the default).
    let r = root.get("/api/v1/notifications").await;
    assert!(!r.text.contains("sync.completed"), "{}", r.text);
    let got = wait_for(&ntfy, 1).await;
    assert_eq!(
        got[0].header("title"),
        Some("ann's iCloud finished syncing")
    );
    assert_eq!(got[0].body, "2 added, 0 updated.");
}
