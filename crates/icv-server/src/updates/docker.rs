//! A small client of the Docker Engine API over its Unix socket: the calls
//! an upgrade needs, nothing else. No docker program is needed.
//!
//! Every call names API version 1.44 (Docker 25), the oldest that keeps an
//! endpoint's MAC address when a container is created.

use std::path::{Path, PathBuf};
use std::time::Duration;

use bytes::Bytes;
use http_body_util::{BodyExt, Full};
use hyper::Request;
use hyper_util::rt::TokioIo;
use serde_json::Value;

/// The API version every request names.
pub const API_VERSION: &str = "v1.44";
/// Where the socket is mounted in the container.
pub const DEFAULT_SOCKET: &str = "/var/run/docker.sock";

#[derive(Debug, thiserror::Error)]
pub enum DockerError {
    #[error("cannot reach the Docker socket {path}: {source}")]
    Connect {
        path: String,
        source: std::io::Error,
    },
    #[error("Docker answered {status} to {what}: {message}")]
    Status {
        status: u16,
        what: String,
        message: String,
    },
    #[error("Docker: {0}")]
    Protocol(String),
    #[error("Docker did not answer {0} in time")]
    Timeout(String),
}

impl DockerError {
    /// The status Docker answered with, if it answered.
    pub fn status(&self) -> Option<u16> {
        match self {
            Self::Status { status, .. } => Some(*status),
            _ => None,
        }
    }
}

pub type Result<T> = std::result::Result<T, DockerError>;

/// A client of the daemon behind one socket.
#[derive(Debug, Clone)]
pub struct Docker {
    socket: PathBuf,
    timeout: Duration,
}

/// An answer: status and body.
struct Answer {
    status: u16,
    body: Bytes,
}

/// Everything but unreserved characters, percent-encoded.
const ESCAPE: &percent_encoding::AsciiSet = &percent_encoding::NON_ALPHANUMERIC
    .remove(b'-')
    .remove(b'.')
    .remove(b'_')
    .remove(b'~');

fn encode(s: &str) -> String {
    percent_encoding::utf8_percent_encode(s, ESCAPE).to_string()
}

impl Docker {
    pub fn new(socket: impl Into<PathBuf>) -> Self {
        Self {
            socket: socket.into(),
            timeout: Duration::from_secs(60),
        }
    }

    pub fn socket(&self) -> &Path {
        &self.socket
    }

    async fn connect(&self) -> Result<hyper::client::conn::http1::SendRequest<Full<Bytes>>> {
        let stream = tokio::net::UnixStream::connect(&self.socket)
            .await
            .map_err(|e| DockerError::Connect {
                path: self.socket.display().to_string(),
                source: e,
            })?;
        let (send, conn) = hyper::client::conn::http1::handshake(TokioIo::new(stream))
            .await
            .map_err(|e| DockerError::Protocol(e.to_string()))?;
        tokio::spawn(async move {
            let _ = conn.await;
        });
        Ok(send)
    }

    fn request(method: &str, path: &str, body: Option<&Value>) -> Request<Full<Bytes>> {
        let uri = format!("/{API_VERSION}{path}");
        let mut b = Request::builder()
            .method(method)
            .uri(uri)
            .header("host", "docker");
        let body = match body {
            Some(v) => {
                b = b.header("content-type", "application/json");
                Full::new(Bytes::from(serde_json::to_vec(v).unwrap_or_default()))
            }
            None => Full::new(Bytes::new()),
        };
        b.body(body).expect("a valid request")
    }

    /// One request, its whole answer.
    async fn call(
        &self,
        method: &str,
        path: &str,
        body: Option<&Value>,
        wait: Duration,
    ) -> Result<Answer> {
        let what = format!("{method} {}", path.split('?').next().unwrap_or(path));
        let fut = async {
            let mut send = self.connect().await?;
            let res = send
                .send_request(Self::request(method, path, body))
                .await
                .map_err(|e| DockerError::Protocol(e.to_string()))?;
            let status = res.status().as_u16();
            let body = res
                .into_body()
                .collect()
                .await
                .map_err(|e| DockerError::Protocol(e.to_string()))?
                .to_bytes();
            Ok(Answer { status, body })
        };
        tokio::time::timeout(wait, fut)
            .await
            .map_err(|_| DockerError::Timeout(what.clone()))?
    }

    /// A call that must succeed (2xx, or 304 "already so").
    async fn ok(&self, method: &str, path: &str, body: Option<&Value>) -> Result<Answer> {
        let a = self.call(method, path, body, self.timeout).await?;
        if (200..300).contains(&a.status) || a.status == 304 {
            Ok(a)
        } else {
            Err(status_error(method, path, &a))
        }
    }

