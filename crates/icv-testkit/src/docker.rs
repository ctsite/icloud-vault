//! A stand-in for the Docker Engine API on a Unix socket: containers and
//! images held in memory, with the calls an upgrade makes (inspect, pull,
//! create, start, stop, rename, update, remove, logs, list by label).
//!
//! What a container does once started depends on its image's
//! [`Behaviour`]: it passes its health check after a while, never passes
//! it, or stops (optionally killed for want of memory). A test can be told
//! when a container starts ([`FakeDocker::on_start`]), to run the upgrade
//! helper in-process when its container starts.

use std::collections::HashMap;
use std::convert::Infallible;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use http_body_util::{BodyExt, Full};
use hyper::body::Bytes;
use hyper::server::conn::http1;
use hyper::service::service_fn;
use hyper::{Request, Response};
use hyper_util::rt::TokioIo;
use serde_json::{Map, Value, json};

/// What a container of an image does once started.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Behaviour {
    /// Passes its health check this long after starting.
    Healthy(Duration),
    /// Runs, but never passes its health check.
    NeverHealthy,
    /// Stops this long after starting, with this exit code.
    Exits {
        after: Duration,
        code: i64,
        oom: bool,
    },
    /// Runs without a health check (the helper).
    Runs,
}

/// An image the fake registry can serve, or that is already local.
#[derive(Debug, Clone)]
pub struct FakeImage {
    /// `repository@sha256:...`.
    pub reference: String,
    /// `sha256:...` (the local id).
    pub id: String,
    pub config: Value,
    pub behaviour: Behaviour,
    pub size: u64,
}

impl FakeImage {
    /// An image of the service, as the Dockerfile makes it.
    pub fn service(reference: &str, version: &str, behaviour: Behaviour) -> Self {
        let id = format!("sha256:{}", hex64(reference.as_bytes()));
        Self {
            reference: reference.to_owned(),
            id,
            config: json!({
                "Env": ["PATH=/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin",
                        "ICV_DATA_DIR=/data", "PUID=1000", "PGID=1000"],
                "Cmd": ["serve"],
                "Entrypoint": ["/sbin/tini", "--", "/usr/local/bin/docker-entrypoint"],
                "Labels": {"org.opencontainers.image.version": version},
                "ExposedPorts": {"8484/tcp": {}, "8485/tcp": {}},
                "Volumes": {"/data": {}, "/cache": {}},
                "Healthcheck": {"Test": ["CMD", "icloud-vault", "healthcheck"]},
                "User": "",
                "WorkingDir": "",
            }),
            behaviour,
            size: 230_000_000,
        }
    }
}

/// A container.
#[derive(Debug, Clone)]
pub struct FakeContainer {
    pub id: String,
    pub name: String,
    pub image_id: String,
    /// `Config` as created (merged with the image's).
    pub config: Value,
    pub host_config: Value,
    pub networks: Value,
    /// `created`, `running`, `exited`.
    pub status: String,
    pub started: Option<Instant>,
    pub exit_code: i64,
    pub oom: bool,
    pub restart_count: u64,
    pub behaviour: Behaviour,
    pub logs: Vec<String>,
}

impl FakeContainer {
    pub fn label(&self, key: &str) -> Option<&str> {
        self.config.pointer(&format!("/Labels/{key}"))?.as_str()
    }

    pub fn restart_policy(&self) -> String {
        self.host_config
            .pointer("/RestartPolicy/Name")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_owned()
    }

    pub fn env(&self) -> Vec<String> {
        self.config
            .get("Env")
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(Value::as_str)
                    .map(str::to_owned)
                    .collect()
            })
            .unwrap_or_default()
    }
}

type StartHook = Arc<dyn Fn(FakeContainer) + Send + Sync>;

#[derive(Default)]
struct World {
    containers: Vec<FakeContainer>,
    images: HashMap<String, FakeImage>,
    registry: HashMap<String, FakeImage>,
    /// Pulls of these references fail.
    failing_pulls: Vec<String>,
    calls: Vec<String>,
}

