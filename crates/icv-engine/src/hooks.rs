//! Pause points for tests.
//!
//! A test that wants to know what survives a crash at a given place gives
//! the engine [`Hooks`] that never return at that place, then drops the
//! runtime: the engine stops there without running any cleanup, as it
//! would if the process were killed.

use std::future::Future;
use std::pin::Pin;

/// A place in the engine's work.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HookPoint {
    /// A page of changes was applied to the catalog (pages so far in this
    /// library).
    PageApplied { pages: u64 },
    /// A download has written part of a file and recorded it.
    Checkpointed { file: i64, bytes: u64 },
    /// A downloaded file was verified but not yet moved into place.
    Verified { file: i64 },
    /// A downloaded file is in place but not yet recorded.
    Placed { file: i64 },
    /// A downloaded file is recorded.
    Recorded { file: i64 },
    /// A purge removed the files of an item but not yet its rows.
    PurgeFilesRemoved { asset: i64 },
}

pub type HookFuture = Pin<Box<dyn Future<Output = ()> + Send>>;

/// What a test hooks into the engine.
pub trait Hooks: Send + Sync {
    /// Called at each point; a returned future is awaited before the
    /// engine goes on.
    fn at(&self, point: HookPoint) -> Option<HookFuture>;
}

pub(crate) async fn reach(hooks: &Option<std::sync::Arc<dyn Hooks>>, point: HookPoint) {
    if let Some(h) = hooks
        && let Some(f) = h.at(point)
    {
        f.await;
    }
}
