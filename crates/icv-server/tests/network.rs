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
use serde_json::json;

fn https_settings(cert: &str, key: &str, port: u16) -> serde_json::Value {
    json!({
        "http_port": 0,
        "https_enabled": true,
        "https_port": port,
        "certificate_path": cert,
        "private_key_path": key,
        "redirect_http_to_https": false,
        "trusted_proxies": [],
    })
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
                json!({"certificate_path": c, "private_key_path": k}),
            )
            .await
        }
    };
    let r = check(cert.clone(), key.clone()).await;
    assert_eq!(r.status, 200, "{}", r.text);
    assert_eq!(r.body["names"], json!(["nas.example.test", "192.0.2.10"]));
    assert_eq!(r.body["key_matches"], true);
    assert_eq!(r.body["self_signed"], true);
    assert!((88..=90).contains(&r.body["days_left"].as_i64().unwrap()));
    assert_eq!(r.body["fingerprint_sha256"].as_str().unwrap().len(), 64);

    let reason = |r: &Resp| {
        r.body["fields"][0]["code"]
            .as_str()
            .unwrap_or("")
            .to_owned()
    };
    let r = check(cert.clone(), other_key).await;
    assert_eq!((r.status, r.code()), (422, "certificate_invalid"));
    assert_eq!(reason(&r), "key_mismatch");
    let r = check(format!("{}/missing.pem", dir.display()), key.clone()).await;
    assert_eq!(reason(&r), "certificate_unreadable");
    assert!(r.body["detail"].as_str().unwrap().contains("no such file"));
    let r = check("relative/cert.pem".into(), key.clone()).await;
    assert_eq!(reason(&r), "path_not_absolute");
    let r = check(old_cert, old_key).await;
    assert_eq!(reason(&r), "certificate_expired");
    // A key file that is a certificate, and a file of noise.
    let r = check(cert.clone(), cert.clone()).await;
    assert_eq!(reason(&r), "key_missing");
    let noise = dir.join("noise.pem");
    std::fs::write(&noise, "not a certificate at all").unwrap();
    let r = check(noise.display().to_string(), key.clone()).await;
    assert_eq!(reason(&r), "certificate_missing");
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
            assert_eq!(reason(&r), "key_unreadable");
            assert!(
                r.body["detail"]
                    .as_str()
                    .unwrap()
                    .contains("permission denied")
            );
        }
    }
    // Only administrators may look at files.
    let (ann, _) = t.user(&root, "ann", "user").await;
    let r = ann
        .post(
            "/api/v1/settings/network/validate",
            json!({"certificate_path": cert, "private_key_path": key}),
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
    let r = c.sign_in("root", ROOT_PASSWORD).await;
    let cookie = r.header("set-cookie").unwrap();
    assert!(cookie.starts_with("__Host-icv_session="), "{cookie}");
    assert!(cookie.contains("; Secure") && cookie.contains("HttpOnly"));
    assert_eq!(c.get("/api/v1/me").await.status, 200);
    // The plain HTTP cookie has another name and no Secure flag.
    let p = t.client();
    let cookie = p
        .sign_in("root", ROOT_PASSWORD)
        .await
        .header("set-cookie")
        .unwrap()
        .to_owned();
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
    s["redirect_http_to_https"] = json!(true);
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
            json!({"http_port": 0, "https_enabled": false, "https_port": port}),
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
        .put("/api/v1/settings/network", json!({"http_port": port}))
        .await;
    assert_eq!((r.status, r.code()), (409, "network_apply_failed"));
    assert_eq!(r.body["fields"][0]["code"], "port_in_use");
    assert_eq!(r.body["fields"][0]["field"], "http_port");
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
    assert_eq!((r.status, r.code()), (409, "network_apply_failed"));
    assert_eq!(r.body["fields"][0]["code"], "key_mismatch");
    assert!(std::net::TcpStream::connect(("127.0.0.1", https_port)).is_err());
    // Settings that make no sense are refused as such.
    let r = root
        .put(
            "/api/v1/settings/network",
            json!({"http_port": 0, "redirect_http_to_https": true}),
        )
        .await;
    assert_eq!(r.body["fields"][0]["code"], "invalid_settings");
    let r = root
        .put(
            "/api/v1/settings/network",
            json!({"http_port": 0, "bogus": 1}),
        )
        .await;
    assert_eq!(r.status, 422);
    let r = root.get("/api/v1/audit?action=network.apply_failed").await;
    assert!(r.body["items"].as_array().unwrap().len() >= 3);
    drop(taken);
}

