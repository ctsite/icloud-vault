//! A real server on an ephemeral port, and an HTTP client that keeps its
//! cookies and CSRF token like the website does. Every name here is made
//! up.

#![allow(dead_code)]

use std::sync::{Arc, Mutex};
use std::time::Duration;

use icv_catalog::time::Clock;
use icv_catalog::{Actor, Catalog};
use icv_server::{KeyRing, NetworkSettings, PasswordParams, RunningServer, ServerOptions};
use reqwest::Method;
use serde_json::{Value, json};
use tempfile::TempDir;

pub const ROOT_PASSWORD: &str = "correct horse battery staple";
pub const PASSWORD: &str = "plum orchard lantern seventy";

pub struct TestServer {
    pub dir: TempDir,
    pub server: Option<RunningServer>,
    pub catalog: Catalog,
    pub keys: Arc<KeyRing>,
    pub base: String,
}

/// Options for tests: loopback, cheap hashing, quick checks.
pub fn options(dir: &std::path::Path) -> ServerOptions {
    let mut o = ServerOptions::new(dir);
    o.bind = "127.0.0.1".parse().unwrap();
    o.allow_any_port = true;
    o.password_params = PasswordParams::insecure_for_tests();
    o.watch_interval = Duration::from_millis(200);
    o.grace = Duration::from_secs(2);
    o.stream_heartbeat = Duration::from_millis(200);
    // Nothing a test does may reach Apple: without a stand-in of its own,
    // a test talks to a loopback port where nothing listens (port 9, a
    // privileged port: a free port chosen now could be taken by another
    // test's listener later).
    o.use_stand_in("http://127.0.0.1:9").unwrap();
    // Time moves when a test says so (sessions, locks, challenges), and
    // the local time is noon, far from the default schedule's window
    // (02:00-06:00), so no scheduled sync starts unless a test asks.
    o.clock = Clock::movable_at_local(Duration::from_secs(12 * 3600));
    o.scheduler_recheck = Duration::from_millis(500);
    o.notify_interval = Duration::from_millis(100);
    o.webhook_interval = Duration::from_millis(100);
    // Nor Telegram.
    o.use_channel_stand_in("http://127.0.0.1:9", Vec::new())
        .unwrap();
    // Nor GitHub, nor a Docker of the machine running the tests.
    o.updates.use_github_stand_in("http://127.0.0.1:9").unwrap();
    o.updates.docker_socket = dir.join("no-docker.sock");
    // Accounts made through the catalog keep the older layout; their
    // folders move only in the tests that ask for it.
    o.folder_moves.after_start = Duration::from_secs(400 * 86_400);
    // Every folder on one roomy disk, whatever the machine's: no disk runs
    // low unless a test sets one up.
    o.storage
        .use_disk_stand_in(Arc::new(icv_server::storage::DiskStandIn::one(
            4_000_000_000_000,
            3_000_000_000_000,
        )))
        .unwrap();
    o
}

impl TestServer {
    pub async fn start() -> Self {
        Self::start_with(|_| {}).await
    }

    pub async fn start_with(f: impl FnOnce(&mut ServerOptions)) -> Self {
        Self::start_prepared(|_, _| (), f).await.0
    }

    /// A server on a catalog `prepare` wrote to before its first start
    /// (no first-run setup, nothing sent yet); with what `prepare`
    /// returned.
    pub async fn start_prepared<T>(
        prepare: impl FnOnce(&Catalog, &KeyRing) -> T,
        f: impl FnOnce(&mut ServerOptions),
    ) -> (Self, T) {
        let dir = tempfile::tempdir().unwrap();
        let catalog = Catalog::open(dir.path().join("icloud-vault.db")).unwrap();
        // Any free port, unless the test sets one.
        catalog
            .writer()
            .unwrap()
            .set_setting(
                &Actor::system(),
                "network",
                &NetworkSettings {
                    http_port: 0,
                    https_port: 0,
                    ..NetworkSettings::default()
                },
                0,
            )
            .unwrap();
        let keys = Arc::new(KeyRing::generate());
        let prepared = prepare(&catalog, &keys);
        let mut o = options(dir.path());
        f(&mut o);
        (Self::run(dir, catalog, keys, o).await, prepared)
    }

