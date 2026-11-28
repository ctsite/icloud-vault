//! Response headers for every answer: the content security policy and
//! other security headers, no caching of API answers, and the request id
//! inside problem documents.

use axum::body::Body;
use axum::extract::Request;
use axum::middleware::Next;
use axum::response::Response;
use http::{HeaderName, HeaderValue, header};

/// The content security policy: the website is a static application that
/// loads nothing from other origins and runs no inline script. Inline
/// `<style>` elements are allowed (the dialogs' scroll lock inserts one
/// sized to the scrollbar); style attributes in markup are not.
pub const CONTENT_SECURITY_POLICY: &str = "default-src 'self'; script-src 'self'; style-src 'self'; \
     style-src-elem 'self' 'unsafe-inline'; style-src-attr 'none'; img-src 'self' blob:; \
     font-src 'self'; connect-src 'self'; worker-src 'self'; manifest-src 'self'; \
     media-src 'self' blob:; object-src 'none'; base-uri 'self'; form-action 'self'; \
     frame-ancestors 'none'";

/// The `Permissions-Policy`: no powerful features.
pub const PERMISSIONS_POLICY: &str = "camera=(), microphone=(), geolocation=(), payment=(), usb=()";

/// The policy when the QNAP package runs the service: the page may also
/// ask the same host on another port (`connect-src`), so that after a port
/// change it can find the new address before moving there. Only for a
/// host name or an IPv4 address (what a source expression can name).
pub fn packaged_policy(host: &str) -> Option<String> {
    let name = match host.rfind(':') {
        Some(i) if !host.contains(']') => &host[..i],
        _ => host,
    };
    let fits = !name.is_empty()
        && name.len() <= 253
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-')
        && !name.starts_with(['.', '-']);
    fits.then(|| {
        CONTENT_SECURITY_POLICY.replace(
            "connect-src 'self'",
            &format!("connect-src 'self' http://{name}:* https://{name}:*"),
        )
    })
}

/// Adds the security headers; API answers are not cached; problem
/// documents get the request id.
pub async fn security_headers(
    axum::extract::State(state): axum::extract::State<crate::state::AppState>,
    req: Request,
    next: Next,
) -> Response {
    let api = req.uri().path().starts_with("/api/");
    let health = req.uri().path() == "/api/v1/health";
    // The host the page was opened with: the `Host` header, or with
    // HTTP/2 (HTTPS in browsers) the request's authority.
    let policy = if crate::ports::packaged(&state) {
        req.headers()
            .get(header::HOST)
            .and_then(|h| h.to_str().ok())
            .or_else(|| req.uri().authority().map(http::uri::Authority::as_str))
            .and_then(packaged_policy)
    } else {
        None
    };
    let request_id = req
        .headers()
        .get("x-request-id")
        .and_then(|v| v.to_str().ok())
        .map(str::to_owned);
    let mut res = next.run(req).await;
    let h = res.headers_mut();
    let set = |h: &mut http::HeaderMap, name: HeaderName, value: &'static str| {
        h.insert(name, HeaderValue::from_static(value));
    };
    match policy.and_then(|p| HeaderValue::from_str(&p).ok()) {
        Some(p) => {
            h.insert(header::CONTENT_SECURITY_POLICY, p);
        }
        None => set(h, header::CONTENT_SECURITY_POLICY, CONTENT_SECURITY_POLICY),
    }
    set(h, header::X_CONTENT_TYPE_OPTIONS, "nosniff");
    set(h, header::X_FRAME_OPTIONS, "DENY");
    set(h, header::REFERRER_POLICY, "same-origin");
    set(
        h,
        HeaderName::from_static("permissions-policy"),
        PERMISSIONS_POLICY,
    );
    set(
        h,
        HeaderName::from_static("cross-origin-opener-policy"),
        "same-origin",
    );
    // The health check may be asked from the website at another port (a
    // port change, see `packaged_policy`); it says nothing private.
    set(
        h,
        HeaderName::from_static("cross-origin-resource-policy"),
        if health {
            "cross-origin"
        } else {
            "same-origin"
        },
    );
    if api && !h.contains_key(header::CACHE_CONTROL) {
        set(h, header::CACHE_CONTROL, "no-store");
    }
    let problem = h
        .get(header::CONTENT_TYPE)
        .is_some_and(|v| v.as_bytes().starts_with(b"application/problem+json"));
    if problem && let Some(id) = request_id {
        res = with_request_id(res, &id).await;
    }
    res
}

async fn with_request_id(res: Response, id: &str) -> Response {
    let (mut parts, body) = res.into_parts();
    let Ok(bytes) = axum::body::to_bytes(body, 64 * 1024).await else {
        return Response::from_parts(parts, Body::empty());
    };
    let body = match serde_json::from_slice::<serde_json::Value>(&bytes) {
        Ok(serde_json::Value::Object(mut map)) => {
            map.insert("requestId".into(), serde_json::Value::String(id.to_owned()));
            let text = serde_json::Value::Object(map).to_string();
            parts.headers.remove(header::CONTENT_LENGTH);
            Body::from(text)
        }
        _ => Body::from(bytes),
    };
    Response::from_parts(parts, body)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_packaged_policy_names_the_host_on_any_port() {
        let p = packaged_policy("nas.example.test:8485").unwrap();
        assert!(
            p.contains("connect-src 'self' http://nas.example.test:* https://nas.example.test:*;")
        );
        assert_eq!(
            p.replace(" http://nas.example.test:* https://nas.example.test:*", ""),
            CONTENT_SECURITY_POLICY
        );
        assert!(
            packaged_policy("192.0.2.10")
                .unwrap()
                .contains("http://192.0.2.10:*")
        );
        // An IPv6 address or anything odd: no source expression fits.
        for bad in ["[::1]:8484", "", "a b", "x;y", ".example", "-x"] {
            assert!(packaged_policy(bad).is_none(), "{bad}");
        }
    }
}
