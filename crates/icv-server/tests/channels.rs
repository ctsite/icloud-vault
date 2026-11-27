//! The notification channels besides ntfy: email through an SMTP server,
//! Telegram, Discord and a generic webhook, each against a stand-in on a
//! loopback port (nothing here reaches a real service). Settings are
//! sealed and their secrets never come back; messages are worded in each
//! recipient's language; a shared place gets one copy; failures are
//! recorded without secrets.

mod common;

use std::sync::{Arc, Mutex};
use std::time::Duration;

use common::*;
use icv_server::i18n::{self, Lang};
use icv_server::messages::{self as m, Notice};
use icv_testkit::Capture;
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncWrite, AsyncWriteExt, BufReader};

const BOT_TOKEN: &str = "123456789:AAH_fake-bot-token-for-tests-only_0";
const SMTP_PASSWORD: &str = "smtp secret password";

/// A mail the stand-in received.
#[derive(Debug, Clone, Default)]
struct Received {
    tls: bool,
    auth: Option<(String, String)>,
    from: String,
    to: Vec<String>,
    data: String,
}

impl Received {
    /// The decoded subject and text.
    fn subject_and_text(&self) -> (String, String) {
        use base64::Engine as _;
        let (head, body) = self.data.split_once("\r\n\r\n").unwrap();
        let subject = head
            .lines()
            .find_map(|l| l.strip_prefix("Subject: "))
            .unwrap()
            .to_owned();
        let subject = match subject
            .strip_prefix("=?UTF-8?B?")
            .and_then(|s| s.strip_suffix("?="))
        {
            Some(b) => {
                String::from_utf8(base64::engine::general_purpose::STANDARD.decode(b).unwrap())
                    .unwrap()
            }
            None => subject,
        };
        let text = String::from_utf8(
            base64::engine::general_purpose::STANDARD
                .decode(body.replace("\r\n", ""))
                .unwrap(),
        )
        .unwrap();
        (subject, text)
    }
}

trait Io: AsyncRead + AsyncWrite + Unpin + Send {}
impl<T: AsyncRead + AsyncWrite + Unpin + Send> Io for T {}

/// An SMTP stand-in: plain, STARTTLS or TLS from the start, with AUTH
/// PLAIN and LOGIN against one password.
#[derive(Clone)]
struct FakeSmtp {
    port: u16,
    mails: Arc<Mutex<Vec<Received>>>,
}

impl FakeSmtp {
    async fn start(tls: Option<Arc<rustls::ServerConfig>>, implicit: bool) -> Self {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let mails = Arc::new(Mutex::new(Vec::new()));
        let m2 = mails.clone();
        tokio::spawn(async move {
            loop {
                let Ok((tcp, _)) = listener.accept().await else {
                    continue;
                };
                let (tls, mails) = (tls.clone(), m2.clone());
                tokio::spawn(async move {
                    let mut io: Box<dyn Io> = Box::new(tcp);
                    let mut secure = false;
                    if implicit {
                        let acc = tokio_rustls::TlsAcceptor::from(tls.clone().unwrap());
                        io = Box::new(acc.accept(io).await.unwrap());
                        secure = true;
                    }
                    let _ = session(io, tls, secure, mails).await;
                });
            }
        });
        Self { port, mails }
    }

    fn mails(&self) -> Vec<Received> {
        self.mails.lock().unwrap().clone()
    }
}