    /// A server whose Apple is the stand-in `fake`, with `<dir>/icloud`
    /// as the allowed backup root and an engine that does not flush to
    /// disk.
    pub async fn with_fake(fake: &icv_testkit::Fake, f: impl FnOnce(&mut ServerOptions)) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let catalog = Catalog::open(dir.path().join("icloud-vault.db")).unwrap();
        catalog
            .writer()
            .unwrap()
            .set_setting(
                &Actor::system(),
                "network",
                &NetworkSettings {
                    http_port: 0,
                    https_port: 0,
                    ..NetworkSettings::default()
                },
                0,
            )
            .unwrap();
        let keys = Arc::new(KeyRing::generate());
        let mut o = options(dir.path());
        o.use_stand_in(&fake.base()).unwrap();
        let root = dir.path().join("icloud");
        std::fs::create_dir_all(&root).unwrap();
        o.backup_roots = vec![root];
        f(&mut o);
        o.sync = Some(sync_parts(dir.path(), &catalog, &keys, &o));
        Self::run(dir, catalog, keys, o).await
    }

    /// [`TestServer::with_fake`] with the engine's configuration changed by
    /// `engine` (for example its waits when Apple asks to slow down).
    pub async fn with_fake_engine(
        fake: &icv_testkit::Fake,
        f: impl FnOnce(&mut ServerOptions),
        engine: impl FnOnce(&mut icv_engine::EngineConfig),
    ) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let catalog = Catalog::open(dir.path().join("icloud-vault.db")).unwrap();
        catalog
            .writer()
            .unwrap()
            .set_setting(
                &Actor::system(),
                "network",
                &NetworkSettings {
                    http_port: 0,
                    https_port: 0,
                    ..NetworkSettings::default()
                },
                0,
            )
            .unwrap();
        let keys = Arc::new(KeyRing::generate());
        let mut o = options(dir.path());
        o.use_stand_in(&fake.base()).unwrap();
        let root = dir.path().join("icloud");
        std::fs::create_dir_all(&root).unwrap();
        o.backup_roots = vec![root];
        f(&mut o);
        let mut parts = sync_parts(dir.path(), &catalog, &keys, &o);
        let mut config = parts.engine.config().clone();
        engine(&mut config);
        parts.engine =
            icv_engine::Engine::new(catalog.clone(), config, parts.sessions.clone(), None);
        o.sync = Some(parts);
        Self::run(dir, catalog, keys, o).await
    }

    /// [`TestServer::with_fake`] whose engine plans media work with
    /// `media` (records Apple's renditions, queues what is made here).
    pub async fn with_fake_media(
        fake: &icv_testkit::Fake,
        media: icv_media::MediaProcessor,
        f: impl FnOnce(&mut ServerOptions),
    ) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let catalog = Catalog::open(dir.path().join("icloud-vault.db")).unwrap();
        catalog
            .writer()
            .unwrap()
            .set_setting(
                &Actor::system(),
                "network",
                &NetworkSettings {
                    http_port: 0,
                    https_port: 0,
                    ..NetworkSettings::default()
                },
                0,
            )
            .unwrap();
        let keys = Arc::new(KeyRing::generate());
        let mut o = options(dir.path());
        o.use_stand_in(&fake.base()).unwrap();
        let root = dir.path().join("icloud");
        std::fs::create_dir_all(&root).unwrap();
        o.backup_roots = vec![root];
        o.media_event_interval = Duration::from_millis(200);
        o.media_idle_interval = Duration::from_millis(300);
        f(&mut o);
        let mut parts = sync_parts(dir.path(), &catalog, &keys, &o);
        let mut config = parts.engine.config().clone();
        config.media_plan_interval = Duration::from_millis(200);
        parts.engine =
            icv_engine::Engine::new(catalog.clone(), config, parts.sessions.clone(), Some(media));
        o.sync = Some(parts);
        Self::run(dir, catalog, keys, o).await
    }

    /// Starts again on the same catalog and data folder (as after a
    /// restart), with `f` applied to the options.
    pub async fn restart(
        self,
        fake: &icv_testkit::Fake,
        f: impl FnOnce(&mut ServerOptions),
    ) -> Self {
        let dir = self.dir;
        let catalog = Catalog::open(dir.path().join("icloud-vault.db")).unwrap();
        let keys = self.keys.clone();
        let mut o = options(dir.path());
        o.use_stand_in(&fake.base()).unwrap();
        o.backup_roots = vec![dir.path().join("icloud")];
        f(&mut o);
        o.sync = Some(sync_parts(dir.path(), &catalog, &keys, &o));
        Self::run(dir, catalog, keys, o).await
    }

    /// The backup root (`<dir>/icloud`) backup folders go in.
    pub fn photos(&self) -> std::path::PathBuf {
        self.dir.path().join("icloud")
    }

    pub async fn run(dir: TempDir, catalog: Catalog, keys: Arc<KeyRing>, o: ServerOptions) -> Self {
        let server = icv_server::start(catalog.clone(), keys.clone(), o)
            .await
            .unwrap();
        let base = format!("http://{}", server.http_addr().unwrap());
        Self {
            dir,
            server: Some(server),
            catalog,
            keys,
            base,
        }
    }

    pub fn server(&self) -> &RunningServer {
        self.server.as_ref().unwrap()
    }

    /// The server's clock.
    pub fn clock(&self) -> &Clock {
        self.server().state().clock()
    }

    /// Lets `by` pass on the server's clock (instead of sleeping).
    pub fn advance(&self, by: Duration) {
        self.clock().advance(by);
    }

    /// A port of 127.0.0.1 kept open for the server: setting it in the
    /// network settings serves this listener (nothing can take the port
    /// in between).
    pub fn reserve_port(&self) -> u16 {
        self.server()
            .state()
            .options()
            .handover
            .reserve("127.0.0.1".parse().unwrap())
            .unwrap()
    }

    pub fn client(&self) -> Client {
        Client::new(&self.base)
    }

    /// A client that opens the site at `http://localhost:<port>` (a host
    /// name, where browsers allow passkeys), still on 127.0.0.1.
    pub fn localhost_client(&self) -> Client {
        let addr = self.server().http_addr().unwrap();
        Client::resolving(
            &format!("http://localhost:{}", addr.port()),
            "localhost",
            addr,
        )
    }

    pub async fn stop(&mut self) {
        if let Some(s) = self.server.take() {
            s.shutdown().await;
        }
    }

    /// First-run setup: the super administrator `root`, signed in.
    pub async fn setup(&self) -> Client {
        let c = self.client();
        let code = self.server().setup_code().unwrap();
        let r = c.post("/api/v1/setup/code", json!({"code": code})).await;
        assert_eq!(r.status, 200, "{}", r.text);
        let r = c
            .post(
                "/api/v1/setup/admin",
                json!({"username": "root", "displayName": "Root", "password": ROOT_PASSWORD}),
            )
            .await;
        assert_eq!(r.status, 201, "{}", r.text);
        c
    }

    /// A user made by `admin` with [`PASSWORD`], signed in in a new client.
    pub async fn user(&self, admin: &Client, name: &str, role: &str) -> (Client, i64) {
        let r = admin
            .post(
                "/api/v1/users",
                json!({"username": name, "displayName": name, "role": role,
                       "password": PASSWORD, "mustChangePassword": false}),
            )
            .await;
        assert_eq!(r.status, 201, "{}", r.text);
        let id = r.body["user"]["id"].as_str().unwrap().parse().unwrap();
        let c = self.client();
        c.sign_in(name, PASSWORD).await;
        (c, id)
    }

    /// Makes an iCloud account owned by `owner` (through the catalog; the
    /// account routes come later). It has no Apple session, and a new
    /// account's schedule (daily, 02:00-06:00): with an empty one it would
    /// be due at once, and the scheduler's first try would find no session
    /// and tell the owner and the administrators it needs signing in.
    pub fn account(&self, owner: i64, name: &str) -> i64 {
        self.catalog
            .writer()
            .unwrap()
            .create_account(
                &Actor::system(),
                icv_catalog::UserId::new(owner),
                &icv_catalog::NewAccount {
                    display_name: name,
                    apple_id: &format!("{name}@example.invalid"),
                    realm: icv_catalog::Realm::Global,
                    folder: icv_catalog::AccountFolder::Photos(&format!("/icloud/{name}")),
                    layout_template: "{yyyy}/{mm}/{dd}/{filename}",
                    schedule: json!({
                        "every_minutes": 1440,
                        "windows": [{"start": "02:00", "end": "06:00"}],
                    }),
                    filters: json!({}),
                    options: json!({}),
                    save_password: true,
                },
                0,
            )
            .unwrap()
            .get()
    }
}

