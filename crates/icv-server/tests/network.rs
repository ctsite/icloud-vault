//! The network settings' life cycle: checking a certificate, applying
//! settings without a restart, a failed apply keeping the old listeners,
//! certificates reloaded from disk, expiry warnings, the redirect to HTTPS,
//! cookies over HTTPS, and the ways back in (environment overrides,
//! changes made from the command line).

mod common;

use common::*;
use icv_catalog::Actor;
use icv_server::NetworkSettings;
use serde_json::{Value, json};

fn https_settings(cert: &str, key: &str, port: u16) -> Value {
    json!({
        "httpPort": 0,
        "httpsEnabled": true,
        "httpsPort": port,
        "certificatePath": cert,
        "privateKeyPath": key,
        "redirectHttpToHttps": false,
        "trustedProxies": [],
    })
}

/// The session cookie's `Set-Cookie` in a response.
fn session_set_cookie(r: &Resp) -> String {
    r.headers
        .get_all("set-cookie")
        .iter()
        .map(|v| v.to_str().unwrap().to_owned())
        .find(|c| c.contains("icv_session="))
        .unwrap()
}

/// The only field error of a problem: its field and code.
fn field_error(r: &Resp) -> (String, String) {
    let f = r.body["fields"].as_object().unwrap();
    let (k, v) = f.iter().next().unwrap();
    (k.clone(), v["code"].as_str().unwrap().to_owned())
}

#[tokio::test]
async fn certificates_are_checked_precisely() {
    let t = TestServer::start().await;
    let root = t.setup().await;
    let dir = t.dir.path();
    let (cert, key, _) = certificate(dir, "a", &["nas.example.test", "192.0.2.10"], 90);
    let (_, other_key, _) = certificate(dir, "b", &["other.example.test"], 90);
    let (old_cert, old_key, _) = certificate(dir, "old", &["old.example.test"], -1);
    let check = |c: String, k: String| {
        let root = root.clone();
        async move {
            root.post(
                "/api/v1/settings/network/validate",
                json!({"certificatePath": c, "privateKeyPath": k}),
            )
            .await
        }
    };
    let r = check(cert.clone(), key.clone()).await;
    assert_eq!(r.status, 200, "{}", r.text);
    assert_eq!(r.body["names"], json!(["nas.example.test", "192.0.2.10"]));
    assert_eq!(r.body["keyMatches"], true);
    assert_eq!(r.body["selfSigned"], true);
    assert!((88..=90).contains(&r.body["daysLeft"].as_i64().unwrap()));
    assert_eq!(r.body["fingerprintSha256"].as_str().unwrap().len(), 64);

    let r = check(cert.clone(), other_key).await;
    assert_eq!((r.status, r.code()), (422, "tls.certificate_invalid"));
    assert_eq!(
        field_error(&r),
        ("privateKeyPath".into(), "tls.key_mismatch".into())
    );
    let missing = format!("{}/missing.pem", dir.display());
    let r = check(missing.clone(), key.clone()).await;
    assert_eq!(field_error(&r).1, "tls.certificate_unreadable");
    assert_eq!(
        r.body["fields"]["certificatePath"]["message"],
        "The file {path} does not exist."
    );
    assert_eq!(r.body["fields"]["certificatePath"]["args"]["path"], missing);
    let r = check("relative/cert.pem".into(), key.clone()).await;
    assert_eq!(field_error(&r).1, "tls.path_not_absolute");
    let r = check(old_cert, old_key).await;
    assert_eq!(field_error(&r).1, "tls.certificate_expired");
    assert!(r.body["fields"]["certificatePath"]["args"]["date"].is_string());
    // A key file that is a certificate, and a file of noise.
    let r = check(cert.clone(), cert.clone()).await;
    assert_eq!(
        field_error(&r),
        ("privateKeyPath".into(), "tls.key_missing".into())
    );
    let noise = dir.join("noise.pem");
    std::fs::write(&noise, "not a certificate at all").unwrap();
    let r = check(noise.display().to_string(), key.clone()).await;
    assert_eq!(field_error(&r).1, "tls.certificate_missing");
    // The key's content never comes back in an answer.
    let key_text = std::fs::read_to_string(&key).unwrap();
    let body_line = key_text.lines().nth(1).unwrap();
    let r = check(key.clone(), key.clone()).await;
    assert!(!r.text.contains(body_line));
    // An unreadable key (not testable as root, who reads everything).
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let locked = dir.join("locked-key.pem");
        std::fs::copy(&key, &locked).unwrap();
        std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o000)).unwrap();
        if std::fs::read(&locked).is_err() {
            let r = check(cert.clone(), locked.display().to_string()).await;
            assert_eq!(
                field_error(&r),
                ("privateKeyPath".into(), "tls.key_unreadable".into())
            );
            assert_eq!(
                r.body["fields"]["privateKeyPath"]["message"],
                "The service may not read {path}. Check the file's owner and permissions."
            );
        }
    }
    // Only administrators may look at files.
    let (ann, _) = t.user(&root, "ann", "user").await;
    let r = ann
        .post(
            "/api/v1/settings/network/validate",
            json!({"certificatePath": cert, "privateKeyPath": key}),
        )
        .await;
    assert_eq!(r.status, 403);
}

