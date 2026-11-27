//! Update checks against a stand-in for GitHub, and upgrades through a
//! stand-in for the Docker Engine API: success, a failed download, a new
//! version that does not pass its health check or runs out of memory, a
//! helper that crashes half-way, one upgrade at a time. The upgrade helper
//! runs in-process when the stand-in starts its container; the restart is
//! a new server on the same data folder, with the version it would have.

mod common;

use std::sync::{Arc, Mutex};
use std::time::Duration;

use common::*;
use icv_server::updates::helper::{self, HelperOptions};
use icv_server::updates::record::{Journal, Outcome, Step};
use icv_testkit::docker::{Behaviour, FakeContainer, FakeDocker, FakeImage};
use icv_testkit::github::{FakeGithub, GithubMode};
use serde_json::{Value, json};

const A: &str = "ghcr.io/ctsite/icloud-vault@sha256:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const B: &str = "ghcr.io/ctsite/icloud-vault@sha256:bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
const NAME: &str = "icv-test-svc";

const NOTES: &str = "Grouping by place.\n\n## Added\n- Places.\n- Lenses.\n\n## Fixed\n- Twice shown.\n\n## Before you upgrade\n- A backup is made.\n";

fn github() -> FakeGithub {
    let g = FakeGithub::start();
    g.set_releases(
        "ctsite/icloud-vault",
        vec![
            FakeGithub::release("0.3.0-beta.1", true, "A preview.", Some(B)),
            FakeGithub::release("0.2.0", false, NOTES, Some(B)),
            FakeGithub::release("0.1.0", false, "The first.", Some(A)),
        ],
    );
    g
}

/// A server at `version` with GitHub and Docker stand-ins; the Docker
/// stand-in runs this server's container (`icv-test-svc`, image A).
struct World {
    t: TestServer,
    gh: FakeGithub,
    docker: FakeDocker,
    root: Client,
    id: String,
}

fn tune(
    o: &mut icv_server::ServerOptions,
    gh: &FakeGithub,
    docker: &FakeDocker,
    id: &str,
    version: &str,
) {
    o.version = version.to_owned();
    o.updates.use_github_stand_in(&gh.base()).unwrap();
    o.updates.docker_socket = docker.socket().to_path_buf();
    o.updates.container_id = Some(id.to_owned());
    o.updates.health_timeout = Duration::from_secs(2);
    o.updates.stop_timeout = Duration::from_secs(5);
    o.updates.watch_every = Duration::from_millis(100);
    o.updates.runner_gone_after = Duration::from_millis(300);
}

async fn world(b: Behaviour) -> World {
    let gh = github();
    let docker = FakeDocker::start();
    docker.add_local_image(FakeImage::service(
        A,
        "0.1.0",
        Behaviour::Healthy(Duration::ZERO),
    ));
    docker.publish(FakeImage::service(B, "0.2.0", b));
    let id = Arc::new(Mutex::new(String::new()));
    let (d2, id2, g2) = (docker.clone(), id.clone(), gh.clone());
    let t = TestServer::start_with(move |o| {
        let data = o.data_dir.display().to_string();
        let c = d2.add_running(
            NAME,
            A,
            &[&format!("/host/vault:{data}"), "/host/icloud:/icloud"],
            &["PUID=500", "TZ=Asia/Taipei"],
        );
        *id2.lock().unwrap() = c.clone();
        tune(o, &g2, &d2, &c, "0.1.0");
    })
    .await;
    let root = t.setup().await;
    let id = id.lock().unwrap().clone();
    World {
        t,
        gh,
        docker,
        root,
        id,
    }
}

/// Runs the helper in-process whenever its container starts, after `gate`
/// (the old server has stopped); its container then exits.
type Results = Arc<Mutex<Vec<Result<Outcome, String>>>>;

fn run_helpers(w: &World, crash_after: Option<Step>) -> (std::sync::mpsc::Sender<()>, Results) {
    run_helpers_and(w, crash_after, |_| {})
}

/// Also calls `on_service` when a new service container starts.
fn run_helpers_and(
    w: &World,
    crash_after: Option<Step>,
    on_service: impl Fn(&FakeContainer) + Send + Sync + 'static,
) -> (std::sync::mpsc::Sender<()>, Results) {
    let (go, gate) = std::sync::mpsc::channel::<()>();
    let gate = Arc::new(Mutex::new(gate));
    let results = Arc::new(Mutex::new(Vec::new()));
    let (docker, data, r2) = (
        w.docker.clone(),
        w.t.dir.path().to_path_buf(),
        results.clone(),
    );
    let crash = Arc::new(Mutex::new(crash_after));
    w.docker.on_start(move |c: FakeContainer| {
        if c.label("icloud-vault.role") == Some("service") {
            on_service(&c);
        }
        if c.label("icloud-vault.role") != Some("upgrade-helper") {
            return;
        }
        let id = c.label("icloud-vault.upgrade").unwrap().to_owned();
        let (docker, data, r3, gate, crash) = (
            docker.clone(),
            data.clone(),
            r2.clone(),
            gate.clone(),
            crash.clone(),
        );
        std::thread::spawn(move || {
            let _ = gate.lock().unwrap().recv_timeout(Duration::from_secs(20));
            let rt = tokio::runtime::Runtime::new().unwrap();
            let mut o = HelperOptions::new(&data, docker.socket());
            o.poll = Duration::from_millis(50);
            o.settle_without_healthcheck = Duration::from_millis(200);
            o.crash_after = crash.lock().unwrap().take();
            let r = rt.block_on(helper::run(o, &id)).map_err(|e| e.to_string());
            let code = if r.is_ok() { 0 } else { 1 };
            r3.lock().unwrap().push(r);
            docker.set_exited(&c.name, code, 0);
        });
    });
    (go, results)
}

