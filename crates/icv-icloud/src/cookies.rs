//! A cookie jar that behaves the way Apple's services expect.
//!
//! General-purpose jars drop cookies whose `Expires` is in the past. Apple
//! sets `X-APPLE-WEBAUTH-HSA-LOGIN` with an expiry in 1970 and still expects
//! it back, so this jar ignores expiry: a cookie is removed only when the
//! server sets it again with an empty value. The jar is serializable so a
//! session can be resumed later.

use std::sync::RwLock;

use reqwest::header::HeaderValue;
use serde::{Deserialize, Serialize};
use url::Url;

/// One stored cookie.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StoredCookie {
    pub name: String,
    pub value: String,
    /// The host it was set by (host-only) or the `Domain` attribute without
    /// its leading dot.
    pub domain: String,
    pub host_only: bool,
    pub path: String,
    /// Unix time of the `Expires`/`Max-Age` the server gave, kept only for
    /// diagnostics.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expires: Option<i64>,
}

impl std::fmt::Debug for StoredCookie {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("StoredCookie")
            .field("name", &self.name)
            .field("value", &format_args!("<{} bytes>", self.value.len()))
            .field("domain", &self.domain)
            .field("host_only", &self.host_only)
            .field("path", &self.path)
            .field("expires", &self.expires)
            .finish()
    }
}

#[derive(Debug, Default)]
pub struct CookieJar {
    cookies: RwLock<Vec<StoredCookie>>,
}

impl CookieJar {
    pub fn new(cookies: Vec<StoredCookie>) -> Self {
        Self {
            cookies: RwLock::new(cookies),
        }
    }

    pub fn snapshot(&self) -> Vec<StoredCookie> {
        self.read().clone()
    }

    /// Whether a cookie with this name would be sent to `url`.
    pub fn has_cookie_for(&self, url: &Url, name: &str) -> bool {
        let Some(host) = url.host_str() else {
            return false;
        };
        self.read()
            .iter()
            .any(|c| c.name == name && c.matches(host, url.path()))
    }

    /// Stores one `Set-Cookie` header received from `url`.
    pub fn store(&self, set_cookie: &str, url: &Url) {
        let Some(host) = url.host_str() else {
            return;
        };
        let Ok(parsed) = cookie::Cookie::parse(set_cookie) else {
            return;
        };
        let (domain, host_only) = match parsed.domain() {
            Some(attr) => {
                let attr = attr.trim_start_matches('.').to_ascii_lowercase();
                if !domain_matches(host, &attr) {
                    return;
                }
                (attr, false)
            }
            None => (host.to_ascii_lowercase(), true),
        };
        let path = match parsed.path() {
            Some(p) if p.starts_with('/') => p.to_owned(),
            _ => default_path(url.path()),
        };
        let expires = parsed
            .max_age()
            .map(|age| unix_now() + age.whole_seconds())
            .or_else(|| parsed.expires_datetime().map(|t| t.unix_timestamp()));

        let mut cookies = self.write();
        cookies.retain(|c| !(c.name == parsed.name() && c.domain == domain && c.path == path));
        if !parsed.value().is_empty() {
            cookies.push(StoredCookie {
                name: parsed.name().to_owned(),
                value: parsed.value().to_owned(),
                domain,
                host_only,
                path,
                expires,
            });
        }
    }

    fn header_for(&self, url: &Url) -> Option<String> {
        let host = url.host_str()?;
        let cookies = self.read();
        let mut matching: Vec<&StoredCookie> = cookies
            .iter()
            .filter(|c| c.matches(host, url.path()))
            .collect();
        if matching.is_empty() {
            return None;
        }
        // Longer paths first, as browsers do.
        matching.sort_by_key(|c| std::cmp::Reverse(c.path.len()));
        Some(
            matching
                .iter()
                .map(|c| format!("{}={}", c.name, c.value))
                .collect::<Vec<_>>()
                .join("; "),
        )
    }

    fn read(&self) -> std::sync::RwLockReadGuard<'_, Vec<StoredCookie>> {
        self.cookies.read().unwrap_or_else(|e| e.into_inner())
    }

    fn write(&self) -> std::sync::RwLockWriteGuard<'_, Vec<StoredCookie>> {
        self.cookies.write().unwrap_or_else(|e| e.into_inner())
    }
}

