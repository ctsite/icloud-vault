//! Who sent a request and how: the client's address and whether it came
//! over HTTPS, from the connection or, behind a trusted reverse proxy,
//! from its `X-Forwarded-*` headers.

use std::net::{IpAddr, SocketAddr};

use axum::extract::{FromRequestParts, Request};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use http::request::Parts;
use http::{HeaderMap, HeaderValue, StatusCode, header};
use ipnet::IpNet;

use crate::error::ApiError;
use crate::state::AppState;

/// Set on every request by the listener.
#[derive(Debug, Clone, Copy)]
pub struct ConnInfo {
    pub peer: SocketAddr,
    pub tls: bool,
}

/// What the server makes of a request's origin. Set by [`client_meta`].
#[derive(Debug, Clone)]
pub struct ClientMeta {
    /// The client's address (through trusted proxies).
    pub ip: IpAddr,
    /// Whether the client reached the service over HTTPS.
    pub https: bool,
    /// The host the client asked for (`Host`, or `X-Forwarded-Host` from a
    /// trusted proxy), with port if given.
    pub host: Option<String>,
}

impl<S: Send + Sync> FromRequestParts<S> for ClientMeta {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, _: &S) -> Result<Self, Self::Rejection> {
        parts
            .extensions
            .get::<ClientMeta>()
            .cloned()
            .ok_or_else(|| ApiError::internal("request without client information"))
    }
}

/// Parses the trusted-proxy setting: addresses or networks in CIDR form.
/// The error is the entry that is neither.
pub fn parse_proxies(items: &[String]) -> Result<Vec<IpNet>, String> {
    items
        .iter()
        .map(|s| {
            let s = s.trim();
            s.parse::<IpNet>()
                .or_else(|_| s.parse::<IpAddr>().map(IpNet::from))
                .map_err(|_| s.to_owned())
        })
        .collect()
}

fn trusted(ip: IpAddr, proxies: &[IpNet]) -> bool {
    let ip = match ip {
        IpAddr::V6(v6) => v6.to_ipv4_mapped().map_or(ip, IpAddr::V4),
        v4 => v4,
    };
    proxies.iter().any(|n| n.contains(&ip))
}

fn first_value(headers: &HeaderMap, name: &str) -> Option<String> {
    headers
        .get(name)?
        .to_str()
        .ok()?
        .split(',')
        .next()
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
}

/// Works out the client from the connection and the headers.
pub fn meta(
    conn: Option<ConnInfo>,
    headers: &HeaderMap,
    uri: &http::Uri,
    proxies: &[IpNet],
) -> ClientMeta {
    let peer_ip = conn.map_or(IpAddr::from([127, 0, 0, 1]), |c| c.peer.ip());
    let tls = conn.is_some_and(|c| c.tls);
    let host = headers
        .get(header::HOST)
        .and_then(|h| h.to_str().ok())
        .map(str::to_owned)
        .or_else(|| uri.authority().map(|a| a.as_str().to_owned()));
    if !trusted(peer_ip, proxies) {
        return ClientMeta {
            ip: peer_ip,
            https: tls,
            host,
        };
    }
    // From the right: the first address not of a trusted proxy is the
    // client; earlier entries may be forged.
    let mut ip = peer_ip;
    if let Some(xff) = headers.get("x-forwarded-for").and_then(|v| v.to_str().ok()) {
        for part in xff.rsplit(',') {
            let Ok(addr) = part.trim().parse::<IpAddr>() else {
                break;
            };
            ip = addr;
            if !trusted(addr, proxies) {
                break;
            }
        }
    }
    let https = match first_value(headers, "x-forwarded-proto").as_deref() {
        Some(p) if p.eq_ignore_ascii_case("https") => true,
        Some(p) if p.eq_ignore_ascii_case("http") => false,
        _ => tls,
    };
    ClientMeta {
        ip,
        https,
        host: first_value(headers, "x-forwarded-host").or(host),
    }
}

