//! Names the places of items in the background: what a sync did not name
//! as it wrote the items (every item of a catalog an earlier version made,
//! or all of them again when the place data is new), in small batches.
//!
//! Each batch is one short write (at most [`icv_catalog::FILL_BATCH`]
//! items), followed by a pause, so that a running sync's writes and the
//! website's reads go on in between. The website hears of the accounts
//! whose items got places as `library.changed` with reason `places`, at
//! most every [`TELL_EVERY`] and once at the end. Naming sends no
//! `asset.updated`.

use std::collections::HashSet;
use std::time::{Duration, Instant};

use icv_catalog::{AccountId, FILL_BATCH};

use crate::state::AppState;

/// Between two batches.
const PAUSE: Duration = Duration::from_millis(100);
/// How often the website hears of the progress.
const TELL_EVERY: Duration = Duration::from_secs(10);
/// How often to look again once nothing is due (a sync names what it
/// brings itself).
const IDLE: Duration = Duration::from_secs(15 * 60);

fn tell(state: &AppState, changed: &mut HashSet<AccountId>) {
    for a in changed.drain() {
        state.library_changed(a, "places");
    }
}

pub(crate) async fn run(state: AppState) {
    let stop = state.inner.stop.clone();
    match state.db(|c| Ok(c.place_resolver().is_some())).await {
        Ok(true) => {}
        _ => return,
    }
    let mut changed: HashSet<AccountId> = HashSet::new();
    let mut last_told = Instant::now();
    let mut named = 0u64;
    let mut started: Option<Instant> = None;
    loop {
        if stop.is_cancelled() {
            return;
        }
        let wait = match state.db(|c| c.writer()?.fill_places(FILL_BATCH)).await {
            Ok(f) => {
                if f.filled > 0 && started.is_none() {
                    started = Some(Instant::now());
                    tracing::info!("naming the places of items from their locations");
                }
                named += f.filled;
                changed.extend(f.accounts);
                if f.more {
                    if last_told.elapsed() >= TELL_EVERY {
                        tell(&state, &mut changed);
                        last_told = Instant::now();
                    }
                    PAUSE
                } else {
                    tell(&state, &mut changed);
                    if let Some(t) = started.take() {
                        tracing::info!(
                            items = named,
                            seconds = t.elapsed().as_secs(),
                            "named the places of items"
                        );
                        named = 0;
                    }
                    IDLE
                }
            }
            Err(e) => {
                tracing::warn!(error = %e.code, "cannot name the places of items");
                IDLE
            }
        };
        tokio::select! {
            () = stop.cancelled() => return,
            () = tokio::time::sleep(wait) => {}
        }
    }
}