/// An engine for tests: the stand-in's hosts, the backup root, no
/// flushing.
pub fn sync_parts(
    dir: &std::path::Path,
    catalog: &Catalog,
    keys: &Arc<KeyRing>,
    o: &ServerOptions,
) -> icv_server::SyncParts {
    let sessions = Arc::new(icv_server::CatalogSessionStore::new(
        catalog.clone(),
        keys.clone(),
        None,
    ));
    let mut config = icv_engine::EngineConfig::new(dir.join("cache"));
    config.realm_override = o.apple_realm.clone();
    config.allowed_roots = o.backup_roots.clone();
    config.fsync = false;
    config.attempts_per_run = 2;
    config.max_throttle_wait = Duration::from_secs(2);
    let engine = icv_engine::Engine::new(catalog.clone(), config, sessions.clone(), None);
    icv_server::SyncParts { engine, sessions }
}

#[derive(Debug)]
pub struct Resp {
    pub status: u16,
    pub headers: reqwest::header::HeaderMap,
    pub text: String,
    pub body: Value,
}

impl Resp {
    pub fn code(&self) -> &str {
        self.body["code"].as_str().unwrap_or("")
    }

    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.get(name).and_then(|v| v.to_str().ok())
    }
}

/// A browser-like client: cookies, CSRF token from session answers.
#[derive(Clone)]
pub struct Client {
    pub http: reqwest::Client,
    pub base: String,
    pub csrf: Arc<Mutex<Option<String>>>,
    pub user_agent: Option<String>,
}

