//! A stand-in for the QNAP package's manager, speaking the service's side
//! of docs/package-manager-protocol.md on a loopback port. It does not
//! touch any container: it moves its jobs (upgrades and port changes)
//! through their states as the service polls, and ends them as the test
//! chooses.

use std::convert::Infallible;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};

use http_body_util::{BodyExt, Full};
use hyper::body::Bytes;
use hyper::server::conn::http1;
use hyper::service::service_fn;
use hyper::{Request, Response};
use hyper_util::rt::TokioIo;
use serde_json::{Map, Value, json};

/// How the replacement ends.
#[derive(Debug, Clone, PartialEq)]
pub enum ManagerOutcome {
    Succeeded,
    /// Rolled back, with the `failure` object the protocol defines.
    RolledBack(Value),
}

struct Job {
    id: String,
    state: String,
    step: String,
    polls: u32,
    log: Vec<String>,
}

/// The network as the package configured it (`GET /network`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FakeNetwork {
    /// `nas` or `own`.
    pub mode: String,
    /// With `own`: `fixed` or `dhcp`.
    pub addressing: Option<String>,
    pub http_port: u16,
    pub https_port: u16,
    pub nas_http_port: Option<u16>,
    pub nas_https_port: Option<u16>,
}

impl FakeNetwork {
    /// The NAS's address, both sides the same numbers.
    pub fn nas(http: u16, https: u16) -> Self {
        Self::mapped(http, https, http, https)
    }

    /// The NAS's address with the NAS side as given.
    pub fn mapped(http: u16, https: u16, nas_http: u16, nas_https: u16) -> Self {
        Self {
            mode: "nas".into(),
            addressing: None,
            http_port: http,
            https_port: https,
            nas_http_port: Some(nas_http),
            nas_https_port: Some(nas_https),
        }
    }

    /// Its own address.
    pub fn own(http: u16, https: u16, addressing: &str) -> Self {
        Self {
            mode: "own".into(),
            addressing: Some(addressing.to_owned()),
            http_port: http,
            https_port: https,
            nas_http_port: None,
            nas_https_port: None,
        }
    }

    fn ports(&self) -> Value {
        json!({
            "httpPort": self.http_port,
            "httpsPort": self.https_port,
            "nasHttpPort": self.nas_http_port,
            "nasHttpsPort": self.nas_https_port,
        })
    }

    fn view(&self) -> Value {
        json!({
            "mode": self.mode,
            "addressing": self.addressing,
            "httpPort": self.http_port,
            "httpsPort": self.https_port,
            "nasHttpPort": self.nas_http_port,
            "nasHttpsPort": self.nas_https_port,
            "minPort": 1,
            "maxPort": 65535,
            "minNasPort": 1024,
        })
    }

    /// The network after the service's ports become `http` and `https`: a
    /// NAS side that was the same number follows, another one stays.
    pub fn after(&self, http: u16, https: u16) -> Self {
        let follow = |service: u16, nas: Option<u16>, new: u16| match nas {
            Some(n) if n == service => Some(new),
            other => other,
        };
        Self {
            mode: self.mode.clone(),
            addressing: self.addressing.clone(),
            http_port: http,
            https_port: https,
            nas_http_port: follow(self.http_port, self.nas_http_port, http),
            nas_https_port: follow(self.https_port, self.nas_https_port, https),
        }
    }
}

/// Something on the NAS that uses a port.
#[derive(Debug, Clone)]
struct Taken {
    port: u16,
    by: String,
    name: Option<String>,
}

struct PortJob {
    id: String,
    state: String,
    step: Option<String>,
    polls: u32,
    from: FakeNetwork,
    to: FakeNetwork,
    stopped_at: Option<String>,
    restarted_at: Option<String>,
    failure: Option<Value>,
    log: Vec<String>,
}

impl PortJob {
    fn view(&self) -> Value {
        json!({
            "id": self.id,
            "state": self.state,
            "step": self.step,
            "stepStartedAt": "2026-11-28T03:02:41Z",
            "from": self.from.ports(),
            "to": self.to.ports(),
            "stoppedAt": self.stopped_at,
            "restartedAt": self.restarted_at,
            "failure": self.failure,
            "log": self.log,
        })
    }

    fn active(&self) -> bool {
        matches!(self.state.as_str(), "ready" | "running")
    }
}

