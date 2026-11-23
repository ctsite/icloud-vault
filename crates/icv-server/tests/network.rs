//! The network settings' life cycle: checking a certificate, applying
//! settings without a restart, a failed apply keeping the old listeners,
//! certificates reloaded from disk, expiry warnings, the redirect to HTTPS,
//! cookies over HTTPS, and the ways back in (environment overrides,
//! changes made from the command line).

mod common;

use std::time::Duration;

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
        ("certificatePath".into(), "tls.key_mismatch".into())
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
    let port = free_port();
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

    // Turning HTTPS off closes it.
    let r = c
        .put(
            "/api/v1/settings/network",
            json!({"httpPort": 0, "httpsEnabled": false, "httpsPort": port}),
        )
        .await;
    assert_eq!(r.status, 200, "{}", r.text);
    assert!(r.body["effective"]["https"].is_null());
    let gone = eventually(Duration::from_secs(5), || async {
        reqwest::Client::builder()
            .tls_danger_accept_invalid_certs(true)
            .build()
            .unwrap()
            .get(format!("{https}/api/v1/health"))
            .send()
            .await
            .is_err()
    })
    .await;
    assert!(gone);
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
    let https_port = free_port();
    let r = root
        .put(
            "/api/v1/settings/network",
            https_settings(&cert, &wrong_key, https_port),
        )
        .await;
    assert_eq!((r.status, r.code()), (409, "network.apply_failed"));
    assert_eq!(field_error(&r).1, "tls.key_mismatch");
    assert!(std::net::TcpStream::connect(("127.0.0.1", https_port)).is_err());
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
    let new_port = free_port();
    let r = root
        .put("/api/v1/settings/network", json!({"httpPort": new_port}))
        .await;
    // The answer arrived over the listener that was replaced.
    assert_eq!(r.status, 200, "{}", r.text);
    assert_eq!(r.body["effective"]["http"]["port"], new_port);
    let moved = root.at(&format!("http://127.0.0.1:{new_port}"));
    assert_eq!(moved.get("/api/v1/me").await.status, 200);
    let old = t.base.trim_start_matches("http://").to_owned();
    let closed = eventually(Duration::from_secs(5), || {
        let old = old.clone();
        async move { std::net::TcpStream::connect(old).is_err() }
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
    let port = free_port();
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
    let renewed = eventually(Duration::from_secs(5), || async {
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
    let noticed = eventually(Duration::from_secs(5), || async {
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
            https_settings(&cert, &key, free_port()),
        )
        .await;
    assert_eq!(r.status, 200, "{}", r.text);
    let warned = eventually(Duration::from_secs(5), || async {
        admin.get("/api/v1/notifications").await.body["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|x| x["code"] == "tls.expiring" && x["args"]["days"].as_i64() <= Some(10))
    })
    .await;
    assert!(warned);
    // Once, not on every check.
    tokio::time::sleep(Duration::from_millis(600)).await;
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
        https_port: free_port(),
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
    let port = free_port();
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
    let ok = eventually(Duration::from_secs(5), || async {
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
