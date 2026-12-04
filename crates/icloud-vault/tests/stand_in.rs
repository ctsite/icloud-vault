//! `serve` (a debug build) against the stand-ins for Apple and iCloud, as
//! the website's full-stack tests run it (see `docs/testing-stand-in.md`):
//! first-run setup, linking an Apple ID with the code its devices show,
//! the first sync of the synthetic library, and the album site's lists and
//! thumbnails, all over HTTP between separate processes.

use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use icv_testkit::library;
use icv_testkit::{AppleAccount, Fake};
use serde_json::{Value, json};

const BIN: &str = env!("CARGO_BIN_EXE_icloud-vault");
const APPLE_ID: &str = "ann@example.invalid";
const APPLE_PASSWORD: &str = "stand-in password";

/// A port for a server started as another process. It is chosen outside
/// the range the system hands out for port 0 (Linux 32768-60999, macOS
/// 49152-65535), so no listener or connection of another test can take it
/// between choosing and binding; distinct within this run, and free now.
fn spare_port() -> u16 {
    static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let start = std::process::id().wrapping_mul(7919) % 9000;
    loop {
        let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let port = u16::try_from(20_000 + (start + n * 37) % 9000).unwrap();
        if std::net::TcpListener::bind(("127.0.0.1", port)).is_ok() {
            return port;
        }
    }
}

struct Http {
    port: u16,
    cookie: String,
    csrf: String,
}

impl Http {
    /// A request; returns the status, the head and the body as bytes.
    fn send(&self, method: &str, path: &str, body: Option<&Value>) -> (u16, String, Vec<u8>) {
        let mut s = TcpStream::connect(("127.0.0.1", self.port)).unwrap();
        s.set_read_timeout(Some(Duration::from_secs(60))).unwrap();
        let mut req = format!(
            "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nConnection: close\r\n",
            self.port
        );
        if !self.cookie.is_empty() {
            req.push_str(&format!("Cookie: {}\r\n", self.cookie));
        }
        if method != "GET" {
            req.push_str(&format!("X-CSRF-Token: {}\r\n", self.csrf));
        }
        let text = body.map(Value::to_string);
        if let Some(b) = &text {
            req.push_str(&format!(
                "Content-Type: application/json\r\nContent-Length: {}\r\n",
                b.len()
            ));
        }
        req.push_str("\r\n");
        if let Some(b) = &text {
            req.push_str(b);
        }
        s.write_all(req.as_bytes()).unwrap();
        let mut out = Vec::new();
        s.read_to_end(&mut out).unwrap();
        let split = out
            .windows(4)
            .position(|w| w == b"\r\n\r\n")
            .unwrap_or(out.len());
        let head = String::from_utf8_lossy(&out[..split]).into_owned();
        let body = out.get(split + 4..).unwrap_or(&[]).to_vec();
        let status = head
            .split_whitespace()
            .nth(1)
            .unwrap_or("0")
            .parse()
            .unwrap_or(0);
        (status, head, body)
    }

    fn json(&self, method: &str, path: &str, body: Option<Value>) -> (u16, Value) {
        let (s, head, b) = self.send(method, path, body.as_ref());
        // Chunked answers: the JSON is between the chunk sizes.
        let text = String::from_utf8_lossy(&b).into_owned();
        let text = if head.to_lowercase().contains("transfer-encoding: chunked") {
            dechunk(&text)
        } else {
            text
        };
        (s, serde_json::from_str(&text).unwrap_or(Value::Null))
    }

    /// Takes the cookie a response sets.
    fn take_cookie(&mut self, head: &str, name: &str) {
        if let Some(c) = head
            .lines()
            .filter_map(|l| l.strip_prefix("set-cookie: "))
            .find(|c| c.starts_with(&format!("{name}=")))
        {
            self.cookie = c.split(';').next().unwrap().to_owned();
        }
    }
}

fn dechunk(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some((size, after)) = rest.split_once("\r\n") {
        let n = usize::from_str_radix(size.trim(), 16).unwrap_or(0);
        if n == 0 {
            break;
        }
        out.push_str(&after[..n]);
        rest = &after[n..];
        rest = rest.strip_prefix("\r\n").unwrap_or(rest);
    }
    out
}