async fn eventually<T>(what: &str, mut f: impl AsyncFnMut() -> Option<T>) -> T {
    let end = tokio::time::Instant::now() + PATIENCE;
    while tokio::time::Instant::now() < end {
        if let Some(v) = f().await {
            return v;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("timed out waiting for {what}");
}

fn journal(w: &World) -> Journal {
    Journal::new(w.t.dir.path())
}

/// Waits until the service handed over, then stops it (as the helper's
/// `docker stop` would).
async fn hand_over(w: &mut World) -> String {
    let j = journal(w);
    let id = eventually("the hand-over", async || {
        let id = j.latest()?;
        let r = j.request(&id)?;
        (r.handed_over_at.is_some() || r.failure.is_some()).then_some(id)
    })
    .await;
    w.t.stop().await;
    id
}

/// The same data folder, at `version` (as after the restart).
async fn restart(w: World, version: &str) -> World {
    let World {
        t, gh, docker, id, ..
    } = w;
    let dir = t.dir;
    let catalog = icv_catalog::Catalog::open(dir.path().join("icloud-vault.db")).unwrap();
    let mut o = options(dir.path());
    tune(&mut o, &gh, &docker, &id, version);
    let t = TestServer::run(dir, catalog, t.keys, o).await;
    let root = t.client();
    root.sign_in("root", ROOT_PASSWORD).await;
    World {
        t,
        gh,
        docker,
        root,
        id,
    }
}

async fn settled(w: &World, id: &str) {
    let j = journal(w);
    eventually("the record to be finished", async || j.settled(id)).await;
}

async fn audit_actions(c: &Client) -> Vec<String> {
    c.get("/api/v1/audit").await.body["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["action"].as_str().unwrap().to_owned())
        .collect()
}

async fn notification_codes(c: &Client) -> Vec<String> {
    c.get("/api/v1/notifications").await.body["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|n| n["code"].as_str().unwrap().to_owned())
        .collect()
}

#[tokio::test]
async fn checks_github_and_reminds_administrators() {
    let w = world(Behaviour::Healthy(Duration::ZERO)).await;
    let r = w.root.post_empty("/api/v1/updates/check").await;
    assert_eq!(r.status, 200, "{}", r.text);
    let s = &r.body;
    assert_eq!(s["current"]["version"], "0.1.0");
    assert_eq!(s["current"]["release"]["version"], "0.1.0");
    assert_eq!(s["available"]["version"], "0.2.0");
    assert_eq!(s["available"]["summary"], "Grouping by place.");
    assert_eq!(
        s["available"]["notes"]["added"],
        json!(["Places.", "Lenses."])
    );
    assert_eq!(s["available"]["notes"]["fixed"], json!(["Twice shown."]));
    assert_eq!(
        s["available"]["notes"]["notes"],
        json!(["A backup is made."])
    );
    assert_eq!(s["available"]["prerelease"], false);
    assert_eq!(s["remind"], true);
    assert!(s["lastCheckedAt"].is_string());
    assert!(s["checkError"].is_null());
    assert_eq!(s["sourceUrl"], "https://github.com/ctsite/icloud-vault");
    assert_eq!(s["install"]["mode"], "docker_socket");
    assert_eq!(s["install"]["canUpgrade"], true);
    assert!(s["upgrade"].is_null());

    // Nothing about the instance goes to GitHub but a generic User-Agent.
    let (path, headers) = w.gh.requests()[0].clone();
    assert_eq!(path, "/repos/ctsite/icloud-vault/releases");
    let names: Vec<&str> = headers.iter().map(|(k, _)| k.as_str()).collect();
    for k in &names {
        assert!(
            [
                "host",
                "user-agent",
                "accept",
                "x-github-api-version",
                "accept-encoding",
                "if-none-match"
            ]
            .contains(k),
            "unexpected header {k}"
        );
    }
    let ua = headers.iter().find(|(k, _)| k == "user-agent").unwrap();
    assert_eq!(ua.1, "icloud-vault");

    // The second check sends the ETag; GitHub's 304 keeps what was known.
    let r = w.root.post_empty("/api/v1/updates/check").await;
    assert_eq!(r.body["available"]["version"], "0.2.0");
    let (_, headers) = w.gh.requests().last().unwrap().clone();
    assert!(headers.iter().any(|(k, _)| k == "if-none-match"));

    // One notification per version, and the navigation's dot.
    let codes = eventually("the notification", async || {
        let c = notification_codes(&w.root).await;
        (!c.is_empty()).then_some(c)
    })
    .await;
    assert_eq!(codes, vec!["update.available"]);
    let n = &w.root.get("/api/v1/notifications").await.body["items"][0];
    assert_eq!(n["title"], "Version {version} is available");
    assert_eq!(n["args"]["version"], "0.2.0");
    assert_eq!(n["link"]["kind"], "about");
    assert_eq!(
        w.root.get("/api/v1/attention").await.body["update"]["version"],
        "0.2.0"
    );

    // Previews only when asked for.
    let r = w
        .root
        .patch(
            "/api/v1/settings",
            json!({"updateCheck": {"automatic": true, "includePrereleases": true}}),
        )
        .await;
    assert_eq!(r.status, 200, "{}", r.text);
    let r = w.root.get("/api/v1/updates").await;
    assert_eq!(r.body["available"]["version"], "0.3.0-beta.1");
    assert_eq!(r.body["available"]["prerelease"], true);
    w.root
        .patch(
            "/api/v1/settings",
            json!({"updateCheck": {"automatic": true, "includePrereleases": false}}),
        )
        .await;

    // Skip, unskip, remind me later.
    let r = w
        .root
        .post("/api/v1/updates/skip", json!({"version": "0.9.9"}))
        .await;
    assert_eq!(r.status, 409);
    assert_eq!(r.code(), "update.version_unavailable");
    assert_eq!(r.body["args"]["version"], "0.9.9");
    let r = w
        .root
        .post("/api/v1/updates/skip", json!({"version": "0.2.0"}))
        .await;
    assert_eq!(r.status, 200, "{}", r.text);
    assert_eq!(r.body["skippedVersion"], "0.2.0");
    assert_eq!(r.body["remind"], false);
    assert!(w.root.get("/api/v1/attention").await.body["update"].is_null());
    let r = w.root.delete("/api/v1/updates/skip").await;
    assert!(r.body["skippedVersion"].is_null());
    assert_eq!(r.body["remind"], true);
    let r = w.root.post_empty("/api/v1/updates/remind-later").await;
    assert_eq!(r.body["remind"], false);
    assert!(r.body["remindAfter"].is_string());
    let actions = audit_actions(&w.root).await;
    assert!(actions.contains(&"updates.skip".to_owned()));
    assert!(actions.contains(&"updates.unskip".to_owned()));
    let entry = w.root.get("/api/v1/audit?action=updates.skip").await.body["items"][0].clone();
    assert_eq!(entry["message"], "{actor} skipped version {version}.");
    assert_eq!(entry["args"]["version"], "0.2.0");
}

#[tokio::test]
async fn a_failed_check_is_quiet_and_a_rate_limit_is_respected() {
    let w = world(Behaviour::Healthy(Duration::ZERO)).await;
    w.gh.set_mode(GithubMode::Failing);
    let r = w.root.post_empty("/api/v1/updates/check").await;
    assert_eq!(r.status, 200);
    assert_eq!(r.body["checkError"]["code"], "update.check_failed");
    assert!(r.body["available"].is_null());
    let reset = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64
        + 3600;
    w.gh.set_mode(GithubMode::RateLimited {
        reset_epoch_s: reset,
    });
    w.root.post_empty("/api/v1/updates/check").await;
    let asked = w.gh.requests().len();
    w.gh.set_mode(GithubMode::Normal);
    // Until GitHub's reset time, nothing is asked.
    let r = w.root.post_empty("/api/v1/updates/check").await;
    assert_eq!(r.body["checkError"]["code"], "update.check_failed");
    assert_eq!(w.gh.requests().len(), asked);
}

#[tokio::test]
async fn automatic_checks_can_be_turned_off() {
    let w = world(Behaviour::Healthy(Duration::ZERO)).await;
    w.root
        .patch(
            "/api/v1/settings",
            json!({"updateCheck": {"automatic": false, "includePrereleases": false}}),
        )
        .await;
    w.root.get("/api/v1/updates").await;
    w.root.get("/api/v1/attention").await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(w.gh.requests().is_empty());
    // Opening the site with them on asks once.
    w.root
        .patch(
            "/api/v1/settings",
            json!({"updateCheck": {"automatic": true, "includePrereleases": false}}),
        )
        .await;
    w.root.get("/api/v1/updates").await;
    eventually("a check", async || {
        (!w.gh.requests().is_empty()).then_some(())
    })
    .await;
}

#[tokio::test]
async fn without_a_usable_socket_the_host_upgrades() {
    let t = TestServer::start().await;
    let root = t.setup().await;
    let r = root.get("/api/v1/updates").await;
    assert_eq!(r.body["install"]["mode"], "manual");
    assert_eq!(r.body["install"]["canUpgrade"], false);
    assert_eq!(
        r.body["install"]["commands"],
        json!(["docker compose pull", "docker compose up -d"])
    );
    let r = root
        .post("/api/v1/upgrade", json!({"version": "0.2.0"}))
        .await;
    assert_eq!(r.status, 409);
    assert_eq!(r.code(), "upgrade.manual_only");

    // A socket, but the data folder is not mounted: a new container would
    // start without it.
    let docker = FakeDocker::start();
    docker.add_local_image(FakeImage::service(
        A,
        "0.1.0",
        Behaviour::Healthy(Duration::ZERO),
    ));
    let id = docker.add_running(NAME, A, &["/host/icloud:/icloud"], &[]);
    let gh = github();
    let t = TestServer::start_with(|o| tune(o, &gh, &docker, &id, "0.1.0")).await;
    let root = t.setup().await;
    let r = root.get("/api/v1/updates").await;
    assert_eq!(r.body["install"]["mode"], "manual");
    assert_eq!(
        r.body["install"]["problem"]["code"],
        "install.data_not_mounted"
    );
}

#[tokio::test]
async fn upgrade_through_the_docker_socket() {
    let mut w = world(Behaviour::Healthy(Duration::from_millis(300))).await;
    let (go, results) = run_helpers(&w, None);
    w.root.post_empty("/api/v1/updates/check").await;
    let r = w
        .root
        .post("/api/v1/upgrade", json!({"version": "0.2.0"}))
        .await;
    assert_eq!(r.status, 202, "{}", r.text);
    assert_eq!(r.body["state"], "running");
    assert_eq!(r.body["from"], "0.1.0");
    assert_eq!(r.body["to"], "0.2.0");
    assert_eq!(r.body["runner"], "docker_socket");
    assert_eq!(r.body["startedBy"]["username"], "root");
    assert_eq!(r.body["newFeatures"], json!(["Places.", "Lenses."]));
    // No reminder while it runs.
    let s = w.root.get("/api/v1/updates").await;
    assert_eq!(s.body["remind"], false);
    let id = hand_over(&mut w).await;
    let req = journal(&w).request(&id).unwrap();
    assert!(req.failure.is_none(), "{:?}", req.log);
    assert!(w.docker.has_image(B));
    let backup = req.backup.clone().unwrap();
    assert_eq!(backup.file_name, "icloud-vault-0.1.0.db");
    assert!(w.t.dir.path().join(&backup.file_name).exists());
    assert!(req.download.seconds.is_some());
    let helper = w.docker.container("icv-test-svc-upgrade").unwrap();
    assert_eq!(helper.host_config["NetworkMode"], "none");
    assert_eq!(helper.host_config["RestartPolicy"]["Name"], "on-failure");
    assert_eq!(helper.host_config["Memory"], 4_294_967_296u64);
    assert!(helper.env().contains(&"PUID=500".to_owned()));
    // The image's cache volume as a tmpfs: no anonymous volume is left.
    // (Here the data folder is a temporary one, so the image's /data is
    // not it and gets a tmpfs too.)
    assert_eq!(helper.host_config["Tmpfs"]["/cache"], "size=1m");
    let data = w.t.dir.path().display().to_string();
    assert!(helper.host_config["Tmpfs"].get(&data).is_none());
    go.send(()).unwrap();
    eventually("the helper", async || {
        (!results.lock().unwrap().is_empty()).then_some(())
    })
    .await;
    assert_eq!(results.lock().unwrap()[0], Ok(Outcome::Succeeded));

    // The new container: the old name, the new image, what the user set.
    let c = w.docker.container(NAME).unwrap();
    assert_ne!(c.id, w.id);
    assert_eq!(c.config["Image"], B);
    assert_eq!(c.status, "running");
    assert!(c.env().contains(&"PUID=500".to_owned()));
    assert!(c.env().contains(&"TZ=Asia/Taipei".to_owned()));
    assert_eq!(c.restart_policy(), "unless-stopped");
    assert_eq!(
        c.config["Labels"]["org.opencontainers.image.version"],
        "0.2.0"
    );
    assert!(
        w.docker.container("icv-test-svc-previous").is_none(),
        "{:#?}",
        journal(&w).runner(&id).unwrap().log
    );

    // The new version finishes the record.
    let w = restart(w, "0.2.0").await;
    settled(&w, &id).await;
    let u = w.root.get("/api/v1/upgrade").await.body["upgrade"].clone();
    assert_eq!(u["state"], "succeeded");
    assert!(u["restartedAt"].is_string());
    assert!(u["finishedAt"].is_string());
    assert!(u["failure"].is_null());
    assert_eq!(u["backup"]["fileName"], "icloud-vault-0.1.0.db");
    let actions = audit_actions(&w.root).await;
    assert!(actions.contains(&"upgrade.start".to_owned()));
    assert!(actions.contains(&"upgrade.done".to_owned()));
    let done = w.root.get("/api/v1/audit?action=upgrade.done").await.body["items"][0].clone();
    assert_eq!(done["message"], "The upgrade to {version} finished.");
    assert_eq!(done["args"]["version"], "0.2.0");
    eventually("the notification", async || {
        notification_codes(&w.root)
            .await
            .contains(&"upgrade.succeeded".to_owned())
            .then_some(())
    })
    .await;
    // The helper's container is gone; the log reads through.
    eventually("the helper to be removed", async || {
        w.docker
            .container("icv-test-svc-upgrade")
            .is_none()
            .then_some(())
    })
    .await;
    let log = w.root.get("/api/v1/upgrade/log").await.body["lines"].clone();
    let text = log.to_string();
    assert!(
        text.contains("Upgrade from 0.1.0 to 0.2.0 started"),
        "{text}"
    );
    assert!(text.contains("passed the health check"), "{text}");
    // Now the running version is 0.2.0: nothing more to offer.
    let s = w.root.get("/api/v1/updates").await.body.clone();
    assert_eq!(s["current"]["version"], "0.2.0");
    assert!(s["available"].is_null());
}

#[tokio::test]
async fn a_failed_download_changes_nothing() {
    let w = world(Behaviour::Healthy(Duration::ZERO)).await;
    w.docker.fail_pull(B);
    w.root.post_empty("/api/v1/updates/check").await;
    let r = w
        .root
        .post("/api/v1/upgrade", json!({"version": "0.2.0"}))
        .await;
    assert_eq!(r.status, 202, "{}", r.text);
    let u = eventually("the end", async || {
        let u = w.root.get("/api/v1/upgrade").await.body["upgrade"].clone();
        (u["state"] != "running").then_some(u)
    })
    .await;
    assert_eq!(u["state"], "rolled_back");
    assert_eq!(u["step"], "download");
    assert_eq!(u["failure"]["summary"]["code"], "upgrade.not_started");
    assert_eq!(u["failure"]["reason"]["code"], "upgrade.download_failed");
    assert!(w.docker.container("icv-test-svc-upgrade").is_none());
    assert_eq!(w.docker.container(NAME).unwrap().id, w.id);
    eventually("the audit entry", async || {
        audit_actions(&w.root)
            .await
            .contains(&"upgrade.rolled_back".to_owned())
            .then_some(())
    })
    .await;
    // And it can be tried again.
    let r = w
        .root
        .post("/api/v1/upgrade", json!({"version": "0.2.0"}))
        .await;
    assert_eq!(r.status, 202, "{}", r.text);
}

async fn rolled_back(behaviour: Behaviour, migrate: bool) -> (World, Value) {
    let mut w = world(behaviour).await;
    let data = w.t.dir.path().to_path_buf();
    let schema = icv_catalog::latest_schema_version();
    let d = data.clone();
    // The new version changes the database's structure when it starts.
    let (go, results) = run_helpers_and(&w, None, move |_| {
        if migrate {
            let conn = rusqlite::Connection::open(d.join("icloud-vault.db")).unwrap();
            conn.pragma_update(None, "user_version", schema + 1)
                .unwrap();
        }
    });
    w.root.post_empty("/api/v1/updates/check").await;
    let r = w
        .root
        .post("/api/v1/upgrade", json!({"version": "0.2.0"}))
        .await;
    assert_eq!(r.status, 202, "{}", r.text);
    let id = hand_over(&mut w).await;
    let _ = go.send(());
    eventually("the helper", async || {
        (!results.lock().unwrap().is_empty()).then_some(())
    })
    .await;
    assert_eq!(results.lock().unwrap()[0], Ok(Outcome::RolledBack));
    // The old container is back as it was.
    let c = w.docker.container(NAME).unwrap();
    assert_eq!(c.id, w.id);
    assert_eq!(c.status, "running");
    assert_eq!(c.restart_policy(), "unless-stopped");
    assert_eq!(
        w.docker
            .containers()
            .iter()
            .filter(|c| c.label("icloud-vault.role") == Some("service"))
            .count(),
        0,
        "the new container is gone"
    );
    if migrate {
        assert_eq!(
            icv_catalog::schema_version_of(&data.join("icloud-vault.db")).unwrap(),
            schema
        );
        assert!(data.join("icloud-vault.db.failed-0.2.0").exists());
    }
    let w = restart(w, "0.1.0").await;
    settled(&w, &id).await;
    let u = w.root.get("/api/v1/upgrade").await.body["upgrade"].clone();
    assert_eq!(u["state"], "rolled_back");
    assert!(u["restartedAt"].is_string());
    let actions = audit_actions(&w.root).await;
    assert!(actions.contains(&"upgrade.rolled_back".to_owned()));
    let entry = w
        .root
        .get("/api/v1/audit?action=upgrade.rolled_back")
        .await
        .body["items"][0]
        .clone();
    assert_eq!(entry["args"]["from"], "0.1.0");
    eventually("the notification", async || {
        notification_codes(&w.root)
            .await
            .contains(&"upgrade.rolled_back".to_owned())
            .then_some(())
    })
    .await;
    (w, u)
}

#[tokio::test]
async fn a_new_version_that_does_not_answer_is_rolled_back() {
    let (_w, u) = rolled_back(Behaviour::NeverHealthy, true).await;
    assert_eq!(u["failure"]["summary"]["code"], "upgrade.health_timeout");
    assert_eq!(u["failure"]["summary"]["args"]["seconds"], 2);
    assert!(!u["failure"]["log"].as_array().unwrap().is_empty());
}

#[tokio::test]
async fn a_new_version_out_of_memory_is_rolled_back_with_the_reason() {
    let (_w, u) = rolled_back(
        Behaviour::Exits {
            after: Duration::from_millis(200),
            code: 137,
            oom: true,
        },
        false,
    )
    .await;
    assert_eq!(
        u["failure"]["summary"]["code"],
        "upgrade.new_version_stopped"
    );
    assert_eq!(u["failure"]["reason"]["code"], "upgrade.out_of_memory");
    assert!(u["failure"]["reason"]["args"]["freeBytes"].is_u64());
}

#[tokio::test]
async fn a_helper_that_crashes_puts_things_back_when_it_starts_again() {
    let mut w = world(Behaviour::Healthy(Duration::ZERO)).await;
    let (go, results) = run_helpers(&w, Some(Step::Stop));
    w.root.post_empty("/api/v1/updates/check").await;
    w.root
        .post("/api/v1/upgrade", json!({"version": "0.2.0"}))
        .await;
    let id = hand_over(&mut w).await;
    go.send(()).unwrap();
    eventually("the helper", async || {
        (!results.lock().unwrap().is_empty()).then_some(())
    })
    .await;
    assert!(
        results.lock().unwrap()[0]
            .as_ref()
            .unwrap_err()
            .contains("on purpose")
    );
    // Stopped and aside: nothing runs.
    let old = w.docker.container("icv-test-svc-previous").unwrap();
    assert_eq!(old.status, "exited");
    assert_eq!(old.restart_policy(), "no");
    // Docker starts the failed helper again; it puts the old one back.
    let mut o = HelperOptions::new(w.t.dir.path(), w.docker.socket());
    o.poll = Duration::from_millis(50);
    assert_eq!(helper::run(o, &id).await.unwrap(), Outcome::RolledBack);
    let c = w.docker.container(NAME).unwrap();
    assert_eq!(c.id, w.id);
    assert_eq!(c.status, "running");
    assert_eq!(c.restart_policy(), "unless-stopped");
    let runner = journal(&w).runner(&id).unwrap();
    assert_eq!(runner.attempts, 2);
    let w = restart(w, "0.1.0").await;
    settled(&w, &id).await;
    let u = w.root.get("/api/v1/upgrade").await.body["upgrade"].clone();
    assert_eq!(u["failure"]["summary"]["code"], "upgrade.interrupted");
    assert_eq!(u["failure"]["reason"]["code"], "upgrade.runner_failed");
}

#[tokio::test]
async fn a_helper_gone_for_good_is_finished_by_the_version_that_runs() {
    // It died after starting the new version, which came up: the new
    // version finishes the record as done.
    let mut w = world(Behaviour::Healthy(Duration::ZERO)).await;
    let (go, results) = run_helpers(&w, Some(Step::Start));
    w.root.post_empty("/api/v1/updates/check").await;
    w.root
        .post("/api/v1/upgrade", json!({"version": "0.2.0"}))
        .await;
    let id = hand_over(&mut w).await;
    go.send(()).unwrap();
    eventually("the helper", async || {
        (!results.lock().unwrap().is_empty()).then_some(())
    })
    .await;
    w.docker.set_exited("icv-test-svc-upgrade", 1, 3);
    let w = restart(w, "0.2.0").await;
    settled(&w, &id).await;
    let u = w.root.get("/api/v1/upgrade").await.body["upgrade"].clone();
    assert_eq!(u["state"], "succeeded");
    assert!(
        w.docker.container("icv-test-svc-previous").is_some(),
        "kept aside"
    );

    // It died after stopping the old version; someone starts the old
    // container again by hand: the old version finishes the record as
    // rolled back and takes its name back.
    let mut w = world(Behaviour::Healthy(Duration::ZERO)).await;
    let (go, results) = run_helpers(&w, Some(Step::Stop));
    w.root.post_empty("/api/v1/updates/check").await;
    w.root
        .post("/api/v1/upgrade", json!({"version": "0.2.0"}))
        .await;
    let id = hand_over(&mut w).await;
    go.send(()).unwrap();
    eventually("the helper", async || {
        (!results.lock().unwrap().is_empty()).then_some(())
    })
    .await;
    w.docker.set_exited("icv-test-svc-upgrade", 1, 3);
    w.docker.start_container("icv-test-svc-previous");
    let w = restart(w, "0.1.0").await;
    settled(&w, &id).await;
    let u = w.root.get("/api/v1/upgrade").await.body["upgrade"].clone();
    assert_eq!(u["state"], "rolled_back");
    assert_eq!(u["failure"]["reason"]["code"], "upgrade.runner_failed");
    let c = w.docker.container(NAME).unwrap();
    assert_eq!(c.id, w.id);
    assert_eq!(c.restart_policy(), "unless-stopped");
}

#[tokio::test]
async fn one_upgrade_at_a_time() {
    let w = world(Behaviour::Healthy(Duration::ZERO)).await;
    w.root.post_empty("/api/v1/updates/check").await;
    let (a, b) = tokio::join!(
        w.root.post("/api/v1/upgrade", json!({"version": "0.2.0"})),
        w.root.post("/api/v1/upgrade", json!({"version": "0.2.0"})),
    );
    let mut statuses = [a.status, b.status];
    statuses.sort_unstable();
    assert_eq!(statuses, [202, 409], "{} / {}", a.text, b.text);
    let refused = if a.status == 409 { &a } else { &b };
    assert_eq!(refused.code(), "upgrade.in_progress");
    let r = w
        .root
        .post("/api/v1/upgrade", json!({"version": "0.2.0"}))
        .await;
    assert_eq!(r.status, 409);
    // Only the available version, only by administrators.
    let r = w
        .root
        .post("/api/v1/upgrade", json!({"version": "0.3.0-beta.1"}))
        .await;
    assert_eq!(r.status, 409);
    let (bob, _) = w.t.user(&w.root, "bob", "user").await;
    let r = bob
        .post("/api/v1/upgrade", json!({"version": "0.2.0"}))
        .await;
    assert_eq!(r.status, 403);
    assert_eq!(r.code(), "auth.forbidden");
}

async fn qpkg_server(
    m: &icv_testkit::qpkg::FakeManager,
    token: &str,
    version: &str,
    dir: Option<tempfile::TempDir>,
    keys: Option<std::sync::Arc<icv_server::KeyRing>>,
) -> (TestServer, FakeGithub) {
    let gh = github();
    let manager = icv_server::updates::install::Manager {
        url: m.base(),
        token: token.to_owned(),
    };
    let set = |o: &mut icv_server::ServerOptions| {
        o.version = version.to_owned();
        o.updates.use_github_stand_in(&gh.base()).unwrap();
        o.updates.manager = Some(manager.clone());
        o.updates.watch_every = Duration::from_millis(100);
    };
    let t = match (dir, keys) {
        (Some(dir), Some(keys)) => {
            let catalog = icv_catalog::Catalog::open(dir.path().join("icloud-vault.db")).unwrap();
            let mut o = options(dir.path());
            set(&mut o);
            TestServer::run(dir, catalog, keys, o).await
        }
        _ => TestServer::start_with(set).await,
    };
    (t, gh)
}

#[tokio::test]
async fn upgrade_through_the_qnap_package() {
    use icv_testkit::qpkg::{FakeManager, ManagerOutcome};
    let m = FakeManager::start("shared-secret", ManagerOutcome::Succeeded);
    let (mut t, _gh) = qpkg_server(&m, "shared-secret", "0.1.0", None, None).await;
    let root = t.setup().await;
    let r = root.post_empty("/api/v1/updates/check").await;
    assert_eq!(r.body["install"]["mode"], "qpkg");
    let r = root
        .post("/api/v1/upgrade", json!({"version": "0.2.0"}))
        .await;
    assert_eq!(r.status, 202, "{}", r.text);
    assert_eq!(r.body["runner"], "qpkg");
    let j = Journal::new(t.dir.path());
    let id = eventually("the hand-over", async || {
        let id = j.latest()?;
        j.request(&id)?.handed_over_at.map(|_| id)
    })
    .await;
    let req = j.request(&id).unwrap();
    assert_eq!(req.download.done_bytes, 2000);
    assert!(req.backup.is_some());
    let calls = m.requests();
    assert!(calls.contains(&"GET /api/service/v1/info".to_owned()));
    assert!(calls.contains(&"POST /api/service/v1/upgrades".to_owned()));
    assert!(calls.contains(&format!("POST /api/service/v1/upgrades/{id}/proceed")));
    t.stop().await;
    let (dir, keys) = (t.dir, t.keys.clone());
    let (t, _gh) = qpkg_server(&m, "shared-secret", "0.2.0", Some(dir), Some(keys)).await;
    eventually("the record to be finished", async || j.settled(&id)).await;
    let root = t.client();
    root.sign_in("root", ROOT_PASSWORD).await;
    let u = root.get("/api/v1/upgrade").await.body["upgrade"].clone();
    assert_eq!(u["state"], "succeeded");
    assert_eq!(u["restartedAt"], "2026-11-24T05:01:00.000Z");
    assert!(
        audit_actions(&root)
            .await
            .contains(&"upgrade.done".to_owned())
    );
}

#[tokio::test]
async fn the_qnap_package_rolls_back_and_refuses_what_it_cannot_run() {
    use icv_testkit::qpkg::{FakeManager, ManagerOutcome};
    let m = FakeManager::start(
        "shared-secret",
        ManagerOutcome::RolledBack(json!({"reason": "health_timeout", "seconds": 120})),
    );
    // A wrong secret: the manager does not answer the service.
    let (t, _gh) = qpkg_server(&m, "wrong", "0.1.0", None, None).await;
    let root = t.setup().await;
    root.post_empty("/api/v1/updates/check").await;
    let r = root
        .post("/api/v1/upgrade", json!({"version": "0.2.0"}))
        .await;
    assert_eq!(r.status, 503);
    assert_eq!(r.code(), "upgrade.runner_unreachable");
    // A version the package cannot run.
    m.set_supported(">=0.1.0, <0.2.0");
    let (mut t, _gh) = qpkg_server(&m, "shared-secret", "0.1.0", None, None).await;
    let root = t.setup().await;
    root.post_empty("/api/v1/updates/check").await;
    let r = root
        .post("/api/v1/upgrade", json!({"version": "0.2.0"}))
        .await;
    assert_eq!(r.status, 409);
    assert_eq!(r.code(), "upgrade.package_too_old");
    // Rolled back by the package.
    m.set_supported(">=0.1.0, <1.0.0");
    let r = root
        .post("/api/v1/upgrade", json!({"version": "0.2.0"}))
        .await;
    assert_eq!(r.status, 202, "{}", r.text);
    let j = Journal::new(t.dir.path());
    let id = eventually("the hand-over", async || {
        let id = j.latest()?;
        j.request(&id)?.handed_over_at.map(|_| id)
    })
    .await;
    t.stop().await;
    let (dir, keys) = (t.dir, t.keys.clone());
    let (t, _gh) = qpkg_server(&m, "shared-secret", "0.1.0", Some(dir), Some(keys)).await;
    eventually("the record to be finished", async || j.settled(&id)).await;
    let root = t.client();
    root.sign_in("root", ROOT_PASSWORD).await;
    let u = root.get("/api/v1/upgrade").await.body["upgrade"].clone();
    assert_eq!(u["state"], "rolled_back");
    assert_eq!(u["failure"]["summary"]["code"], "upgrade.health_timeout");
    assert_eq!(u["failure"]["summary"]["args"]["seconds"], 120);
}

#[tokio::test]
async fn syncs_pause_for_the_upgrade_and_continue_afterwards() {
    use icv_testkit::{AppleAccount, Fake};
    let fake = Fake::start();
    fake.add_photos(0, 40);
    fake.add_apple_account(AppleAccount::new("ann@example.invalid", "apple password 1"));
    fake.state.lock().unwrap().download_delay_ms = 150;
    let gh = github();
    let docker = FakeDocker::start();
    docker.add_local_image(FakeImage::service(
        A,
        "0.1.0",
        Behaviour::Healthy(Duration::ZERO),
    ));
    docker.publish(FakeImage::service(
        B,
        "0.2.0",
        Behaviour::Healthy(Duration::ZERO),
    ));
    let id = Arc::new(Mutex::new(String::new()));
    let (d2, id2, g2) = (docker.clone(), id.clone(), gh.clone());
    let mut t = TestServer::with_fake(&fake, move |o| {
        let data = o.data_dir.display().to_string();
        let c = d2.add_running(NAME, A, &[&format!("/host/vault:{data}")], &[]);
        *id2.lock().unwrap() = c.clone();
        tune(o, &g2, &d2, &c, "0.1.0");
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
    eventually("downloading", async || {
        let p = root.get(&path).await.body["sync"].clone();
        (p["stage"] == "downloading" && p["done"].as_u64().unwrap_or(0) > 0).then_some(())
    })
    .await;
    let w = World {
        t,
        gh: gh.clone(),
        docker: docker.clone(),
        root: root.clone(),
        id: id.lock().unwrap().clone(),
    };
    let (go, results) = run_helpers(&w, None);
    w.root.post_empty("/api/v1/updates/check").await;
    let r = w
        .root
        .post("/api/v1/upgrade", json!({"version": "0.2.0"}))
        .await;
    assert_eq!(r.status, 202, "{}", r.text);
    let j = journal(&w);
    let upgrade = eventually("the hand-over", async || {
        let id = j.latest()?;
        j.request(&id)?.handed_over_at.map(|_| id)
    })
    .await;
    let req = j.request(&upgrade).unwrap();
    assert_eq!(req.paused_accounts.len(), 1, "{:?}", req.log);
    assert_eq!(req.paused_accounts[0].id, account);
    assert_eq!(w.root.get(&path).await.body["sync"]["state"], "paused");
    let u = w.root.get("/api/v1/upgrade").await.body["upgrade"].clone();
    assert_eq!(u["pausedAccounts"][0]["id"], account.as_str());
    // The container stops (the run is interrupted at a safe point).
    t = w.t;
    t.stop().await;
    go.send(()).unwrap();
    eventually("the helper", async || {
        (!results.lock().unwrap().is_empty()).then_some(())
    })
    .await;
    assert_eq!(results.lock().unwrap()[0], Ok(Outcome::Succeeded));
    fake.state.lock().unwrap().download_delay_ms = 0;
    let container = id.lock().unwrap().clone();
    let t = t
        .restart(&fake, |o| tune(o, &gh, &docker, &container, "0.2.0"))
        .await;
    let root = t.client();
    root.sign_in("root", ROOT_PASSWORD).await;
    eventually("the record to be finished", async || j.settled(&upgrade)).await;
    // The sync goes on in a new run, which finishes.
    let runs = eventually("a new run", async || {
        let runs = root.get(&format!("{path}/runs")).await.body["items"].clone();
        let list = runs.as_array()?.clone();
        list.iter()
            .any(|r| r["id"] != first_run.as_str() && r["status"] == "succeeded")
            .then_some(list)
    })
    .await;
    assert!(runs.len() >= 2, "{runs:?}");
}
