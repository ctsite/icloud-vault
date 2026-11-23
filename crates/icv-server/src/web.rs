//! The website's static files: the built single-page application, with a
//! fallback to `index.html` for its routes, or a small placeholder page
//! when the program was built without it.
//!
//! Files are looked up by exact name in a table, so a request path cannot
//! reach anything else; [`asset_key`] also refuses any path with `..`,
//! empty or hidden segments, backslashes or control characters.
//!
//! Caching: files under `assets/` carry a content hash in their name and
//! are cached for a year (`immutable`); everything else, `index.html`
//! included, is revalidated on every use (`no-cache` with an `ETag`).

use std::collections::HashMap;
use std::sync::Arc;

use axum::body::Body;
use axum::extract::State;
use axum::response::{IntoResponse, Response};
use http::{HeaderMap, HeaderValue, Method, StatusCode, Uri, header};

use crate::state::AppState;
use crate::util::{b64url, sha256};

/// One file.
#[derive(Debug, Clone)]
pub struct Asset {
    pub bytes: Arc<[u8]>,
    pub content_type: &'static str,
    pub etag: String,
}

/// Where the website's files come from.
pub trait AssetSource: Send + Sync {
    /// The file at `key` (a path relative to the site's root, without a
    /// leading slash).
    fn get(&self, key: &str) -> Option<Asset>;
    /// Whether a built website is there (an `index.html`).
    fn has_site(&self) -> bool {
        self.get("index.html").is_some()
    }
}

/// Files held in memory, by key.
pub struct MemoryAssets {
    files: HashMap<String, Asset>,
}

impl MemoryAssets {
    pub fn new<I, K, B>(files: I) -> Self
    where
        I: IntoIterator<Item = (K, B)>,
        K: Into<String>,
        B: Into<Vec<u8>>,
    {
        Self {
            files: files
                .into_iter()
                .map(|(k, b)| {
                    let k = k.into();
                    let bytes: Vec<u8> = b.into();
                    let asset = Asset {
                        etag: format!("\"{}\"", &b64url(&sha256(&bytes))[..22]),
                        content_type: content_type(&k),
                        bytes: bytes.into(),
                    };
                    (k, asset)
                })
                .collect(),
        }
    }

    /// The files built into the program (empty without a website).
    pub fn embedded() -> Self {
        static FILES: &[(&str, &[u8])] = include!(concat!(env!("OUT_DIR"), "/web_assets.rs"));
        Self::new(FILES.iter().map(|(k, b)| (*k, b.to_vec())))
    }
}

impl AssetSource for MemoryAssets {
    fn get(&self, key: &str) -> Option<Asset> {
        self.files.get(key).cloned()
    }
}

/// The content type of a file name.
pub fn content_type(name: &str) -> &'static str {
    let ext = name.rsplit_once('.').map_or("", |(_, e)| e);
    match ext.to_ascii_lowercase().as_str() {
        "html" => "text/html; charset=utf-8",
        "js" | "mjs" => "text/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "json" => "application/json",
        "webmanifest" => "application/manifest+json",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "webp" => "image/webp",
        "ico" => "image/x-icon",
        "woff2" => "font/woff2",
        "woff" => "font/woff",
        "txt" => "text/plain; charset=utf-8",
        "map" => "application/json",
        "wasm" => "application/wasm",
        _ => "application/octet-stream",
    }
}

/// The table key for a request path, or `None` when the path is not one a
/// file could have. `/` is `index.html`.
pub fn asset_key(path: &str) -> Option<String> {
    let rest = path.strip_prefix('/')?;
    if rest.is_empty() {
        return Some("index.html".into());
    }
    // A route of the application may end in a slash.
    let rest = rest.strip_suffix('/').unwrap_or(rest);
    let decoded = percent_encoding::percent_decode_str(rest)
        .decode_utf8()
        .ok()?;
    let mut out = Vec::new();
    for seg in decoded.split('/') {
        let bad = seg.is_empty()
            || seg.starts_with('.')
            || seg.len() > 255
            || seg.chars().any(|c| {
                c.is_control() || matches!(c, '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|')
            });
        if bad {
            return None;
        }
        out.push(seg);
    }
    Some(out.join("/"))
}

fn cache_control(key: &str) -> &'static str {
    if key.starts_with("assets/") {
        "public, max-age=31536000, immutable"
    } else {
        "no-cache"
    }
}

fn file_response(asset: &Asset, key: &str, headers: &HeaderMap, method: &Method) -> Response {
    let not_modified = headers
        .get(header::IF_NONE_MATCH)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| {
            v.split(',')
                .any(|t| t.trim() == asset.etag || t.trim() == "*")
        });
    let mut res = if not_modified {
        StatusCode::NOT_MODIFIED.into_response()
    } else if method == Method::HEAD {
        let mut r = Response::new(Body::empty());
        if let Ok(v) = HeaderValue::from_str(&asset.bytes.len().to_string()) {
            r.headers_mut().insert(header::CONTENT_LENGTH, v);
        }
        r
    } else {
        Response::new(Body::from(axum::body::Bytes::from_owner(SharedBytes(
            asset.bytes.clone(),
        ))))
    };
    let h = res.headers_mut();
    h.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static(asset.content_type),
    );
    h.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static(cache_control(key)),
    );
    if let Ok(v) = HeaderValue::from_str(&asset.etag) {
        h.insert(header::ETAG, v);
    }
    res
}

