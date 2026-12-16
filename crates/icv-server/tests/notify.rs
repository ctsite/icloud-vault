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
    // Nobody receives it before turning it on, administrators neither.
    let r = root.get("/api/v1/settings/notification-channels").await;
    assert_eq!(r.body["items"][0]["recipients"], 0);
    let r = root.get("/api/v1/me/notification-channels").await;
    assert_eq!(r.body["items"][0]["enabled"], false);
    let r = root
        .patch(
            &format!("/api/v1/me/notification-channels/{channel}"),
            json!({"enabled": true}),
        )
        .await;
    assert_eq!(r.body["enabled"], true, "{}", r.text);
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
    let channel = r.body["id"].as_str().unwrap().to_owned();
    ann.patch(
        &format!("/api/v1/me/notification-channels/{channel}"),
        json!({"enabled": true}),
    )
    .await;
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

/// Choices made before nobody-until-turned-on: a person who turned a
/// channel on keeps it, one who turned it off or never chose gets nothing
/// (the shared topic used to reach those who never chose).
#[tokio::test]
async fn shared_topics_reach_only_those_who_turned_them_on() {
    let ntfy = Capture::start();
    let t = TestServer::start().await;
    let root = t.setup().await;
    let (_, ann_id) = t.user(&root, "ann", "user").await;
    let (bob, bob_id) = t.user(&root, "bob", "user").await;
    let (cat, cat_id) = t.user(&root, "cat", "user").await;
    let r = root
        .post(
            "/api/v1/settings/notification-channels",
            json!({"name": "Phones", "settings": {"kind": "ntfy", "serverUrl": ntfy.base(), "topic": "family"}}),
        )
        .await;
    assert_eq!(r.status, 201, "{}", r.text);
    let channel: i64 = r.body["id"].as_str().unwrap().parse().unwrap();
    // As stored by an earlier version: Ann turned it on, Bob off, Cat and
    // Root never chose.
    {
        let mut w = t.catalog.writer().unwrap();
        let id = icv_catalog::ChannelId::new(channel);
        w.set_channel_subscription(id, icv_catalog::UserId::new(ann_id), true, None, 0)
            .unwrap();
        w.set_channel_subscription(id, icv_catalog::UserId::new(bob_id), false, None, 0)
            .unwrap();
    }
    let root_id: i64 = my_id(&root).await.parse().unwrap();
    {
        let mut w = t.catalog.writer().unwrap();
        for (u, who) in [
            (ann_id, "ann"),
            (bob_id, "bob"),
            (cat_id, "cat"),
            (root_id, "root"),
        ] {
            let n = icv_server::messages::Notice::new(
                icv_server::messages::NOTE_TEST_TITLE,
                Some(icv_server::messages::NOTE_TEST_BODY),
            )
            .arg("instance", who);
            w.notify_user(
                icv_catalog::UserId::new(u),
                "sync.failed",
                "warning",
                &n.to_value(),
                0,
            )
            .unwrap();
        }
    }
    let got = wait_for(&ntfy, 1).await;
    // A round later still only Ann's.
    let last = t
        .catalog
        .reader()
        .unwrap()
        .latest_notification_id()
        .unwrap();
    assert!(
        eventually(PATIENCE, || async {
            t.catalog
                .reader()
                .unwrap()
                .server_state::<i64>("notify.cursor")
                .unwrap()
                .is_some_and(|c| c >= last.get())
        })
        .await
    );
    let got = if ntfy.requests().len() > got.len() {
        ntfy.requests()
    } else {
        got
    };
    assert_eq!(got.len(), 1, "{got:?}");
    assert_eq!(got[0].path, "/family");
    assert_eq!(got[0].header("title"), Some("Test message from ann"));
    let list = root.get("/api/v1/settings/notification-channels").await;
    assert_eq!(list.body["items"][0]["recipients"], 1);
    for (c, on) in [(&bob, false), (&cat, false), (&root, false)] {
        let mine = c.get("/api/v1/me/notification-channels").await;
        assert_eq!(mine.body["items"][0]["enabled"], on, "{}", mine.text);
    }
}

