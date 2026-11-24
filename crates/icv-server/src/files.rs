//! Serving photo files from disk: originals and the other backup files,
//! Apple's renditions and those made here.
//!
//! Nothing from a request reaches the filesystem: handlers resolve an id
//! through the catalog (with the caller's `Viewer`) to a recorded path
//! under a configured root (an account's backup folder, the cache). The
//! path is then opened one component at a time below that root, never
//! following a symbolic link (`O_NOFOLLOW` on every component, so a link
//! put anywhere in a backup folder cannot lead out of it, and nothing can
//! swap one in between a check and the open), and only a regular file is
//! served. Its size comes from the open file itself.
//!
//! Answers support single byte ranges (video seeking), `ETag` and
//! `Last-Modified` with their conditional requests, and are streamed in
//! chunks without loading the file into memory.

use std::io::{self, SeekFrom};
use std::os::fd::OwnedFd;
use std::path::Path;
use std::time::SystemTime;

use axum::body::Body;
use axum::response::{IntoResponse, Response};
use bytes::{Bytes, BytesMut};
use http::{HeaderMap, HeaderValue, StatusCode, header};
use rustix::fs::{FileType, Mode, OFlags};
use tokio::io::{AsyncReadExt, AsyncSeekExt};

use crate::error::ApiError;

/// A file opened safely below its root.
#[derive(Debug)]
pub struct Opened {
    pub file: std::fs::File,
    pub len: u64,
    pub modified: Option<SystemTime>,
}

fn refused(what: &str) -> io::Error {
    io::Error::new(io::ErrorKind::PermissionDenied, what.to_owned())
}

/// Whether a stored relative path is one this module will open: `/`
/// separated, no empty, `.` or `..` component, no NUL, not absolute.
pub fn valid_relative(relative: &str) -> bool {
    !relative.is_empty()
        && !relative.starts_with('/')
        && relative
            .split('/')
            .all(|c| !c.is_empty() && c != "." && c != ".." && !c.contains('\0'))
}

/// Opens `relative` below `root` without following symbolic links (the
/// root itself may be one: it is configured, not requested). Blocking.
pub fn open_under(root: &Path, relative: &str) -> io::Result<Opened> {
    if !valid_relative(relative) {
        return Err(refused("not a plain relative path"));
    }
    let dir_flags = OFlags::RDONLY | OFlags::DIRECTORY | OFlags::CLOEXEC;
    let mut dir: OwnedFd = rustix::fs::open(root, dir_flags, Mode::empty())?;
    let parts: Vec<&str> = relative.split('/').collect();
    let (last, folders) = parts.split_last().ok_or_else(|| refused("empty path"))?;
    for name in folders {
        dir = rustix::fs::openat(&dir, *name, dir_flags | OFlags::NOFOLLOW, Mode::empty())?;
    }
    // Non-blocking, so a FIFO put there cannot hold the open; it is then
    // refused as not a regular file.
    let fd = rustix::fs::openat(
        &dir,
        *last,
        OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::CLOEXEC | OFlags::NONBLOCK,
        Mode::empty(),
    )?;
    let st = rustix::fs::fstat(&fd)?;
    if FileType::from_raw_mode(st.st_mode) != FileType::RegularFile {
        return Err(refused("not a regular file"));
    }
    let file = std::fs::File::from(fd);
    let meta = file.metadata()?;
    Ok(Opened {
        len: meta.len(),
        modified: meta.modified().ok(),
        file,
    })
}

/// How an answer may be cached.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Caching {
    /// The URL names this content for good.
    Immutable,
    /// Check with the server before using a stored copy.
    Revalidate,
    /// Never store.
    NoStore,
}

impl Caching {
    fn header(self) -> &'static str {
        match self {
            Self::Immutable => "private, max-age=31536000, immutable",
            Self::Revalidate => "private, no-cache",
            Self::NoStore => "private, no-store",
        }
    }
}

/// What to say about a file besides its bytes.
#[derive(Debug, Clone)]
pub struct Serve {
    pub content_type: String,
    /// A strong validator of the content (quoted when sent).
    pub etag: String,
    pub caching: Caching,
    /// Sent as an attachment under this name.
    pub attachment: Option<String>,
}

/// A name fit for `Content-Disposition`: no control characters, quotes,
/// backslashes or path separators.
pub fn safe_name(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| {
            if c.is_control() || matches!(c, '"' | '\\' | '/' | ';') {
                '_'
            } else {
                c
            }
        })
        .collect();
    let trimmed = cleaned.trim().trim_start_matches('.').to_owned();
    if trimmed.is_empty() {
        "download".to_owned()
    } else {
        trimmed
    }
}

