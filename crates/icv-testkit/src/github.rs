//! A stand-in for GitHub's releases API on a loopback port: lists the
//! releases a test sets, answers 304 to a matching `If-None-Match`, and can
//! fail or say that the rate limit is reached. Records every request.

use std::convert::Infallible;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};

use http_body_util::Full;
use hyper::body::Bytes;
use hyper::server::conn::http1;
use hyper::service::service_fn;
use hyper::{Request, Response};
use hyper_util::rt::TokioIo;
use serde_json::{Value, json};

/// How the stand-in answers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GithubMode {
    Normal,
    /// 500.
    Failing,
    /// 403 with `x-ratelimit-remaining: 0` and a reset time.
    RateLimited {
        reset_epoch_s: i64,
    },
}

struct State {
    /// Releases by repository (`owner/name`), as GitHub lists them.
    releases: std::collections::HashMap<String, Vec<Value>>,
    mode: GithubMode,
    requests: Vec<(String, Vec<(String, String)>)>,
}

#[derive(Clone)]
pub struct FakeGithub {
    pub addr: SocketAddr,
    state: Arc<Mutex<State>>,
}

impl FakeGithub {
    pub fn start() -> Self {
        let state = Arc::new(Mutex::new(State {
            releases: Default::default(),
            mode: GithubMode::Normal,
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
                            async move { Ok::<_, Infallible>(answer(&st, &req)) }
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

    pub fn base(&self) -> String {
        format!("http://{}", self.addr)
    }

    /// Sets the releases of `repository`, newest first or not.
    pub fn set_releases(&self, repository: &str, releases: Vec<Value>) {
        self.state
            .lock()
            .expect("not poisoned")
            .releases
            .insert(repository.to_owned(), releases);
    }

    pub fn set_mode(&self, mode: GithubMode) {
        self.state.lock().expect("not poisoned").mode = mode;
    }

    /// The paths asked for, with their headers.
    pub fn requests(&self) -> Vec<(String, Vec<(String, String)>)> {
        self.state.lock().expect("not poisoned").requests.clone()
    }

    /// A release as GitHub lists it: tag `v<version>`, the notes, and an
    /// `Image:` line when `image` is given.
    pub fn release(version: &str, prerelease: bool, notes: &str, image: Option<&str>) -> Value {
        let mut body = notes.to_owned();
        if let Some(i) = image {
            body.push_str(&format!("\n\nImage: `{i}`\n"));
        }
        json!({
            "tag_name": format!("v{version}"),
            "name": version,
            "draft": false,
            "prerelease": prerelease,
            "published_at": "2026-11-20T08:00:00Z",
            "body": body,
            "html_url": format!("https://github.com/ctsite/icloud-vault/releases/tag/v{version}"),
        })
    }
}

fn answer(st: &Arc<Mutex<State>>, req: &Request<hyper::body::Incoming>) -> Response<Full<Bytes>> {
    let path = req.uri().path().to_owned();
    let headers: Vec<(String, String)> = req
        .headers()
        .iter()
        .map(|(k, v)| (k.as_str().to_owned(), v.to_str().unwrap_or("").to_owned()))
        .collect();
    let mut s = st.lock().expect("not poisoned");
    s.requests.push((path.clone(), headers.clone()));
    let reply = |status: u16, body: String| {
        let mut r = Response::new(Full::new(Bytes::from(body)));
        *r.status_mut() = hyper::StatusCode::from_u16(status).expect("a status");
        r
    };
    match s.mode {
        GithubMode::Failing => return reply(500, "{}".into()),
        GithubMode::RateLimited { reset_epoch_s } => {
            let mut r = reply(403, r#"{"message":"API rate limit exceeded"}"#.into());
            let h = r.headers_mut();
            h.insert("x-ratelimit-remaining", "0".parse().expect("a value"));
            h.insert(
                "x-ratelimit-reset",
                reset_epoch_s.to_string().parse().expect("a value"),
            );
            return r;
        }
        GithubMode::Normal => {}
    }
    let Some(repo) = path
        .strip_prefix("/repos/")
        .and_then(|p| p.strip_suffix("/releases"))
    else {
        return reply(404, r#"{"message":"Not Found"}"#.into());
    };
    let list = s.releases.get(repo).cloned().unwrap_or_default();
    let body = Value::Array(list).to_string();
    let etag = format!("\"{:x}\"", fnv(body.as_bytes()));
    let sent = headers
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case("if-none-match"))
        .map(|(_, v)| v.clone());
    if sent.as_deref() == Some(etag.as_str()) {
        let mut r = reply(304, String::new());
        r.headers_mut()
            .insert("etag", etag.parse().expect("a value"));
        return r;
    }
    let mut r = reply(200, body);
    r.headers_mut()
        .insert("etag", etag.parse().expect("a value"));
    r.headers_mut()
        .insert("content-type", "application/json".parse().expect("a value"));
    r
}

fn fnv(data: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in data {
        h ^= u64::from(*b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    h
}
