//! Changing the website's ports through the QNAP package's manager: what
//! the page learns from the package, checks relayed to it, refusals, a
//! change across the restart that replaces the container (succeeded,
//! rolled back, or never started), the ports people use when they differ
//! from the listeners', the policy that lets the page find its new
//! address, and the package's certificate folder.

mod common;

use std::time::Duration;

use common::*;
use icv_testkit::github::FakeGithub;
use icv_testkit::qpkg::{FakeManager, FakeNetwork, ManagerOutcome};
use serde_json::{Value, json};

const TOKEN: &str = "shared-secret-for-the-tests";

fn manager_of(m: &FakeManager, token: &str) -> icv_server::updates::install::Manager {
    icv_server::updates::install::Manager {
        url: m.base(),
        token: token.to_owned(),
    }
}

/// A server the package runs, its manager `m`.
async fn packaged(m: &FakeManager, gh: Option<&FakeGithub>) -> TestServer {
    let manager = manager_of(m, TOKEN);
    let gh = gh.map(FakeGithub::base);
    TestServer::start_with(|o| {
        o.updates.manager = Some(manager);
        o.updates.watch_every = Duration::from_millis(100);
        if let Some(g) = &gh {
            o.updates.use_github_stand_in(g).unwrap();
        }
    })
    .await
}

/// The same data folder again, as after the package created the container
/// anew.
async fn restarted(mut t: TestServer, m: &FakeManager) -> TestServer {
    t.stop().await;
    let (dir, keys) = (t.dir, t.keys.clone());
    let catalog = icv_catalog::Catalog::open(dir.path().join("icloud-vault.db")).unwrap();
    let mut o = options(dir.path());
    o.updates.manager = Some(manager_of(m, TOKEN));
    o.updates.watch_every = Duration::from_millis(100);
    TestServer::run(dir, catalog, keys, o).await
}

