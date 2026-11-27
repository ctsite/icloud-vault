//! `serve` as the container runs it, and the rescue commands beside it:
//! the health check, the setup code, network changes applied live,
//! password reset and the super administrator from the host, SIGTERM.
//! Everything runs as separate processes on loopback ports.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::time::{Duration, Instant};

use serde_json::Value;

const BIN: &str = env!("CARGO_BIN_EXE_icloud-vault");

fn command(data: &Path, args: &[&str]) -> Command {
    let mut c = Command::new(BIN);
    c.args(args)
        .env("ICV_DATA_DIR", data)
        .env("ICV_BIND", "127.0.0.1")
        .env("ICV_MEDIA", "false")
        .env_remove("ICV_CONFIG")
        .env_remove("ICV_BACKUP_ROOTS")
        .env_remove("ICV_PHOTO_ROOTS")
        .env_remove("ICV_HTTP_PORT")
        .env_remove("ICV_HTTPS")
        .env_remove("ICV_SECRET_KEY")
        .env_remove("ICV_SECRET_KEY_FILE")
        .stdin(Stdio::null());
    c
}

fn run(data: &Path, args: &[&str]) -> Output {
    command(data, args).output().unwrap()
}

fn text(o: &Output) -> String {
    format!(
        "status {:?}\nstdout: {}\nstderr: {}",
        o.status.code(),
        String::from_utf8_lossy(&o.stdout),
        String::from_utf8_lossy(&o.stderr)
    )
}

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

/// A minimal HTTP/1.1 request; returns the status, headers and body.
fn http(
    port: u16,
    method: &str,
    path: &str,
    headers: &[(&str, &str)],
    body: Option<&str>,
) -> (u16, String, String) {
    let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(60))).unwrap();
    let mut req =
        format!("{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n");
    for (k, v) in headers {
        req.push_str(&format!("{k}: {v}\r\n"));
    }
    if let Some(b) = body {
        req.push_str(&format!(
            "Content-Type: application/json\r\nContent-Length: {}\r\n",
            b.len()
        ));
    }
    req.push_str("\r\n");
    if let Some(b) = body {
        req.push_str(b);
    }
    s.write_all(req.as_bytes()).unwrap();
    let mut out = String::new();
    s.read_to_string(&mut out).unwrap();
    let (head, body) = out.split_once("\r\n\r\n").unwrap_or((&out, ""));
    let status = head
        .split_whitespace()
        .nth(1)
        .unwrap_or("0")
        .parse()
        .unwrap_or(0);
    (status, head.to_owned(), body.to_owned())
}