impl Client {
    pub fn new(base: &str) -> Self {
        Self {
            http: reqwest::Client::builder()
                .cookie_store(true)
                .redirect(reqwest::redirect::Policy::none())
                .tls_danger_accept_invalid_certs(true)
                .build()
                .unwrap(),
            base: base.to_owned(),
            csrf: Arc::new(Mutex::new(None)),
            user_agent: None,
        }
    }

    /// A client for `base`, whose host name `host` is reached at `addr`.
    pub fn resolving(base: &str, host: &str, addr: std::net::SocketAddr) -> Self {
        let mut c = Self::new(base);
        c.http = reqwest::Client::builder()
            .cookie_store(true)
            .redirect(reqwest::redirect::Policy::none())
            .tls_danger_accept_invalid_certs(true)
            .resolve(host, addr)
            .build()
            .unwrap();
        c
    }

    /// The same cookies, against another address.
    pub fn at(&self, base: &str) -> Self {
        Self {
            base: base.to_owned(),
            ..self.clone()
        }
    }

    pub fn csrf(&self) -> Option<String> {
        self.csrf.lock().unwrap().clone()
    }

    pub fn set_csrf(&self, v: Option<String>) {
        *self.csrf.lock().unwrap() = v;
    }

    /// Sends a request as built, without the website's retry.
    pub async fn raw(&self, req: reqwest::RequestBuilder) -> Resp {
        let res = req.send().await.unwrap();
        let status = res.status().as_u16();
        let headers = res.headers().clone();
        let path = res.url().path().to_owned();
        let text = res.text().await.unwrap();
        let body = serde_json::from_str(&text).unwrap_or(Value::Null);
        // Like the website: the token comes from session answers only.
        if matches!(
            path.as_str(),
            "/api/v1/session"
                | "/api/v1/session/totp"
                | "/api/v1/session/passkey"
                | "/api/v1/session/elevate"
                | "/api/v1/setup/admin"
        ) && let Some(t) = body.get("csrfToken").and_then(Value::as_str)
        {
            *self.csrf.lock().unwrap() = Some(t.to_owned());
        }
        Resp {
            status,
            headers,
            text,
            body,
        }
    }

