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
    /// A written file was checked again (`verify`, or a sync's recheck)
    /// but the verdict is not yet recorded.
    Checked { file: i64 },
    /// A purge removed the files of an item but not yet its rows.
    PurgeFilesRemoved { asset: i64 },
    /// A media job was claimed and is about to run.
    MediaJobStarted { job: i64 },
    /// Planning an account's media work is about to start.
    PlanningMedia { account: i64 },
    /// A step of a folder move is recorded as started (`done: false`, the
    /// step not yet run; can fail) or has run but is not yet recorded as
    /// done (`done: true`).
    FolderMoveStep { seq: i64, done: bool },
    /// The same for undoing a step.
    FolderMoveUndo { seq: i64, done: bool },
}

pub type HookFuture = Pin<Box<dyn Future<Output = ()> + Send>>;

/// What a test hooks into the engine.
pub trait Hooks: Send + Sync {
    /// Called at each point; a returned future is awaited before the
    /// engine goes on.
    fn at(&self, point: HookPoint) -> Option<HookFuture>;

    /// Called at each point that can fail; an error makes the step fail
    /// with it.
    fn fail(&self, _point: HookPoint) -> Option<String> {
        None
    }
}

/// The error a test wants a step to fail with, if any.
pub(crate) fn failure(
    hooks: &Option<std::sync::Arc<dyn Hooks>>,
    point: HookPoint,
) -> Option<String> {
    hooks.as_ref().and_then(|h| h.fail(point))
}

pub(crate) async fn reach(hooks: &Option<std::sync::Arc<dyn Hooks>>, point: HookPoint) {
    if let Some(h) = hooks
        && let Some(f) = h.at(point)
    {
        f.await;
    }
}
