//! A web server on a loopback port that records every request (a stand-in
//! for an ntfy server, or any endpoint messages are sent to) and answers
//! with a status the test chooses.

use std::convert::Infallible;
use std::net::SocketAddr;
use std::sync::atomic::{AtomicU16, Ordering};
use std::sync::{Arc, Mutex};

use http_body_util::{BodyExt, Full};
use hyper::body::Bytes;
use hyper::server::conn::http1;
use hyper::service::service_fn;
use hyper::{Request, Response};
use hyper_util::rt::TokioIo;

/// One request it received.
#[derive(Debug, Clone)]
pub struct Captured {
    pub method: String,
    pub path: String,
    pub headers: Vec<(String, String)>,
    pub body: String,
}

impl Captured {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }
}

/// The recording server.
#[derive(Clone)]
pub struct Capture {
    pub addr: SocketAddr,
    seen: Arc<Mutex<Vec<Captured>>>,
    status: Arc<AtomicU16>,
}

impl Capture {
    /// Starts on a free loopback port, answering 200.
    pub fn start() -> Self {
        let seen = Arc::new(Mutex::new(Vec::new()));
        let status = Arc::new(AtomicU16::new(200));
        let (tx, rx) = std::sync::mpsc::channel();
        let (s2, st2) = (seen.clone(), status.clone());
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
                    let (s3, st3) = (s2.clone(), st2.clone());
                    tokio::spawn(async move {
                        let svc = service_fn(move |req: Request<hyper::body::Incoming>| {
                            let (s4, st4) = (s3.clone(), st3.clone());
                            async move {
                                let method = req.method().as_str().to_owned();
                                let path = req.uri().path().to_owned();
                                let headers = req
                                    .headers()
                                    .iter()
                                    .map(|(k, v)| {
                                        (k.as_str().to_owned(), v.to_str().unwrap_or("").to_owned())
                                    })
                                    .collect();
                                let body = req
                                    .into_body()
                                    .collect()
                                    .await
                                    .map(|b| String::from_utf8_lossy(&b.to_bytes()).into_owned())
                                    .unwrap_or_default();
                                s4.lock().expect("not poisoned").push(Captured {
                                    method,
                                    path,
                                    headers,
                                    body,
                                });
                                let mut r = Response::new(Full::new(Bytes::from_static(b"{}")));
                                *r.status_mut() =
                                    hyper::StatusCode::from_u16(st4.load(Ordering::SeqCst))
                                        .unwrap_or(hyper::StatusCode::OK);
                                Ok::<_, Infallible>(r)
                            }
                        });
                        let _ = http1::Builder::new()
                            .serve_connection(TokioIo::new(stream), svc)
                            .await;
                    });
                }
            });
        });
        let addr = rx.recv().expect("the server started");
        Self { addr, seen, status }
    }

    pub fn base(&self) -> String {
        format!("http://{}", self.addr)
    }

    /// The status of the next answers.
    pub fn answer(&self, status: u16) {
        self.status.store(status, Ordering::SeqCst);
    }

    /// What was received so far.
    pub fn requests(&self) -> Vec<Captured> {
        self.seen.lock().expect("not poisoned").clone()
    }
}