    pub fn request(&self, method: Method, path: &str) -> reqwest::RequestBuilder {
        let mut r = self
            .http
            .request(method.clone(), format!("{}{path}", self.base));
        if method != Method::GET
            && method != Method::HEAD
            && let Some(t) = self.csrf()
        {
            r = r.header("x-csrf-token", t);
        }
        if let Some(ua) = &self.user_agent {
            r = r.header("user-agent", ua);
        }
        r
    }

    /// Reads the session (and its CSRF token), as the website does.
    pub async fn refresh(&self) -> Resp {
        self.raw(self.request(Method::GET, "/api/v1/session")).await
    }

    /// Like the website: fetches a CSRF token first if it has none, and
    /// after `csrf.invalid` reads the session once and tries again.
    pub async fn send(&self, method: Method, path: &str, body: Option<Value>) -> Resp {
        let unsafe_method = method != Method::GET && method != Method::HEAD;
        if unsafe_method && self.csrf().is_none() {
            self.refresh().await;
        }
        let build = || {
            let mut r = self.request(method.clone(), path);
            if let Some(b) = &body {
                r = r.json(b);
            }
            r
        };
        let r = self.raw(build()).await;
        if unsafe_method && r.status == 403 && r.code() == "csrf.invalid" {
            self.refresh().await;
            return self.raw(build()).await;
        }
        r
    }

    pub async fn get(&self, path: &str) -> Resp {
        self.send(Method::GET, path, None).await
    }

    pub async fn post(&self, path: &str, body: Value) -> Resp {
        self.send(Method::POST, path, Some(body)).await
    }

    /// A POST without a body (as the website sends some actions).
    pub async fn post_empty(&self, path: &str) -> Resp {
        self.send(Method::POST, path, None).await
    }

    pub async fn put(&self, path: &str, body: Value) -> Resp {
        self.send(Method::PUT, path, Some(body)).await
    }

    pub async fn patch(&self, path: &str, body: Value) -> Resp {
        self.send(Method::PATCH, path, Some(body)).await
    }

    pub async fn delete(&self, path: &str) -> Resp {
        self.send(Method::DELETE, path, None).await
    }

    /// Signs in (no second factor); panics unless it works.
    pub async fn sign_in(&self, username: &str, password: &str) -> Resp {
        let r = self
            .post(
                "/api/v1/session",
                json!({"username": username, "password": password}),
            )
            .await;
        assert_eq!(r.status, 200, "{}", r.text);
        r
    }
}