#[tokio::test]
async fn https_starts_without_a_restart_and_cookies_become_secure() {
    let t = TestServer::start().await;
    let root = t.setup().await;
    let (cert, key, _) = certificate(t.dir.path(), "a", &["localhost", "127.0.0.1"], 90);
    let port = t.reserve_port();
    let r = root
        .put(
            "/api/v1/settings/network",
            https_settings(&cert, &key, port),
        )
        .await;
    assert_eq!(r.status, 200, "{}", r.text);
    assert_eq!(r.body["effective"]["https"]["port"], port);
    assert_eq!(r.body["effective"]["certificate"]["names"][0], "localhost");
    assert!(
        r.body["urls"][0]
            .as_str()
            .unwrap()
            .starts_with("https://127.0.0.1:")
    );
    // Still served over HTTP; now over HTTPS too.
    assert_eq!(root.get("/api/v1/health").await.status, 200);
    let https = format!("https://127.0.0.1:{port}");
    let c = Client::new(&https);
    assert_eq!(c.get("/api/v1/health").await.status, 200);
    let pre = c.refresh().await;
    assert!(
        pre.header("set-cookie")
            .unwrap()
            .starts_with("__Host-icv_anon=")
    );
    let r = c.sign_in("root", ROOT_PASSWORD).await;
    let cookie = session_set_cookie(&r);
    assert!(cookie.starts_with("__Host-icv_session="), "{cookie}");
    assert!(cookie.contains("; Secure") && cookie.contains("HttpOnly"));
    assert_eq!(c.get("/api/v1/me").await.status, 200);
    // The plain HTTP cookie has another name and no Secure flag.
    let p = t.client();
    let cookie = session_set_cookie(&p.sign_in("root", ROOT_PASSWORD).await);
    assert!(cookie.starts_with("icv_session=") && !cookie.contains("Secure"));
    // Saved and audited.
    let saved: NetworkSettings = t
        .catalog
        .reader()
        .unwrap()
        .setting("network")
        .unwrap()
        .unwrap();
    assert!(saved.https_enabled);
    let r = root.get("/api/v1/audit?action=network.apply").await;
    assert_eq!(r.body["items"].as_array().unwrap().len(), 1);

    // Redirecting plain HTTP, except the health check.
    let mut s = https_settings(&cert, &key, port);
    s["redirectHttpToHttps"] = json!(true);
    let r = root.put("/api/v1/settings/network", s).await;
    assert_eq!(r.status, 200, "{}", r.text);
    let r = p.get("/photos/2024?x=1").await;
    assert_eq!(r.status, 308);
    let loc = r.header("location").unwrap();
    assert_eq!(loc, format!("https://127.0.0.1:{port}/photos/2024?x=1"));
    assert_eq!(p.get("/api/v1/health").await.status, 200);

    // Turning HTTPS off closes it. (Its socket closing is seen from the
    // server: once closed, the port is free for any other program, such as
    // another test's server, so a connection to it proves nothing.)
    assert_eq!(t.server().state().network().accepting(), 2);
    let r = c
        .put(
            "/api/v1/settings/network",
            json!({"httpPort": 0, "httpsEnabled": false, "httpsPort": port}),
        )
        .await;
    assert_eq!(r.status, 200, "{}", r.text);
    assert!(r.body["effective"]["https"].is_null());
    let gone = eventually(PATIENCE, || async {
        t.server().state().network().accepting() == 1
    })
    .await;
    assert!(gone, "the HTTPS listener is still open");
    assert_eq!(p.get("/api/v1/health").await.status, 200);
    assert_eq!(p.get("/").await.status, 200);
}