#[tokio::test]
async fn moving_the_http_port_answers_on_the_old_connection_first() {
    let t = TestServer::start().await;
    let root = t.setup().await;
    let new_port = free_port();
    let r = root
        .put("/api/v1/settings/network", json!({"http_port": new_port}))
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
    let info: serde_json::Value =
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
    let first = r.body["effective"]["certificate"]["fingerprint_sha256"]
        .as_str()
        .unwrap()
        .to_owned();

    // A renewal writes new files in place (as an ACME client does).
    let (c2, k2, _) = certificate(dir, "renewed", &["localhost", "renewed.example.test"], 60);
    std::fs::copy(&c2, &cert).unwrap();
    std::fs::copy(&k2, &key).unwrap();
    let renewed = eventually(Duration::from_secs(5), || async {
        let r = root.get("/api/v1/settings/network").await;
        r.body["effective"]["certificate"]["fingerprint_sha256"].as_str() != Some(first.as_str())
    })
    .await;
    assert!(renewed);
    let r = root.get("/api/v1/settings/network").await;
    assert_eq!(
        r.body["effective"]["certificate"]["names"][1],
        "renewed.example.test"
    );
    let second = r.body["effective"]["certificate"]["fingerprint_sha256"]
        .as_str()
        .unwrap()
        .to_owned();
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
            .any(|p| p["code"] == "certificate_reload_failed")
    })
    .await;
    assert!(noticed);
    let r = root.get("/api/v1/settings/network").await;
    assert_eq!(
        r.body["effective"]["certificate"]["fingerprint_sha256"],
        second
    );
    assert_eq!(c.get("/api/v1/health").await.status, 200);
    let n = root.get("/api/v1/notifications").await;
    assert!(
        n.body["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|x| x["kind"] == "certificate.reload_failed")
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
            .any(|x| {
                x["kind"] == "certificate.expiring"
                    && x["payload"]["days_left"].as_i64() <= Some(10)
            })
    })
    .await;
    assert!(warned);
    // Once, not on every check.
    tokio::time::sleep(Duration::from_millis(600)).await;
    let n = admin.get("/api/v1/notifications").await;
    let count = n.body["items"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|x| x["kind"] == "certificate.expiring")
        .count();
    assert_eq!(count, 1);
    assert!(n.body["unread_count"].as_i64().unwrap() >= 1);
    // Users do not get it.
    let n = ann.get("/api/v1/notifications").await;
    assert_eq!(n.body["items"].as_array().unwrap().len(), 0);
    // Marking read.
    let r = admin.post("/api/v1/notifications/read", json!({})).await;
    assert!(r.body["count"].as_u64().unwrap() >= 1);
    assert_eq!(
        admin.get("/api/v1/notifications").await.body["unread_count"],
        0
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
    assert_eq!(
        r.body["overridden_by_environment"],
        json!(["https_enabled"])
    );
    assert!(r.body["effective"]["https"].is_null());
    assert_eq!(r.body["effective"]["redirect_http_to_https"], false);
    assert_eq!(r.body["settings"]["https_enabled"], true);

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
    assert!(
        r.body["problems"]
            .as_array()
            .unwrap()
            .iter()
            .any(|p| p["code"] == "startup_failed")
    );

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
    assert!(
        !r.body["problems"]
            .as_array()
            .unwrap()
            .iter()
            .any(|p| p["code"] == "startup_failed")
    );
}

#[tokio::test]
async fn trusted_proxies_tell_the_client_and_the_scheme() {
    let t = TestServer::start().await;
    let root = t.setup().await;
    // Not trusted: the forwarded headers are ignored.
    let c = t.client();
    let r = c
        .raw(
            c.request(reqwest::Method::POST, "/api/v1/session")
                .header("x-forwarded-for", "198.51.100.7")
                .header("x-forwarded-proto", "https")
                .json(&json!({"username": "root", "password": ROOT_PASSWORD})),
        )
        .await;
    assert!(r.header("set-cookie").unwrap().starts_with("icv_session="));
    let r = root
        .put(
            "/api/v1/settings/network",
            json!({"http_port": 0, "trusted_proxies": ["127.0.0.1"]}),
        )
        .await;
    assert_eq!(r.status, 200, "{}", r.text);
    let d = t.client();
    let r = d
        .raw(
            d.request(reqwest::Method::POST, "/api/v1/session")
                .header("x-forwarded-for", "198.51.100.7")
                .header("x-forwarded-proto", "https")
                .json(&json!({"username": "root", "password": ROOT_PASSWORD})),
        )
        .await;
    assert!(
        r.header("set-cookie")
            .unwrap()
            .starts_with("__Host-icv_session=")
    );
    let r = root.get("/api/v1/audit?action=auth.sign_in&limit=1").await;
    assert_eq!(r.body["items"][0]["ip"], "198.51.100.7");
}