struct State {
    token: String,
    supported: String,
    manager: String,
    capabilities: Option<Vec<String>>,
    outcome: ManagerOutcome,
    jobs: Vec<Job>,
    network: FakeNetwork,
    taken: Vec<Taken>,
    busy: bool,
    ports_outcome: ManagerOutcome,
    /// A running port change stays running (the container is "being
    /// recreated") until released.
    hold_ports: bool,
    /// `proceed` of a port change answers `409 wrong_state` (as when the
    /// manager gave up waiting for it).
    refuse_proceed: bool,
    port_jobs: Vec<PortJob>,
    requests: Vec<String>,
    bodies: Vec<(String, Value)>,
}

#[derive(Clone)]
pub struct FakeManager {
    pub addr: SocketAddr,
    state: Arc<Mutex<State>>,
}

impl FakeManager {
    /// Starts with the shared `token`; runs images `>=0.1.0, <1.0.0`, can
    /// change ports, and serves on the NAS's address with 8484 and 8485 on
    /// both sides.
    pub fn start(token: &str, outcome: ManagerOutcome) -> Self {
        let state = Arc::new(Mutex::new(State {
            token: token.to_owned(),
            supported: ">=0.1.0, <1.0.0".into(),
            manager: "1.2.0".into(),
            capabilities: Some(vec!["ports".into()]),
            outcome,
            jobs: Vec::new(),
            network: FakeNetwork::nas(8484, 8485),
            taken: Vec::new(),
            busy: false,
            ports_outcome: ManagerOutcome::Succeeded,
            hold_ports: false,
            refuse_proceed: false,
            port_jobs: Vec::new(),
            requests: Vec::new(),
            bodies: Vec::new(),
        }));
        let (tx, rx) = std::sync::mpsc::channel();
        let st = state.clone();
        std::thread::spawn(move || {
            let rt = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .expect("a runtime");
            rt.block_on(async move {
                let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
                    .await
                    .expect("a port");
                tx.send(listener.local_addr().expect("an address"))
                    .expect("the caller waits");
                loop {
                    let Ok((stream, _)) = listener.accept().await else {
                        continue;
                    };
                    let st = st.clone();
                    tokio::spawn(async move {
                        let svc = service_fn(move |req: Request<hyper::body::Incoming>| {
                            let st = st.clone();
                            async move { Ok::<_, Infallible>(answer(&st, req).await) }
                        });
                        let _ = http1::Builder::new()
                            .serve_connection(TokioIo::new(stream), svc)
                            .await;
                    });
                }
            });
        });
        let addr = rx.recv().expect("the server started");
        Self { addr, state }
    }

    fn with<T>(&self, f: impl FnOnce(&mut State) -> T) -> T {
        f(&mut self.state.lock().expect("not poisoned"))
    }

    /// The base URL the service is given.
    pub fn base(&self) -> String {
        format!("http://{}/api/service/v1", self.addr)
    }

    pub fn set_supported(&self, range: &str) {
        self.with(|s| range.clone_into(&mut s.supported));
    }

    /// The package's own version (`manager` in `GET /info`).
    pub fn set_version(&self, version: &str) {
        self.with(|s| version.clone_into(&mut s.manager));
    }

    /// What `GET /info` lists in `capabilities`; `None` leaves the field
    /// out, as a manager from before port changes does.
    pub fn set_capabilities(&self, capabilities: Option<&[&str]>) {
        self.with(|s| {
            s.capabilities = capabilities.map(|c| c.iter().map(|x| (*x).to_owned()).collect());
        });
    }

    /// The network the package configured.
    pub fn set_network(&self, network: FakeNetwork) {
        self.with(|s| s.network = network);
    }

    pub fn network(&self) -> FakeNetwork {
        self.with(|s| s.network.clone())
    }

    /// Something on the NAS uses `port`: `by` is `qts`, `container` or
    /// `program`.
    pub fn take_port(&self, port: u16, by: &str, name: Option<&str>) {
        self.with(|s| {
            s.taken.push(Taken {
                port,
                by: by.to_owned(),
                name: name.map(str::to_owned),
            });
        });
    }

    /// Another job runs in the package (its own apply, for example).
    pub fn set_busy(&self, busy: bool) {
        self.with(|s| s.busy = busy);
    }

    /// How port changes end.
    pub fn set_ports_outcome(&self, outcome: ManagerOutcome) {
        self.with(|s| s.ports_outcome = outcome);
    }

    /// Keeps a port change that proceeded running until [`Self::release_ports`].
    pub fn hold_ports(&self) {
        self.with(|s| s.hold_ports = true);
    }