/// Middleware: computes [`ClientMeta`], and sends plain-HTTP requests to
/// HTTPS when that is configured (except the health check, which the
/// container's health probe calls over plain HTTP).
pub async fn client_meta(
    axum::extract::State(state): axum::extract::State<AppState>,
    mut req: Request,
    next: Next,
) -> Response {
    let conn = req.extensions().get::<ConnInfo>().copied();
    let net = state.network().snapshot();
    let m = meta(conn, req.headers(), req.uri(), &net.trusted);
    if let Some(port) = net.redirect_to
        && !m.https
        && req.uri().path() != "/api/v1/health"
    {
        return redirect(&m, port, req.uri());
    }
    req.extensions_mut().insert(m);
    next.run(req).await
}

fn redirect(m: &ClientMeta, port: u16, uri: &http::Uri) -> Response {
    let host = m.host.as_deref().map_or_else(
        || m.ip.to_string(),
        |h| {
            // Drop the port; keep IPv6 brackets.
            match h.rfind(':') {
                Some(i) if !h[i..].contains(']') => h[..i].to_owned(),
                _ => h.to_owned(),
            }
        },
    );
    let path = uri.path_and_query().map_or("/", |p| p.as_str());
    let location = if port == 443 {
        format!("https://{host}{path}")
    } else {
        format!("https://{host}:{port}{path}")
    };
    match HeaderValue::from_str(&location) {
        Ok(v) => (StatusCode::PERMANENT_REDIRECT, [(header::LOCATION, v)]).into_response(),
        Err(_) => StatusCode::BAD_REQUEST.into_response(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn headers(pairs: &[(&str, &str)]) -> HeaderMap {
        let mut h = HeaderMap::new();
        for (k, v) in pairs {
            h.append(
                http::HeaderName::from_bytes(k.as_bytes()).unwrap(),
                HeaderValue::from_str(v).unwrap(),
            );
        }
        h
    }

    fn conn(ip: &str) -> Option<ConnInfo> {
        Some(ConnInfo {
            peer: SocketAddr::new(ip.parse().unwrap(), 4000),
            tls: false,
        })
    }

    #[test]
    fn forwarded_headers_count_only_from_trusted_proxies() {
        let uri: http::Uri = "/x".parse().unwrap();
        let h = headers(&[
            ("x-forwarded-for", "198.51.100.7, 10.0.0.2"),
            ("x-forwarded-proto", "https"),
            ("x-forwarded-host", "photos.example.org"),
            ("host", "10.0.0.9:8484"),
        ]);
        let none = meta(conn("10.0.0.2"), &h, &uri, &[]);
        assert_eq!(none.ip.to_string(), "10.0.0.2");
        assert!(!none.https);
        assert_eq!(none.host.as_deref(), Some("10.0.0.9:8484"));
        let proxies = parse_proxies(&["10.0.0.0/24".into()]).unwrap();
        let m = meta(conn("10.0.0.2"), &h, &uri, &proxies);
        assert_eq!(m.ip.to_string(), "198.51.100.7");
        assert!(m.https);
        assert_eq!(m.host.as_deref(), Some("photos.example.org"));
        // A client cannot pretend to be someone else by adding entries on
        // the left.
        let h = headers(&[("x-forwarded-for", "203.0.113.1, 198.51.100.7")]);
        assert_eq!(
            meta(conn("10.0.0.2"), &h, &uri, &proxies).ip.to_string(),
            "198.51.100.7"
        );
        assert!(parse_proxies(&["nonsense".into()]).is_err());
        assert_eq!(
            parse_proxies(&["192.0.2.1".into()]).unwrap()[0].to_string(),
            "192.0.2.1/32"
        );
    }

    #[test]
    fn redirects_keep_the_host_and_path() {
        let uri: http::Uri = "/photos?x=1".parse().unwrap();
        let m = ClientMeta {
            ip: "192.0.2.1".parse().unwrap(),
            https: false,
            host: Some("nas.local:8484".into()),
        };
        let r = redirect(&m, 8485, &uri);
        assert_eq!(r.status(), StatusCode::PERMANENT_REDIRECT);
        assert_eq!(
            r.headers()[header::LOCATION],
            "https://nas.local:8485/photos?x=1"
        );
        let m6 = ClientMeta {
            host: Some("[2001:db8::1]:8484".into()),
            ..m
        };
        assert_eq!(
            redirect(&m6, 443, &uri).headers()[header::LOCATION],
            "https://[2001:db8::1]/photos?x=1"
        );
    }
}