impl World {
    fn find(&self, key: &str) -> Option<usize> {
        let key = key.trim_start_matches('/');
        self.containers
            .iter()
            .position(|c| c.id == key || c.name == key)
            .or_else(|| {
                (key.len() >= 12)
                    .then(|| self.containers.iter().position(|c| c.id.starts_with(key)))
                    .flatten()
            })
    }

    fn image(&self, key: &str) -> Option<&FakeImage> {
        self.images
            .values()
            .find(|i| i.id == key || i.reference == key)
    }

    /// Moves time forward for a container: its behaviour decides.
    fn tick(&mut self, i: usize) {
        let c = &mut self.containers[i];
        if c.status != "running" {
            return;
        }
        if let (Behaviour::Exits { after, code, oom }, Some(t)) = (c.behaviour, c.started)
            && t.elapsed() >= after
        {
            c.status = "exited".into();
            c.exit_code = code;
            c.oom = oom;
            c.logs.push("Updating the database structure".into());
            if oom {
                c.logs.push("Killed".into());
            }
        }
    }
}

/// The stand-in.
#[derive(Clone)]
pub struct FakeDocker {
    pub socket: PathBuf,
    world: Arc<Mutex<World>>,
    hook: Arc<Mutex<Option<StartHook>>>,
    _dir: Arc<tempdir::Dir>,
}

mod tempdir {
    use std::path::{Path, PathBuf};

    /// A folder removed when dropped.
    pub struct Dir(pub PathBuf);

    impl Dir {
        pub fn new() -> Self {
            let mut name = [0u8; 8];
            getrandom::fill(&mut name).expect("randomness");
            let p = std::env::temp_dir().join(format!(
                "icv-docker-{}",
                name.iter().map(|b| format!("{b:02x}")).collect::<String>()
            ));
            std::fs::create_dir_all(&p).expect("a temporary folder");
            Self(p)
        }

        pub fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
}

fn hex64(seed: &[u8]) -> String {
    use sha1::Digest;
    let a = sha1::Sha1::digest(seed);
    let b = sha1::Sha1::digest(a);
    let mut out = String::new();
    for x in a.iter().chain(b.iter()).take(32) {
        out.push_str(&format!("{x:02x}"));
    }
    out
}

fn random_id() -> String {
    let mut b = [0u8; 16];
    getrandom::fill(&mut b).expect("randomness");
    hex64(&b)
}

impl FakeDocker {
    /// Starts on a socket in a new temporary folder.
    pub fn start() -> Self {
        let dir = tempdir::Dir::new();
        let socket = dir.path().join("docker.sock");
        let world = Arc::new(Mutex::new(World::default()));
        let hook: Arc<Mutex<Option<StartHook>>> = Arc::new(Mutex::new(None));
        let (tx, rx) = std::sync::mpsc::channel();
        let (w2, h2, s2) = (world.clone(), hook.clone(), socket.clone());
        std::thread::spawn(move || {
            let rt = tokio::runtime::Builder::new_multi_thread()
                .worker_threads(2)
                .enable_all()
                .build()
                .expect("a runtime");
            rt.block_on(async move {
                let listener = tokio::net::UnixListener::bind(&s2).expect("a socket");
                tx.send(()).expect("the caller waits");
                loop {
                    let Ok((stream, _)) = listener.accept().await else {
                        continue;
                    };
                    let (w3, h3) = (w2.clone(), h2.clone());
                    tokio::spawn(async move {
                        let svc = service_fn(move |req: Request<hyper::body::Incoming>| {
                            let (w4, h4) = (w3.clone(), h3.clone());
                            async move { Ok::<_, Infallible>(handle(&w4, &h4, req).await) }
                        });
                        let _ = http1::Builder::new()
                            .serve_connection(TokioIo::new(stream), svc)
                            .await;
                    });
                }
            });
        });
        rx.recv().expect("the socket is ready");
        Self {
            socket,
            world,
            hook,
            _dir: Arc::new(dir),
        }
    }

    pub fn socket(&self) -> &Path {
        &self.socket
    }

    /// Makes an image available for pulling.
    pub fn publish(&self, image: FakeImage) {
        self.world
            .lock()
            .expect("not poisoned")
            .registry
            .insert(image.reference.clone(), image);
    }