async fn until<T>(what: &str, mut f: impl AsyncFnMut() -> Option<T>) -> T {
    let end = tokio::time::Instant::now() + PATIENCE;
    while tokio::time::Instant::now() < end {
        if let Some(v) = f().await {
            return v;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("timed out waiting for {what}");
}

async fn audit_actions(c: &Client) -> Vec<String> {
    c.get("/api/v1/audit").await.body["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["action"].as_str().unwrap().to_owned())
        .collect()
}

async fn notifications(c: &Client) -> Vec<Value> {
    c.get("/api/v1/notifications").await.body["items"]
        .as_array()
        .unwrap()
        .clone()
}

fn ports(http: u16, https: u16) -> Value {
    json!({"httpPort": http, "httpsPort": https})
}

#[tokio::test]
async fn without_the_package_there_is_nothing_to_ask() {
    let t = TestServer::start().await;
    let root = t.setup().await;
    let r = root.get("/api/v1/settings/network").await;
    assert_eq!(r.body["installedByPackage"], false);
    assert!(r.body["effective"]["http"]["publicPort"].is_u64());
    let r = root.get("/api/v1/settings/network/package").await;
    assert_eq!((r.status, r.code()), (409, "network.not_packaged"));
    let r = root
        .post("/api/v1/settings/network/ports/check", ports(8484, 9443))
        .await;
    assert_eq!((r.status, r.code()), (409, "network.not_packaged"));
    let r = root
        .post("/api/v1/settings/network/ports", ports(8484, 9443))
        .await;
    assert_eq!((r.status, r.code()), (409, "network.not_packaged"));
    // The policy stays the website's own.
    let r = root.get("/").await;
    assert!(
        r.header("content-security-policy")
            .unwrap()
            .contains("connect-src 'self';")
    );
}

#[tokio::test]
async fn the_page_learns_the_ports_and_how_the_nas_maps_them() {
    let m = FakeManager::start(TOKEN, ManagerOutcome::Succeeded);
    m.set_network(FakeNetwork::mapped(8484, 8485, 9000, 8485));
    let t = packaged(&m, None).await;
    let root = t.setup().await;
    let r = root.get("/api/v1/settings/network").await;
    assert_eq!(r.body["installedByPackage"], true);
    let r = root.get("/api/v1/settings/network/package").await;
    assert_eq!(r.status, 200, "{}", r.text);
    let p = &r.body;
    assert_eq!(p["reachable"], true);
    assert_eq!(p["canChangePorts"], true);
    assert_eq!(p["managerVersion"], "1.2.0");
    assert!(p["requiredPackage"].is_null());
    assert_eq!(p["network"]["mode"], "nas");
    assert!(p["network"]["addressing"].is_null());
    assert_eq!(p["network"]["httpPort"], 8484);
    assert_eq!(p["network"]["nasHttpPort"], 9000);
    assert_eq!(p["network"]["nasHttpsPort"], 8485);
    assert_eq!(p["network"]["minNasPort"], 1024);
    assert!(p["change"].is_null());

    // Its own address: no mapping, and how it gets its address.
    m.set_network(FakeNetwork::own(80, 443, "dhcp"));
    let p = root.get("/api/v1/settings/network/package").await.body;
    assert_eq!(p["network"]["mode"], "own");
    assert_eq!(p["network"]["addressing"], "dhcp");
    assert!(p["network"]["nasHttpPort"].is_null());

    // The page lets the browser ask the same host on other ports, and the
    // health check answers such a request.
    let r = root.get("/").await;
    let csp = r.header("content-security-policy").unwrap().to_owned();
    assert!(
        csp.contains("connect-src 'self' http://127.0.0.1:* https://127.0.0.1:*;"),
        "{csp}"
    );
    let r = root.get("/api/v1/health").await;
    assert_eq!(
        r.header("cross-origin-resource-policy"),
        Some("cross-origin")
    );
    let r = root.get("/api/v1/settings/network").await;
    assert_eq!(
        r.header("cross-origin-resource-policy"),
        Some("same-origin")
    );
}

#[tokio::test]
async fn an_older_package_cannot_change_ports_and_an_absent_one_is_said_so() {
    let m = FakeManager::start(TOKEN, ManagerOutcome::Succeeded);
    m.set_capabilities(None);
    m.set_version("0.1.0");
    let gh = FakeGithub::start();
    gh.set_releases(
        "ctsite/icloud-vault-qnap",
        vec![FakeGithub::release("0.2.0", false, "Ports.", None)],
    );
    let t = packaged(&m, Some(&gh)).await;
    let root = t.setup().await;
    // The update check learns the package's releases.
    root.post_empty("/api/v1/updates/check").await;
    let p = root.get("/api/v1/settings/network/package").await.body;
    assert_eq!(p["reachable"], true);
    assert_eq!(p["canChangePorts"], false);
    assert_eq!(p["managerVersion"], "0.1.0");
    assert_eq!(p["requiredPackage"], "0.2.0");
    assert!(p["network"].is_null());
    let r = root
        .post("/api/v1/settings/network/ports/check", ports(8484, 9443))
        .await;
    assert_eq!((r.status, r.code()), (409, "network.ports_unsupported"));
    let r = root
        .post("/api/v1/settings/network/ports", ports(8484, 9443))
        .await;
    assert_eq!((r.status, r.code()), (409, "network.ports_unsupported"));
    // Upgrades still read its answer.
    let r = root.get("/api/v1/updates").await;
    assert_eq!(r.body["install"]["mode"], "qpkg");

    // A manager that does not answer (here: a wrong secret).
    let m2 = FakeManager::start("another secret entirely", ManagerOutcome::Succeeded);
    let t2 = packaged(&m2, None).await;
    let root2 = t2.setup().await;
    let p = root2.get("/api/v1/settings/network/package").await.body;
    assert_eq!(p["reachable"], false);
    assert_eq!(p["canChangePorts"], false);
    let r = root2
        .post("/api/v1/settings/network/ports/check", ports(8484, 9443))
        .await;
    assert_eq!((r.status, r.code()), (503, "network.manager_unreachable"));
    let r = root2
        .post("/api/v1/settings/network/ports", ports(8484, 9443))
        .await;
    assert_eq!((r.status, r.code()), (503, "network.manager_unreachable"));
}

#[tokio::test]
async fn checks_go_to_the_package_and_say_what_the_nas_side_does() {
    let m = FakeManager::start(TOKEN, ManagerOutcome::Succeeded);
    m.take_port(8581, "container", Some("homebridge"));
    m.take_port(8080, "qts", None);
    let t = packaged(&m, None).await;
    let root = t.setup().await;
    let check = async |http: u16, https: u16| {
        let r = root
            .post("/api/v1/settings/network/ports/check", ports(http, https))
            .await;
        assert_eq!(r.status, 200, "{}", r.text);
        r.body
    };
    let c = check(8484, 9443).await;
    assert_eq!(c["ok"], true);
    assert_eq!(c["result"]["nasHttpsPort"], 9443);
    assert_eq!(c["result"]["addressChanges"], true);
    let c = check(8484, 8581).await;
    assert_eq!(c["ok"], false);
    let p = &c["problems"]["httpsPort"];
    assert_eq!(
        (&p["code"], &p["by"], &p["name"]),
        (&json!("in_use"), &json!("container"), &json!("homebridge"))
    );
    let c = check(8080, 8485).await;
    assert_eq!(c["problems"]["httpPort"]["by"], "qts");
    let c = check(80, 8485).await;
    assert_eq!(c["problems"]["httpPort"]["code"], "reserved");
    assert_eq!(c["problems"]["httpPort"]["min"], 1024);
    let c = check(8485, 8485).await;
    assert_eq!(c["problems"]["httpsPort"]["code"], "same");
    // A NAS side mapped on the QTS page stays: nothing to ask on the NAS.
    m.set_network(FakeNetwork::mapped(8484, 8485, 9000, 9001));
    let c = check(80, 8581).await;
    assert_eq!(c["ok"], true, "{c}");
    assert_eq!(c["result"]["nasHttpPort"], 9000);
    assert_eq!(c["result"]["addressChanges"], false);
    // Its own address: only the range and the two being different.
    m.set_network(FakeNetwork::own(80, 443, "fixed"));
    let c = check(8080, 8581).await;
    assert_eq!(c["ok"], true, "{c}");
    let r = root
        .post(
            "/api/v1/settings/network/ports/check",
            json!({"httpPort": 70000, "httpsPort": 443}),
        )
        .await;
    assert_eq!((r.status, r.code()), (422, "validation.failed"));
}

#[tokio::test]
async fn refusals_change_nothing_and_say_why() {
    let m = FakeManager::start(TOKEN, ManagerOutcome::Succeeded);
    m.take_port(8581, "container", Some("homebridge"));
    let t = packaged(&m, None).await;
    let root = t.setup().await;
    let change = async |http: u16, https: u16| {
        root.post("/api/v1/settings/network/ports", ports(http, https))
            .await
    };
    let r = change(8484, 8485).await;
    assert_eq!((r.status, r.code()), (409, "network.ports_unchanged"));
    let r = change(8484, 8581).await;
    assert_eq!((r.status, r.code()), (409, "network.port_unavailable"));
    let f = &r.body["fields"]["httpsPort"];
    assert_eq!(f["code"], "network.nas_port_in_use");
    assert_eq!(
        f["message"],
        "Something on the NAS uses port {port}. Choose another port."
    );
    assert_eq!(f["args"]["port"], 8581);
    assert_eq!(f["args"]["by"], "container");
    assert_eq!(f["args"]["name"], "homebridge");
    let r = change(443, 8485).await;
    assert_eq!(
        r.body["fields"]["httpPort"]["code"],
        "network.nas_port_reserved"
    );
    assert_eq!(r.body["fields"]["httpPort"]["args"]["min"], 1024);
    let r = change(8485, 8485).await;
    assert_eq!(r.body["fields"]["httpsPort"]["code"], "network.ports_equal");
    m.set_busy(true);
    let r = change(8484, 9443).await;
    assert_eq!((r.status, r.code()), (409, "network.manager_busy"));
    m.set_busy(false);
    // Only administrators.
    let (bob, _) = t.user(&root, "bob", "user").await;
    let r = bob
        .post("/api/v1/settings/network/ports", ports(8484, 9443))
        .await;
    assert_eq!((r.status, r.code()), (403, "auth.forbidden"));
    assert!(
        !m.requests().iter().any(|r| r.contains("/proceed")),
        "{:?}",
        m.requests()
    );
    assert!(
        !audit_actions(&root)
            .await
            .iter()
            .any(|a| a.starts_with("network.ports"))
    );
}

#[tokio::test]
async fn a_change_goes_on_across_the_restart_and_is_recorded_once() {
    let m = FakeManager::start(TOKEN, ManagerOutcome::Succeeded);
    m.hold_ports();
    let t = packaged(&m, None).await;
    let root = t.setup().await;
    let r = root
        .post("/api/v1/settings/network/ports", ports(8484, 9443))
        .await;
    assert_eq!(r.status, 202, "{}", r.text);
    let change = r.body.clone();
    assert_eq!(change["state"], "starting");
    assert_eq!(change["from"]["httpsPort"], 8485);
    assert_eq!(change["to"]["httpsPort"], 9443);
    assert_eq!(change["to"]["nasHttpsPort"], 9443);
    assert_eq!(change["startedBy"]["username"], "root");
    let id = change["id"].as_str().unwrap().to_owned();
    let order = &m.bodies("POST /api/service/v1/network/ports")[0];
    assert_eq!(order["id"], id.as_str());
    assert_eq!(order["httpsPort"], 9443);
    assert_eq!(order["healthTimeoutSeconds"], 120);
    // Handed over: the manager is told to go on.
    let path = format!("/api/v1/settings/network/ports/{id}");
    let moving = until("the hand-over", async || {
        let r = root.get(&path).await;
        (r.body["state"] == "moving").then_some(r.body)
    })
    .await;
    assert!(
        m.requests()
            .contains(&format!("POST /api/service/v1/network/ports/{id}/proceed"))
    );
    assert!(moving["step"].is_string(), "{moving}");
    // Meanwhile nothing else starts.
    let r = root
        .post("/api/v1/upgrade", json!({"version": "0.2.0"}))
        .await;
    assert_eq!((r.status, r.code()), (409, "upgrade.in_progress"));
    let r = root
        .post("/api/v1/settings/network/ports", ports(8080, 9443))
        .await;
    assert_eq!((r.status, r.code()), (409, "network.manager_busy"));
    let p = root.get("/api/v1/settings/network/package").await.body;
    assert_eq!(p["change"]["id"], id.as_str());

    // The package stops this container and starts a new one.
    let t = restarted(t, &m).await;
    m.release_ports();
    let root = t.client();
    root.sign_in("root", ROOT_PASSWORD).await;
    let done = until("the outcome", async || {
        let r = root.get(&path).await;
        (r.body["state"] == "succeeded").then_some(r.body)
    })
    .await;
    assert_eq!(done["downSeconds"], 48);
    assert_eq!(done["restartedAt"], "2026-11-28T03:03:29.000Z");
    assert!(done["failure"].is_null());
    let actions = until("the audit entry", async || {
        let a = audit_actions(&root).await;
        a.contains(&"network.ports_changed".to_owned()).then_some(a)
    })
    .await;
    assert!(actions.contains(&"network.ports_change".to_owned()));
    let entry = root.get("/api/v1/audit?action=network.ports_change").await;
    assert_eq!(
        entry.body["items"][0]["message"],
        "{actor} asked the QNAP package to change the ports."
    );
    let n = until("the notification", async || {
        notifications(&root)
            .await
            .into_iter()
            .find(|n| n["code"] == "network.ports_changed")
    })
    .await;
    assert_eq!(n["args"]["https"], 9443);
    // Once: another restart records nothing more.
    let t = restarted(t, &m).await;
    let root = t.client();
    root.sign_in("root", ROOT_PASSWORD).await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    let changed = audit_actions(&root)
        .await
        .into_iter()
        .filter(|a| a == "network.ports_changed")
        .count();
    assert_eq!(changed, 1);
    let p = root.get("/api/v1/settings/network/package").await.body;
    assert_eq!(p["change"]["state"], "succeeded");
    assert_eq!(p["network"]["httpsPort"], 9443);
}

#[tokio::test]
async fn a_change_the_package_switched_back_says_why() {
    let m = FakeManager::start(TOKEN, ManagerOutcome::Succeeded);
    m.set_ports_outcome(ManagerOutcome::RolledBack(json!({
        "reason": "port_in_use", "field": "httpsPort", "port": 9443, "by": "program", "name": null
    })));
    m.hold_ports();
    let t = packaged(&m, None).await;
    let root = t.setup().await;
    let r = root
        .post("/api/v1/settings/network/ports", ports(8484, 9443))
        .await;
    assert_eq!(r.status, 202, "{}", r.text);
    let id = r.body["id"].as_str().unwrap().to_owned();
    let path = format!("/api/v1/settings/network/ports/{id}");
    until("the hand-over", async || {
        (root.get(&path).await.body["state"] == "moving").then_some(())
    })
    .await;
    // The old container comes back.
    let t = restarted(t, &m).await;
    m.release_ports();
    let root = t.client();
    root.sign_in("root", ROOT_PASSWORD).await;
    let done = until("the outcome", async || {
        let r = root.get(&path).await;
        (r.body["state"] == "rolled_back").then_some(r.body)
    })
    .await;
    assert_eq!(done["failure"]["reason"], "port_in_use");
    assert_eq!(done["failure"]["field"], "httpsPort");
    assert_eq!(done["failure"]["port"], 9443);
    assert_eq!(done["failure"]["by"], "program");
    assert_eq!(done["downSeconds"], 48);
    let log: Vec<&str> = done["log"]
        .as_array()
        .unwrap()
        .iter()
        .map(|l| l.as_str().unwrap())
        .collect();
    assert!(
        log.iter()
            .any(|l| l.ends_with("Put the old container back")),
        "{log:?}"
    );
    let n = until("the notification", async || {
        notifications(&root)
            .await
            .into_iter()
            .find(|n| n["code"] == "network.ports_rolled_back")
    })
    .await;
    assert_eq!(n["args"]["https"], 8485);
    assert!(
        audit_actions(&root)
            .await
            .contains(&"network.ports_rolled_back".to_owned())
    );
}

#[tokio::test]
async fn a_change_the_package_does_not_go_on_with_leaves_everything_as_it_was() {
    let m = FakeManager::start(TOKEN, ManagerOutcome::Succeeded);
    m.refuse_proceed();
    let t = packaged(&m, None).await;
    let root = t.setup().await;
    let r = root
        .post("/api/v1/settings/network/ports", ports(8484, 9443))
        .await;
    assert_eq!(r.status, 202, "{}", r.text);
    let id = r.body["id"].as_str().unwrap().to_owned();
    let path = format!("/api/v1/settings/network/ports/{id}");
    let done = until("the outcome", async || {
        let r = root.get(&path).await;
        (r.body["state"] == "not_started").then_some(r.body)
    })
    .await;
    assert_eq!(done["failure"]["reason"], "cancelled");
    assert!(done["stoppedAt"].is_null());
    until("the notification", async || {
        notifications(&root)
            .await
            .into_iter()
            .find(|n| n["code"] == "network.ports_rolled_back")
    })
    .await;
    // A new change may start.
    let r = root
        .post("/api/v1/settings/network/ports", ports(8484, 9443))
        .await;
    assert_eq!(r.status, 202, "{}", r.text);
}

#[tokio::test]
async fn addresses_and_the_redirect_use_the_ports_people_use() {
    let t = TestServer::start_with(|o| {
        o.public_ports = icv_server::net::PublicPorts {
            http: Some(9000),
            https: Some(9443),
        };
    })
    .await;
    let root = t.setup().await;
    let dir = t.dir.path();
    let (cert, key, _) = certificate(dir, "pub", &["127.0.0.1"], 90);
    let port = t.reserve_port();
    let r = root
        .put(
            "/api/v1/settings/network",
            json!({
                "httpPort": 0, "httpsEnabled": true, "httpsPort": port,
                "certificatePath": cert, "privateKeyPath": key,
                "redirectHttpToHttps": true, "trustedProxies": [],
            }),
        )
        .await;
    assert_eq!(r.status, 200, "{}", r.text);
    assert_eq!(r.body["effective"]["https"]["port"], port);
    assert_eq!(r.body["effective"]["https"]["publicPort"], 9443);
    assert_eq!(r.body["effective"]["http"]["publicPort"], 9000);
    assert_eq!(r.body["urls"], json!(["https://127.0.0.1:9443/"]));
    let r = t.client().get("/photos/2024?x=1").await;
    assert_eq!(r.status, 308);
    assert_eq!(
        r.header("location"),
        Some("https://127.0.0.1:9443/photos/2024?x=1")
    );
    // Without the redirect, both addresses.
    let r = Client::new(&format!("https://127.0.0.1:{port}"))
        .get("/api/v1/health")
        .await;
    assert_eq!(r.status, 200);
}

#[tokio::test]
async fn the_packages_certificate_folder_is_offered_and_read() {
    let certs = tempfile::tempdir().unwrap();
    let real = std::fs::canonicalize(certs.path()).unwrap();
    let (cert, key, _) = certificate(&real, "photos", &["photos.example.test"], 90);
    let folder = real.clone();
    let t = TestServer::start_with(move |o| o.certificate_dirs = vec![folder]).await;
    let root = t.setup().await;
    let r = root.get("/api/v1/settings/network/files").await;
    assert_eq!(r.status, 200, "{}", r.text);
    let shown = real.display().to_string();
    assert!(
        r.body["roots"]
            .as_array()
            .unwrap()
            .iter()
            .any(|x| x == shown.as_str()),
        "{}",
        r.text
    );
    let r = root
        .get(&format!("/api/v1/settings/network/files?path={shown}"))
        .await;
    let names: Vec<&str> = r.body["entries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["photos-cert.pem", "photos-key.pem"]);
    let r = root
        .post(
            "/api/v1/settings/network/validate",
            json!({"certificatePath": cert, "privateKeyPath": key}),
        )
        .await;
    assert_eq!(r.status, 200, "{}", r.text);
    assert_eq!(r.body["names"][0], "photos.example.test");
    assert_eq!(r.body["keyMatches"], true);
}

#[tokio::test]
async fn syncs_pause_for_the_change_and_continue_afterwards() {
    use icv_testkit::{AppleAccount, Fake};
    let fake = Fake::start();
    fake.add_photos(0, 40);
    fake.add_apple_account(AppleAccount::new("ann@example.invalid", "apple password 1"));
    fake.state.lock().unwrap().download_delay_ms = 150;
    let m = FakeManager::start(TOKEN, ManagerOutcome::Succeeded);
    m.hold_ports();
    let manager = manager_of(&m, TOKEN);
    let t = TestServer::with_fake(&fake, |o| {
        o.updates.manager = Some(manager.clone());
        o.updates.watch_every = Duration::from_millis(100);
    })
    .await;
    let root = t.setup().await;
    let account = link_account(
        &t,
        &fake,
        &root,
        "ann@example.invalid",
        "apple password 1",
        json!({"firstRun": "none"}),
    )
    .await;
    let path = format!("/api/v1/accounts/{account}");
    let r = root.post_empty(&format!("{path}/sync")).await;
    assert_eq!(r.status, 202, "{}", r.text);
    let first_run = r.body["runId"].as_str().unwrap().to_owned();
    until("downloading", async || {
        let p = root.get(&path).await.body["sync"].clone();
        (p["stage"] == "downloading" && p["done"].as_u64().unwrap_or(0) > 0).then_some(())
    })
    .await;
    let r = root
        .post("/api/v1/settings/network/ports", ports(8484, 9443))
        .await;
    assert_eq!(r.status, 202, "{}", r.text);
    let id = r.body["id"].as_str().unwrap().to_owned();
    let change = format!("/api/v1/settings/network/ports/{id}");
    let moving = until("the hand-over", async || {
        let r = root.get(&change).await;
        (r.body["state"] == "moving").then_some(r.body)
    })
    .await;
    assert_eq!(moving["pausedSyncs"], 1);
    assert_eq!(root.get(&path).await.body["sync"]["state"], "paused");
    fake.state.lock().unwrap().download_delay_ms = 0;
    let mut t = t;
    t.stop().await;
    let t = t
        .restart(&fake, |o| {
            o.updates.manager = Some(manager.clone());
            o.updates.watch_every = Duration::from_millis(100);
        })
        .await;
    // The engine works on the account as the outcome is recorded (as when
    // it empties the trash of every account it starts with): the paused
    // sync waits for it instead of being taken for a sync that runs.
    let id = icv_catalog::AccountId::new(account.parse().unwrap());
    let hold = until("the account to be free", async || {
        t.server().state().engine().hold(id).ok()
    })
    .await;
    m.release_ports();
    let root = t.client();
    root.sign_in("root", ROOT_PASSWORD).await;
    until("the outcome", async || {
        (root.get(&change).await.body["state"] == "succeeded").then_some(())
    })
    .await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    let runs = root.get(&format!("{path}/runs")).await.body["items"].clone();
    assert_eq!(runs.as_array().unwrap().len(), 1, "{runs}");
    drop(hold);
    // The sync goes on in a new run, which finishes.
    until("a new run", async || {
        let runs = root.get(&format!("{path}/runs")).await.body["items"].clone();
        runs.as_array()?
            .iter()
            .any(|r| r["id"] != first_run.as_str() && r["status"] == "succeeded")
            .then_some(())
    })
    .await;
}

#[tokio::test]
async fn a_package_that_stops_answering_leaves_the_outcome_to_the_ports_in_use() {
    let m = FakeManager::start(TOKEN, ManagerOutcome::Succeeded);
    m.hold_ports();
    let t = packaged(&m, None).await;
    let root = t.setup().await;
    let r = root
        .post("/api/v1/settings/network/ports", ports(8484, 9443))
        .await;
    assert_eq!(r.status, 202, "{}", r.text);
    let id = r.body["id"].as_str().unwrap().to_owned();
    let path = format!("/api/v1/settings/network/ports/{id}");
    until("the hand-over", async || {
        (root.get(&path).await.body["state"] == "moving").then_some(())
    })
    .await;
    // Started again where the package's manager no longer answers; this
    // process listens on neither of the new ports.
    let mut t = t;
    t.stop().await;
    let (dir, keys) = (t.dir, t.keys.clone());
    let catalog = icv_catalog::Catalog::open(dir.path().join("icloud-vault.db")).unwrap();
    let mut o = options(dir.path());
    o.updates.manager = Some(icv_server::updates::install::Manager {
        url: "http://127.0.0.1:9/api/service/v1".into(),
        token: TOKEN.into(),
    });
    o.updates.watch_every = Duration::from_millis(100);
    o.updates.runner_gone_after = Duration::from_millis(1);
    let t = TestServer::run(dir, catalog, keys, o).await;
    let root = t.client();
    root.sign_in("root", ROOT_PASSWORD).await;
    let done = until("the outcome", async || {
        let r = root.get(&path).await;
        (r.body["state"] == "rolled_back").then_some(r.body)
    })
    .await;
    assert_eq!(done["failure"]["reason"], "unknown");
    assert!(done["log"].as_array().unwrap().iter().any(|l| {
        l.as_str()
            .unwrap()
            .ends_with("the service runs on the previous ports")
    }));
}