fn wait_for(what: &str, timeout: Duration, mut f: impl FnMut() -> bool) {
    let end = Instant::now() + timeout;
    while Instant::now() < end {
        if f() {
            return;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    panic!("timed out waiting for {what}");
}

/// A pre-session: its cookie (`name=value`) and CSRF token.
fn pre_session(port: u16) -> (String, String) {
    let (status, head, body) = http(port, "GET", "/api/v1/session", &[], None);
    assert_eq!(status, 200, "{body}");
    let cookie = head
        .lines()
        .filter_map(|l| l.strip_prefix("set-cookie: "))
        .find(|c| c.starts_with("icv_anon="))
        .unwrap()
        .split(';')
        .next()
        .unwrap()
        .to_owned();
    let v: Value = serde_json::from_str(&body).unwrap();
    (cookie, v["csrfToken"].as_str().unwrap().to_owned())
}

struct Server {
    child: Child,
    log: PathBuf,
}

impl Server {
    fn log(&self) -> String {
        std::fs::read_to_string(&self.log).unwrap_or_default()
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn serve(data: &Path) -> Server {
    let log = data.with_extension("log");
    let file = std::fs::File::create(&log).unwrap();
    let child = command(data, &["serve"])
        .env("ICV_LOG", "info")
        .stdout(Stdio::null())
        .stderr(file)
        .spawn()
        .unwrap();
    Server { child, log }
}

#[test]
fn serve_and_the_rescue_commands() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path().join("data");
    // Before the first start: a port of our choosing, set from the host.
    let p1 = spare_port();
    let out = run(&data, &["network", "set", "--http-port", &p1.to_string()]);
    assert_eq!(out.status.code(), Some(0), "{}", text(&out));
    // Nothing runs yet: the health check falls back to the folders, but
    // the container's (server only) says unhealthy.
    assert_eq!(run(&data, &["healthcheck"]).status.code(), Some(0));
    assert_eq!(
        run(&data, &["healthcheck", "--server"]).status.code(),
        Some(1)
    );

    let mut server = serve(&data);
    wait_for("the server", Duration::from_secs(180), || {
        run(&data, &["healthcheck", "--server"]).status.code() == Some(0)
            && data.join("server.json").exists()
    });
    assert_eq!(http(p1, "GET", "/api/v1/health", &[], None).0, 200);
    // A second server on the same data folder is refused (the lock).
    let out = run(&data, &["serve"]);
    assert_eq!(out.status.code(), Some(6), "{}", text(&out));

    // The setup code: in the log, in a private file, from the command.
    let out = run(&data, &["setup-code"]);
    assert_eq!(out.status.code(), Some(0), "{}", text(&out));
    let code = String::from_utf8_lossy(&out.stdout).trim().to_owned();
    assert_eq!(code.len(), 14);
    wait_for(
        "the setup code in the log",
        Duration::from_secs(180),
        || {
            server
                .log()
                .contains(&format!("first-run setup code: {code}"))
        },
    );
    let out = run(&data, &["--json", "setup-code"]);
    let v: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(v["code"], code.as_str());
    assert_eq!(run(&data, &["super-admin", "show"]).status.code(), Some(1));

    // The master key was made, private.
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(data.join("secret.key"))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o600);
    }

    // Moving the port from the host: the running server follows.
    let p2 = spare_port();
    let out = run(&data, &["network", "set", "--http-port", &p2.to_string()]);
    assert_eq!(out.status.code(), Some(0), "{}", text(&out));
    wait_for("the new port", Duration::from_secs(180), || {
        TcpStream::connect(("127.0.0.1", p2)).is_ok()
    });
    assert_eq!(http(p2, "GET", "/api/v1/health", &[], None).0, 200);
    wait_for("server.json", Duration::from_secs(180), || {
        std::fs::read_to_string(data.join("server.json")).is_ok_and(|t| t.contains(&p2.to_string()))
    });
    assert_eq!(run(&data, &["healthcheck"]).status.code(), Some(0));
    let out = run(&data, &["--json", "network", "show"]);
    let v: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(v["saved"]["httpPort"], p2);
    assert_eq!(v["running"]["http_port"], p2);

    // First-run setup over HTTP, as a browser does it: the pre-session
    // and its CSRF token, the code, then the administrator.
    let (anon, csrf) = pre_session(p2);
    let pre = [("Cookie", anon.as_str()), ("X-CSRF-Token", csrf.as_str())];
    let body = format!(r#"{{"code":"{code}"}}"#);
    let (status, _, b) = http(p2, "POST", "/api/v1/setup/code", &pre, Some(&body));
    assert_eq!(status, 200, "{b}");
    let body =
        r#"{"username":"root","displayName":"Root","password":"correct horse battery staple"}"#;
    let (status, head, text_body) = http(p2, "POST", "/api/v1/setup/admin", &pre, Some(body));
    assert_eq!(status, 201, "{head}\n{text_body}");
    let cookie = head
        .lines()
        .filter_map(|l| l.strip_prefix("set-cookie: "))
        .find(|c| c.starts_with("icv_session="))
        .unwrap()
        .split(';')
        .next()
        .unwrap()
        .to_owned();
    assert_eq!(
        http(p2, "GET", "/api/v1/me", &[("Cookie", &cookie)], None).0,
        200
    );
    assert!(!data.join("setup-code").exists());
    assert_eq!(run(&data, &["setup-code"]).status.code(), Some(1));
    let out = run(&data, &["super-admin", "show"]);
    assert!(String::from_utf8_lossy(&out.stdout).starts_with("root"));

    // A forgotten password, reset from the host: signed out everywhere.
    // Passkeys are not removed with it: the command says so, and root is
    // notified.
    let catalog = icv_catalog::Catalog::open(data.join("icloud-vault.db")).unwrap();
    let root_user = catalog
        .reader()
        .unwrap()
        .user_credentials("root")
        .unwrap()
        .unwrap()
        .id;
    catalog
        .writer()
        .unwrap()
        .ensure_webauthn_user_handle(root_user, &[7; 32])
        .unwrap();
    catalog
        .writer()
        .unwrap()
        .add_passkey(
            &icv_catalog::Actor::system(),
            root_user,
            &icv_catalog::NewPasskey {
                credential_id: b"a credential id for the test",
                public_key: b"not a real key",
                alg: -7,
                sign_count: 0,
                transports: &[],
                backup_eligible: false,
                backed_up: false,
                aaguid: None,
                rp_id: "localhost",
                name: "Test key",
            },
            20,
            0,
        )
        .unwrap()
        .unwrap();
    let out = run(&data, &["user", "reset-password", "root"]);
    assert_eq!(out.status.code(), Some(0), "{}", text(&out));
    assert!(
        text(&out).contains("root still has 1 passkey(s)")
            && text(&out).contains("icloud-vault user remove-passkeys root"),
        "{}",
        text(&out)
    );
    let notes = catalog
        .reader()
        .unwrap()
        .notifications(root_user, false, None, 10)
        .unwrap();
    assert_eq!(notes[0].kind, "security.password_reset");
    assert_eq!(notes[0].payload["args"]["count"], 1);
    let password = String::from_utf8_lossy(&out.stdout).trim().to_owned();
    assert_eq!(password.len(), 19);
    assert_eq!(
        http(p2, "GET", "/api/v1/me", &[("Cookie", &cookie)], None).0,
        401
    );
    let body = format!(r#"{{"username":"root","password":"{password}"}}"#);
    let (anon, csrf) = pre_session(p2);
    let pre = [("Cookie", anon.as_str()), ("X-CSRF-Token", csrf.as_str())];
    let (status, _, b) = http(p2, "POST", "/api/v1/session", &pre, Some(&body));
    assert_eq!(status, 200, "{b}");
    assert!(b.contains("auth.password_change_required"));
    let out = run(&data, &["user", "list"]);
    assert!(String::from_utf8_lossy(&out.stdout).contains("super_admin"));
    // Lost passkeys, removed from the host (the super administrator's too).
    let out = run(&data, &["user", "remove-passkeys", "root"]);
    assert_eq!(out.status.code(), Some(0), "{}", text(&out));
    assert!(
        text(&out).contains("removed 1 passkey(s) of root"),
        "{}",
        text(&out)
    );
    assert_ne!(
        run(&data, &["user", "remove-passkeys", "nobody"])
            .status
            .code(),
        Some(0)
    );

    // Back to the defaults from the host: also applied live.
    let out = run(&data, &["network", "reset"]);
    assert_eq!(out.status.code(), Some(0), "{}", text(&out));

    // The API description for the website's build.
    let out = run(&data, &["openapi"]);
    let doc: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert!(doc["paths"]["/api/v1/session"].is_object());

    // SIGTERM: stops cleanly, removes server.json.
    let status = Command::new("sh")
        .args(["-c", &format!("kill -TERM {}", server.child.id())])
        .status()
        .unwrap();
    assert!(status.success());
    let end = Instant::now() + Duration::from_secs(30);
    let exit = loop {
        if let Some(s) = server.child.try_wait().unwrap() {
            break s;
        }
        assert!(Instant::now() < end, "serve did not stop on SIGTERM");
        std::thread::sleep(Duration::from_millis(100));
    };
    assert_eq!(exit.code(), Some(0), "{}", server.log());
    assert!(!data.join("server.json").exists());
    let log = server.log();
    // The log names no password or cookie.
    assert!(!log.contains("correct horse battery staple"));
    assert!(!log.contains(&password));
    assert!(!log.contains(cookie.split('=').nth(1).unwrap()));
    let _ = BufReader::new(log.as_bytes()).lines();
}