struct SharedBytes(Arc<[u8]>);

impl AsRef<[u8]> for SharedBytes {
    fn as_ref(&self) -> &[u8] {
        &self.0
    }
}

/// The page shown when the program was built without the website. No
/// inline script or style (the content security policy forbids them).
const PLACEHOLDER: &str = "<!doctype html>
<html lang=\"en\">
<head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">
<title>Vault for iCloud</title></head>
<body>
<h1>Vault for iCloud</h1>
<p>The service is running, but this build does not include the website.</p>
<p>The API is at <code>/api/v1</code>; its description is at <a href=\"/api/v1/openapi.json\">/api/v1/openapi.json</a>.</p>
</body>
</html>
";

/// Serves the website: a file, the application's `index.html` for its
/// routes, or the placeholder page.
pub async fn serve(
    State(state): State<AppState>,
    method: Method,
    uri: Uri,
    headers: HeaderMap,
) -> Response {
    if method != Method::GET && method != Method::HEAD {
        return crate::error::ApiError::new(
            StatusCode::METHOD_NOT_ALLOWED,
            "request.method_not_allowed",
        )
        .into_response();
    }
    let assets = &state.inner.assets;
    let Some(key) = asset_key(uri.path()) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    if let Some(asset) = assets.get(&key) {
        return file_response(&asset, &key, &headers, &method);
    }
    // A missing file (a name with an extension, or under assets/) is a 404;
    // anything else is a route of the application.
    let last = key.rsplit('/').next().unwrap_or("");
    if key != "index.html" && (key.starts_with("assets/") || last.contains('.')) {
        return StatusCode::NOT_FOUND.into_response();
    }
    match assets.get("index.html") {
        Some(index) => file_response(&index, "index.html", &headers, &method),
        None => {
            let mut r = (StatusCode::OK, PLACEHOLDER).into_response();
            r.headers_mut().insert(
                header::CONTENT_TYPE,
                HeaderValue::from_static("text/html; charset=utf-8"),
            );
            r.headers_mut()
                .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-cache"));
            r
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_of_ordinary_paths() {
        assert_eq!(asset_key("/").as_deref(), Some("index.html"));
        assert_eq!(
            asset_key("/assets/index-D2X38d1W.js").as_deref(),
            Some("assets/index-D2X38d1W.js")
        );
        assert_eq!(asset_key("/photos/2024").as_deref(), Some("photos/2024"));
        assert_eq!(asset_key("/caf%C3%A9").as_deref(), Some("café"));
        assert_eq!(asset_key("/photos/").as_deref(), Some("photos"));
        for bad in [
            "",
            "x",
            "//",
            "/..",
            "/../etc/passwd",
            "/a/../b",
            "/a//b",
            "/.env",
            "/%2e%2e/x",
            "/a%2f..%2fb",
            "/a\\b",
            "/a%5c..",
            "/%00",
            "/a%0ab",
            "/c:/x",
            "/%ff",
        ] {
            assert_eq!(asset_key(bad), None, "{bad:?}");
        }
    }

    /// Random paths never produce a key that could climb out, whatever
    /// they decode to.
    #[test]
    fn no_path_escapes() {
        let mut seed = 0x2545_f491_4f6c_dd1du64;
        let mut next = || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };
        let pieces = [
            "/", ".", "..", "%2e", "%2E", "%2f", "%5c", "\\", "a", "b.js", "%00", "%", "~",
            "assets",
        ];
        for _ in 0..50_000 {
            let n = usize::try_from(next() % 10).unwrap();
            let mut p = String::from("/");
            for _ in 0..n {
                p.push_str(pieces[usize::try_from(next() % pieces.len() as u64).unwrap()]);
            }
            if let Some(k) = asset_key(&p) {
                assert!(!k.starts_with('/'), "{p:?} -> {k:?}");
                assert!(!k.contains('\\') && !k.contains('\0'), "{p:?} -> {k:?}");
                assert!(
                    k.split('/').all(|s| !s.is_empty() && !s.starts_with('.')),
                    "{p:?} -> {k:?}"
                );
            }
        }
    }

    #[test]
    fn caching_rules() {
        assert_eq!(
            cache_control("assets/index-abc.js"),
            "public, max-age=31536000, immutable"
        );
        assert_eq!(cache_control("index.html"), "no-cache");
        assert_eq!(cache_control("theme-init.js"), "no-cache");
        assert_eq!(content_type("a/b.woff2"), "font/woff2");
        assert_eq!(
            content_type("manifest.webmanifest"),
            "application/manifest+json"
        );
    }
}