async fn session(
    io: Box<dyn Io>,
    tls: Option<Arc<rustls::ServerConfig>>,
    mut secure: bool,
    mails: Arc<Mutex<Vec<Received>>>,
) -> std::io::Result<()> {
    use base64::Engine as _;
    let b64 = base64::engine::general_purpose::STANDARD;
    let mut r = BufReader::new(io);
    r.get_mut().write_all(b"220 fake ESMTP\r\n").await?;
    let mut mail = Received::default();
    loop {
        let mut line = String::new();
        if r.read_line(&mut line).await? == 0 {
            return Ok(());
        }
        let line = line.trim_end().to_owned();
        let upper = line.to_ascii_uppercase();
        let reply: String = if upper.starts_with("EHLO") {
            let mut s = String::from("250-fake\r\n");
            if tls.is_some() && !secure {
                s.push_str("250-STARTTLS\r\n");
            }
            s.push_str("250-AUTH PLAIN LOGIN\r\n250 8BITMIME\r\n");
            s
        } else if upper == "STARTTLS" {
            r.get_mut().write_all(b"220 go ahead\r\n").await?;
            let acc = tokio_rustls::TlsAcceptor::from(tls.clone().unwrap());
            let inner = r.into_inner();
            r = BufReader::new(Box::new(acc.accept(inner).await?));
            secure = true;
            continue;
        } else if let Some(token) = line.strip_prefix("AUTH PLAIN ") {
            let plain = String::from_utf8(b64.decode(token).unwrap()).unwrap();
            let mut parts = plain.split('\0').skip(1);
            let (u, p) = (
                parts.next().unwrap().to_owned(),
                parts.next().unwrap().to_owned(),
            );
            let ok = p == SMTP_PASSWORD;
            mail.auth = Some((u, p));
            if ok {
                "235 ok\r\n".into()
            } else {
                "535 5.7.8 bad credentials\r\n".into()
            }
        } else if let Some(from) = line.strip_prefix("MAIL FROM:") {
            mail.from = from.trim_matches(['<', '>']).to_owned();
            "250 ok\r\n".into()
        } else if let Some(to) = line.strip_prefix("RCPT TO:") {
            mail.to.push(to.trim_matches(['<', '>']).to_owned());
            "250 ok\r\n".into()
        } else if upper == "DATA" {
            r.get_mut().write_all(b"354 go on\r\n").await?;
            let mut data = String::new();
            loop {
                let mut l = String::new();
                r.read_line(&mut l).await?;
                if l == ".\r\n" {
                    break;
                }
                data.push_str(&l);
            }
            mail.data = data;
            mail.tls = secure;
            mails.lock().unwrap().push(std::mem::take(&mut mail));
            "250 queued\r\n".into()
        } else if upper == "QUIT" {
            r.get_mut().write_all(b"221 bye\r\n").await?;
            return Ok(());
        } else {
            "502 not here\r\n".into()
        };
        r.get_mut().write_all(reply.as_bytes()).await?;
        r.get_mut().flush().await?;
    }
}

/// A test CA and a certificate it issued for 127.0.0.1: the server's TLS
/// settings and the root to trust.
fn tls_pair() -> (
    Arc<rustls::ServerConfig>,
    rustls::pki_types::CertificateDer<'static>,
) {
    use rcgen::{BasicConstraints, CertificateParams, IsCa, Issuer, KeyPair, KeyUsagePurpose};
    let ca_key = KeyPair::generate().unwrap();
    let mut ca = CertificateParams::new(Vec::<String>::new()).unwrap();
    ca.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
    ca.key_usages = vec![KeyUsagePurpose::KeyCertSign, KeyUsagePurpose::CrlSign];
    let ca_cert = ca.self_signed(&ca_key).unwrap();
    let issuer = Issuer::from_params(&ca, &ca_key);
    let leaf_key = KeyPair::generate().unwrap();
    let leaf = CertificateParams::new(vec!["127.0.0.1".to_owned()])
        .unwrap()
        .signed_by(&leaf_key, &issuer)
        .unwrap();
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let config = rustls::ServerConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(
            vec![leaf.der().clone()],
            rustls::pki_types::PrivateKeyDer::Pkcs8(leaf_key.serialize_der().into()),
        )
        .unwrap();
    (Arc::new(config), ca_cert.der().clone())
}

/// Notifies `users` (the same notice to each), as the service does.
fn notify(t: &TestServer, users: &[i64], code: &str, notice: &Notice) {
    let mut w = t.catalog.writer().unwrap();
    for u in users {
        w.notify_user(
            icv_catalog::UserId::new(*u),
            code,
            "warning",
            &notice.to_value(),
            0,
        )
        .unwrap();
    }
}

async fn channel(root: &Client, name: &str, settings: Value) -> (String, Resp) {
    let r = root
        .post(
            "/api/v1/settings/notification-channels",
            json!({"name": name, "settings": settings}),
        )
        .await;
    assert_eq!(r.status, 201, "{}", r.text);
    (r.body["id"].as_str().unwrap().to_owned(), r)
}

async fn deliveries(root: &Client, id: &str) -> Vec<Value> {
    root.get(&format!(
        "/api/v1/settings/notification-channels/{id}/deliveries"
    ))
    .await
    .body["items"]
        .as_array()
        .unwrap()
        .clone()
}