    /// Makes an image local already.
    pub fn add_local_image(&self, image: FakeImage) {
        self.world
            .lock()
            .expect("not poisoned")
            .images
            .insert(image.reference.clone(), image);
    }

    pub fn fail_pull(&self, reference: &str) {
        self.world
            .lock()
            .expect("not poisoned")
            .failing_pulls
            .push(reference.to_owned());
    }

    /// Adds a running container of a local image (the service, as
    /// installed), with `binds` (`source:destination`); returns its id.
    pub fn add_running(
        &self,
        name: &str,
        image_reference: &str,
        binds: &[&str],
        env: &[&str],
    ) -> String {
        let mut w = self.world.lock().expect("not poisoned");
        let image = w
            .image(image_reference)
            .cloned()
            .expect("the image is local");
        let mut config = image.config.clone();
        if let Some(list) = config.get_mut("Env").and_then(Value::as_array_mut) {
            for e in env {
                list.push(Value::from(*e));
            }
        }
        let id = random_id();
        config["Hostname"] = Value::from(&id[..12]);
        config["Image"] = Value::from(image_reference);
        w.containers.push(FakeContainer {
            id: id.clone(),
            name: name.to_owned(),
            image_id: image.id.clone(),
            config,
            host_config: json!({
                "Binds": binds,
                "RestartPolicy": {"Name": "unless-stopped", "MaximumRetryCount": 0},
                "NetworkMode": "icv-test-net",
                "NanoCpus": 2_000_000_000u64,
                "Memory": 4_294_967_296u64,
            }),
            networks: json!({"icv-test-net": {"Aliases": [name, &id[..12]], "MacAddress": "02:42:ac:11:00:02"}}),
            status: "running".into(),
            started: Some(Instant::now() - Duration::from_secs(3600)),
            exit_code: 0,
            oom: false,
            restart_count: 0,
            behaviour: Behaviour::Healthy(Duration::ZERO),
            logs: vec!["the website is served over HTTP".into()],
        });
        id
    }

    /// Called with each container when it starts.
    pub fn on_start(&self, f: impl Fn(FakeContainer) + Send + Sync + 'static) {
        *self.hook.lock().expect("not poisoned") = Some(Arc::new(f));
    }

    pub fn containers(&self) -> Vec<FakeContainer> {
        let mut w = self.world.lock().expect("not poisoned");
        for i in 0..w.containers.len() {
            w.tick(i);
        }
        w.containers.clone()
    }

    pub fn container(&self, name: &str) -> Option<FakeContainer> {
        self.containers().into_iter().find(|c| c.name == name)
    }

    /// Sets a container's state from the outside (a crashed helper).
    pub fn set_exited(&self, name: &str, code: i64, restarts: u64) {
        let mut w = self.world.lock().expect("not poisoned");
        if let Some(i) = w.find(name) {
            let c = &mut w.containers[i];
            c.status = "exited".into();
            c.exit_code = code;
            c.restart_count = restarts;
        }
    }

    /// Starts a stopped container from the outside (`docker start`).
    pub fn start_container(&self, name: &str) {
        let mut w = self.world.lock().expect("not poisoned");
        if let Some(i) = w.find(name) {
            let c = &mut w.containers[i];
            c.status = "running".into();
            c.started = Some(Instant::now());
        }
    }

    pub fn has_image(&self, reference: &str) -> bool {
        self.world
            .lock()
            .expect("not poisoned")
            .images
            .contains_key(reference)
    }

