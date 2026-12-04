//! ZIP archives as answers: written on the blocking pool into a small
//! bounded channel that the response body drains, so an archive of any
//! size takes a few hundred kilobytes of memory and is never built on disk
//! first. A client that goes away closes the channel, which stops the
//! writer at its next chunk. A few archives run at a time, and fewer per
//! user or token; beyond that the answer is `429`.

use std::collections::HashMap;
use std::io::{self, Write};
use std::sync::{Arc, Mutex};

use axum::body::Body;
use axum::response::{IntoResponse, Response};
use bytes::Bytes;
use http::{HeaderMap, HeaderValue, StatusCode, header};
use tokio::sync::{OwnedSemaphorePermit, Semaphore, mpsc};

use crate::auth::Caller;
use crate::error::{ApiError, ApiResult};
use crate::files::{content_disposition, open_under};
use crate::routes::photos::ArchiveEntry;
use crate::state::AppState;
use crate::zip::ZipWriter;

/// Bytes gathered before a chunk is handed to the body.
const CHUNK: usize = 256 * 1024;
/// Chunks waiting for the client at most.
const QUEUE: usize = 4;

/// Who an archive is for, to count them per caller.
pub(crate) fn principal_key(caller: &Caller) -> String {
    match caller {
        // While signed in as someone: theirs only until that ends.
        Caller::User(s) => match &s.acting {
            None => format!("u{}", s.user.id),
            Some(a) => format!("u{}@u{}:{}", s.user.id, a.by.id, a.since),
        },
        Caller::Token(t) => format!("t{}", t.token),
    }
}

/// The archives running now: in all, and per caller.
pub struct ArchiveSlots {
    all: Arc<Semaphore>,
    per_caller: usize,
    running: Arc<Mutex<HashMap<String, usize>>>,
}

impl ArchiveSlots {
    pub fn new(total: usize, per_caller: usize) -> Self {
        Self {
            all: Arc::new(Semaphore::new(total.max(1))),
            per_caller: per_caller.max(1),
            running: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    /// Archives being written now.
    pub fn running(&self) -> usize {
        self.running
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .values()
            .sum()
    }

    fn take(&self, key: String) -> Option<Slot> {
        let permit = self.all.clone().try_acquire_owned().ok()?;
        let mut running = self
            .running
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let n = running.entry(key.clone()).or_insert(0);
        if *n >= self.per_caller {
            return None;
        }
        *n += 1;
        Some(Slot {
            _permit: permit,
            key,
            running: self.running.clone(),
        })
    }
}

/// A running archive's place; freed when the writer ends.
struct Slot {
    _permit: OwnedSemaphorePermit,
    key: String,
    running: Arc<Mutex<HashMap<String, usize>>>,
}

impl Drop for Slot {
    fn drop(&mut self) {
        let mut running = self
            .running
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(n) = running.get_mut(&self.key) {
            *n = n.saturating_sub(1);
            if *n == 0 {
                running.remove(&self.key);
            }
        }
    }
}

/// Hands what is written to the response body, a chunk at a time.
struct ChannelWriter {
    tx: mpsc::Sender<Result<Bytes, io::Error>>,
    buf: Vec<u8>,
}

impl ChannelWriter {
    fn send_buffer(&mut self) -> io::Result<()> {
        if self.buf.is_empty() {
            return Ok(());
        }
        let chunk = Bytes::from(std::mem::replace(&mut self.buf, Vec::with_capacity(CHUNK)));
        self.tx
            .blocking_send(Ok(chunk))
            .map_err(|_| io::Error::new(io::ErrorKind::BrokenPipe, "the client went away"))
    }
}

impl Write for ChannelWriter {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        self.buf.extend_from_slice(data);
        if self.buf.len() >= CHUNK {
            self.send_buffer()?;
        }
        Ok(data.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        self.send_buffer()
    }
}

/// Writes the archive of `entries` into `tx`. Files that are gone or
/// refused are left out (and logged); anything else ends the archive
/// early, which the client sees as a broken download.
fn write_archive(entries: Vec<ArchiveEntry>, tx: mpsc::Sender<Result<Bytes, io::Error>>) {
    let fail = tx.clone();
    let mut zip = ZipWriter::new(ChannelWriter {
        tx,
        buf: Vec::with_capacity(CHUNK),
    });
    for e in entries {
        let mut opened = match open_under(&e.root, &e.path) {
            Ok(o) => o,
            Err(err) => {
                tracing::warn!(path = %e.path, error = %err, "a file was left out of an archive");
                continue;
            }
        };
        if let Err(err) = zip.add(&e.name, e.time, opened.len, &mut opened.file) {
            if err.kind() != io::ErrorKind::BrokenPipe {
                tracing::warn!(error = %err, "an archive stopped");
                let _ = fail.blocking_send(Err(err));
            }
            return;
        }
    }
    if let Err(err) = zip.finish()
        && err.kind() != io::ErrorKind::BrokenPipe
    {
        let _ = fail.blocking_send(Err(err));
    }
}

/// Answers with the archive of `entries`, saved as `name`.
pub(crate) fn respond(
    state: &AppState,
    caller: &Caller,
    entries: Vec<ArchiveEntry>,
    name: &str,
) -> ApiResult<Response> {
    let Some(slot) = state.inner.archives.take(principal_key(caller)) else {
        return Err(ApiError::rate_limited(30));
    };
    let (tx, rx) = mpsc::channel::<Result<Bytes, io::Error>>(QUEUE);
    tokio::task::spawn_blocking(move || {
        let _slot = slot;
        write_archive(entries, tx);
    });
    let body = Body::from_stream(futures_util::stream::unfold(rx, |mut rx| async move {
        rx.recv().await.map(|item| (item, rx))
    }));
    let mut h = HeaderMap::new();
    h.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/zip"),
    );
    h.insert(header::CONTENT_DISPOSITION, content_disposition(name));
    h.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("private, no-store"),
    );
    h.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    Ok((StatusCode::OK, h, body).into_response())
}