/// A media processor that finds no tools: Apple's renditions are used,
/// what would be made here waits for the tools (the same on every
/// machine).
pub fn media_without_tools() -> icv_media::MediaProcessor {
    let none = icv_media::ToolPaths {
        vips: "/nonexistent/vips".into(),
        ffmpeg: "/nonexistent/ffmpeg".into(),
        ffprobe: "/nonexistent/ffprobe".into(),
        nice: None,
    };
    let config = icv_media::MediaConfig {
        tools: none.clone(),
        ..icv_media::MediaConfig::default()
    };
    icv_media::MediaProcessor::new(config, icv_media::Capabilities::detect(&none))
}

/// A self-signed certificate for `names`, valid from `days_from` to
/// `days_to` days from now, written as PEM files in `dir`.
pub fn certificate(
    dir: &std::path::Path,
    stem: &str,
    names: &[&str],
    days_to: i64,
) -> (String, String, String) {
    use rcgen::{CertificateParams, KeyPair};
    let mut params =
        CertificateParams::new(names.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>()).unwrap();
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs();
    let to_time = |secs: i64| {
        let ts = i64::try_from(now).unwrap() + secs;
        rcgen::date_time_ymd(1970, 1, 1) + Duration::from_secs(u64::try_from(ts).unwrap())
    };
    params.not_before = to_time(-86_400);
    params.not_after = to_time(days_to * 86_400);
    let key = KeyPair::generate().unwrap();
    let cert = params.self_signed(&key).unwrap();
    let cert_path = dir.join(format!("{stem}-cert.pem"));
    let key_path = dir.join(format!("{stem}-key.pem"));
    std::fs::write(&cert_path, cert.pem()).unwrap();
    std::fs::write(&key_path, key.serialize_pem()).unwrap();
    (
        cert_path.display().to_string(),
        key_path.display().to_string(),
        cert.pem(),
    )
}

/// How long a test waits for something that happens in the background
/// before calling it a failure: generous, because a loaded machine (the
/// whole workspace's tests at once, a small NAS) can be slow, and a wait
/// that succeeds ends as soon as it does.
pub const PATIENCE: Duration = Duration::from_secs(120);