    pub fn release_ports(&self) {
        self.with(|s| s.hold_ports = false);
    }

    /// Port changes are cancelled before `proceed` arrives.
    pub fn refuse_proceed(&self) {
        self.with(|s| s.refuse_proceed = true);
    }

    /// A port change as `GET /network/ports/{id}` shows it.
    pub fn port_job(&self, id: &str) -> Option<Value> {
        self.with(|s| s.port_jobs.iter().find(|j| j.id == id).map(PortJob::view))
    }

    /// `METHOD path` of every request.
    pub fn requests(&self) -> Vec<String> {
        self.with(|s| s.requests.clone())
    }

    /// The bodies sent with `METHOD path`.
    pub fn bodies(&self, what: &str) -> Vec<Value> {
        self.with(|s| {
            s.bodies
                .iter()
                .filter(|(w, _)| w == what)
                .map(|(_, b)| b.clone())
                .collect()
        })
    }
}

fn reply(status: u16, body: &Value) -> Response<Full<Bytes>> {
    let mut r = Response::new(Full::new(Bytes::from(body.to_string())));
    *r.status_mut() = hyper::StatusCode::from_u16(status).expect("a status");
    r.headers_mut()
        .insert("content-type", "application/json".parse().expect("a value"));
    r
}

fn view(j: &Job, outcome: &ManagerOutcome) -> Value {
    let failure = (j.state == "rolled_back").then(|| match outcome {
        ManagerOutcome::RolledBack(f) => f.clone(),
        ManagerOutcome::Succeeded => Value::Null,
    });
    json!({
        "id": j.id,
        "state": j.state,
        "step": j.step,
        "stepStartedAt": "2026-11-24T05:00:00Z",
        "download": {"doneBytes": 1000, "totalBytes": 2000},
        "restartedAt": if matches!(j.state.as_str(), "succeeded" | "rolled_back") { json!("2026-11-24T05:01:00Z") } else { Value::Null },
        "failure": failure,
        "log": j.log,
    })
}

/// A port as sent: a number from 0 to 65535 or nothing.
fn port_of(body: &Value, field: &str) -> Option<i64> {
    body.get(field).and_then(Value::as_i64)
}

/// The check of `POST /network/ports/check`: problems by field, and the
/// network after the change.
fn check(s: &State, http: i64, https: i64) -> (Map<String, Value>, FakeNetwork) {
    let n = &s.network;
    let mut problems = Map::new();
    let fields = [
        ("httpPort", http, n.http_port, n.nas_http_port),
        ("httpsPort", https, n.https_port, n.nas_https_port),
    ];
    for (field, new, current, nas) in fields {
        if new == i64::from(current) {
            continue;
        }
        let Some(port) = u16::try_from(new).ok().filter(|p| *p > 0) else {
            problems.insert(
                field.into(),
                json!({"code": "out_of_range", "min": 1, "max": 65535}),
            );
            continue;
        };
        if field == "httpsPort" && http == https {
            problems.insert(field.into(), json!({"code": "same"}));
            continue;
        }
        let follows = n.mode == "nas" && nas == Some(current);
        if !follows {
            continue;
        }
        if port < 1024 {
            problems.insert(
                field.into(),
                json!({"code": "reserved", "min": 1024, "max": 65535}),
            );
        } else if let Some(t) = s.taken.iter().find(|t| t.port == port) {
            problems.insert(
                field.into(),
                json!({"code": "in_use", "by": t.by, "name": t.name}),
            );
        }
    }
    if http == https && !problems.contains_key("httpsPort") {
        problems.insert("httpsPort".into(), json!({"code": "same"}));
    }
    let clamp = |p: i64, current: u16| u16::try_from(p).unwrap_or(current);
    let after = n.after(clamp(http, n.http_port), clamp(https, n.https_port));
    (problems, after)
}

fn address_changes(before: &FakeNetwork, after: &FakeNetwork) -> bool {
    if before.mode == "nas" {
        before.nas_http_port != after.nas_http_port || before.nas_https_port != after.nas_https_port
    } else {
        before.http_port != after.http_port || before.https_port != after.https_port
    }
}