    fn json(a: &Answer) -> Result<Value> {
        if a.body.is_empty() {
            return Ok(Value::Null);
        }
        serde_json::from_slice(&a.body).map_err(|e| DockerError::Protocol(e.to_string()))
    }

    /// Whether the daemon answers.
    pub async fn ping(&self) -> Result<()> {
        let a = self
            .call("GET", "/_ping", None, Duration::from_secs(5))
            .await?;
        if a.status == 200 {
            Ok(())
        } else {
            Err(status_error("GET", "/_ping", &a))
        }
    }

    /// The daemon's version (`Version`, `ApiVersion`, ...).
    pub async fn version(&self) -> Result<Value> {
        Self::json(&self.ok("GET", "/version", None).await?)
    }

    /// A container, or `None` when there is none by that id or name.
    pub async fn inspect_container(&self, id: &str) -> Result<Option<Value>> {
        let path = format!("/containers/{}/json", encode(id));
        let a = self.call("GET", &path, None, self.timeout).await?;
        match a.status {
            200 => Ok(Some(Self::json(&a)?)),
            404 => Ok(None),
            _ => Err(status_error("GET", &path, &a)),
        }
    }

    /// An image, or `None`.
    pub async fn inspect_image(&self, reference: &str) -> Result<Option<Value>> {
        let path = format!("/images/{}/json", encode(reference));
        let a = self.call("GET", &path, None, self.timeout).await?;
        match a.status {
            200 => Ok(Some(Self::json(&a)?)),
            404 => Ok(None),
            _ => Err(status_error("GET", &path, &a)),
        }
    }

    /// Pulls `reference` (`repository@sha256:...`), reporting the bytes
    /// downloaded so far and the total known so far. Fails when the daemon
    /// reports an error in the stream.
    pub async fn pull(
        &self,
        reference: &str,
        mut progress: impl FnMut(u64, u64) + Send,
        wait: Duration,
    ) -> Result<()> {
        let path = format!("/images/create?fromImage={}", encode(reference));
        let fut = async {
            let mut send = self.connect().await?;
            let res = send
                .send_request(Self::request("POST", &path, None))
                .await
                .map_err(|e| DockerError::Protocol(e.to_string()))?;
            let status = res.status().as_u16();
            let mut body = res.into_body();
            if status != 200 {
                let bytes = body
                    .collect()
                    .await
                    .map(|b| b.to_bytes())
                    .unwrap_or_default();
                return Err(status_error(
                    "POST",
                    &path,
                    &Answer {
                        status,
                        body: bytes,
                    },
                ));
            }
            let mut layers: std::collections::HashMap<String, (u64, u64)> = Default::default();
            let mut buf = Vec::new();
            while let Some(frame) = body.frame().await {
                let frame = frame.map_err(|e| DockerError::Protocol(e.to_string()))?;
                let Ok(data) = frame.into_data() else {
                    continue;
                };
                buf.extend_from_slice(&data);
                while let Some(end) = buf.iter().position(|&b| b == b'\n') {
                    let line: Vec<u8> = buf.drain(..=end).collect();
                    let Ok(v) = serde_json::from_slice::<Value>(&line) else {
                        continue;
                    };
                    if let Some(e) = v.get("error").and_then(Value::as_str) {
                        return Err(DockerError::Status {
                            status: 500,
                            what: "the download".into(),
                            message: e.to_owned(),
                        });
                    }
                    let (Some(id), Some(d)) =
                        (v.get("id").and_then(Value::as_str), v.get("progressDetail"))
                    else {
                        continue;
                    };
                    let status = v.get("status").and_then(Value::as_str).unwrap_or("");
                    let entry = layers.entry(id.to_owned()).or_default();
                    if let (Some(c), Some(t)) = (
                        d.get("current").and_then(Value::as_u64),
                        d.get("total").and_then(Value::as_u64),
                    ) && status.starts_with("Downloading")
                    {
                        *entry = (c.min(t), t);
                    } else if status.starts_with("Download complete")
                        || status.starts_with("Pull complete")
                        || status.starts_with("Already exists")
                    {
                        entry.0 = entry.1;
                    }
                    let done: u64 = layers.values().map(|l| l.0).sum();
                    let total: u64 = layers.values().map(|l| l.1).sum();
                    progress(done, total);
                }
            }
            Ok(())
        };
        tokio::time::timeout(wait, fut)
            .await
            .map_err(|_| DockerError::Timeout("the download".into()))?
    }