/// Polls `f` until it is true or `timeout` passes.
pub async fn eventually<F, Fut>(timeout: Duration, mut f: F) -> bool
where
    F: FnMut() -> Fut,
    Fut: std::future::Future<Output = bool>,
{
    let end = tokio::time::Instant::now() + timeout;
    loop {
        if f().await {
            return true;
        }
        if tokio::time::Instant::now() > end {
            return false;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

/// The id of the user `c` is signed in as.
pub async fn my_id(c: &Client) -> String {
    c.get("/api/v1/me").await.body["id"]
        .as_str()
        .unwrap()
        .to_owned()
}

/// Starts signing in to Apple for `apple_id` and types the code from the
/// stand-in: a verified session's id.
pub async fn verified_session(
    fake: &icv_testkit::Fake,
    c: &Client,
    apple_id: &str,
    password: &str,
    extra: Value,
) -> String {
    let mut start = json!({"appleId": apple_id, "password": password});
    if let (Value::Object(b), Value::Object(e)) = (&mut start, extra) {
        b.extend(e);
    }
    let r = c.post("/api/v1/apple/sessions", start).await;
    assert_eq!(r.status, 201, "{}", r.text);
    let id = r.body["id"].as_str().unwrap().to_owned();
    if r.body["state"] == "code_sent" {
        let code = fake.device_code(apple_id).unwrap();
        let r = c
            .post(
                &format!("/api/v1/apple/sessions/{id}/verify"),
                json!({"code": code}),
            )
            .await;
        assert_eq!(r.body["state"], "verified", "{}", r.text);
    }
    id
}

/// Links `apple_id` (known to the stand-in with `password`) as `c`,
/// typing the code from the stand-in; `extra` adds to the new account's
/// request (`ownerId`, `viewerIds`, `firstRun`…). Returns the account's id.
pub async fn link_account(
    t: &TestServer,
    fake: &icv_testkit::Fake,
    c: &Client,
    apple_id: &str,
    password: &str,
    extra: Value,
) -> String {
    let mut start_extra = json!({});
    if let Some(k) = extra.get("keepPassword") {
        start_extra["keepPassword"] = k.clone();
    }
    let session = verified_session(fake, c, apple_id, password, start_extra).await;
    let folder = apple_id.split('@').next().unwrap().to_owned();
    let mut body = json!({
        "session": session,
        "name": format!("{folder}'s iCloud"),
        "ownerId": my_id(c).await,
        "accountFolder": t.photos().join(&folder).display().to_string(),
    });
    if let (Value::Object(b), Value::Object(e)) = (&mut body, extra) {
        for (k, v) in e {
            if k != "keepPassword" {
                b.insert(k, v);
            }
        }
    }
    let r = c.post("/api/v1/accounts", body).await;
    assert_eq!(r.status, 201, "{}", r.text);
    r.body["id"].as_str().unwrap().to_owned()
}

/// Starts a sync, waiting for one that runs to end first.
pub async fn sync_now(c: &Client, account: &str) {
    let end = tokio::time::Instant::now() + PATIENCE;
    while tokio::time::Instant::now() < end {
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

/// Waits until the account has `status` and no run in progress.
pub async fn settled(c: &Client, account: &str, status: &str) -> Value {
    let mut last = Value::Null;
    let end = tokio::time::Instant::now() + PATIENCE;
    while tokio::time::Instant::now() < end {
        let r = c.get(&format!("/api/v1/accounts/{account}")).await;
        last = r.body;
        if last["status"] == status && last["sync"].is_null() {
            return last;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("the account never settled as {status}: {last}");
}

/// An open event stream and what it delivered so far.
pub struct Events {
    body: std::pin::Pin<Box<dyn futures_util::Stream<Item = reqwest::Result<bytes::Bytes>> + Send>>,
    pub seen: String,
}

impl Events {
    pub async fn open(c: &Client, last_event_id: Option<&str>) -> Self {
        let mut req = c.request(Method::GET, "/api/v1/events");
        if let Some(id) = last_event_id {
            req = req.header("last-event-id", id);
        }
        let res = req.send().await.unwrap();
        assert_eq!(res.status(), 200);
        let mut e = Self {
            body: Box::pin(res.bytes_stream()),
            seen: String::new(),
        };
        assert!(e.until("event: ready", PATIENCE).await);
        e
    }

    /// Reads until `what` was seen (true) or the time is up (false).
    pub async fn until(&mut self, what: &str, within: Duration) -> bool {
        use futures_util::StreamExt;
        let deadline = tokio::time::Instant::now() + within;
        while !self.seen.contains(what) {
            match tokio::time::timeout_at(deadline, self.body.next()).await {
                Ok(Some(Ok(chunk))) => self.seen.push_str(&String::from_utf8_lossy(&chunk)),
                _ => return false,
            }
        }
        true
    }

    /// Reads until the stream sends a heartbeat it had not sent yet: it
    /// sends one only when it has nothing else to send, so everything
    /// published before has been delivered by then.
    pub async fn settle(&mut self) {
        use futures_util::StreamExt;
        let before = self.seen.matches(": ping").count();
        let deadline = tokio::time::Instant::now() + PATIENCE;
        while self.seen.matches(": ping").count() <= before {
            match tokio::time::timeout_at(deadline, self.body.next()).await {
                Ok(Some(Ok(chunk))) => self.seen.push_str(&String::from_utf8_lossy(&chunk)),
                _ => panic!("the stream never went quiet: {}", self.seen),
            }
        }
    }

    /// The ids of the events seen.
    pub fn ids(&self) -> Vec<String> {
        self.seen
            .lines()
            .filter_map(|l| l.strip_prefix("id: "))
            .map(str::to_owned)
            .collect()
    }
}