/// `attachment; filename="…"`, with `filename*` for names beyond ASCII.
pub fn content_disposition(name: &str) -> HeaderValue {
    let name = safe_name(name);
    let ascii: String = name
        .chars()
        .map(|c| if c.is_ascii() { c } else { '_' })
        .collect();
    let mut v = format!("attachment; filename=\"{ascii}\"");
    if !name.is_ascii() {
        // RFC 8187's attr-char are left as they are.
        const ENCODED: &percent_encoding::AsciiSet = &percent_encoding::NON_ALPHANUMERIC
            .remove(b'!')
            .remove(b'#')
            .remove(b'$')
            .remove(b'&')
            .remove(b'+')
            .remove(b'-')
            .remove(b'.')
            .remove(b'^')
            .remove(b'_')
            .remove(b'`')
            .remove(b'|')
            .remove(b'~');
        let encoded = percent_encoding::utf8_percent_encode(&name, ENCODED);
        v.push_str(&format!("; filename*=UTF-8''{encoded}"));
    }
    HeaderValue::from_str(&v).unwrap_or_else(|_| HeaderValue::from_static("attachment"))
}

/// A byte range asked for, resolved against the length.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Range {
    /// The whole file (no range, or one that cannot be honoured as one
    /// range).
    Full,
    /// Bytes `start..=end`.
    Part(u64, u64),
    /// Nothing of the file is in the range.
    Unsatisfiable,
}

/// Reads `Range: bytes=…`. Several ranges, other units and malformed
/// values are answered with the whole file, as the standard allows.
pub fn parse_range(value: Option<&str>, len: u64) -> Range {
    let Some(v) = value else {
        return Range::Full;
    };
    let Some(spec) = v.trim().strip_prefix("bytes=") else {
        return Range::Full;
    };
    if spec.contains(',') {
        return Range::Full;
    }
    let Some((a, b)) = spec.trim().split_once('-') else {
        return Range::Full;
    };
    let (a, b) = (a.trim(), b.trim());
    if a.is_empty() {
        // The last `b` bytes.
        let Ok(n) = b.parse::<u64>() else {
            return Range::Full;
        };
        if n == 0 || len == 0 {
            return Range::Unsatisfiable;
        }
        return Range::Part(len.saturating_sub(n), len - 1);
    }
    let Ok(start) = a.parse::<u64>() else {
        return Range::Full;
    };
    let end = if b.is_empty() {
        len.saturating_sub(1)
    } else {
        match b.parse::<u64>() {
            Ok(e) if e >= start => e.min(len.saturating_sub(1)),
            _ => return Range::Full,
        }
    };
    if start >= len {
        return Range::Unsatisfiable;
    }
    Range::Part(start, end)
}

fn http_date(t: SystemTime) -> String {
    httpdate::fmt_http_date(t)
}

/// Whether an `If-None-Match` value names `etag` (or is `*`).
fn none_match(value: &str, etag: &str) -> bool {
    value
        .split(',')
        .map(str::trim)
        .any(|v| v == "*" || v.trim_start_matches("W/") == etag)
}

/// Whether the request's conditions say the client's copy is current.
pub fn not_modified(req: &HeaderMap, etag: &str, modified: Option<SystemTime>) -> bool {
    if let Some(v) = req.get(header::IF_NONE_MATCH).and_then(|v| v.to_str().ok()) {
        return none_match(v, etag);
    }
    if let (Some(since), Some(m)) = (
        req.get(header::IF_MODIFIED_SINCE)
            .and_then(|v| v.to_str().ok())
            .and_then(|v| httpdate::parse_http_date(v).ok()),
        modified,
    ) {
        // Whole seconds, as the header has them.
        let secs = |t: SystemTime| {
            t.duration_since(SystemTime::UNIX_EPOCH)
                .map(|d| d.as_secs())
                .unwrap_or(0)
        };
        return secs(m) <= secs(since);
    }
    false
}

/// Whether `If-Range` lets a range be used.
fn if_range_ok(req: &HeaderMap, etag: &str, modified: Option<SystemTime>) -> bool {
    let Some(v) = req.get(header::IF_RANGE).and_then(|v| v.to_str().ok()) else {
        return true;
    };
    let v = v.trim();
    if v.starts_with('"') {
        return v == etag;
    }
    match (httpdate::parse_http_date(v), modified) {
        (Ok(since), Some(m)) => {
            let secs = |t: SystemTime| {
                t.duration_since(SystemTime::UNIX_EPOCH)
                    .map(|d| d.as_secs())
                    .unwrap_or(0)
            };
            secs(m) == secs(since)
        }
        _ => false,
    }
}

