//! A stand-in for the QNAP package's manager, speaking the service's side
//! of docs/package-manager-protocol.md on a loopback port. It does not
//! touch any container: it moves its jobs through their states as the
//! service polls, and ends them as the test chooses.

use std::convert::Infallible;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};

use http_body_util::{BodyExt, Full};
use hyper::body::Bytes;
use hyper::server::conn::http1;
use hyper::service::service_fn;
use hyper::{Request, Response};
use hyper_util::rt::TokioIo;
use serde_json::{Value, json};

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

struct State {
    token: String,
    supported: String,
    outcome: ManagerOutcome,
    jobs: Vec<Job>,
    requests: Vec<String>,
}

#[derive(Clone)]
pub struct FakeManager {
    pub addr: SocketAddr,
    state: Arc<Mutex<State>>,
}

impl FakeManager {
    /// Starts with the shared `token`; runs images `>=0.1.0, <1.0.0`.
    pub fn start(token: &str, outcome: ManagerOutcome) -> Self {
        let state = Arc::new(Mutex::new(State {
            token: token.to_owned(),
            supported: ">=0.1.0, <1.0.0".into(),
            outcome,
            jobs: Vec::new(),
            requests: Vec::new(),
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

    /// The base URL the service is given.
    pub fn base(&self) -> String {
        format!("http://{}/api/service/v1", self.addr)
    }

    pub fn set_supported(&self, range: &str) {
        self.state.lock().expect("not poisoned").supported = range.to_owned();
    }

    /// `METHOD path` of every request.
    pub fn requests(&self) -> Vec<String> {
        self.state.lock().expect("not poisoned").requests.clone()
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
    if auth != format!("Bearer {}", s.token) {
        return reply(401, &json!({"code": "unauthorized"}));
    }
    let Some(rest) = path.strip_prefix("/api/service/v1") else {
        return reply(404, &json!({"code": "not_found"}));
    };
    let parts: Vec<&str> = rest.trim_start_matches('/').split('/').collect();
    let outcome = s.outcome.clone();
    match (method.as_str(), parts.as_slice()) {
        ("GET", ["info"]) => reply(
            200,
            &json!({"protocol": 1, "manager": "1.2.0", "supportedImages": s.supported}),
        ),
        ("POST", ["upgrades"]) => {
            if s.jobs
                .iter()
                .any(|j| matches!(j.state.as_str(), "preparing" | "ready" | "running"))
            {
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
        _ => reply(404, &json!({"code": "not_found"})),
    }
}