    /// Creates a container; returns its id.
    pub async fn create_container(&self, name: &str, body: &Value) -> Result<String> {
        let path = format!("/containers/create?name={}", encode(name));
        let v = Self::json(&self.ok("POST", &path, Some(body)).await?)?;
        v.get("Id")
            .and_then(Value::as_str)
            .map(str::to_owned)
            .ok_or_else(|| DockerError::Protocol("no Id in the answer".into()))
    }

    pub async fn start(&self, id: &str) -> Result<()> {
        self.ok("POST", &format!("/containers/{}/start", encode(id)), None)
            .await
            .map(|_| ())
    }

    /// Stops a container, giving it `seconds` before it is killed.
    pub async fn stop(&self, id: &str, seconds: u64) -> Result<()> {
        let path = format!("/containers/{}/stop?t={seconds}", encode(id));
        let a = self
            .call("POST", &path, None, Duration::from_secs(seconds + 30))
            .await?;
        if (200..300).contains(&a.status) || a.status == 304 {
            Ok(())
        } else {
            Err(status_error("POST", &path, &a))
        }
    }

    pub async fn rename(&self, id: &str, name: &str) -> Result<()> {
        self.ok(
            "POST",
            &format!("/containers/{}/rename?name={}", encode(id), encode(name)),
            None,
        )
        .await
        .map(|_| ())
    }

    /// Sets a container's restart policy.
    pub async fn set_restart_policy(&self, id: &str, policy: &Value) -> Result<()> {
        let body = serde_json::json!({ "RestartPolicy": policy });
        self.ok(
            "POST",
            &format!("/containers/{}/update", encode(id)),
            Some(&body),
        )
        .await
        .map(|_| ())
    }

    /// Removes a stopped container (never its volumes).
    pub async fn remove(&self, id: &str) -> Result<()> {
        let path = format!("/containers/{}", encode(id));
        let a = self.call("DELETE", &path, None, self.timeout).await?;
        if (200..300).contains(&a.status) || a.status == 404 {
            Ok(())
        } else {
            Err(status_error("DELETE", &path, &a))
        }
    }

    /// The last `tail` lines a container wrote (stdout and stderr).
    pub async fn logs(&self, id: &str, tail: u32) -> Result<Vec<String>> {
        let path = format!(
            "/containers/{}/logs?stdout=1&stderr=1&tail={tail}",
            encode(id)
        );
        let a = self.ok("GET", &path, None).await?;
        Ok(demux_logs(&a.body))
    }

    /// Containers with a label (`key=value`), stopped ones too.
    pub async fn containers_with_label(&self, label: &str) -> Result<Vec<Value>> {
        let filters = serde_json::json!({ "label": [label] }).to_string();
        let path = format!("/containers/json?all=1&filters={}", encode(&filters));
        let v = Self::json(&self.ok("GET", &path, None).await?)?;
        Ok(v.as_array().cloned().unwrap_or_default())
    }
}

fn status_error(method: &str, path: &str, a: &Answer) -> DockerError {
    let message = serde_json::from_slice::<Value>(&a.body)
        .ok()
        .and_then(|v| v.get("message").and_then(Value::as_str).map(str::to_owned))
        .unwrap_or_else(|| String::from_utf8_lossy(&a.body).chars().take(300).collect());
    DockerError::Status {
        status: a.status,
        what: format!("{method} {}", path.split('?').next().unwrap_or(path)),
        message,
    }
}

/// The lines of a log answer: either plain text (a container with a
/// terminal) or Docker's multiplexed frames (8-byte headers).
pub fn demux_logs(body: &[u8]) -> Vec<String> {
    let framed = body.len() >= 8 && matches!(body[0], 0..=2) && body[1..4] == [0, 0, 0];
    let mut text = Vec::new();
    if framed {
        let mut rest = body;
        while rest.len() >= 8 {
            let len = u32::from_be_bytes([rest[4], rest[5], rest[6], rest[7]]) as usize;
            let end = (8 + len).min(rest.len());
            text.extend_from_slice(&rest[8..end]);
            rest = &rest[end..];
        }
    } else {
        text.extend_from_slice(body);
    }
    String::from_utf8_lossy(&text)
        .lines()
        .map(str::to_owned)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn logs_with_and_without_frames() {
        let mut framed = vec![1, 0, 0, 0, 0, 0, 0, 6];
        framed.extend_from_slice(b"hello\n");
        framed.extend_from_slice(&[2, 0, 0, 0, 0, 0, 0, 4]);
        framed.extend_from_slice(b"bye\n");
        assert_eq!(demux_logs(&framed), vec!["hello", "bye"]);
        assert_eq!(demux_logs(b"plain\ntext\n"), vec!["plain", "text"]);
    }
}