    /// The calls made, `METHOD /path`.
    pub fn calls(&self) -> Vec<String> {
        self.world.lock().expect("not poisoned").calls.clone()
    }
}

fn reply(status: u16, body: Value) -> Response<Full<Bytes>> {
    let text = if body.is_null() {
        String::new()
    } else {
        body.to_string()
    };
    let mut r = Response::new(Full::new(Bytes::from(text)));
    *r.status_mut() = hyper::StatusCode::from_u16(status).expect("a status");
    r.headers_mut()
        .insert("content-type", "application/json".parse().expect("a value"));
    r
}

fn not_found(what: &str) -> Response<Full<Bytes>> {
    reply(404, json!({ "message": format!("No such {what}") }))
}

fn query(uri: &hyper::Uri, key: &str) -> Option<String> {
    uri.query()?.split('&').find_map(|kv| {
        let (k, v) = kv.split_once('=')?;
        (k == key).then(|| percent_decode(v))
    })
}

fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        let hex = (b[i] == b'%' && i + 2 < b.len())
            .then(|| std::str::from_utf8(&b[i + 1..i + 3]).ok())
            .flatten()
            .and_then(|h| u8::from_str_radix(h, 16).ok());
        if let Some(v) = hex {
            out.push(v);
            i += 3;
        } else {
            out.push(if b[i] == b'+' { b' ' } else { b[i] });
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn inspect(c: &FakeContainer) -> Value {
    let health = match c.behaviour {
        Behaviour::Runs => None,
        Behaviour::NeverHealthy => Some("starting"),
        Behaviour::Healthy(after) => Some(if c.started.is_some_and(|t| t.elapsed() >= after) {
            "healthy"
        } else {
            "starting"
        }),
        Behaviour::Exits { .. } => Some("starting"),
    };
    let mut state = json!({
        "Status": c.status,
        "Running": c.status == "running",
        "Restarting": false,
        "OOMKilled": c.oom,
        "ExitCode": c.exit_code,
    });
    if let Some(h) = health
        && c.config
            .pointer("/Healthcheck/Test/0")
            .and_then(Value::as_str)
            != Some("NONE")
    {
        state["Health"] = json!({ "Status": h });
    }
    let mounts: Vec<Value> = c
        .host_config
        .get("Binds")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(Value::as_str)
                .map(|b| {
                    let mut p = b.split(':');
                    let src = p.next().unwrap_or("");
                    let dst = p.next().unwrap_or("");
                    if src.starts_with('/') {
                        json!({"Type": "bind", "Source": src, "Destination": dst, "RW": true})
                    } else {
                        json!({"Type": "volume", "Name": src, "Source": format!("/var/lib/docker/volumes/{src}/_data"), "Destination": dst, "RW": true})
                    }
                })
                .collect()
        })
        .unwrap_or_default();
    json!({
        "Id": c.id,
        "Name": format!("/{}", c.name),
        "Image": c.image_id,
        "Config": c.config,
        "HostConfig": c.host_config,
        "Mounts": mounts,
        "NetworkSettings": {"Networks": c.networks},
        "State": state,
        "RestartCount": c.restart_count,
    })
}