/// Bytes read at a time.
const CHUNK: usize = 128 * 1024;

/// A body that reads `len` bytes of `file` from `start`, a chunk at a
/// time.
fn stream_body(file: std::fs::File, start: u64, len: u64) -> Body {
    let file = tokio::fs::File::from_std(file);
    let stream = futures_util::stream::unfold(
        (file, start, len, false),
        |(mut file, pos, left, seeked)| async move {
            if left == 0 {
                return None;
            }
            if !seeked
                && pos > 0
                && let Err(e) = file.seek(SeekFrom::Start(pos)).await
            {
                return Some((Err(e), (file, pos, 0, true)));
            }
            let want = usize::try_from(left.min(CHUNK as u64)).unwrap_or(CHUNK);
            let mut buf = BytesMut::zeroed(want);
            match file.read(&mut buf).await {
                Ok(0) => Some((
                    Err(io::Error::new(
                        io::ErrorKind::UnexpectedEof,
                        "the file became shorter while it was sent",
                    )),
                    (file, pos, 0, true),
                )),
                Ok(n) => {
                    buf.truncate(n);
                    let n64 = n as u64;
                    Some((
                        Ok::<Bytes, io::Error>(buf.freeze()),
                        (file, pos + n64, left - n64, true),
                    ))
                }
                Err(e) => Some((Err(e), (file, pos, 0, true))),
            }
        },
    );
    Body::from_stream(stream)
}

/// The answer for an opened file: 200, 206, 304 or 416.
pub fn respond(req: &HeaderMap, opened: Opened, serve: &Serve) -> Response {
    let etag = format!("\"{}\"", serve.etag);
    let mut h = HeaderMap::new();
    let put = |h: &mut HeaderMap, name: header::HeaderName, value: &str| {
        if let Ok(v) = HeaderValue::from_str(value) {
            h.insert(name, v);
        }
    };
    put(&mut h, header::ETAG, &etag);
    put(&mut h, header::CACHE_CONTROL, serve.caching.header());
    if let Some(m) = opened.modified {
        put(&mut h, header::LAST_MODIFIED, &http_date(m));
    }
    h.insert(header::ACCEPT_RANGES, HeaderValue::from_static("bytes"));
    h.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    if not_modified(req, &etag, opened.modified) {
        return (StatusCode::NOT_MODIFIED, h).into_response();
    }
    put(&mut h, header::CONTENT_TYPE, &serve.content_type);
    if let Some(name) = &serve.attachment {
        h.insert(header::CONTENT_DISPOSITION, content_disposition(name));
    }
    let len = opened.len;
    let range = if if_range_ok(req, &etag, opened.modified) {
        parse_range(req.get(header::RANGE).and_then(|v| v.to_str().ok()), len)
    } else {
        Range::Full
    };
    match range {
        Range::Full => {
            put(&mut h, header::CONTENT_LENGTH, &len.to_string());
            (StatusCode::OK, h, stream_body(opened.file, 0, len)).into_response()
        }
        Range::Part(a, b) => {
            let n = b - a + 1;
            put(&mut h, header::CONTENT_LENGTH, &n.to_string());
            put(
                &mut h,
                header::CONTENT_RANGE,
                &format!("bytes {a}-{b}/{len}"),
            );
            (
                StatusCode::PARTIAL_CONTENT,
                h,
                stream_body(opened.file, a, n),
            )
                .into_response()
        }
        Range::Unsatisfiable => {
            put(&mut h, header::CONTENT_RANGE, &format!("bytes */{len}"));
            h.remove(header::CONTENT_TYPE);
            h.remove(header::CONTENT_DISPOSITION);
            (StatusCode::RANGE_NOT_SATISFIABLE, h).into_response()
        }
    }
}

/// Opens and answers a file on the blocking pool; a file that is missing
/// or refused answers `404 not_found` (and is logged).
pub async fn serve_file(
    req: &HeaderMap,
    root: std::path::PathBuf,
    relative: String,
    serve: Serve,
) -> Result<Response, ApiError> {
    let rel = relative.clone();
    let opened = tokio::task::spawn_blocking(move || open_under(&root, &rel)).await?;
    match opened {
        Ok(o) => Ok(respond(req, o, &serve)),
        Err(e) => {
            if e.kind() != io::ErrorKind::NotFound {
                tracing::warn!(path = %relative, error = %e, "a recorded file could not be served");
            }
            Err(ApiError::not_found())
        }
    }
}

