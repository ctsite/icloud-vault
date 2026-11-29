//! Reads the records the catalog keeps again, once after an upgrade whose
//! parsing of iCloud's records adds something
//! ([`icv_engine::mapping::EXTRACT_VERSION`]): for 0.1.3, who is in each
//! photo, merged people, and face crops. Nothing is asked of iCloud.
//!
//! Each step is one short write of at most [`REREAD_BATCH`] records,
//! followed by a pause, so that a running sync's writes and the website's
//! reads go on in between; a pass resumes where it stopped after a restart.
//! The website hears of the accounts whose items changed as
//! `library.changed` with reason `people`, at most every [`TELL_EVERY`] and
//! once at the end. Reading again sends no `asset.updated`.

use std::collections::HashSet;
use std::time::{Duration, Instant};

use icv_catalog::{AccountId, REREAD_BATCH};
use icv_engine::mapping::{EXTRACT_VERSION, reparse};

use crate::state::AppState;

/// Between two steps.
const PAUSE: Duration = Duration::from_millis(100);
/// How often the website hears of the progress.
const TELL_EVERY: Duration = Duration::from_secs(10);
/// After a failed step.
const AFTER_FAILURE: Duration = Duration::from_secs(5 * 60);

fn tell(state: &AppState, changed: &mut HashSet<AccountId>) {
    for a in changed.drain() {
        state.library_changed(a, "people");
    }
}

pub(crate) async fn run(state: AppState) {
    let stop = state.inner.stop.clone();
    let mut changed: HashSet<AccountId> = HashSet::new();
    let mut last_told = Instant::now();
    let mut read = 0u64;
    let mut items = 0u64;
    let started = Instant::now();
    loop {
        if stop.is_cancelled() {
            return;
        }
        let now = icv_catalog::time::now_ms();
        let wait = match state
            .db(move |c| {
                c.writer()?
                    .reread_records(EXTRACT_VERSION, REREAD_BATCH, now, &reparse)
            })
            .await
        {
            Ok(step) if !step.more => {
                tell(&state, &mut changed);
                if read > 0 {
                    tracing::info!(
                        records = read,
                        items,
                        seconds = started.elapsed().as_secs(),
                        "read the kept records again"
                    );
                }
                return;
            }
            Ok(step) => {
                if read == 0 {
                    tracing::info!("reading the kept records again for who is in each photo");
                }
                read += step.records;
                items += step.assets;
                changed.extend(step.accounts);
                if last_told.elapsed() >= TELL_EVERY {
                    tell(&state, &mut changed);
                    last_told = Instant::now();
                }
                PAUSE
            }
            Err(e) => {
                tracing::warn!(error = %e.code, "cannot read the kept records again");
                AFTER_FAILURE
            }
        };
        tokio::select! {
            () = stop.cancelled() => return,
            () = tokio::time::sleep(wait) => {}
        }
    }
}
