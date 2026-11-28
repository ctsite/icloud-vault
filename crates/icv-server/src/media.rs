//! The media work of the server: what browsers are shown in place of the
//! originals (thumbnails, previews, posters, playable video) is made in the
//! background with the engine's media queue, at the engine's configured
//! concurrency, and the website hears of it.
//!
//! * Each sync plans the media work of what it brought ([`icv_engine`]),
//!   as its files land and at its end; this loop plans what is due outside
//!   a sync (an item whose files changed, a request for a rendition that
//!   was never planned) for the accounts the engine is not working on
//!   (which may be moving or removing their files), and runs the queue of
//!   every account, also during a sync.
//! * A job that needs a missing tool fails at once and waits for the tool
//!   (the engine queues it again when it starts with the tool present);
//!   meanwhile the item shows what there is (Apple's rendition, or its
//!   thumbnail in place of a preview).
//! * Renditions planning recorded and finished jobs are told to the
//!   website as `library.changed` with reason `media`, at most once per
//!   interval per account (a first sync brings thousands).

use std::collections::HashSet;
use std::time::Instant;

use icv_catalog::{AccountId, AssetId};

use crate::state::{AppState, Audience, ServerEvent};

/// Asks the loop to look at an item whose rendition was asked for and is
/// not there.
pub(crate) fn nudge(state: &AppState, asset: AssetId) {
    if !state.engine().has_media() {
        return;
    }
    let mut n = state
        .inner
        .media_nudged
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    // Bounded: a flood of requests does not grow it without end.
    if n.len() < 10_000 && n.insert(asset) {
        state.inner.media_wake.notify_one();
    }
}

/// Records that a media job of an account finished.
pub(crate) fn job_done(state: &AppState, account: Option<AccountId>) {
    if let Some(a) = account {
        state
            .inner
            .media_changed
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .insert(a);
    }
}

/// Records that planning gave items of an account something to show, or
/// queued jobs for them (which the loop then runs at once).
pub(crate) fn planned(state: &AppState, account: AccountId, jobs_queued: u64) {
    job_done(state, Some(account));
    if jobs_queued > 0 {
        state.inner.media_wake.notify_one();
    }
}

/// Tells the website about the accounts whose media changed.
fn flush(state: &AppState) {
    let changed: Vec<AccountId> = std::mem::take(
        &mut *state
            .inner
            .media_changed
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner),
    )
    .into_iter()
    .collect();
    for a in changed {
        state.library_changed(a, "media");
    }
}

/// Runs until the server stops.
pub(crate) async fn run(state: AppState) {
    let engine = state.engine().clone();
    if !engine.has_media() {
        return;
    }
    let stop = state.inner.stop.clone();
    let opts = state.options().clone();
    let mut last_flush = Instant::now();
    loop {
        if stop.is_cancelled() {
            return;
        }
        // Items asked for without a rendition: planned again if nothing
        // was ever tried for them.
        let nudged: Vec<AssetId> = std::mem::take(
            &mut *state
                .inner
                .media_nudged
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner),
        )
        .into_iter()
        .collect();
        if !nudged.is_empty() {
            let now = crate::util::now_ms();
            if let Err(e) = state
                .db(move |c| c.writer()?.replan_media_if_untried(&nudged, now))
                .await
            {
                tracing::warn!(error = %e.code, "cannot plan the media of items asked for");
            }
        }
        // What is due outside a sync, for the accounts not syncing now.
        let due: Vec<AccountId> = match state
            .db(|c| {
                let accounts = c.reader()?.accounts()?;
                let mut w = c.writer()?;
                let mut out = Vec::new();
                for a in accounts {
                    if !w.assets_due_for_media(a.id, None, 1)?.is_empty() {
                        out.push(a.id);
                    }
                }
                Ok(out)
            })
            .await
        {
            Ok(d) => d,
            Err(e) => {
                tracing::warn!(error = %e.code, "cannot look for media work");
                Vec::new()
            }
        };
        let mut seen: HashSet<AccountId> = HashSet::new();
        for a in due {
            if engine.is_running(a) || !seen.insert(a) {
                continue;
            }
            if let Err(e) = engine.plan_media(a).await {
                tracing::warn!(account = a.get(), error = %e, "planning media work failed");
            }
        }
        let report = match engine
            .run_media_jobs(Some(opts.media_batch.max(1)), stop.clone())
            .await
        {
            Ok(r) => r,
            Err(e) => {
                tracing::warn!(error = %e, "running media jobs failed");
                icv_engine::MediaReport::default()
            }
        };
        let worked = report.jobs_done + report.jobs_failed + report.jobs_waiting_for_tools > 0;
        if last_flush.elapsed() >= opts.media_event_interval {
            flush(&state);
            last_flush = Instant::now();
        }
        if worked {
            continue;
        }
        let wait = opts.media_idle_interval.min(opts.media_event_interval);
        tokio::select! {
            () = stop.cancelled() => return,
            () = state.inner.media_wake.notified() => {}
            () = tokio::time::sleep(wait) => {}
        }
    }
}

impl AppState {
    /// Tells the website that items of an account changed (`library.changed`
    /// to those who may see or manage the account).
    pub fn library_changed(&self, account: AccountId, reason: &str) {
        self.publish(ServerEvent {
            audience: Audience::Account(account),
            event: "library.changed".into(),
            data: serde_json::json!({ "reason": reason }),
        });
    }
}