impl reqwest::cookie::CookieStore for CookieJar {
    fn set_cookies(&self, cookie_headers: &mut dyn Iterator<Item = &HeaderValue>, url: &Url) {
        for header in cookie_headers {
            if let Ok(value) = header.to_str() {
                self.store(value, url);
            }
        }
    }

    fn cookies(&self, url: &Url) -> Option<HeaderValue> {
        self.header_for(url)
            .and_then(|header| HeaderValue::from_str(&header).ok())
    }
}

impl StoredCookie {
    fn matches(&self, host: &str, path: &str) -> bool {
        let host = host.to_ascii_lowercase();
        let domain_ok = if self.host_only {
            host == self.domain
        } else {
            domain_matches(&host, &self.domain)
        };
        domain_ok && path_matches(path, &self.path)
    }
}

fn domain_matches(host: &str, domain: &str) -> bool {
    let host = host.to_ascii_lowercase();
    host == domain || host.ends_with(&format!(".{domain}"))
}

fn path_matches(request: &str, cookie: &str) -> bool {
    request == cookie
        || (request.starts_with(cookie)
            && (cookie.ends_with('/') || request[cookie.len()..].starts_with('/')))
}

fn default_path(request: &str) -> String {
    match request.rfind('/') {
        Some(0) | None => "/".to_owned(),
        Some(i) => request[..i].to_owned(),
    }
}

fn unix_now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use reqwest::cookie::CookieStore;

    fn url(s: &str) -> Url {
        Url::parse(s).unwrap()
    }

    #[test]
    fn keeps_cookies_with_past_expiry() {
        let jar = CookieJar::default();
        let setup = url("https://setup.icloud.com/setup/ws/1/accountLogin");
        jar.store(
            "X-APPLE-WEBAUTH-HSA-LOGIN=abc; Domain=.icloud.com; Path=/; Expires=Thu, 01 Jan 1970 00:16:40 GMT; Secure",
            &setup,
        );
        let header = jar
            .cookies(&url("https://p61-ckdatabasews.icloud.com/database"))
            .unwrap();
        assert_eq!(header.to_str().unwrap(), "X-APPLE-WEBAUTH-HSA-LOGIN=abc");
    }

    #[test]
    fn empty_value_deletes() {
        let jar = CookieJar::default();
        let u = url("https://idmsa.apple.com/appleauth/auth/signin/init");
        jar.store("aasp=1; Path=/", &u);
        assert!(jar.has_cookie_for(&u, "aasp"));
        jar.store("aasp=; Path=/", &u);
        assert!(!jar.has_cookie_for(&u, "aasp"));
    }

    #[test]
    fn scopes_by_domain_and_path() {
        let jar = CookieJar::default();
        let idmsa = url("https://idmsa.apple.com/appleauth/auth/signin/init");
        jar.store("aasp=1; Path=/", &idmsa);
        jar.store("dslang=US-EN; Domain=apple.com; Path=/", &idmsa);
        jar.store("evil=1; Domain=example.com; Path=/", &idmsa);
        jar.store("deep=1; Path=/appleauth/auth/x", &idmsa);

        let other = url("https://www.apple.com/");
        assert!(!jar.has_cookie_for(&other, "aasp"));
        assert!(jar.has_cookie_for(&other, "dslang"));
        assert!(jar.snapshot().iter().all(|c| c.name != "evil"));
        assert!(!jar.has_cookie_for(&idmsa, "deep"));
        assert!(jar.has_cookie_for(&url("https://idmsa.apple.com/appleauth/auth/x/y"), "deep"));
    }

    #[test]
    fn replaces_and_round_trips() {
        let jar = CookieJar::default();
        let u = url("https://setup.icloud.com/setup/ws/1/validate");
        jar.store("a=1; Domain=icloud.com; Path=/", &u);
        jar.store("a=2; Domain=.icloud.com; Path=/", &u);
        let json = serde_json::to_string(&jar.snapshot()).unwrap();
        let restored = CookieJar::new(serde_json::from_str(&json).unwrap());
        assert_eq!(restored.cookies(&u).unwrap().to_str().unwrap(), "a=2");
    }
}