/// The media type of a file from its type identifier (Apple's UTI) or a
/// derivative's format.
pub fn media_type(uti: Option<&str>, format: Option<&str>) -> &'static str {
    match format {
        Some("webp") => return "image/webp",
        Some("jpeg" | "jpg") => return "image/jpeg",
        Some("mp4") => return "video/mp4",
        Some("png") => return "image/png",
        _ => {}
    }
    match uti.unwrap_or("") {
        "public.jpeg" => "image/jpeg",
        "public.png" => "image/png",
        "public.heic" => "image/heic",
        "public.heif" => "image/heif",
        "com.compuserve.gif" => "image/gif",
        "public.tiff" => "image/tiff",
        "org.webmproject.webp" => "image/webp",
        "public.avif" => "image/avif",
        "com.apple.quicktime-movie" => "video/quicktime",
        "public.mpeg-4" => "video/mp4",
        "public.avi" => "video/x-msvideo",
        "com.adobe.raw-image" => "image/x-adobe-dng",
        _ => "application/octet-stream",
    }
}

/// The file name extension of a media type, for names made here.
pub fn extension_of(media_type: &str) -> &'static str {
    match media_type {
        "image/jpeg" => "jpg",
        "image/png" => "png",
        "image/webp" => "webp",
        "image/heic" => "heic",
        "image/gif" => "gif",
        "video/mp4" => "mp4",
        "video/quicktime" => "mov",
        _ => "bin",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ranges() {
        assert_eq!(parse_range(None, 10), Range::Full);
        assert_eq!(parse_range(Some("bytes=0-"), 10), Range::Part(0, 9));
        assert_eq!(parse_range(Some("bytes=2-4"), 10), Range::Part(2, 4));
        assert_eq!(parse_range(Some("bytes=2-400"), 10), Range::Part(2, 9));
        assert_eq!(parse_range(Some("bytes=-3"), 10), Range::Part(7, 9));
        assert_eq!(parse_range(Some("bytes=-30"), 10), Range::Part(0, 9));
        assert_eq!(parse_range(Some("bytes=10-"), 10), Range::Unsatisfiable);
        assert_eq!(parse_range(Some("bytes=-0"), 10), Range::Unsatisfiable);
        assert_eq!(parse_range(Some("bytes=5-2"), 10), Range::Full);
        assert_eq!(parse_range(Some("bytes=0-1,4-5"), 10), Range::Full);
        assert_eq!(parse_range(Some("items=0-1"), 10), Range::Full);
        assert_eq!(parse_range(Some("bytes=x-"), 10), Range::Full);
        assert_eq!(parse_range(Some("bytes=0-0"), 0), Range::Unsatisfiable);
    }

    #[test]
    fn relative_paths() {
        assert!(valid_relative("2024/01/IMG_1.HEIC"));
        for bad in [
            "",
            "/etc/passwd",
            "a/../b",
            "a//b",
            "./a",
            "a/.",
            "..",
            "a\0b",
        ] {
            assert!(!valid_relative(bad), "{bad:?}");
        }
    }

    #[test]
    fn dispositions() {
        assert_eq!(
            content_disposition("IMG_1.HEIC").to_str().unwrap(),
            "attachment; filename=\"IMG_1.HEIC\""
        );
        let v = content_disposition("\u{53f0}\u{5317} \"1\".jpg");
        let v = v.to_str().unwrap();
        assert!(v.starts_with("attachment; filename=\"__ _1_.jpg\""), "{v}");
        assert!(
            v.contains("filename*=UTF-8''%E5%8F%B0%E5%8C%97%20_1_.jpg"),
            "{v}"
        );
        assert_eq!(safe_name("../..\r\n"), "_..__");
        assert_eq!(safe_name(".."), "download");
    }

    #[test]
    fn opening_refuses_links_and_escapes() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("root");
        std::fs::create_dir_all(root.join("a")).unwrap();
        std::fs::write(root.join("a/f.jpg"), b"ok").unwrap();
        std::fs::write(dir.path().join("secret"), b"no").unwrap();
        std::os::unix::fs::symlink(dir.path().join("secret"), root.join("a/link.jpg")).unwrap();
        std::os::unix::fs::symlink(dir.path(), root.join("up")).unwrap();
        let o = open_under(&root, "a/f.jpg").unwrap();
        assert_eq!(o.len, 2);
        assert!(open_under(&root, "a/link.jpg").is_err());
        assert!(open_under(&root, "up/secret").is_err());
        assert!(open_under(&root, "../secret").is_err());
        assert!(open_under(&root, "a").is_err(), "a folder is not served");
        assert_eq!(
            open_under(&root, "a/missing").unwrap_err().kind(),
            io::ErrorKind::NotFound
        );
    }
}