/// On a first start (nothing sent before), what is already there is not
/// sent, and what is written as soon as the server runs is, even before
/// the dispatcher's first round: where it starts is settled before the
/// server is up.
#[tokio::test]
async fn a_first_start_sends_what_comes_after_it_and_not_what_was_there() {
    use icv_catalog::{Actor, NewUser, Role};
    use icv_server::channels::{self, Config, NtfyConfig};
    let ntfy = Capture::start();
    let note = |who: &str| {
        icv_server::messages::Notice::new(
            icv_server::messages::NOTE_TEST_TITLE,
            Some(icv_server::messages::NOTE_TEST_BODY),
        )
        .arg("instance", who)
        .to_value()
    };
    // Ann gets an ntfy channel at a topic of her own, and has a notice from
    // before the server ever ran.
    let (t, ann) = TestServer::start_prepared(
        |catalog, keys| {
            let mut w = catalog.writer().unwrap();
            let ann = w
                .create_user(
                    &Actor::system(),
                    &NewUser {
                        username: "ann",
                        display_name: "Ann",
                        password_hash: None,
                        role: Role::User,
                        locale: None,
                        must_change_password: false,
                    },
                    0,
                )
                .unwrap();
            let cfg = Config::Ntfy(NtfyConfig {
                server: ntfy.base(),
                topic: None,
                token: None,
            });
            let placeholder = channels::seal(keys, "channel/new", &cfg);
            let id = w
                .create_channel(
                    &Actor::system(),
                    "ntfy",
                    "Phones",
                    &placeholder.0,
                    &placeholder.1,
                    &[],
                    0,
                )
                .unwrap();
            let sealed = channels::seal(keys, &channels::context(id), &cfg);
            w.update_channel(
                &Actor::system(),
                id,
                None,
                Some((&sealed.0, &sealed.1)),
                None,
                Some(true),
                0,
            )
            .unwrap();
            w.set_channel_subscription(id, ann, true, Some("ann-phone"), 0)
                .unwrap();
            w.notify_user(ann, "sync.failed", "warning", &note("before"), 0)
                .unwrap();
            ann
        },
        |_| {},
    )
    .await;
    // Nothing in between: on this test's one thread the server's tasks
    // have not run yet.
    let after = t
        .catalog
        .writer()
        .unwrap()
        .notify_user(ann, "sync.failed", "warning", &note("after"), 0)
        .unwrap();
    let got = wait_for(&ntfy, 1).await;
    assert!(
        eventually(PATIENCE, || async {
            t.catalog
                .reader()
                .unwrap()
                .server_state::<i64>("notify.cursor")
                .unwrap()
                .is_some_and(|c| c >= after.get())
        })
        .await
    );
    let got = if ntfy.requests().len() > got.len() {
        ntfy.requests()
    } else {
        got
    };
    assert_eq!(got.len(), 1, "{got:?}");
    assert_eq!(got[0].path, "/ann-phone");
    assert_eq!(got[0].header("title"), Some("Test message from after"));
}

/// A test message's notice, from `who`.
fn test_note(who: &str) -> Value {
    icv_server::messages::Notice::new(
        icv_server::messages::NOTE_TEST_TITLE,
        Some(icv_server::messages::NOTE_TEST_BODY),
    )
    .arg("instance", who)
    .to_value()
}

/// Root, and Bob, who gets an ntfy channel at a topic of his own and was
/// told something through it before.
struct Bob {
    t: TestServer,
    root: Client,
    ntfy: Capture,
    bob: Client,
    bob_id: icv_catalog::UserId,
}

impl Bob {
    async fn start() -> Self {
        let ntfy = Capture::start();
        let t = TestServer::start().await;
        let root = t.setup().await;
        let (bob, bob_id) = t.user(&root, "bob", "user").await;
        let r = root
            .post(
                "/api/v1/settings/notification-channels",
                json!({"name": "Phones", "enabled": true,
                       "settings": {"kind": "ntfy", "serverUrl": ntfy.base(), "topic": "family"}}),
            )
            .await;
        assert_eq!(r.status, 201, "{}", r.text);
        let channel = r.body["id"].as_str().unwrap().to_owned();
        let r = bob
            .patch(
                &format!("/api/v1/me/notification-channels/{channel}"),
                json!({"enabled": true, "address": "bob-phone"}),
            )
            .await;
        assert_eq!(r.status, 200, "{}", r.text);
        let w = Self {
            t,
            root,
            ntfy,
            bob,
            bob_id: icv_catalog::UserId::new(bob_id),
        };
        w.tell_bob("before").await;
        w
    }

    /// Where the dispatcher is.
    fn cursor(&self) -> i64 {
        self.t
            .catalog
            .reader()
            .unwrap()
            .server_state::<i64>("notify.cursor")
            .unwrap()
            .unwrap_or(0)
    }

    /// Waits until the dispatcher has passed every notification there is.
    async fn all_passed(&self) {
        let last = self
            .t
            .catalog
            .reader()
            .unwrap()
            .latest_notification_id()
            .unwrap();
        assert!(
            eventually(PATIENCE, || async { self.cursor() >= last.get() }).await,
            "the dispatcher never passed {last}"
        );
    }

