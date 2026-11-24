//! Asks GitHub's REST API for a repository's releases.
//!
//! Anonymous (GitHub allows 60 such requests an hour per address), with a
//! generic `User-Agent` and nothing else about this instance: no version,
//! no name, no cookies. The answer's `ETag` is sent back next time; an
//! unchanged list answers 304, which GitHub's documentation says does not
//! count against the limit. When GitHub says the limit is reached, no
//! request is made before the time it names.

use std::time::Duration;

use reqwest::StatusCode;

use super::release::{GithubRelease, KnownRelease, from_github};

/// GitHub's API.
pub const API: &str = "https://api.github.com";
/// The only thing the request says about who asks.
pub const USER_AGENT: &str = "icloud-vault";

/// The answer to one request.
#[derive(Debug)]
pub enum Fetched {
    /// The list changed (with its new ETag).
    Releases(Vec<KnownRelease>, Option<String>),
    /// Unchanged since the ETag sent.
    NotModified,
}

/// Why a request failed.
#[derive(Debug, thiserror::Error)]
pub enum FetchError {
    #[error("GitHub limits requests until {until_ms}")]
    RateLimited { until_ms: i64 },
    #[error("GitHub answered {0}")]
    Status(u16),
    #[error("cannot reach GitHub: {0}")]
    Network(String),
    #[error("the answer cannot be read: {0}")]
    Body(String),
}

/// A client for GitHub's API at `base` (`https://api.github.com`; a
/// loopback stand-in in tests).
#[derive(Clone)]
pub struct Github {
    base: String,
    http: reqwest::Client,
}

impl Github {
    pub fn new(base: &str) -> Self {
        let http = reqwest::Client::builder()
            .user_agent(USER_AGENT)
            .timeout(Duration::from_secs(20))
            .connect_timeout(Duration::from_secs(10))
            .redirect(reqwest::redirect::Policy::limited(3))
            .build()
            .unwrap_or_default();
        Self {
            base: base.trim_end_matches('/').to_owned(),
            http,
        }
    }

    /// The releases of `repository` (`owner/name`), newest first.
    pub async fn releases(
        &self,
        repository: &str,
        etag: Option<&str>,
        now_ms: i64,
    ) -> Result<Fetched, FetchError> {
        let url = format!("{}/repos/{repository}/releases?per_page=30", self.base);
        let mut req = self
            .http
            .get(&url)
            .header("Accept", "application/vnd.github+json")
            .header("X-GitHub-Api-Version", "2022-11-28");
        if let Some(e) = etag {
            req = req.header("If-None-Match", e);
        }
        let res = req
            .send()
            .await
            .map_err(|e| FetchError::Network(e.without_url().to_string()))?;
        let status = res.status();
        if status == StatusCode::NOT_MODIFIED {
            return Ok(Fetched::NotModified);
        }
        if status == StatusCode::FORBIDDEN || status == StatusCode::TOO_MANY_REQUESTS {
            let h = res.headers();
            let num = |name: &str| {
                h.get(name)
                    .and_then(|v| v.to_str().ok())
                    .and_then(|v| v.trim().parse::<i64>().ok())
            };
            let until = num("retry-after")
                .map(|s| now_ms + s.max(1) * 1000)
                .or_else(|| {
                    (num("x-ratelimit-remaining") == Some(0))
                        .then(|| num("x-ratelimit-reset").map(|r| r * 1000))
                        .flatten()
                })
                // A secondary limit without a time: an hour.
                .unwrap_or(now_ms + 3_600_000);
            return Err(FetchError::RateLimited { until_ms: until });
        }
        if !status.is_success() {
            return Err(FetchError::Status(status.as_u16()));
        }
        let etag = res
            .headers()
            .get("etag")
            .and_then(|v| v.to_str().ok())
            .map(str::to_owned);
        // A release list is small; refuse anything absurd.
        let bytes = res
            .bytes()
            .await
            .map_err(|e| FetchError::Network(e.without_url().to_string()))?;
        if bytes.len() > 4 << 20 {
            return Err(FetchError::Body("too large".into()));
        }
        let list: Vec<GithubRelease> =
            serde_json::from_slice(&bytes).map_err(|e| FetchError::Body(e.to_string()))?;
        Ok(Fetched::Releases(from_github(repository, list), etag))
    }
}

/// The API's address: GitHub's, or in debug builds a loopback stand-in from
/// `ICV_TEST_GITHUB_API` (anything else there is refused, so a release build
/// only ever asks GitHub).
pub fn api_base_from_env() -> String {
    #[cfg(debug_assertions)]
    if let Ok(v) = std::env::var("ICV_TEST_GITHUB_API") {
        match loopback_base(&v) {
            Some(b) => return b,
            None => tracing::error!(
                "ICV_TEST_GITHUB_API must be http://127.0.0.1:<port> (or another loopback address); it is ignored"
            ),
        }
    }
    API.to_owned()
}

/// `base` when it is plain HTTP to a loopback address.
pub fn loopback_base(base: &str) -> Option<String> {
    let url = reqwest::Url::parse(base).ok()?;
    if url.scheme() != "http" {
        return None;
    }
    let ok = match url.host()? {
        url::Host::Ipv4(ip) => ip.is_loopback(),
        url::Host::Ipv6(ip) => ip.is_loopback(),
        url::Host::Domain(d) => d == "localhost",
    };
    ok.then(|| base.trim_end_matches('/').to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_loopback_stand_ins() {
        assert!(loopback_base("http://127.0.0.1:9000").is_some());
        assert!(loopback_base("http://[::1]:9000/").is_some());
        assert!(loopback_base("http://localhost:9000").is_some());
        assert!(loopback_base("http://10.0.0.2:9000").is_none());
        assert!(loopback_base("https://127.0.0.1:9000").is_none());
        assert!(loopback_base("http://127.0.0.1.example.com").is_none());
    }
}