async fn handle(
    world: &Arc<Mutex<World>>,
    hook: &Arc<Mutex<Option<StartHook>>>,
    req: Request<hyper::body::Incoming>,
) -> Response<Full<Bytes>> {
    let method = req.method().as_str().to_owned();
    let uri = req.uri().clone();
    let path = uri
        .path()
        .strip_prefix("/v1.44")
        .unwrap_or(uri.path())
        .to_owned();
    let body: Value = req
        .into_body()
        .collect()
        .await
        .ok()
        .and_then(|b| serde_json::from_slice(&b.to_bytes()).ok())
        .unwrap_or(Value::Null);
    let decoded: Vec<String> = path
        .trim_start_matches('/')
        .split('/')
        .map(percent_decode)
        .collect();
    let parts: Vec<&str> = decoded.iter().map(String::as_str).collect();
    let mut started: Option<FakeContainer> = None;
    let response = {
        let mut w = world.lock().expect("not poisoned");
        w.calls.push(format!("{method} {path}"));
        match (method.as_str(), parts.as_slice()) {
            ("GET", ["_ping"]) => reply(200, Value::Null),
            ("GET", ["version"]) => reply(200, json!({"Version": "27.1.2", "ApiVersion": "1.46"})),
            ("GET", ["containers", "json"]) => {
                let filters = query(&uri, "filters")
                    .and_then(|f| serde_json::from_str::<Value>(&f).ok())
                    .unwrap_or(Value::Null);
                let labels: Vec<String> = filters
                    .get("label")
                    .and_then(Value::as_array)
                    .map(|a| {
                        a.iter()
                            .filter_map(Value::as_str)
                            .map(str::to_owned)
                            .collect()
                    })
                    .unwrap_or_default();
                for i in 0..w.containers.len() {
                    w.tick(i);
                }
                let list: Vec<Value> = w
                    .containers
                    .iter()
                    .filter(|c| {
                        labels.iter().all(|l| {
                            let (k, v) = l.split_once('=').unwrap_or((l, ""));
                            c.label(k).is_some_and(|x| v.is_empty() || x == v)
                        })
                    })
                    .map(|c| {
                        json!({"Id": c.id, "Names": [format!("/{}", c.name)], "State": c.status,
                               "Labels": c.config.get("Labels").cloned().unwrap_or(json!({}))})
                    })
                    .collect();
                reply(200, Value::Array(list))
            }
            ("GET", ["containers", key, "json"]) => match w.find(key) {
                Some(i) => {
                    w.tick(i);
                    reply(200, inspect(&w.containers[i]))
                }
                None => not_found("container"),
            },
            ("GET", ["containers", key, "logs"]) => match w.find(key) {
                Some(i) => {
                    let mut out = Vec::new();
                    for l in &w.containers[i].logs {
                        let line = format!("{l}\n");
                        out.extend_from_slice(&[2, 0, 0, 0]);
                        out.extend_from_slice(
                            &u32::try_from(line.len()).unwrap_or(0).to_be_bytes(),
                        );
                        out.extend_from_slice(line.as_bytes());
                    }
                    let mut r = Response::new(Full::new(Bytes::from(out)));
                    *r.status_mut() = hyper::StatusCode::OK;
                    r
                }
                None => not_found("container"),
            },
            ("GET", ["images", rest @ ..]) if rest.last() == Some(&"json") => {
                let key = percent_decode(&rest[..rest.len() - 1].join("/"));
                match w.image(&key) {
                    Some(i) => reply(
                        200,
                        json!({"Id": i.id, "RepoDigests": [i.reference], "Config": i.config, "Size": i.size}),
                    ),
                    None => not_found("image"),
                }
            }
            ("POST", ["images", "create"]) => {
                let from = query(&uri, "fromImage").unwrap_or_default();
                if w.failing_pulls.contains(&from) {
                    let lines = format!(
                        "{}\n{}\n",
                        json!({"status": "Pulling from ctsite/icloud-vault", "id": "x"}),
                        json!({"error": "Get \"https://ghcr.io/v2/\": dial tcp: lookup ghcr.io: no such host"})
                    );
                    let mut r = Response::new(Full::new(Bytes::from(lines)));
                    *r.status_mut() = hyper::StatusCode::OK;
                    r
                } else {
                    match w.registry.get(&from).cloned() {
                        Some(img) => {
                            let half = img.size / 2;
                            let lines = [
                                json!({"status": "Pulling fs layer", "id": "l1"}),
                                json!({"status": "Downloading", "id": "l1", "progressDetail": {"current": half / 2, "total": half}}),
                                json!({"status": "Downloading", "id": "l2", "progressDetail": {"current": 1, "total": img.size - half}}),
                                json!({"status": "Download complete", "id": "l1", "progressDetail": {}}),
                                json!({"status": "Download complete", "id": "l2", "progressDetail": {}}),
                                json!({"status": format!("Digest: {}", img.reference.split('@').nth(1).unwrap_or(""))}),
                            ];
                            w.images.insert(img.reference.clone(), img);
                            let text: String = lines.iter().map(|l| format!("{l}\n")).collect();
                            let mut r = Response::new(Full::new(Bytes::from(text)));
                            *r.status_mut() = hyper::StatusCode::OK;
                            r
                        }
                        None => reply(404, json!({"message": "manifest unknown"})),
                    }
                }
            }
            ("POST", ["containers", "create"]) => {
                let name = query(&uri, "name").unwrap_or_else(|| random_id()[..8].to_owned());
                if w.find(&name).is_some() {
                    reply(
                        409,
                        json!({"message": format!("Conflict. The container name \"/{name}\" is already in use")}),
                    )
                } else {
                    let image_ref = body.get("Image").and_then(Value::as_str).unwrap_or("");
                    match w.image(image_ref).cloned() {
                        None => not_found("image"),
                        Some(img) => {
                            let mut config = img.config.clone();
                            let cfg = config.as_object_mut().expect("an object");
                            for (k, v) in body.as_object().cloned().unwrap_or_default() {
                                if k == "HostConfig" || k == "NetworkingConfig" {
                                    continue;
                                }
                                if k == "Labels" {
                                    let mut l: Map<String, Value> = cfg
                                        .get("Labels")
                                        .and_then(Value::as_object)
                                        .cloned()
                                        .unwrap_or_default();
                                    for (lk, lv) in v.as_object().cloned().unwrap_or_default() {
                                        l.insert(lk, lv);
                                    }
                                    cfg.insert(k, l.into());
                                } else if k == "Env" {
                                    let mut e: Vec<Value> = cfg
                                        .get("Env")
                                        .and_then(Value::as_array)
                                        .cloned()
                                        .unwrap_or_default();
                                    for item in v.as_array().cloned().unwrap_or_default() {
                                        let key = item
                                            .as_str()
                                            .and_then(|s| s.split('=').next())
                                            .unwrap_or("")
                                            .to_owned();
                                        e.retain(|x| {
                                            x.as_str().and_then(|s| s.split('=').next())
                                                != Some(key.as_str())
                                        });
                                        e.push(item);
                                    }
                                    cfg.insert(k, e.into());
                                } else {
                                    cfg.insert(k, v);
                                }
                            }
                            let id = random_id();
                            cfg.entry("Hostname").or_insert(Value::from(&id[..12]));
                            let helper =
                                body.pointer("/Healthcheck/Test/0").and_then(Value::as_str)
                                    == Some("NONE");
                            let networks = body
                                .pointer("/NetworkingConfig/EndpointsConfig")
                                .cloned()
                                .unwrap_or(json!({}));
                            w.containers.push(FakeContainer {
                                id: id.clone(),
                                name,
                                image_id: img.id.clone(),
                                config,
                                host_config: body.get("HostConfig").cloned().unwrap_or(json!({})),
                                networks,
                                status: "created".into(),
                                started: None,
                                exit_code: 0,
                                oom: false,
                                restart_count: 0,
                                behaviour: if helper {
                                    Behaviour::Runs
                                } else {
                                    img.behaviour
                                },
                                logs: Vec::new(),
                            });
                            reply(201, json!({"Id": id, "Warnings": []}))
                        }
                    }
                }
            }
            ("POST", ["containers", key, action]) => match w.find(key) {
                None => not_found("container"),
                Some(i) => match *action {
                    "start" => {
                        let c = &mut w.containers[i];
                        if c.status == "running" {
                            reply(304, Value::Null)
                        } else {
                            c.status = "running".into();
                            c.started = Some(Instant::now());
                            c.exit_code = 0;
                            c.oom = false;
                            started = Some(c.clone());
                            reply(204, Value::Null)
                        }
                    }
                    "stop" => {
                        let c = &mut w.containers[i];
                        if c.status == "running" {
                            c.status = "exited".into();
                            c.exit_code = 0;
                            reply(204, Value::Null)
                        } else {
                            reply(304, Value::Null)
                        }
                    }
                    "rename" => {
                        let new = query(&uri, "name").unwrap_or_default();
                        if w.find(&new).is_some_and(|j| j != i) {
                            reply(409, json!({"message": "name in use"}))
                        } else {
                            w.containers[i].name = new;
                            reply(204, Value::Null)
                        }
                    }
                    "update" => {
                        if let Some(p) = body.get("RestartPolicy") {
                            w.containers[i].host_config["RestartPolicy"] = p.clone();
                        }
                        reply(200, json!({"Warnings": []}))
                    }
                    _ => reply(404, json!({"message": "page not found"})),
                },
            },
            ("DELETE", ["containers", key]) => match w.find(key) {
                None => not_found("container"),
                Some(i) => {
                    w.tick(i);
                    if w.containers[i].status == "running" {
                        reply(
                            409,
                            json!({"message": "You cannot remove a running container"}),
                        )
                    } else {
                        w.containers.remove(i);
                        reply(204, Value::Null)
                    }
                }
            },
            _ => reply(404, json!({"message": "page not found"})),
        }
    };
    if let Some(c) = started {
        let f = hook.lock().expect("not poisoned").clone();
        if let Some(f) = f {
            f(c);
        }
    }
    response
}