    /// Writes a notice for Bob from `who` and checks that it reaches his
    /// event stream and his topic.
    async fn tell_bob(&self, who: &str) -> icv_catalog::NotificationId {
        let mut events = Events::open(&self.bob, None).await;
        let id = self
            .t
            .catalog
            .writer()
            .unwrap()
            .notify_user(
                self.bob_id,
                "sync.failed",
                "warning",
                &test_note(who),
                self.t.clock().now_ms(),
            )
            .unwrap();
        let title = format!("Test message from {who}");
        let arg = format!("\"instance\":\"{who}\"");
        let (streamed, sent) = tokio::join!(
            events.until(&arg, PATIENCE),
            eventually(PATIENCE, || async {
                self.ntfy
                    .requests()
                    .iter()
                    .any(|c| c.path == "/bob-phone" && c.header("title") == Some(title.as_str()))
            }),
        );
        assert!(
            streamed && sent,
            "notification {id} on the stream: {streamed}, sent: {sent} (the dispatcher is at {})",
            self.cursor()
        );
        id
    }
}

/// An account whose problem was the newest notification is removed: what
/// comes after still goes out, and the ids of the removed notifications
/// are not given to new ones (a page still showing one would mark another
/// read).
#[tokio::test]
async fn notifications_after_an_account_is_removed_still_go_out() {
    use icv_catalog::{AccountId, AccountStatus, UserId};
    let w = Bob::start().await;
    let (_, ann_id) = w.t.user(&w.root, "ann", "user").await;
    let root_id = UserId::new(my_id(&w.root).await.parse().unwrap());
    // Ann's account needs signing in again: Ann and Root are told.
    let account = w.t.account(ann_id, "ann");
    w.t.catalog
        .writer()
        .unwrap()
        .set_account_status(
            AccountId::new(account),
            AccountStatus::NeedsReauth,
            None,
            w.t.clock().now_ms(),
        )
        .unwrap();
    let to_root =
        w.t.catalog
            .reader()
            .unwrap()
            .notifications(root_id, false, None, 10)
            .unwrap()
            .into_iter()
            .find(|n| n.kind == "account.needs_reauth")
            .unwrap()
            .id;
    w.all_passed().await;
    // An administrator removes the account, and its notifications with it.
    let r = w.root.delete(&format!("/api/v1/accounts/{account}")).await;
    assert_eq!(r.status, 204, "{}", r.text);
    let reader = w.t.catalog.reader().unwrap();
    assert!(reader.notification(root_id, to_root).unwrap().is_none());
    assert!(reader.latest_notification_id().unwrap().get() < w.cursor());
    drop(reader);
    // Root is told something new, and so is Bob.
    let new_to_root =
        w.t.catalog
            .writer()
            .unwrap()
            .notify_user(
                root_id,
                "sync.failed",
                "warning",
                &test_note("root"),
                w.t.clock().now_ms(),
            )
            .unwrap();
    w.tell_bob("after the account").await;
    // Root's page still shows the removed notification and marks it read:
    // there is no such notification any more, and the new one stays unread.
    assert_ne!(new_to_root, to_root);
    let r = w
        .root
        .post_empty(&format!("/api/v1/notifications/{to_root}/read"))
        .await;
    assert_eq!(r.status, 404, "{}", r.text);
    let list = w.root.get("/api/v1/notifications").await;
    let item = list.body["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|i| i["id"] == new_to_root.to_string())
        .unwrap_or_else(|| panic!("{}", list.text));
    assert!(item["readAt"].is_null(), "{}", list.text);
}

/// A user whose notification was the newest is deleted: what comes after
/// still goes out.
#[tokio::test]
async fn notifications_after_a_user_is_deleted_still_go_out() {
    let w = Bob::start().await;
    let (_, cat_id) = w.t.user(&w.root, "cat", "user").await;
    w.t.catalog
        .writer()
        .unwrap()
        .notify_user(
            icv_catalog::UserId::new(cat_id),
            "sync.failed",
            "warning",
            &test_note("cat"),
            w.t.clock().now_ms(),
        )
        .unwrap();
    w.all_passed().await;
    let r = w.root.delete(&format!("/api/v1/users/{cat_id}")).await;
    assert_eq!(r.status, 204, "{}", r.text);
    assert!(
        w.t.catalog
            .reader()
            .unwrap()
            .latest_notification_id()
            .unwrap()
            .get()
            < w.cursor()
    );
    w.tell_bob("after the user").await;
}