#[tokio::test]
async fn a_failed_apply_keeps_the_old_listeners_and_settings() {
    let t = TestServer::start().await;
    let root = t.setup().await;
    let before: Option<NetworkSettings> = t.catalog.reader().unwrap().setting("network").unwrap();
    // A port someone else holds.
    let taken = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = taken.local_addr().unwrap().port();
    let r = root
        .put("/api/v1/settings/network", json!({"httpPort": port}))
        .await;
    assert_eq!((r.status, r.code()), (409, "network.apply_failed"));
    assert_eq!(
        field_error(&r),
        ("httpPort".into(), "network.port_in_use".into())
    );
    assert_eq!(
        r.body["fields"]["httpPort"]["message"],
        "Port {port} is already in use. Choose another port or stop what uses it."
    );
    assert_eq!(r.body["fields"]["httpPort"]["args"]["port"], port);
    assert_eq!(root.get("/api/v1/health").await.status, 200);
    let after: Option<NetworkSettings> = t.catalog.reader().unwrap().setting("network").unwrap();
    assert_eq!(before, after);

    // A broken certificate: nothing changes either.
    let (cert, _, _) = certificate(t.dir.path(), "a", &["localhost"], 90);
    let (_, wrong_key, _) = certificate(t.dir.path(), "b", &["localhost"], 90);
    let https_port = t.reserve_port();
    let r = root
        .put(
            "/api/v1/settings/network",
            https_settings(&cert, &wrong_key, https_port),
        )
        .await;
    assert_eq!((r.status, r.code()), (409, "network.apply_failed"));
    assert_eq!(field_error(&r).1, "tls.key_mismatch");
    // The port was never taken into use, and only plain HTTP listens.
    assert!(t.server().state().options().handover.holds(https_port));
    assert_eq!(t.server().state().network().accepting(), 1);
    // Settings that make no sense are refused as such.
    let r = root
        .put(
            "/api/v1/settings/network",
            json!({"httpPort": 0, "redirectHttpToHttps": true}),
        )
        .await;
    assert_eq!(
        field_error(&r),
        (
            "redirectHttpToHttps".into(),
            "network.redirect_needs_https".into()
        )
    );
    let r = root
        .put(
            "/api/v1/settings/network",
            json!({"httpPort": 0, "trustedProxies": ["nonsense"]}),
        )
        .await;
    assert_eq!(field_error(&r).1, "network.proxy_invalid");
    assert_eq!(
        r.body["fields"]["trustedProxies"]["args"]["value"],
        "nonsense"
    );
    let r = root
        .put(
            "/api/v1/settings/network",
            json!({"httpPort": 0, "bogus": 1}),
        )
        .await;
    assert_eq!(r.status, 422);
    let r = root.get("/api/v1/audit?action=network.apply_failed").await;
    assert!(r.body["items"].as_array().unwrap().len() >= 4);
    drop(taken);
}

#[tokio::test]
async fn moving_the_http_port_answers_on_the_old_connection_first() {
    let t = TestServer::start().await;
    let root = t.setup().await;
    let new_port = t.reserve_port();
    let r = root
        .put("/api/v1/settings/network", json!({"httpPort": new_port}))
        .await;
    // The answer arrived over the listener that was replaced.
    assert_eq!(r.status, 200, "{}", r.text);
    assert_eq!(r.body["effective"]["http"]["port"], new_port);
    let moved = root.at(&format!("http://127.0.0.1:{new_port}"));
    assert_eq!(moved.get("/api/v1/me").await.status, 200);
    // The old listener closes. (Seen from the server: a closed port is
    // free for any other program, so a connection to it proves nothing.)
    let closed = eventually(PATIENCE, || async {
        t.server().state().network().accepting() == 1
    })
    .await;
    assert!(closed, "the old port still accepts connections");
    // The health check finds the new port in server.json.
    let info: Value =
        serde_json::from_str(&std::fs::read_to_string(t.dir.path().join("server.json")).unwrap())
            .unwrap();
    assert_eq!(info["http_port"], new_port);
}

