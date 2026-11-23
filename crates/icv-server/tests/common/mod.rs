//! A real server on an ephemeral port, and an HTTP client that keeps its
//! cookies and CSRF token like the website does. Every name here is made
//! up.

#![allow(dead_code)]

use std::sync::{Arc, Mutex};
use std::time::Duration;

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
    o
}

impl TestServer {
    pub async fn start() -> Self {
        Self::start_with(|_| {}).await
    }

    pub async fn start_with(f: impl FnOnce(&mut ServerOptions)) -> Self {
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
        let mut o = options(dir.path());
        f(&mut o);
        Self::run(dir, catalog, keys, o).await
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

    pub fn client(&self) -> Client {
        Client::new(&self.base)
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
    /// account routes come later).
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
                    backup_dir: &format!("/photos/{name}"),
                    layout_template: "{yyyy}/{mm}/{dd}/{filename}",
                    schedule: json!({}),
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

impl Drop for TestServer {
    fn drop(&mut self) {
        // Listeners end with the runtime; nothing to do.
    }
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
            "/api/v1/session" | "/api/v1/session/totp" | "/api/v1/setup/admin"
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

/// A port nothing listens on right now.
pub fn free_port() -> u16 {
    std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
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