fn wait_for(what: &str, timeout: Duration, mut f: impl FnMut() -> bool) {
    let end = Instant::now() + timeout;
    while Instant::now() < end {
        if f() {
            return;
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    panic!("timed out waiting for {what}");
}

struct Server(Child);

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn command(data: &Path, photos: &Path, fake: &Fake) -> Command {
    let mut c = Command::new(BIN);
    c.env("ICV_DATA_DIR", data)
        .env("ICV_CACHE_DIR", data.join("cache"))
        .env("ICV_BACKUP_ROOTS", photos)
        .env_remove("ICV_PHOTO_ROOTS")
        .env("ICV_BIND", "127.0.0.1")
        .env("ICV_TEST_ICLOUD_BASE", fake.base())
        .env_remove("ICV_CONFIG")
        .env_remove("ICV_HTTP_PORT")
        .env_remove("ICV_HTTPS")
        .env_remove("ICV_MEDIA")
        .stdin(Stdio::null());
    c
}

#[test]
fn serve_links_syncs_and_shows_the_synthetic_library() {
    let fake = Fake::start();
    let synthetic = library::populate(&fake, 0, 20);
    fake.apple(|i| {
        i.strict = true;
        i.fixed_code = Some("123456".into());
    });
    fake.add_apple_account(AppleAccount::new(APPLE_ID, APPLE_PASSWORD));
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path().join("data");
    let photos = dir.path().join("photos");
    std::fs::create_dir_all(&photos).unwrap();
    let port = spare_port();
    let out = command(&data, &photos, &fake)
        .args(["network", "set", "--http-port", &port.to_string()])
        .output()
        .unwrap();
    assert!(out.status.success());
    let log = std::fs::File::create(dir.path().join("serve.log")).unwrap();
    let _server = Server(
        command(&data, &photos, &fake)
            .arg("serve")
            .env("ICV_LOG", "info")
            .stdout(Stdio::null())
            .stderr(log)
            .spawn()
            .unwrap(),
    );
    wait_for("the server", Duration::from_secs(180), || {
        TcpStream::connect(("127.0.0.1", port)).is_ok()
    });
    let code = String::from_utf8_lossy(
        &command(&data, &photos, &fake)
            .arg("setup-code")
            .output()
            .unwrap()
            .stdout,
    )
    .trim()
    .to_owned();
    // First-run setup, as a browser does it.
    let mut c = Http {
        port,
        cookie: String::new(),
        csrf: String::new(),
    };
    let (_, head, body) = c.send("GET", "/api/v1/session", None);
    c.take_cookie(&head, "icv_anon");
    c.csrf = serde_json::from_slice::<Value>(&body).unwrap()["csrfToken"]
        .as_str()
        .unwrap()
        .to_owned();
    let (s, _) = c.json("POST", "/api/v1/setup/code", Some(json!({"code": code})));
    assert_eq!(s, 200);
    let (s, head, body) = c.send(
        "POST",
        "/api/v1/setup/admin",
        Some(&json!({"username": "root", "displayName": "Root",
                     "password": "correct horse battery staple"})),
    );
    assert_eq!(s, 201, "{}", String::from_utf8_lossy(&body));
    c.take_cookie(&head, "icv_session");
    c.csrf = serde_json::from_slice::<Value>(&body).unwrap()["csrfToken"]
        .as_str()
        .unwrap()
        .to_owned();
    // Linking the Apple ID with the code the stand-in's devices show.
    let (s, flow) = c.json(
        "POST",
        "/api/v1/apple/sessions",
        Some(json!({"appleId": APPLE_ID, "password": APPLE_PASSWORD})),
    );
    assert_eq!(s, 201, "{flow}");
    assert_eq!(flow["state"], "code_sent");
    let id = flow["id"].as_str().unwrap();
    let (s, v) = c.json(
        "POST",
        &format!("/api/v1/apple/sessions/{id}/verify"),
        Some(json!({"code": "123456"})),
    );
    assert_eq!((s, v["state"].as_str()), (200, Some("verified")), "{v}");
    let (_, me) = c.json("GET", "/api/v1/me", None);
    let (s, account) = c.json(
        "POST",
        "/api/v1/accounts",
        Some(
            json!({"session": id, "name": "Ann's iCloud", "ownerId": me["id"],
                    "accountFolder": photos.join("ann").display().to_string()}),
        ),
    );
    assert_eq!(s, 201, "{account}");
    let account = account["id"].as_str().unwrap().to_owned();
    // The first sync runs by itself.
    wait_for("the first sync", Duration::from_secs(120), || {
        let (_, a) = c.json("GET", &format!("/api/v1/accounts/{account}"), None);
        a["status"] == "ok" && a["sync"].is_null()
    });
    let visible = synthetic.items.iter().filter(|i| !i.hidden).count();
    let (s, page) = c.json("GET", "/api/v1/library/assets?limit=100", None);
    assert_eq!(s, 200, "{page}");
    let items = page["items"].as_array().unwrap();
    assert_eq!(items.len(), visible);
    // Thumbnails (Apple's) and the JPEG originals as previews are there
    // without any media tools.
    let thumb = items[0]["thumb"]["url"].as_str().unwrap();
    let (s, head, body) = c.send("GET", &format!("{thumb}?w=240"), None);
    assert_eq!(s, 200, "{head}");
    assert!(head.to_lowercase().contains("content-type: image/jpeg"));
    assert_eq!(&body[..2], b"\xFF\xD8");
    let (_, albums) = c.json("GET", "/api/v1/albums", None);
    assert_eq!(albums["albums"].as_array().unwrap().len(), 3);
}