#[tokio::test]
async fn email_goes_over_starttls_or_tls_to_each_persons_address() {
    let (server_tls, root_cert) = tls_pair();
    let starttls = FakeSmtp::start(Some(server_tls.clone()), false).await;
    let implicit = FakeSmtp::start(Some(server_tls), true).await;
    let plain = FakeSmtp::start(None, false).await;
    let telegram = Capture::start();
    let t = TestServer::start_with(|o| {
        o.use_channel_stand_in(&telegram.base(), vec![root_cert])
            .unwrap();
    })
    .await;
    let root = t.setup().await;
    let (ann, ann_id) = t.user(&root, "ann", "user").await;
    let root_id: i64 = my_id(&root).await.parse().unwrap();

    // What an email channel must hold.
    let r = root
        .post(
            "/api/v1/settings/notification-channels",
            json!({"name": "Mail", "settings": {"kind": "email", "host": "", "port": 70000,
                   "security": "carrier", "from": "not an address", "topic": "x"}}),
        )
        .await;
    assert_eq!(r.status, 422, "{}", r.text);
    let f = &r.body["fields"];
    assert_eq!(f["settings.host"]["code"], "channel.required");
    assert_eq!(f["settings.port"]["code"], "network.port_invalid");
    assert_eq!(f["settings.security"]["code"], "value.invalid");
    assert_eq!(f["settings.from"]["code"], "channel.email_invalid");
    assert_eq!(f["settings.topic"]["code"], "value.invalid");

    let (mail, r) = channel(
        &root,
        "Mail",
        json!({"kind": "email", "host": "127.0.0.1", "port": starttls.port,
               "security": "starttls", "username": "vault", "password": SMTP_PASSWORD,
               "from": "vault@example.com"}),
    )
    .await;
    let s = &r.body["settings"];
    assert_eq!(
        (
            s["kind"].as_str(),
            s["passwordSet"].as_bool(),
            s["username"].as_str()
        ),
        (Some("email"), Some(true), Some("vault"))
    );
    assert!(!r.text.contains(SMTP_PASSWORD));
    // Nobody gets email before giving an address.
    assert_eq!(r.body["recipients"], 0);
    let r = ann
        .patch(
            &format!("/api/v1/me/notification-channels/{mail}"),
            json!({"enabled": true}),
        )
        .await;
    assert_eq!((r.status, r.code()), (409, "channel.no_address"));
    assert_eq!(
        r.body["message"],
        "Enter your email address for this channel first."
    );
    let r = ann
        .patch(
            &format!("/api/v1/me/notification-channels/{mail}"),
            json!({"enabled": true, "address": "not mail"}),
        )
        .await;
    assert_eq!(r.body["fields"]["address"]["code"], "channel.email_invalid");
    ann.patch("/api/v1/me/preferences", json!({"language": "zh-TW"}))
        .await;
    let r = ann
        .patch(
            &format!("/api/v1/me/notification-channels/{mail}"),
            json!({"enabled": true, "address": "ann@example.com"}),
        )
        .await;
    assert_eq!(r.status, 200, "{}", r.text);
    assert_eq!(
        (r.body["address"].as_str(), r.body["takesAddress"].as_bool()),
        (Some("ann@example.com"), Some(true))
    );

    // A notification for Ann and Root: only Ann gave an address.
    let notice = Notice::new(m::NOTE_SYNC_STOPPED_TITLE, Some(m::SYNC_WRITE_FAILED))
        .arg("account", "Family");
    notify(&t, &[ann_id, root_id], "sync.failed", &notice);
    assert!(eventually(PATIENCE, || async { starttls.mails().len() == 1 }).await);
    let got = &starttls.mails()[0];
    assert!(got.tls, "sent after STARTTLS");
    assert_eq!(
        got.auth,
        Some(("vault".to_owned(), SMTP_PASSWORD.to_owned()))
    );
    assert_eq!(got.from, "vault@example.com");
    assert_eq!(got.to, vec!["ann@example.com".to_owned()]);
    let (subject, text) = got.subject_and_text();
    let (zh_title, zh_body) = i18n::render(
        Lang::ZhTw,
        notice.title.as_str(),
        notice.body.as_deref(),
        &notice.args,
    );
    assert_eq!(subject, zh_title);
    assert_eq!(text, zh_body.unwrap());
    assert!(
        got.data
            .contains("From: Vault for iCloud <vault@example.com>")
    );

    // The administrator's test goes to the sender's address when they
    // gave none.
    let r = root
        .post_empty(&format!(
            "/api/v1/settings/notification-channels/{mail}/test"
        ))
        .await;
    assert_eq!(r.body["ok"], true, "{}", r.text);
    assert_eq!(starttls.mails()[1].to, vec!["vault@example.com".to_owned()]);

    // TLS from the start.
    let r = root
        .patch(
            &format!("/api/v1/settings/notification-channels/{mail}"),
            json!({"settings": {"kind": "email", "security": "tls", "port": implicit.port}}),
        )
        .await;
    assert_eq!(r.status, 200, "{}", r.text);
    assert_eq!(
        r.body["settings"]["passwordSet"], true,
        "the password stays"
    );
    let r = ann
        .post_empty(&format!("/api/v1/me/notification-channels/{mail}/test"))
        .await;
    assert_eq!(r.body["sent"], true, "{}", r.text);
    assert!(implicit.mails()[0].tls);
    // A wrong password: refused, recorded, the password not in the record.
    root.patch(
        &format!("/api/v1/settings/notification-channels/{mail}"),
        json!({"settings": {"kind": "email", "password": "wrong one"}}),
    )
    .await;
    let r = ann
        .post_empty(&format!("/api/v1/me/notification-channels/{mail}/test"))
        .await;
    assert_eq!((r.status, r.code()), (502, "channel.send_failed"));
    let d = &deliveries(&root, &mail).await[0];
    assert_eq!(d["status"], "failed");
    let e = d["error"].as_str().unwrap();
    assert!(e.contains("535") && !e.contains("wrong one"), "{e}");
    // In the clear: no password is sent.
    root.patch(
        &format!("/api/v1/settings/notification-channels/{mail}"),
        json!({"settings": {"kind": "email", "security": "none", "port": plain.port,
                            "password": SMTP_PASSWORD}}),
    )
    .await;
    let r = ann
        .post_empty(&format!("/api/v1/me/notification-channels/{mail}/test"))
        .await;
    assert_eq!(r.status, 502);
    assert!(plain.mails().is_empty());
    assert!(
        deliveries(&root, &mail).await[0]["error"]
            .as_str()
            .unwrap()
            .contains("only over TLS")
    );
    root.patch(
        &format!("/api/v1/settings/notification-channels/{mail}"),
        json!({"settings": {"kind": "email", "username": null, "password": null}}),
    )
    .await;
    let r = ann
        .post_empty(&format!("/api/v1/me/notification-channels/{mail}/test"))
        .await;
    assert_eq!(r.body["sent"], true, "{}", r.text);
    assert!(!plain.mails()[0].tls && plain.mails()[0].auth.is_none());
    // The settings are sealed in the catalog.
    let sealed = t.catalog.reader().unwrap().channels().unwrap();
    assert!(sealed.iter().all(|c| {
        !c.config
            .windows(SMTP_PASSWORD.len())
            .any(|w| w == SMTP_PASSWORD.as_bytes())
    }));
}