#[tokio::test]
async fn changed_certificate_files_are_picked_up_and_bad_ones_are_not() {
    let t = TestServer::start().await;
    let root = t.setup().await;
    let dir = t.dir.path();
    let (cert, key, _) = certificate(dir, "live", &["localhost"], 90);
    let port = t.reserve_port();
    let r = root
        .put(
            "/api/v1/settings/network",
            https_settings(&cert, &key, port),
        )
        .await;
    assert_eq!(r.status, 200, "{}", r.text);
    let fingerprint = |r: &Resp| {
        r.body["effective"]["certificate"]["fingerprintSha256"]
            .as_str()
            .unwrap()
            .to_owned()
    };
    let first = fingerprint(&r);

    // A renewal writes new files in place (as an ACME client does).
    let (c2, k2, _) = certificate(dir, "renewed", &["localhost", "renewed.example.test"], 60);
    std::fs::copy(&c2, &cert).unwrap();
    std::fs::copy(&k2, &key).unwrap();
    let renewed = eventually(PATIENCE, || async {
        fingerprint(&root.get("/api/v1/settings/network").await) != first
    })
    .await;
    assert!(renewed);
    let r = root.get("/api/v1/settings/network").await;
    assert_eq!(
        r.body["effective"]["certificate"]["names"][1],
        "renewed.example.test"
    );
    let second = fingerprint(&r);
    // The listener serves it.
    let c = Client::new(&format!("https://127.0.0.1:{port}"));
    assert_eq!(c.get("/api/v1/health").await.status, 200);

    // A broken renewal: the previous certificate stays, and it says so.
    std::fs::write(&cert, "garbage").unwrap();
    let noticed = eventually(PATIENCE, || async {
        let r = root.get("/api/v1/settings/network").await;
        r.body["problems"]
            .as_array()
            .unwrap()
            .iter()
            .any(|p| p["code"] == "tls.reload_failed")
    })
    .await;
    assert!(noticed);
    let r = root.get("/api/v1/settings/network").await;
    assert_eq!(fingerprint(&r), second);
    let problem = r.body["problems"][0].clone();
    assert!(
        problem["message"]
            .as_str()
            .unwrap()
            .starts_with("The changed certificate files")
    );
    assert!(problem["args"].is_object());
    assert_eq!(c.get("/api/v1/health").await.status, 200);
    let n = root.get("/api/v1/notifications").await;
    assert!(
        n.body["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|x| x["code"] == "tls.reload_failed" && x["needsAction"] == true)
    );
}

#[tokio::test]
async fn administrators_hear_of_certificates_about_to_expire() {
    let t = TestServer::start().await;
    let root = t.setup().await;
    let (admin, _) = t.user(&root, "ada", "admin").await;
    let (ann, _) = t.user(&root, "ann", "user").await;
    let (cert, key, _) = certificate(t.dir.path(), "soon", &["localhost"], 10);
    let r = root
        .put(
            "/api/v1/settings/network",
            https_settings(&cert, &key, t.reserve_port()),
        )
        .await;
    assert_eq!(r.status, 200, "{}", r.text);
    let warned = eventually(PATIENCE, || async {
        admin.get("/api/v1/notifications").await.body["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|x| x["code"] == "tls.expiring" && x["args"]["days"].as_i64() <= Some(10))
    })
    .await;
    assert!(warned);
    // Once, not on every check: two more rounds of the watcher see the
    // same certificate.
    let net = t.server().state().network();
    let rounds = net.watch_rounds();
    assert!(eventually(PATIENCE, || async { net.watch_rounds() >= rounds + 2 }).await);
    let n = admin.get("/api/v1/notifications").await;
    let items = n.body["items"].as_array().unwrap();
    assert_eq!(
        items.iter().filter(|x| x["code"] == "tls.expiring").count(),
        1
    );
    assert!(n.body["unreadCount"].as_i64().unwrap() >= 1);
    assert!(n.body["needsActionCount"].as_i64().unwrap() >= 1);
    let item = items.iter().find(|x| x["code"] == "tls.expiring").unwrap();
    assert_eq!(
        item["link"],
        json!({"kind": "system", "section": "network"})
    );
    assert_eq!(item["args"]["domain"], "localhost");
    assert_eq!(item["title"], "HTTPS certificate expires in {days} days");
    assert!(item["body"].as_str().unwrap().contains("{expiresAt}"));
    assert!(item["args"]["expiresAt"].is_string());
    // The badges count it.
    let a = admin.get("/api/v1/attention").await;
    assert!(a.body["systemWarnings"].as_u64().unwrap() >= 1);
    // Users do not get it.
    let n = ann.get("/api/v1/notifications").await;
    assert_eq!(n.body["items"].as_array().unwrap().len(), 0);
    assert_eq!(ann.get("/api/v1/attention").await.body["systemWarnings"], 0);
    // Marking read.
    let id = item["id"].as_str().unwrap().to_owned();
    let r = admin
        .post_empty(&format!("/api/v1/notifications/{id}/read"))
        .await;
    assert_eq!(r.status, 204, "{}", r.text);
    let r = admin.post_empty("/api/v1/notifications/read-all").await;
    assert_eq!(r.status, 204, "{}", r.text);
    let n = admin.get("/api/v1/notifications").await;
    assert_eq!(
        (
            n.body["unreadCount"].as_u64(),
            n.body["needsActionCount"].as_u64()
        ),
        (Some(0), Some(0))
    );
}

#[tokio::test]
async fn the_environment_and_the_command_line_are_ways_back_in() {
    // Saved settings with HTTPS on a certificate that is gone; the
    // environment switches HTTPS off.
    let dir = tempfile::tempdir().unwrap();
    let catalog = icv_catalog::Catalog::open(dir.path().join("icloud-vault.db")).unwrap();
    let broken = NetworkSettings {
        http_port: 0,
        https_enabled: true,
        // Never opened: the certificate files do not exist.
        https_port: 9,
        certificate_path: Some("/nonexistent/cert.pem".into()),
        private_key_path: Some("/nonexistent/key.pem".into()),
        redirect_http_to_https: true,
        trusted_proxies: vec![],
    };
    catalog
        .writer()
        .unwrap()
        .set_setting(&Actor::system(), "network", &broken, 0)
        .unwrap();
    let mut o = options(dir.path());
    o.overrides.https_enabled = Some(false);
    let keys = std::sync::Arc::new(icv_server::KeyRing::generate());
    let t = TestServer::run(dir, catalog.clone(), keys.clone(), o).await;
    let root = t.setup().await;
    let r = root.get("/api/v1/settings/network").await;
    assert_eq!(r.body["overriddenByEnvironment"], json!(["httpsEnabled"]));
    assert!(r.body["effective"]["https"].is_null());
    assert_eq!(r.body["effective"]["redirectHttpToHttps"], false);
    assert_eq!(r.body["settings"]["httpsEnabled"], true);

    // Without the override, the broken HTTPS does not take the website
    // down: plain HTTP starts and the problem is shown.
    let dir2 = tempfile::tempdir().unwrap();
    let cat2 = icv_catalog::Catalog::open(dir2.path().join("icloud-vault.db")).unwrap();
    cat2.writer()
        .unwrap()
        .set_setting(&Actor::system(), "network", &broken, 0)
        .unwrap();
    let o2 = options(dir2.path());
    let t2 = TestServer::run(dir2, cat2.clone(), keys, o2).await;
    let root2 = t2.setup().await;
    let r = root2.get("/api/v1/settings/network").await;
    assert!(r.body["effective"]["https"].is_null());
    let has = |r: &Resp, code: &str| {
        r.body["problems"]
            .as_array()
            .unwrap()
            .iter()
            .any(|p| p["code"] == code)
    };
    assert!(has(&r, "network.startup_failed"));

    // A change written to the catalog from outside (as `icloud-vault
    // network reset` or `network set` do) is applied by the running server.
    let port = t2.reserve_port();
    cat2.writer()
        .unwrap()
        .set_setting(
            &Actor::system(),
            "network",
            &NetworkSettings {
                http_port: port,
                ..NetworkSettings::default()
            },
            0,
        )
        .unwrap();
    let moved = root2.at(&format!("http://127.0.0.1:{port}"));
    let ok = eventually(PATIENCE, || async {
        reqwest::get(format!("http://127.0.0.1:{port}/api/v1/health"))
            .await
            .is_ok_and(|r| r.status() == 200)
    })
    .await;
    assert!(ok);
    let r = moved.get("/api/v1/settings/network").await;
    assert_eq!(r.body["effective"]["http"]["port"], port);
    assert!(!has(&r, "network.startup_failed"));
}

#[tokio::test]
async fn trusted_proxies_tell_the_client_and_the_scheme() {
    let t = TestServer::start().await;
    let root = t.setup().await;
    let sign_in = |c: Client| async move {
        c.refresh().await;
        c.raw(
            c.request(reqwest::Method::POST, "/api/v1/session")
                .header("x-forwarded-for", "198.51.100.7")
                .header("x-forwarded-proto", "https")
                .json(&json!({"username": "root", "password": ROOT_PASSWORD})),
        )
        .await
    };
    // Not trusted: the forwarded headers are ignored.
    let r = sign_in(t.client()).await;
    assert!(session_set_cookie(&r).starts_with("icv_session="));
    let r = root
        .put(
            "/api/v1/settings/network",
            json!({"httpPort": 0, "trustedProxies": ["127.0.0.1"]}),
        )
        .await;
    assert_eq!(r.status, 200, "{}", r.text);
    // Trusted: the scheme is HTTPS, so the pre-session cookie it reads is
    // the HTTPS one; a fresh client gets one over the proxy first.
    let d = t.client();
    let pre = d
        .raw(
            d.request(reqwest::Method::GET, "/api/v1/session")
                .header("x-forwarded-proto", "https"),
        )
        .await;
    assert!(
        pre.header("set-cookie")
            .unwrap()
            .starts_with("__Host-icv_anon=")
    );
    let r = d
        .raw(
            d.request(reqwest::Method::POST, "/api/v1/session")
                .header("x-forwarded-for", "198.51.100.7")
                .header("x-forwarded-proto", "https")
                .header("cookie", format!("__Host-icv_anon={}", anon_token(&pre)))
                .json(&json!({"username": "root", "password": ROOT_PASSWORD})),
        )
        .await;
    assert_eq!(r.status, 200, "{}", r.text);
    assert!(session_set_cookie(&r).starts_with("__Host-icv_session="));
    let r = root.get("/api/v1/audit?action=auth.sign_in&limit=1").await;
    assert_eq!(r.body["items"][0]["ip"], "198.51.100.7");
}

/// The pre-session token in a response's `Set-Cookie`.
fn anon_token(r: &Resp) -> String {
    r.header("set-cookie")
        .unwrap()
        .split(';')
        .next()
        .unwrap()
        .split_once('=')
        .unwrap()
        .1
        .to_owned()
}

/// A version 1 certificate, as LibreSSL's `req -x509` writes one without
/// extensions (its key is not needed: the version is refused first).
const VERSION_1_CERT: &str = "-----BEGIN CERTIFICATE-----
MIICqDCCAZACCQDGzIOxqYI4ljANBgkqhkiG9w0BAQsFADAVMRMwEQYDVQQDDAp2
YXVsdC50ZXN0MCAXDTI2MTEyMzIwMDUzMFoYDzIxMjYxMDMwMjAwNTMwWjAVMRMw
EQYDVQQDDAp2YXVsdC50ZXN0MIIBIjANBgkqhkiG9w0BAQEFAAOCAQ8AMIIBCgKC
AQEA0d9cM0NiT5R1+fzJj/Uxw7xeP9ybojTUew4oF41aoZ8+yCbqoNGF8hiXEkti
7gp7zXA1brzv65HJSPYGCTBH98DDvZcn9uORwYsn+cLShLrff7w55tXMQhTM4VAd
8ldfDxWr2nT2qtuXdlCyk/Y1zfKpSkpwJL2n9CPeNYFBU/s+uoXSBC5xq94RdOMd
iHjNykUHu7crtgZoJppBk97pTPwooAc5Fe3j1MUglaOCBQqbi/9G/h/jEnok0xYq
POpIElzP/ZjrzkZQ0vXWTv2+Jf3nRoTQsoYQvni94H67z0gET4rUJsA4H965okES
3AlEoC4I2TMcY2cF9JvxC+DToQIDAQABMA0GCSqGSIb3DQEBCwUAA4IBAQCKhTz6
weir7Y9bZfWGI5fpeHQtLUzAqpgLxS/G59MTvACiVNj77121EE7Z0YLNnAd636IN
OTcaE/nuldq6sdbYS41Bd5utbI53fp4Zx/cWkEdsH00xRmr5HMcgBLTHOl1V37Ic
EfqCRYRVL7YiudP8mKUzXKMf9i/kt9g0KZWxYybgWc1khQ4KeN1CrxiWeP6S6aN7
G09LX5Q3dysZ2xqqWzOSV0f9l9QZqLk+D5iINMeu5TduuI8yzXEfSMVPPHL5at7O
C+CBEd3pexmbUHFTh77B/2VbTNX8r7zq/LFBykRkon4zdHfjlLRT2wKNc/Up/AhK
FGQAzEO6Hq1NmxoS
-----END CERTIFICATE-----
";

/// A version 3 certificate whose P-256 key spells out the curve instead of
/// naming it, as LibreSSL writes by default.
const EXPLICIT_CURVE_CERT: &str = "-----BEGIN CERTIFICATE-----
MIICLzCCAdagAwIBAgIJAMl3FBCUvaIxMAoGCCqGSM49BAMCMBUxEzARBgNVBAMM
CnZhdWx0LnRlc3QwIBcNMjYxMTIzMjAwNTM2WhgPMjEyNjEwMzAyMDA1MzZaMBUx
EzARBgNVBAMMCnZhdWx0LnRlc3QwggFLMIIBAwYHKoZIzj0CATCB9wIBATAsBgcq
hkjOPQEBAiEA/////wAAAAEAAAAAAAAAAAAAAAD///////////////8wWwQg////
/wAAAAEAAAAAAAAAAAAAAAD///////////////wEIFrGNdiqOpPns+u9VXaYhrxl
HQawzFOw9jvOPD4n0mBLAxUAxJ02CIbnBJNqZnjhE50mt4GffpAEQQRrF9Hy4SxC
R/i85uVjpEDydwN9gS3rM6D0oTlF2JjClk/jQuL+Gn+bjufrSnwPnhYrzjNXazFe
zsu2QGg3v1H1AiEA/////wAAAAD//////////7zm+q2nF56E87nKwvxjJVECAQED
QgAEpINwXgnsD4yL8XyuGaz5hufnVy8JuNTMretVp4/4+zSurh/IEz74T27HBoEA
saeEVVeH4UpG2d7mRr2OW35kh6MZMBcwFQYDVR0RBA4wDIIKdmF1bHQudGVzdDAK
BggqhkjOPQQDAgNHADBEAiB4fgyw3vT0VnX3UT+4HRHdLnFzG3PxPnlTy7QbUqnA
LwIgC6BfaYmETyybSMZbSKdJ9de0fZcjK2JeW5OCSUiv+Cw=
-----END CERTIFICATE-----
";

fn pem(label: &str, der: &[u8]) -> String {
    use base64::Engine as _;
    let b64 = base64::engine::general_purpose::STANDARD.encode(der);
    let mut out = format!("-----BEGIN {label}-----\n");
    for line in b64.as_bytes().chunks(64) {
        out.push_str(std::str::from_utf8(line).unwrap());
        out.push('\n');
    }
    out.push_str(&format!("-----END {label}-----\n"));
    out
}

/// A self-signed certificate for vault.test with a key of `alg`, the key
/// written as PKCS#8, or as SEC1 when `sec1` names the curve.
fn pair(
    dir: &std::path::Path,
    stem: &str,
    alg: &'static rcgen::SignatureAlgorithm,
    sec1: Option<&'static aws_lc_rs::signature::EcdsaSigningAlgorithm>,
) -> (String, String) {
    use aws_lc_rs::encoding::AsDer as _;
    let key = rcgen::KeyPair::generate_for(alg).unwrap();
    let params =
        rcgen::CertificateParams::new(vec!["vault.test".to_owned(), "127.0.0.1".to_owned()])
            .unwrap();
    let cert = params.self_signed(&key).unwrap();
    let key_pem = match sec1 {
        Some(curve) => {
            let k = aws_lc_rs::signature::EcdsaKeyPair::from_pkcs8(curve, &key.serialize_der())
                .unwrap();
            pem("EC PRIVATE KEY", k.private_key().as_der().unwrap().as_ref())
        }
        None => key.serialize_pem(),
    };
    let c = dir.join(format!("{stem}-cert.pem"));
    let k = dir.join(format!("{stem}-key.pem"));
    std::fs::write(&c, cert.pem()).unwrap();
    std::fs::write(&k, key_pem).unwrap();
    (c.display().to_string(), k.display().to_string())
}

#[tokio::test]
async fn elliptic_curve_and_ed25519_pairs_work_and_odd_certificates_are_named() {
    use aws_lc_rs::signature::{ECDSA_P256_SHA256_ASN1_SIGNING, ECDSA_P384_SHA384_ASN1_SIGNING};
    let t = TestServer::start().await;
    let root = t.setup().await;
    let dir = t.dir.path();
    let check = |c: String, k: String| {
        let root = root.clone();
        async move {
            root.post(
                "/api/v1/settings/network/validate",
                json!({"certificatePath": c, "privateKeyPath": k}),
            )
            .await
        }
    };
    let pairs = [
        ("p256", &rcgen::PKCS_ECDSA_P256_SHA256, None),
        (
            "p256-sec1",
            &rcgen::PKCS_ECDSA_P256_SHA256,
            Some(&ECDSA_P256_SHA256_ASN1_SIGNING),
        ),
        ("p384", &rcgen::PKCS_ECDSA_P384_SHA384, None),
        (
            "p384-sec1",
            &rcgen::PKCS_ECDSA_P384_SHA384,
            Some(&ECDSA_P384_SHA384_ASN1_SIGNING),
        ),
        ("ed25519", &rcgen::PKCS_ED25519, None),
    ];
    for (stem, alg, sec1) in pairs {
        let (c, k) = pair(dir, stem, alg, sec1);
        let r = check(c, k).await;
        assert_eq!(r.status, 200, "{stem}: {}", r.text);
        assert_eq!(r.body["keyMatches"], true, "{stem}");
        assert_eq!(
            r.body["names"],
            json!(["vault.test", "127.0.0.1"]),
            "{stem}"
        );
    }
    // Another pair's key: the key is marked.
    let (c1, _) = pair(dir, "one", &rcgen::PKCS_ECDSA_P256_SHA256, None);
    let (_, k2) = pair(dir, "two", &rcgen::PKCS_ECDSA_P256_SHA256, None);
    let r = check(c1, k2.clone()).await;
    assert_eq!((r.status, r.code()), (422, "tls.certificate_invalid"));
    assert_eq!(
        field_error(&r),
        ("privateKeyPath".into(), "tls.key_mismatch".into())
    );
    // A version 1 certificate: the certificate is marked, and why.
    let v1 = dir.join("v1-cert.pem");
    std::fs::write(&v1, VERSION_1_CERT).unwrap();
    let r = check(v1.display().to_string(), k2.clone()).await;
    assert_eq!(
        field_error(&r),
        ("certificatePath".into(), "tls.certificate_version".into()),
        "{}",
        r.text
    );
    assert_eq!(r.body["fields"]["certificatePath"]["args"]["version"], 1);
    // Explicit curve parameters: the certificate is marked, and why.
    let ex = dir.join("explicit-cert.pem");
    std::fs::write(&ex, EXPLICIT_CURVE_CERT).unwrap();
    let r = check(ex.display().to_string(), k2).await;
    assert_eq!(
        field_error(&r),
        (
            "certificatePath".into(),
            "tls.certificate_explicit_curve".into()
        ),
        "{}",
        r.text
    );
}

#[tokio::test]
async fn the_certificate_file_chooser_lists_the_allowed_folders_only() {
    let certs = tempfile::tempdir().unwrap();
    let certs_path = std::fs::canonicalize(certs.path()).unwrap();
    let c2 = certs_path.clone();
    let t = TestServer::start_with(move |o| o.certificate_dirs = vec![c2]).await;
    let root = t.setup().await;
    let (ann, _) = t.user(&root, "ann", "user").await;
    let data = std::fs::canonicalize(t.dir.path()).unwrap();
    std::fs::create_dir_all(data.join("tls")).unwrap();
    certificate(&data.join("tls"), "site", &["localhost"], 90);
    let r = root.get("/api/v1/settings/network/files").await;
    assert_eq!(r.status, 200, "{}", r.text);
    let roots: Vec<&str> = r.body["roots"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap())
        .collect();
    assert_eq!(
        roots,
        [data.display().to_string(), certs_path.display().to_string()]
    );
    assert!(r.body["path"].is_null());
    let tls = data.join("tls").display().to_string();
    let r = root
        .get(&format!(
            "/api/v1/settings/network/files?path={}",
            percent_encode(&tls)
        ))
        .await;
    assert_eq!(r.status, 200, "{}", r.text);
    let names: Vec<&str> = r.body["entries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["site-cert.pem", "site-key.pem"]);
    assert_eq!(r.body["parent"], data.display().to_string());
    let r = root.get("/api/v1/settings/network/files?path=%2Fetc").await;
    assert_eq!((r.status, r.code()), (403, "files.outside_allowed"));
    assert_eq!(
        r.body["message"],
        "Certificates must be under /data or a certificate folder mounted into the container."
    );
    assert_eq!(
        ann.get("/api/v1/settings/network/files").await.code(),
        "auth.forbidden"
    );
}

fn percent_encode(s: &str) -> String {
    s.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                (b as char).to_string()
            }
            _ => format!("%{b:02X}"),
        })
        .collect()
}