#[allow(clippy::too_many_lines)]
async fn answer(
    st: &Arc<Mutex<State>>,
    req: Request<hyper::body::Incoming>,
) -> Response<Full<Bytes>> {
    let method = req.method().as_str().to_owned();
    let path = req.uri().path().to_owned();
    let auth = req
        .headers()
        .get("authorization")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_owned();
    let body: Value = req
        .into_body()
        .collect()
        .await
        .ok()
        .and_then(|b| serde_json::from_slice(&b.to_bytes()).ok())
        .unwrap_or(Value::Null);
    let mut s = st.lock().expect("not poisoned");
    s.requests.push(format!("{method} {path}"));
    s.bodies.push((format!("{method} {path}"), body.clone()));
    if auth != format!("Bearer {}", s.token) {
        return reply(401, &json!({"code": "unauthorized"}));
    }
    let Some(rest) = path.strip_prefix("/api/service/v1") else {
        return reply(404, &json!({"code": "not_found"}));
    };
    let parts: Vec<&str> = rest.trim_start_matches('/').split('/').collect();
    let outcome = s.outcome.clone();
    let anything_running = s
        .jobs
        .iter()
        .any(|j| matches!(j.state.as_str(), "preparing" | "ready" | "running"))
        || s.port_jobs.iter().any(PortJob::active)
        || s.busy;
    match (method.as_str(), parts.as_slice()) {
        ("GET", ["info"]) => {
            let mut info =
                json!({"protocol": 1, "manager": s.manager, "supportedImages": s.supported});
            if let Some(c) = &s.capabilities {
                info["capabilities"] = json!(c);
            }
            reply(200, &info)
        }
        ("POST", ["upgrades"]) => {
            if anything_running {
                return reply(409, &json!({"code": "busy"}));
            }
            let image = body.get("image").and_then(Value::as_str).unwrap_or("");
            if !image.starts_with("ghcr.io/ctsite/icloud-vault@sha256:") {
                return reply(422, &json!({"code": "image_not_allowed"}));
            }
            let job = Job {
                id: body
                    .get("id")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_owned(),
                state: "preparing".into(),
                step: "download".into(),
                polls: 0,
                log: vec![format!("2026-11-24T05:00:00Z Pulling {image}")],
            };
            let v = view(&job, &outcome);
            s.jobs.push(job);
            reply(202, &v)
        }
        ("GET", ["upgrades", id]) => match s.jobs.iter_mut().find(|j| j.id == *id) {
            None => reply(404, &json!({"code": "not_found"})),
            Some(j) => {
                j.polls += 1;
                match j.state.as_str() {
                    "preparing" => {
                        j.state = "ready".into();
                        j.log.push("2026-11-24T05:00:05Z Pulled".into());
                    }
                    "running" if j.polls >= 2 => match &outcome {
                        ManagerOutcome::Succeeded => {
                            j.state = "succeeded".into();
                            j.step = "verify".into();
                            j.log
                                .push("2026-11-24T05:01:00Z The new version is healthy".into());
                        }
                        ManagerOutcome::RolledBack(_) => {
                            j.state = "rolled_back".into();
                            j.step = "rollback".into();
                            j.log
                                .push("2026-11-24T05:02:00Z Put the old container back".into());
                        }
                    },
                    _ => {}
                }
                reply(200, &view(j, &outcome))
            }
        },
        ("POST", ["upgrades", id, "proceed"]) => match s.jobs.iter_mut().find(|j| j.id == *id) {
            Some(j) if j.state == "ready" => {
                j.state = "running".into();
                j.step = "stop".into();
                j.polls = 0;
                reply(202, &view(j, &outcome))
            }
            Some(_) => reply(409, &json!({"code": "wrong_state"})),
            None => reply(404, &json!({"code": "not_found"})),
        },
        ("DELETE", ["upgrades", id]) => match s.jobs.iter_mut().find(|j| j.id == *id) {
            Some(j) => {
                j.state = "cancelled".into();
                reply(200, &view(j, &outcome))
            }
            None => reply(404, &json!({"code": "not_found"})),
        },
        (_, ["network", ..])
            if !s
                .capabilities
                .as_ref()
                .is_some_and(|c| c.iter().any(|x| x == "ports")) =>
        {
            reply(404, &json!({"code": "not_found"}))
        }
        ("GET", ["network"]) => reply(200, &s.network.view()),
        ("POST", ["network", "ports", "check"]) => {
            let (Some(http), Some(https)) =
                (port_of(&body, "httpPort"), port_of(&body, "httpsPort"))
            else {
                return reply(422, &json!({"code": "invalid_request"}));
            };
            let (problems, after) = check(&s, http, https);
            let mut result = after.ports();
            result["addressChanges"] = json!(address_changes(&s.network, &after));
            reply(
                200,
                &json!({"ok": problems.is_empty(), "problems": problems, "result": result}),
            )
        }
        ("POST", ["network", "ports"]) => {
            let (Some(http), Some(https)) =
                (port_of(&body, "httpPort"), port_of(&body, "httpsPort"))
            else {
                return reply(422, &json!({"code": "invalid_request"}));
            };
            if anything_running {
                return reply(409, &json!({"code": "busy"}));
            }
            if http == i64::from(s.network.http_port) && https == i64::from(s.network.https_port) {
                return reply(409, &json!({"code": "unchanged"}));
            }
            let (problems, after) = check(&s, http, https);
            if let Some((field, p)) = problems.iter().next() {
                let code = p.get("code").and_then(Value::as_str).unwrap_or("");
                if code == "in_use" {
                    return reply(
                        409,
                        &json!({"code": "port_in_use", "field": field, "by": p["by"], "name": p["name"]}),
                    );
                }
                let mut refused = json!({"code": "invalid_port", "field": field, "reason": code});
                for k in ["min", "max"] {
                    if let Some(v) = p.get(k) {
                        refused[k] = v.clone();
                    }
                }
                return reply(422, &refused);
            }
            let job = PortJob {
                id: body
                    .get("id")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_owned(),
                state: "ready".into(),
                step: None,
                polls: 0,
                from: s.network.clone(),
                to: after,
                stopped_at: None,
                restarted_at: None,
                failure: None,
                log: vec!["2026-11-28T03:02:40Z Checked the new ports: free".into()],
            };
            let v = job.view();
            s.port_jobs.push(job);
            reply(202, &v)
        }
        ("POST", ["network", "ports", id, "proceed"]) => {
            if s.refuse_proceed {
                if let Some(job) = s.port_jobs.iter_mut().find(|j| j.id == *id) {
                    job.state = "cancelled".into();
                }
                return reply(409, &json!({"code": "wrong_state"}));
            }
            match s.port_jobs.iter_mut().find(|j| j.id == *id) {
                Some(j) if j.state == "ready" => {
                    j.state = "running".into();
                    j.step = Some("stop".into());
                    j.polls = 0;
                    j.stopped_at = Some("2026-11-28T03:02:41Z".into());
                    j.log
                        .push("2026-11-28T03:02:41Z Stopped the container".into());
                    reply(202, &j.view())
                }
                Some(_) => reply(409, &json!({"code": "wrong_state"})),
                None => reply(404, &json!({"code": "not_found"})),
            }
        }
        ("GET", ["network", "ports", id]) => {
            let hold = s.hold_ports;
            let ports_outcome = s.ports_outcome.clone();
            let Some(i) = s.port_jobs.iter().position(|j| j.id == *id) else {
                return reply(404, &json!({"code": "not_found"}));
            };
            let mut finished_to = None;
            {
                let j = &mut s.port_jobs[i];
                j.polls += 1;
                if j.state == "running" {
                    j.step = Some(if j.polls < 2 { "start" } else { "verify" }.into());
                    if !hold && j.polls >= 2 {
                        j.restarted_at = Some("2026-11-28T03:03:29Z".into());
                        match &ports_outcome {
                            ManagerOutcome::Succeeded => {
                                j.state = "succeeded".into();
                                j.log.push(
                                    "2026-11-28T03:03:29Z The new container is healthy".into(),
                                );
                                finished_to = Some(j.to.clone());
                            }
                            ManagerOutcome::RolledBack(f) => {
                                j.state = "rolled_back".into();
                                j.step = Some("rollback".into());
                                j.failure = Some(f.clone());
                                j.log
                                    .push("2026-11-28T03:03:29Z Put the old container back".into());
                            }
                        }
                    }
                }
            }
            if let Some(to) = finished_to {
                s.network = to;
            }
            reply(200, &s.port_jobs[i].view())
        }
        ("DELETE", ["network", "ports", id]) => {
            match s.port_jobs.iter_mut().find(|j| j.id == *id) {
                Some(j) if j.state == "ready" => {
                    j.state = "cancelled".into();
                    reply(200, &j.view())
                }
                Some(_) => reply(409, &json!({"code": "wrong_state"})),
                None => reply(404, &json!({"code": "not_found"})),
            }
        }
        _ => reply(404, &json!({"code": "not_found"})),
    }
}