#[tokio::test]
async fn telegram_discord_and_webhooks_get_what_they_should() {
    let telegram = Capture::start();
    let discord = Capture::start();
    let hook = Capture::start();
    let t = TestServer::start_with(|o| {
        o.use_channel_stand_in(&telegram.base(), Vec::new())
            .unwrap();
    })
    .await;
    let root = t.setup().await;
    let (ann, ann_id) = t.user(&root, "ann", "user").await;
    // Bob is an administrator: an account's notice reaches its owner and
    // every administrator, written together (one round of the dispatcher).
    let (bob, _) = t.user(&root, "bob", "admin").await;
    let root_id: i64 = my_id(&root).await.parse().unwrap();
    let family = t.account(ann_id, "family");
    // Off, so that no sync of it (and no notice of its own) gets in the way.
    t.catalog
        .writer()
        .unwrap()
        .set_account_enabled(
            &icv_catalog::Actor::system(),
            icv_catalog::AccountId::new(family),
            false,
            0,
        )
        .unwrap();
    let discord_url = format!("{}/api/webhooks/42/discord-secret-part", discord.base());
    let secret = "whsec_c2VjcmV0LWtleS1mb3ItdGhlLXdlYmhvb2stdGVzdA==";

    // What each must hold.
    let r = root
        .post(
            "/api/v1/settings/notification-channels",
            json!({"name": "T", "settings": {"kind": "telegram", "chatId": "nope", "botToken": "x"}}),
        )
        .await;
    assert_eq!(
        r.body["fields"]["settings.chatId"]["code"],
        "channel.chat_invalid"
    );
    assert_eq!(
        r.body["fields"]["settings.botToken"]["code"],
        "value.invalid"
    );
    let r = root
        .post(
            "/api/v1/settings/notification-channels",
            json!({"name": "D", "settings": {"kind": "discord"}}),
        )
        .await;
    assert_eq!(
        r.body["fields"]["settings.webhookUrl"]["code"],
        "channel.required"
    );
    let r = root
        .post(
            "/api/v1/settings/notification-channels",
            json!({"name": "W", "settings": {"kind": "webhook", "url": "mailto:x"}}),
        )
        .await;
    assert_eq!(
        r.body["fields"]["settings.url"]["code"],
        "channel.url_invalid"
    );

    let (tg, r) = channel(
        &root,
        "Family chat",
        json!({"kind": "telegram", "chatId": "-1001234567890", "botToken": BOT_TOKEN}),
    )
    .await;
    assert_eq!(r.body["settings"]["botTokenSet"], true);
    assert_eq!(r.body["settings"]["chatId"], "-1001234567890");
    assert!(!r.text.contains(BOT_TOKEN));
    let (dc, r) = channel(
        &root,
        "Discord",
        json!({"kind": "discord", "webhookUrl": discord_url}),
    )
    .await;
    assert_eq!(
        r.body["settings"],
        json!({"kind": "discord", "webhookUrlSet": true})
    );
    assert!(!r.text.contains("discord-secret-part"));
    let (wh, r) = channel(
        &root,
        "Automation",
        json!({"kind": "webhook", "url": format!("{}/notify", hook.base()), "secret": secret}),
    )
    .await;
    assert_eq!(r.body["settings"]["secretSet"], true);
    assert!(!r.text.contains(secret));
    // Nobody receives a shared place before turning it on, administrators
    // neither.
    let list = root.get("/api/v1/settings/notification-channels").await;
    assert!(!list.text.contains(BOT_TOKEN) && !list.text.contains("discord-secret-part"));
    assert!(
        list.body["items"]
            .as_array()
            .unwrap()
            .iter()
            .all(|c| c["recipients"] == 0)
    );
    let mine = root.get("/api/v1/me/notification-channels").await;
    assert!(
        mine.body["items"]
            .as_array()
            .unwrap()
            .iter()
            .all(|c| c["enabled"] == false)
    );
    let early =
        Notice::new(m::NOTE_TEST_TITLE, Some(m::NOTE_TEST_BODY)).arg("instance", "Too early");
    t.catalog
        .writer()
        .unwrap()
        .notify_account(
            icv_catalog::AccountId::new(family),
            "sync.failed",
            "warning",
            &early.to_value(),
            0,
        )
        .unwrap();
    // The dispatcher has gone past it before anyone turns a channel on.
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
    // Root and Bob turn the three on; Ann gives a chat of her own (which
    // turns Telegram on) and turns Discord and the webhook on; Bob turns
    // Discord off again. Discord takes no address.
    for c in [&root, &bob] {
        for id in [&tg, &dc, &wh] {
            let r = c
                .patch(
                    &format!("/api/v1/me/notification-channels/{id}"),
                    json!({"enabled": true}),
                )
                .await;
            assert_eq!(r.body["enabled"], true, "{}", r.text);
        }
    }
    let r = ann
        .patch(
            &format!("/api/v1/me/notification-channels/{tg}"),
            json!({"address": "424242"}),
        )
        .await;
    assert_eq!(r.status, 200, "{}", r.text);
    assert_eq!(r.body["enabled"], true);
    for id in [&dc, &wh] {
        ann.patch(
            &format!("/api/v1/me/notification-channels/{id}"),
            json!({"enabled": true}),
        )
        .await;
    }
    let list = root.get("/api/v1/settings/notification-channels").await;
    assert!(
        list.body["items"]
            .as_array()
            .unwrap()
            .iter()
            .all(|c| c["recipients"] == 3)
    );
    let r = ann
        .patch(
            &format!("/api/v1/me/notification-channels/{dc}"),
            json!({"address": "anywhere"}),
        )
        .await;
    assert_eq!(r.body["fields"]["address"]["code"], "value.invalid");
    bob.patch(
        &format!("/api/v1/me/notification-channels/{dc}"),
        json!({"enabled": false}),
    )
    .await;
    let mine = ann.get("/api/v1/me/notification-channels").await;
    let d = mine.body["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["id"] == dc)
        .unwrap()
        .clone();
    assert_eq!(
        (
            d["takesAddress"].as_bool(),
            d["defaultAddress"].clone(),
            d["enabled"].as_bool()
        ),
        (Some(false), Value::Null, Some(true))
    );

    // The same notice for all three, written together.
    let notice =
        Notice::new(m::NOTE_TEST_TITLE, Some(m::NOTE_TEST_BODY)).arg("instance", "Family *pics*");
    let told = t
        .catalog
        .writer()
        .unwrap()
        .notify_account(
            icv_catalog::AccountId::new(family),
            "sync.failed",
            "warning",
            &notice.to_value(),
            0,
        )
        .unwrap();
    assert_eq!(told, 3);
    // Telegram: Ann at her chat, Root and Bob at the shared one (once).
    assert!(
        eventually(PATIENCE, || async { telegram.requests().len() == 2 }).await,
        "{:?}",
        telegram.requests()
    );
    tokio::time::sleep(Duration::from_millis(300)).await;
    let tg_reqs = telegram.requests();
    assert_eq!(tg_reqs.len(), 2, "{tg_reqs:?}");
    for q in &tg_reqs {
        assert_eq!(q.path, format!("/bot{BOT_TOKEN}/sendMessage"));
    }
    let chats: Vec<String> = tg_reqs
        .iter()
        .map(|q| {
            serde_json::from_str::<Value>(&q.body).unwrap()["chat_id"]
                .as_str()
                .unwrap()
                .to_owned()
        })
        .collect();
    assert!(chats.contains(&"424242".to_owned()) && chats.contains(&"-1001234567890".to_owned()));
    let text = serde_json::from_str::<Value>(&tg_reqs[0].body).unwrap()["text"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(
        text.starts_with("Test message from Family *pics*\n\n"),
        "{text}"
    );
    // Discord: one post for the place (Bob is off), mentions off, the
    // markdown of names escaped.
    assert!(eventually(PATIENCE, || async { !discord.requests().is_empty() }).await);
    let dq = discord.requests();
    assert_eq!(dq.len(), 1, "{dq:?}");
    assert_eq!(dq[0].path, "/api/webhooks/42/discord-secret-part");
    let body: Value = serde_json::from_str(&dq[0].body).unwrap();
    assert_eq!(body["allowed_mentions"], json!({"parse": []}));
    assert!(
        body["content"]
            .as_str()
            .unwrap()
            .starts_with("**Test message from Family \\*pics\\***\n")
    );
    // The webhook: each person's copy, signed, worded and with the keys.
    assert!(eventually(PATIENCE, || async { hook.requests().len() == 3 }).await);
    let mut users = Vec::new();
    for q in hook.requests() {
        assert!(webhook_signed(&q, secret), "{q:?}");
        let b: Value = serde_json::from_str(&q.body).unwrap();
        assert_eq!(b["type"], "notification");
        assert_eq!(b["notification"]["code"], "sync.failed");
        assert_eq!(
            b["notification"]["message"]["title"],
            "Test message from {instance}"
        );
        assert_eq!(
            b["notification"]["title"],
            "Test message from Family *pics*"
        );
        assert_eq!(q.header("webhook-id"), b["id"].as_str());
        users.push(b["user"]["username"].as_str().unwrap().to_owned());
    }
    users.sort();
    assert_eq!(users, ["ann", "bob", "root"]);
    let log = deliveries(&root, &wh).await;
    assert_eq!(log.len(), 3);
    assert!(log.iter().all(|d| d["status"] == "sent"));
    // Nothing of what came before they turned the channels on.
    for c in [&telegram, &discord, &hook] {
        assert!(c.requests().iter().all(|q| !q.body.contains("Too early")));
    }

    // A notice about one's own sign-in goes only to one's own address:
    // Ann's chat, not the shared chat, Discord or the webhook.
    let security = Notice::new(
        m::NOTE_PASSKEY_ADDED_TITLE,
        Some(m::NOTE_PASSKEY_ADDED_BODY),
    )
    .arg("user", "someone")
    .arg("name", "Unknown key")
    .arg("host", "photos.example.com");
    let (before_dc, before_wh) = (discord.requests().len(), hook.requests().len());
    {
        let mut w = t.catalog.writer().unwrap();
        for u in [ann_id, root_id] {
            w.notify_user(
                icv_catalog::UserId::new(u),
                "security.passkey_added",
                "warning",
                &security.to_value(),
                0,
            )
            .unwrap();
        }
    }
    assert!(
        eventually(PATIENCE, || async {
            telegram
                .requests()
                .iter()
                .any(|q| q.body.contains("Unknown key"))
        })
        .await
    );
    // A round later nothing else came.
    let marker = Notice::new(m::NOTE_TEST_TITLE, Some(m::NOTE_TEST_BODY)).arg("instance", "Later");
    t.catalog
        .writer()
        .unwrap()
        .notify_account(
            icv_catalog::AccountId::new(family),
            "sync.failed",
            "warning",
            &marker.to_value(),
            0,
        )
        .unwrap();
    assert!(
        eventually(PATIENCE, || async {
            hook.requests()
                .iter()
                .filter(|q| q.body.contains("Later"))
                .count()
                == 3
        })
        .await
    );
    let personal: Vec<Value> = telegram
        .requests()
        .iter()
        .filter(|q| q.body.contains("Unknown key"))
        .map(|q| serde_json::from_str(&q.body).unwrap())
        .collect();
    assert_eq!(personal.len(), 1, "{personal:?}");
    assert_eq!(personal[0]["chat_id"], "424242");
    assert!(
        personal[0]["text"]
            .as_str()
            .unwrap()
            .starts_with("New passkey for someone")
    );
    assert!(
        discord.requests()[before_dc..]
            .iter()
            .all(|q| !q.body.contains("Unknown key"))
    );
    assert!(
        hook.requests()[before_wh..]
            .iter()
            .all(|q| !q.body.contains("Unknown key"))
    );

    // Failures are recorded without the secrets in the address.
    telegram.answer(401);
    discord.answer(500);
    for (id, secret_text) in [(&tg, BOT_TOKEN), (&dc, "discord-secret-part")] {
        let r = root
            .post_empty(&format!("/api/v1/settings/notification-channels/{id}/test"))
            .await;
        assert_eq!(r.body["ok"], false, "{}", r.text);
        let d = &deliveries(&root, id).await[0];
        let e = d["error"].as_str().unwrap();
        assert!(!e.contains(secret_text), "{e}");
        assert!(e.contains("401") || e.contains("500"), "{e}");
    }
    // Nothing reached: also recorded without the address.
    let r = root
        .patch(
            &format!("/api/v1/settings/notification-channels/{dc}"),
            json!({"settings": {"kind": "discord", "webhookUrl": "http://127.0.0.1:9/api/webhooks/1/unreachable-secret"}}),
        )
        .await;
    assert_eq!(r.status, 200, "{}", r.text);
    root.post_empty(&format!("/api/v1/settings/notification-channels/{dc}/test"))
        .await;
    let e = deliveries(&root, &dc).await[0]["error"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(
        !e.contains("unreachable-secret") && !e.contains("127.0.0.1"),
        "{e}"
    );
}

/// Checks a generic webhook's Standard Webhooks signature.
fn webhook_signed(req: &icv_testkit::Captured, secret: &str) -> bool {
    use base64::Engine as _;
    use hmac::Mac as _;
    let b64 = base64::engine::general_purpose::STANDARD;
    let (Some(id), Some(ts), Some(sig)) = (
        req.header("webhook-id"),
        req.header("webhook-timestamp"),
        req.header("webhook-signature"),
    ) else {
        return false;
    };
    let key = b64.decode(secret.strip_prefix("whsec_").unwrap()).unwrap();
    let mut mac = hmac::Hmac::<sha2::Sha256>::new_from_slice(&key).unwrap();
    mac.update(format!("{id}.{ts}.{}", req.body).as_bytes());
    sig == format!("v1,{}", b64.encode(mac.finalize().into_bytes()))
}
