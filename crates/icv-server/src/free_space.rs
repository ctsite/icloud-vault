//! Freeing iCloud space (`docs/api/free-space.md`): who may, what can be
//! chosen, and the runs, which belong to the server: a countdown, then
//! batches sent through the engine one after the other, each waiting for
//! iCloud's answer. A batch iCloud answers as busy is sent again after the
//! waits of [`FreeSpaceOptions::busy_waits`]; after three busy answers the
//! run ends and the rest waits for "try again". Nothing is ever sent again
//! by itself after a restart.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use http::StatusCode;
use icv_catalog::{
    Account, AccountId, AccountStatus, AssetId, FreeSpaceFilter, FreeSpaceItem, FreeSpaceRules,
    FreeSpaceRun, FreeSpaceRunId, MediaKind, Readiness, UserId, VaultMode, item_state, run_state,
};
use icv_engine::{BatchItem, EngineError, FreeSpaceSession, ItemOutcome};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use utoipa::ToSchema;

use crate::error::ApiError;
use crate::messages::{self as m, Message, Notice};
use crate::routes::views::UserSummary;
use crate::state::{AppState, Audience, ServerEvent};
use crate::util::rfc3339;

const DAY_MS: i64 = 86_400_000;

/// The numbers of freeing iCloud space.
#[derive(Debug, Clone)]
pub struct FreeSpaceOptions {
    /// Items in one run.
    pub max_per_run: usize,
    /// Items in one request to iCloud.
    pub batch_size: usize,
    /// Before anything is sent; the run can be cancelled meanwhile.
    pub countdown: Duration,
    /// After a busy answer, before the batch is sent again (the first and
    /// the second time; the third busy answer ends the run).
    pub busy_waits: [Duration; 2],
    /// A longer wait iCloud asks for ends the run at once (busy).
    pub max_retry_after: Duration,
    /// How long iCloud keeps Recently Deleted.
    pub recently_deleted_days: i64,
    /// "Only larger than".
    pub large_bytes: i64,
    /// Every file an item keeps must have been confirmed this recently.
    pub recheck_days: i64,
    /// How long a run waits for a sync of the account to end before it
    /// gives up (busy).
    pub sync_wait: Duration,
}

impl Default for FreeSpaceOptions {
    fn default() -> Self {
        Self {
            max_per_run: 10_000,
            batch_size: 200,
            countdown: Duration::from_secs(10),
            busy_waits: [Duration::from_secs(10), Duration::from_secs(20)],
            max_retry_after: Duration::from_secs(60),
            recently_deleted_days: 30,
            large_bytes: 100_000_000,
            recheck_days: 60,
            sync_wait: Duration::from_secs(30 * 60),
        }
    }
}

/// How a run running in this process is told to stop or cancel.
#[derive(Default)]
struct Control {
    wake: tokio::sync::Notify,
    stop: AtomicBool,
    cancel: AtomicBool,
}

/// The runs this process drives.
#[derive(Default)]
pub struct FreeSpaceHub {
    runs: Mutex<HashMap<FreeSpaceRunId, Arc<Control>>>,
    tasks: Mutex<Vec<tokio::task::JoinHandle<()>>>,
}

impl FreeSpaceHub {
    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<FreeSpaceRunId, Arc<Control>>> {
        self.runs
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn control(&self, run: FreeSpaceRunId) -> Option<Arc<Control>> {
        self.lock().get(&run).cloned()
    }

    /// Wakes a run to stop after its batch in flight.
    pub(crate) fn stop(&self, run: FreeSpaceRunId) {
        if let Some(c) = self.control(run) {
            c.stop.store(true, Ordering::SeqCst);
            c.wake.notify_one();
        }
    }

    /// Wakes a run counting down to end without sending anything.
    pub(crate) fn cancel(&self, run: FreeSpaceRunId) {
        if let Some(c) = self.control(run) {
            c.cancel.store(true, Ordering::SeqCst);
            c.wake.notify_one();
        }
    }

    /// Waits (a little) for the runs to end after a shutdown: each lets
    /// its batch in flight finish and records how it ended.
    pub(crate) async fn wait_for_runs(&self, grace: Duration) {
        let handles: Vec<_> = std::mem::take(
            &mut *self
                .tasks
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner),
        );
        let all = futures_util::future::join_all(handles);
        if tokio::time::timeout(grace, all).await.is_err() {
            tracing::warn!("free-space runs did not end in time");
        }
    }
}

/// Why the user may not free the account's iCloud space, in the order of
/// the contract (after "may see it"): not the owner, mirror mode, turned
/// off, signed out.
pub fn refusal(a: &Account, me: UserId, owner_name: Option<&str>) -> Option<ApiError> {
    if a.owner != Some(me) {
        let owner = owner_name.unwrap_or("?");
        return Some(
            ApiError::new(StatusCode::FORBIDDEN, "free_space.not_owner")
                .with_message(Message::new(m::FREE_SPACE_NOT_OWNER).arg("owner", owner)),
        );
    }
    if a.policy.mode == VaultMode::Mirror {
        return Some(ApiError::new(
            StatusCode::CONFLICT,
            "free_space.mirror_mode",
        ));
    }
    if !a.enabled {
        return Some(ApiError::new(
            StatusCode::CONFLICT,
            "free_space.account_disabled",
        ));
    }
    if a.status == AccountStatus::NeedsReauth {
        return Some(ApiError::new(
            StatusCode::CONFLICT,
            "free_space.needs_reauth",
        ));
    }
    None
}

/// The conditions of a choice.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Criteria {
    /// `year`, `two_years` or `range`.
    pub taken: String,
    /// `range` only, inclusive; null: no lower bound.
    pub from: Option<String>,
    /// `range` only, inclusive; null: up to today.
    pub to: Option<String>,
    /// `all`, `videos` or `photos`.
    pub kind: String,
    pub large_only: bool,
    pub include_favorites: bool,
    /// Accepted, but the shared library is not offered yet (see
    /// `FreeSpaceLimits.sharedLibrary`).
    pub include_shared: bool,
}

/// Criteria as they come, from a query or a body.
#[derive(Debug, Clone, Default, Deserialize, ToSchema, utoipa::IntoParams)]
#[serde(rename_all = "camelCase")]
#[into_params(parameter_in = Query)]
pub struct CriteriaInput {
    pub taken: Option<String>,
    pub from: Option<String>,
    pub to: Option<String>,
    pub kind: Option<String>,
    #[serde(default, deserialize_with = "flag")]
    #[param(value_type = Option<bool>)]
    #[schema(value_type = Option<bool>)]
    pub large_only: Option<bool>,
    #[serde(default, deserialize_with = "flag")]
    #[param(value_type = Option<bool>)]
    #[schema(value_type = Option<bool>)]
    pub include_favorites: Option<bool>,
    #[serde(default, deserialize_with = "flag")]
    #[param(value_type = Option<bool>)]
    #[schema(value_type = Option<bool>)]
    pub include_shared: Option<bool>,
}

/// `true`/`false` as a boolean or as the text of a query parameter.
fn flag<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<bool>, D::Error> {
    let v = Option::<Value>::deserialize(d)?;
    Ok(match v {
        Some(Value::Bool(b)) => Some(b),
        Some(Value::String(s)) => Some(s == "true"),
        _ => None,
    })
}

fn day_of(field: &str, v: Option<&str>) -> Result<Option<icv_catalog::time::Day>, ApiError> {
    crate::routes::library::parse_day(field, &v.map(str::to_owned))
        .map_err(|_| ApiError::validation(field, "value.invalid"))
}

impl CriteriaInput {
    /// The conditions, with their defaults; or why they are wrong.
    pub fn read(&self) -> Result<Criteria, ApiError> {
        let taken = match self.taken.as_deref() {
            None | Some("year") => "year",
            Some("two_years") => "two_years",
            Some("range") => "range",
            Some(_) => return Err(ApiError::validation("taken", "value.invalid")),
        };
        let kind = match self.kind.as_deref() {
            None | Some("all") => "all",
            Some("videos") => "videos",
            Some("photos") => "photos",
            Some(_) => return Err(ApiError::validation("kind", "value.invalid")),
        };
        let range = taken == "range";
        let from = if range {
            day_of("from", self.from.as_deref())?
        } else {
            None
        };
        let to = if range {
            day_of("to", self.to.as_deref())?
        } else {
            None
        };
        if let (Some(f), Some(t)) = (from, to)
            && t < f
        {
            return Err(ApiError::validation("to", "free_space.range_invalid"));
        }
        Ok(Criteria {
            taken: taken.into(),
            from: from.map(|d| d.to_string()),
            to: to.map(|d| d.to_string()),
            kind: kind.into(),
            large_only: self.large_only.unwrap_or(false),
            include_favorites: self.include_favorites.unwrap_or(false),
            include_shared: self.include_shared.unwrap_or(false),
        })
    }
}

/// The local day `years` years before today in the server's time zone.
async fn years_ago(state: &AppState, years: i64) -> Result<icv_catalog::time::Day, ApiError> {
    let now = state.now_ms();
    let text: String = state
        .db(move |c| c.reader()?.local_date_years_ago(now, years))
        .await?;
    crate::routes::library::parse_day("taken", &Some(text))?
        .ok_or_else(|| ApiError::internal("no local date"))
}

/// What a choice covers.
pub struct Evaluation {
    pub criteria: Criteria,
    pub taken_before: Option<String>,
    /// What can be chosen, oldest first.
    pub items: Vec<FreeSpaceItem>,
    pub favorites: i64,
    pub shared: i64,
    pub not_downloaded: i64,
    pub verify_failed: i64,
    pub not_rechecked: i64,
    pub unsupported: i64,
    pub not_kept: i64,
    pub oldest_check: Option<i64>,
}

pub(crate) fn rules(state: &AppState) -> FreeSpaceRules {
    FreeSpaceRules {
        checked_since: state.now_ms() - state.options().free_space.recheck_days * DAY_MS,
    }
}

/// Works out a choice over the account's items now.
pub async fn evaluate(
    state: &AppState,
    owner: UserId,
    account: AccountId,
    criteria: Criteria,
) -> Result<Evaluation, ApiError> {
    let opts = state.options().free_space.clone();
    let taken_before = match criteria.taken.as_str() {
        "year" => Some(years_ago(state, 1).await?),
        "two_years" => Some(years_ago(state, 2).await?),
        _ => None,
    };
    let day = |v: &Option<String>| -> Result<Option<icv_catalog::time::Day>, ApiError> {
        crate::routes::library::parse_day("from", v)
    };
    let filter = FreeSpaceFilter {
        taken_before: taken_before.map(icv_catalog::time::Day::start_ms),
        from: day(&criteria.from)?.map(icv_catalog::time::Day::start_ms),
        until: day(&criteria.to)?.map(icv_catalog::time::Day::end_ms),
        kind: match criteria.kind.as_str() {
            "videos" => Some(MediaKind::Video),
            "photos" => Some(MediaKind::Photo),
            _ => None,
        },
    };
    let rules = rules(state);
    let all = state
        .db(move |c| c.reader()?.free_space_items(owner, account, &filter, rules))
        .await?;
    let mut e = Evaluation {
        criteria: criteria.clone(),
        taken_before: taken_before.map(|d| d.to_string()),
        items: Vec::new(),
        favorites: 0,
        shared: 0,
        not_downloaded: 0,
        verify_failed: 0,
        not_rechecked: 0,
        unsupported: 0,
        not_kept: 0,
        oldest_check: None,
    };
    for item in all {
        if criteria.large_only && item.bytes <= opts.large_bytes {
            continue;
        }
        let ready = item.readiness == Readiness::Ready;
        if ready && item.favorite {
            e.favorites += 1;
        }
        if ready && item.shared {
            e.shared += 1;
        }
        // The shared library is not offered yet, whatever was asked.
        if item.shared || (item.favorite && !criteria.include_favorites) {
            continue;
        }
        match item.readiness {
            Readiness::Ready => e.items.push(item),
            Readiness::NotDownloaded => e.not_downloaded += 1,
            Readiness::VerifyFailed => e.verify_failed += 1,
            Readiness::NotRechecked => {
                e.not_rechecked += 1;
                if let Some(t) = item.oldest_check {
                    e.oldest_check = Some(e.oldest_check.map_or(t, |o| o.min(t)));
                }
            }
            Readiness::Unsupported => e.unsupported += 1,
            Readiness::NotKept => e.not_kept += 1,
        }
    }
    Ok(e)
}

/// What was chosen.
#[derive(Debug, Clone, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Selection {
    /// The conditions and the ids left out.
    pub criteria: Option<CriteriaInput>,
    #[serde(default)]
    pub exclude: Vec<String>,
    /// The retryable items of that run (instead of conditions).
    pub retry_of: Option<String>,
}

/// The items a selection names now, oldest first; and the run it retries.
pub async fn resolve(
    state: &AppState,
    account: AccountId,
    user: UserId,
    selection: &Selection,
) -> Result<(Vec<FreeSpaceItem>, Option<FreeSpaceRunId>), ApiError> {
    if let Some(r) = &selection.retry_of {
        if selection.criteria.is_some() || !selection.exclude.is_empty() {
            return Err(ApiError::validation("selection", "value.invalid"));
        }
        let id = crate::extract::parse_id("retryOf", r)
            .map(FreeSpaceRunId::new)
            .map_err(|_| ApiError::not_found())?;
        let found = state
            .db(move |c| {
                let r = c.reader()?;
                Ok(match r.free_space_run(id)? {
                    Some(run) => Some((run, r.free_space_run_items(id)?)),
                    None => None,
                })
            })
            .await?;
        let Some((run, items)) = found else {
            return Err(ApiError::not_found());
        };
        if run.user != Some(user) || run.account != account {
            return Err(ApiError::not_found());
        }
        let ids: Vec<AssetId> = items
            .iter()
            .filter(|i| {
                run.state == run_state::FINISHED
                    && item_state::RETRYABLE.contains(&i.state.as_str())
            })
            .filter_map(|i| i.asset)
            .collect();
        let rules = rules(state);
        let now: Vec<FreeSpaceItem> = state
            .db(move |c| c.reader()?.free_space_items_by_id(account, &ids, rules))
            .await?
            .into_iter()
            .filter(|i| i.in_library() && !i.shared && i.readiness == Readiness::Ready)
            .collect();
        if now.is_empty() {
            return Err(ApiError::new(
                StatusCode::CONFLICT,
                "free_space.retry_nothing",
            ));
        }
        return Ok((now, Some(id)));
    }
    let criteria = selection.criteria.clone().unwrap_or_default().read()?;
    let e = evaluate(state, user, account, criteria).await?;
    let exclude: std::collections::HashSet<&str> =
        selection.exclude.iter().map(String::as_str).collect();
    Ok((
        e.items
            .into_iter()
            .filter(|i| !exclude.contains(i.asset.to_string().as_str()))
            .collect(),
        None,
    ))
}

/// The size limits of a run.
pub fn check_size(state: &AppState, n: usize) -> Result<(), ApiError> {
    if n == 0 {
        return Err(ApiError::new(
            StatusCode::UNPROCESSABLE_ENTITY,
            "free_space.empty",
        ));
    }
    let max = state.options().free_space.max_per_run;
    if n > max {
        return Err(
            ApiError::new(StatusCode::UNPROCESSABLE_ENTITY, "free_space.too_many").arg("max", max),
        );
    }
    Ok(())
}

// ---------------------------------------------------------------- views

/// A batch as the website shows it.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct BatchView {
    pub number: i64,
    pub size: i64,
    /// `pending`, `sending`, `retrying`, `done`, `busy`, `skipped`.
    pub state: String,
    pub moved: i64,
    pub gone: i64,
    /// Answers so far, busy ones included.
    pub attempts: i64,
    pub retry_at: Option<String>,
    pub started_at: Option<String>,
    pub finished_at: Option<String>,
}

/// The account a run is about.
#[derive(Debug, Clone, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct RunAccount {
    pub id: String,
    pub name: String,
    pub apple_id: String,
}

/// Items a finished run did not move, by why.
#[derive(Debug, Clone, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct NotMoved {
    /// `busy`, `stopped`, `gone`; additions: `changed` (no longer safe to
    /// move: changed in iCloud or in the vault since it was chosen),
    /// `signed_out` (the Apple sign-in expired).
    pub reason: String,
    pub count: i64,
    pub bytes: i64,
    /// Busy, stopped and signed out: "try the remaining again".
    pub retryable: bool,
    /// Busy: the batch that stayed busy; stopped: the last one sent.
    pub batch: Option<i64>,
}

/// A run (`FreeSpaceRun` of the contract).
#[derive(Debug, Clone, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct RunView {
    pub id: String,
    pub account: RunAccount,
    /// `countdown`, `running`, `stopping`, `finished`, `cancelled`.
    pub state: String,
    /// Finished runs: `done` or `partial`.
    pub outcome: Option<String>,
    pub created_at: String,
    pub starts_at: String,
    pub finished_at: Option<String>,
    pub started_by: Option<UserSummary>,
    pub total: i64,
    pub bytes: i64,
    pub taken_from: Option<String>,
    pub taken_to: Option<String>,
    pub moved: i64,
    pub moved_bytes: i64,
    pub batch_size: i64,
    pub batches: Vec<BatchView>,
    pub stop_requested: bool,
    pub not_moved: Vec<NotMoved>,
    /// When iCloud empties them from Recently Deleted (an estimate).
    pub clears_at: Option<String>,
    pub dismissed: bool,
    /// Addition: the run whose remaining items this one tries again.
    pub retry_of: Option<String>,
}

fn initial_batches(total: i64, size: i64) -> Vec<BatchView> {
    let size = size.max(1);
    (0..(total + size - 1) / size)
        .map(|i| BatchView {
            number: i + 1,
            size: (total - i * size).min(size),
            state: "pending".into(),
            moved: 0,
            gone: 0,
            attempts: 0,
            retry_at: None,
            started_at: None,
            finished_at: None,
        })
        .collect()
}

fn batches_of(run: &FreeSpaceRun) -> Vec<BatchView> {
    match serde_json::from_value::<Vec<BatchView>>(run.batches.clone()) {
        Ok(b) if !b.is_empty() => b,
        _ => initial_batches(run.total, run.batch_size),
    }
}

/// The batches as they stand, for runs ended by a restart.
pub(crate) fn recovered_batches(run: &FreeSpaceRun) -> Value {
    let mut b = batches_of(run);
    for x in &mut b {
        if matches!(x.state.as_str(), "pending" | "sending" | "retrying") {
            x.state = "skipped".into();
            x.retry_at = None;
        }
    }
    serde_json::to_value(b).unwrap_or(Value::Array(Vec::new()))
}

/// Builds the view of a run.
pub async fn view(state: &AppState, run: &FreeSpaceRun) -> Result<RunView, ApiError> {
    let account = run.account;
    let user = run.user;
    let (acct, owner) = state
        .db(move |c| {
            let r = c.reader()?;
            let owner = match user {
                Some(u) => r.user(u)?,
                None => None,
            };
            Ok((r.account(account)?, owner))
        })
        .await?;
    let batches = batches_of(run);
    let finished = run.state == run_state::FINISHED;
    let (moved, moved_bytes) = run.count(item_state::MOVED);
    let mut not_moved = Vec::new();
    if finished {
        let last_sent = batches
            .iter()
            .filter(|b| matches!(b.state.as_str(), "done" | "busy"))
            .map(|b| b.number)
            .max();
        for (state_name, reason, retryable) in [
            (item_state::BUSY, "busy", true),
            (item_state::STOPPED, "stopped", true),
            (item_state::SIGNED_OUT, "signed_out", true),
            (item_state::GONE, "gone", false),
            (item_state::CHANGED, "changed", false),
        ] {
            let Some(s) = run.states.iter().find(|s| s.state == state_name) else {
                continue;
            };
            let batch = match reason {
                "busy" => batches
                    .iter()
                    .find(|b| b.state == "busy")
                    .map(|b| b.number)
                    .or(Some(s.first_batch)),
                "stopped" => last_sent,
                _ => None,
            };
            not_moved.push(NotMoved {
                reason: reason.into(),
                count: s.count,
                bytes: s.bytes,
                retryable,
                batch,
            });
        }
    }
    let days = state.options().free_space.recently_deleted_days;
    Ok(RunView {
        id: run.id.to_string(),
        account: RunAccount {
            id: run.account.to_string(),
            name: acct
                .as_ref()
                .map(|a| a.display_name.clone())
                .unwrap_or_default(),
            apple_id: acct
                .as_ref()
                .map(|a| a.apple_id.clone())
                .unwrap_or_default(),
        },
        state: run.state.clone(),
        outcome: run.outcome.clone(),
        created_at: rfc3339(run.created_at),
        starts_at: rfc3339(run.starts_at),
        finished_at: run.finished_at.map(rfc3339),
        started_by: owner.as_ref().map(UserSummary::from),
        total: run.total,
        bytes: run.bytes,
        taken_from: run.taken_from.map(rfc3339),
        taken_to: run.taken_to.map(rfc3339),
        moved,
        moved_bytes,
        batch_size: run.batch_size,
        batches,
        stop_requested: run.stop_requested,
        not_moved,
        clears_at: match (finished, run.finished_at) {
            (true, Some(t)) if moved > 0 => Some(rfc3339(t + days * DAY_MS)),
            _ => None,
        },
        dismissed: run.dismissed,
        retry_of: run.retry_of.map(|r| r.to_string()),
    })
}

/// Reads a run and builds its view.
pub async fn load_view(state: &AppState, id: FreeSpaceRunId) -> Result<Option<RunView>, ApiError> {
    let run = state.db(move |c| c.reader()?.free_space_run(id)).await?;
    match run {
        Some(r) => Ok(Some(view(state, &r).await?)),
        None => Ok(None),
    }
}

async fn publish_progress(state: &AppState, id: FreeSpaceRunId) {
    let Ok(Some(run)) = state.db(move |c| c.reader()?.free_space_run(id)).await else {
        return;
    };
    let Some(user) = run.user else {
        return;
    };
    if let Ok(v) = view(state, &run).await {
        state.publish(ServerEvent {
            audience: Audience::User(user),
            event: "free_space.progress".into(),
            data: json!({ "accountId": run.account.to_string(), "run": v }),
        });
    }
}

// ---------------------------------------------------------------- the run

/// Where the run is, kept as it goes.
struct Progress {
    id: FreeSpaceRunId,
    batches: Vec<BatchView>,
    stop_requested: bool,
}

impl Progress {
    /// Records where the run is; a stop asked for meanwhile is kept.
    async fn save(&mut self, state: &AppState, control: &Control) -> Result<(), ApiError> {
        self.stop_requested |= control.stop.load(Ordering::SeqCst);
        let id = self.id;
        let batches = serde_json::to_value(&self.batches).map_err(ApiError::internal)?;
        let stop = self.stop_requested;
        let s = if stop {
            run_state::STOPPING
        } else {
            run_state::RUNNING
        }
        .to_owned();
        let now = state.now_ms();
        state
            .db(move |c| c.writer()?.save_free_space_run(id, &s, stop, &batches, now))
            .await?;
        Ok(())
    }
}

/// Starts driving a run that was just created (counting down).
pub(crate) fn spawn(state: &AppState, id: FreeSpaceRunId, account: AccountId) {
    let control = Arc::new(Control::default());
    state.inner.free_space.lock().insert(id, control.clone());
    let st = state.clone();
    let handle = tokio::spawn(async move {
        if let Err(e) = drive(&st, id, account, &control).await {
            tracing::error!(run = id.get(), error = ?e, "a free-space run failed");
            // Whatever it was, it ends as it is; the rest can be tried again.
            let batches = st
                .db(move |c| c.reader()?.free_space_run(id))
                .await
                .ok()
                .flatten()
                .map(|r| recovered_batches(&r))
                .unwrap_or(Value::Array(Vec::new()));
            let now = st.now_ms();
            let ended = st
                .db(move |c| {
                    c.writer()?
                        .finish_free_space_run(id, false, &batches, None, now)
                })
                .await;
            if let Ok(run) = ended {
                after_end(&st, &run).await;
            }
        }
        st.inner.free_space.lock().remove(&id);
    });
    let mut tasks = state
        .inner
        .free_space
        .tasks
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    tasks.retain(|h| !h.is_finished());
    tasks.push(handle);
}

/// Waits up to `d`, or until the run is woken. Returns whether it was
/// asked to stop (or cancel, or the server stops).
async fn wait(state: &AppState, control: &Control, d: Duration) -> bool {
    let stopping = || {
        control.stop.load(Ordering::SeqCst)
            || control.cancel.load(Ordering::SeqCst)
            || state.inner.stop.is_cancelled()
    };
    if stopping() {
        return true;
    }
    tokio::select! {
        () = tokio::time::sleep(d) => {}
        () = control.wake.notified() => {}
        () = state.inner.stop.cancelled() => {}
    }
    stopping()
}

fn now_text(state: &AppState) -> Option<String> {
    Some(rfc3339(state.now_ms()))
}

async fn set_items(
    state: &AppState,
    id: FreeSpaceRunId,
    positions: Vec<i64>,
    s: &'static str,
) -> Result<(), ApiError> {
    if positions.is_empty() {
        return Ok(());
    }
    state
        .db(move |c| c.writer()?.set_free_space_items(id, &positions, s))
        .await?;
    Ok(())
}

/// Opens the engine's session, waiting while a sync of the account runs.
async fn open(
    state: &AppState,
    account: AccountId,
    control: &Control,
) -> Result<Result<FreeSpaceSession, &'static str>, ApiError> {
    let started = tokio::time::Instant::now();
    let wait_for = state.options().free_space.sync_wait;
    loop {
        match state
            .engine()
            .open_free_space(account, icv_engine::Cancel::new())
            .await
        {
            Ok(s) => return Ok(Ok(s)),
            Err(EngineError::Busy) => {
                if started.elapsed() >= wait_for {
                    return Ok(Err(item_state::BUSY));
                }
                if wait(state, control, Duration::from_secs(2)).await {
                    return Ok(Err(item_state::STOPPED));
                }
            }
            Err(EngineError::NeedsReauth | EngineError::NoSession) => {
                state.account_updated(account);
                return Ok(Err(item_state::SIGNED_OUT));
            }
            Err(e) => {
                tracing::warn!(account = account.get(), error = %e, "freeing iCloud space could not start");
                return Ok(Err(item_state::BUSY));
            }
        }
    }
}

async fn drive(
    state: &AppState,
    id: FreeSpaceRunId,
    account: AccountId,
    control: &Control,
) -> Result<(), ApiError> {
    let opts = state.options().free_space.clone();
    let run = state
        .db(move |c| c.reader()?.free_space_run(id))
        .await?
        .ok_or_else(ApiError::not_found)?;
    // The countdown: nothing is sent before it ends.
    let deadline = tokio::time::Instant::now()
        + Duration::from_millis(u64::try_from(run.starts_at - state.now_ms()).unwrap_or(0));
    loop {
        if control.cancel.load(Ordering::SeqCst) {
            // The route has ended it already.
            return Ok(());
        }
        if state.inner.stop.is_cancelled() {
            // Ended as cancelled at the next start.
            return Ok(());
        }
        let left = deadline.saturating_duration_since(tokio::time::Instant::now());
        if left.is_zero() {
            break;
        }
        tokio::select! {
            () = tokio::time::sleep(left) => {}
            () = control.wake.notified() => {}
            () = state.inner.stop.cancelled() => {}
        }
    }
    // The cancel and the end of the countdown race: the state decides.
    let mut p = Progress {
        id,
        batches: batches_of(&run),
        stop_requested: false,
    };
    if control.cancel.load(Ordering::SeqCst) || p.save(state, control).await.is_err() {
        // Cancelled just now.
        return Ok(());
    }
    state.account_updated(account);
    publish_progress(state, id).await;
    let items = state
        .db(move |c| c.reader()?.free_space_run_items(id))
        .await?;
    let session = match open(state, account, control).await? {
        Ok(s) => s,
        Err(why) => {
            let rest: Vec<i64> = items.iter().map(|i| i.position).collect();
            set_items(state, id, rest, why).await?;
            for b in &mut p.batches {
                b.state = "skipped".into();
            }
            return end(state, &p).await;
        }
    };
    let result = run_batches(state, &mut p, account, &items, &session, control, &opts).await;
    session.close().await;
    result?;
    end(state, &p).await
}

async fn run_batches(
    state: &AppState,
    p: &mut Progress,
    account: AccountId,
    items: &[icv_catalog::RunItem],
    session: &FreeSpaceSession,
    control: &Control,
    opts: &FreeSpaceOptions,
) -> Result<(), ApiError> {
    let id = p.id;
    let n = p.batches.len();
    let run_user = state
        .db(move |c| c.reader()?.free_space_run(id))
        .await?
        .and_then(|r| r.user);
    for bi in 0..n {
        let number = p.batches[bi].number;
        let stopping = control.stop.load(Ordering::SeqCst)
            || session.cancelled()
            || state.inner.stop.is_cancelled();
        if stopping {
            skip_from(p, bi);
            return Ok(());
        }
        // Still its owner's, still allowed (an administrator may have
        // given the account another owner, turned it off or switched it
        // to mirror mode meanwhile).
        let acct = state.db(move |c| c.reader()?.account(account)).await?;
        let allowed = acct
            .as_ref()
            .is_some_and(|a| run_user.is_some_and(|u| refusal(a, u, None).is_none()));
        if !allowed {
            skip_from(p, bi);
            return Ok(());
        }
        let mut pending: Vec<&icv_catalog::RunItem> = items
            .iter()
            .filter(|i| i.batch == number && i.state == item_state::PENDING)
            .collect();
        p.batches[bi].state = "sending".into();
        p.batches[bi].started_at = now_text(state);
        loop {
            let positions: Vec<i64> = pending.iter().map(|i| i.position).collect();
            set_items(state, id, positions.clone(), item_state::SENDING).await?;
            p.save(state, control).await?;
            publish_progress(state, id).await;
            let batch: Vec<BatchItem> = pending
                .iter()
                .filter_map(|i| {
                    i.asset.map(|asset| BatchItem {
                        position: i.position,
                        asset,
                    })
                })
                .collect();
            // Items whose photo the vault no longer has.
            let lost: Vec<i64> = pending
                .iter()
                .filter(|i| i.asset.is_none())
                .map(|i| i.position)
                .collect();
            set_items(state, id, lost.clone(), item_state::GONE).await?;
            p.batches[bi].gone += i64::try_from(lost.len()).unwrap_or(0);
            let answer = if batch.is_empty() {
                icv_engine::BatchAnswer::default()
            } else {
                session
                    .send(&batch, rules(state))
                    .await
                    .map_err(|e| ApiError::internal(e.to_string()))?
            };
            p.batches[bi].attempts += 1;
            let mut by: HashMap<&'static str, Vec<i64>> = HashMap::new();
            for (pos, o) in &answer.items {
                let s = match o {
                    ItemOutcome::Moved => item_state::MOVED,
                    ItemOutcome::Gone => item_state::GONE,
                    ItemOutcome::Changed => item_state::CHANGED,
                    ItemOutcome::Busy => item_state::PENDING,
                    ItemOutcome::SignedOut => item_state::SIGNED_OUT,
                };
                by.entry(s).or_default().push(*pos);
            }
            let count = |s: &str| i64::try_from(by.get(s).map_or(0, Vec::len)).unwrap_or(0);
            p.batches[bi].moved += count(item_state::MOVED);
            p.batches[bi].gone += count(item_state::GONE);
            for (s, positions) in &by {
                set_items(state, id, positions.clone(), s).await?;
            }
            if count(item_state::SIGNED_OUT) > 0 {
                // Nothing more can be sent: the rest waits for a sign-in.
                let rest: Vec<i64> = items
                    .iter()
                    .filter(|i| i.batch > number && i.state == item_state::PENDING)
                    .map(|i| i.position)
                    .chain(by.get(item_state::PENDING).into_iter().flatten().copied())
                    .collect();
                set_items(state, id, rest, item_state::SIGNED_OUT).await?;
                p.batches[bi].state = "busy".into();
                p.batches[bi].finished_at = now_text(state);
                skip_from(p, bi + 1);
                state.account_updated(account);
                return Ok(());
            }
            let busy: Vec<i64> = by.remove(item_state::PENDING).unwrap_or_default();
            if busy.is_empty() {
                p.batches[bi].state = "done".into();
                p.batches[bi].retry_at = None;
                p.batches[bi].finished_at = now_text(state);
                break;
            }
            let attempts = usize::try_from(p.batches[bi].attempts).unwrap_or(usize::MAX);
            let asked = answer.retry_after.map(Duration::from_secs);
            let too_long = asked.is_some_and(|a| a > opts.max_retry_after);
            if attempts >= 3 || too_long {
                // Three busy answers: the rest waits for "try again".
                let rest: Vec<i64> = items
                    .iter()
                    .filter(|i| i.batch > number && i.state == item_state::PENDING)
                    .map(|i| i.position)
                    .chain(busy.iter().copied())
                    .collect();
                set_items(state, id, rest, item_state::BUSY).await?;
                p.batches[bi].state = "busy".into();
                p.batches[bi].retry_at = None;
                p.batches[bi].finished_at = now_text(state);
                skip_from(p, bi + 1);
                return Ok(());
            }
            let pause =
                opts.busy_waits[attempts.saturating_sub(1).min(1)].max(asked.unwrap_or_default());
            p.batches[bi].state = "retrying".into();
            p.batches[bi].retry_at = Some(rfc3339(
                state.now_ms() + i64::try_from(pause.as_millis()).unwrap_or(0),
            ));
            p.save(state, control).await?;
            publish_progress(state, id).await;
            if wait(state, control, pause).await {
                // A run waiting to send a busy batch again ends at once.
                set_items(state, id, busy, item_state::STOPPED).await?;
                p.batches[bi].state = "skipped".into();
                p.batches[bi].retry_at = None;
                skip_from(p, bi + 1);
                return Ok(());
            }
            pending.retain(|i| busy.contains(&i.position));
            p.batches[bi].state = "sending".into();
            p.batches[bi].retry_at = None;
        }
        p.save(state, control).await?;
        publish_progress(state, id).await;
    }
    Ok(())
}

fn skip_from(p: &mut Progress, from: usize) {
    for b in p.batches.iter_mut().skip(from) {
        if matches!(b.state.as_str(), "pending" | "sending" | "retrying") {
            b.state = "skipped".into();
            b.retry_at = None;
        }
    }
}

async fn end(state: &AppState, p: &Progress) -> Result<(), ApiError> {
    let id = p.id;
    let batches = serde_json::to_value(&p.batches).map_err(ApiError::internal)?;
    let now = state.now_ms();
    let run = state
        .db(move |c| {
            c.writer()?
                .finish_free_space_run(id, false, &batches, None, now)
        })
        .await?;
    after_end(state, &run).await;
    Ok(())
}

/// What follows the end of a run: the events, the owner's notification.
pub(crate) async fn after_end(state: &AppState, run: &FreeSpaceRun) {
    let account = run.account;
    if let Some(user) = run.user {
        state.publish(ServerEvent {
            audience: Audience::User(user),
            event: "free_space.finished".into(),
            data: json!({ "accountId": account.to_string(), "runId": run.id.to_string() }),
        });
    }
    state.account_updated(account);
    let (moved, _) = run.count(item_state::MOVED);
    if moved > 0 {
        state.library_changed(account, "freed");
    }
    if run.state != run_state::FINISHED {
        return;
    }
    let Some(user) = run.user else {
        return;
    };
    let days = state.options().free_space.recently_deleted_days;
    let (code, severity, notice) = if run.outcome.as_deref() == Some("done") {
        let body = if moved == 1 {
            m::NOTE_FREE_SPACE_DONE_ONE_BODY
        } else {
            m::NOTE_FREE_SPACE_DONE_BODY
        };
        (
            "free_space.finished",
            "success",
            Notice::new(m::NOTE_FREE_SPACE_DONE_TITLE, Some(body))
                .arg("count", moved)
                .arg("days", days),
        )
    } else {
        (
            "free_space.partial",
            "warning",
            Notice::new(
                m::NOTE_FREE_SPACE_PARTIAL_TITLE,
                Some(m::NOTE_FREE_SPACE_PARTIAL_BODY),
            )
            .arg("moved", moved)
            .arg("total", run.total),
        )
    };
    let payload = notice.to_value();
    let now = state.now_ms();
    let _ = state
        .db(move |c| {
            c.writer()?
                .notify_user_about(user, code, severity, account, &payload, now)
        })
        .await;
}

/// After a restart: runs this process did not finish end without sending
/// anything more.
pub(crate) async fn recover(state: &AppState) {
    let now = state.now_ms();
    let ended = state
        .db(move |c| c.writer()?.recover_free_space_runs(recovered_batches, now))
        .await;
    match ended {
        Ok(runs) => {
            for run in &runs {
                tracing::info!(
                    run = run.id.get(),
                    state = %run.state,
                    "a free-space run ended by a restart"
                );
                after_end(state, run).await;
            }
        }
        Err(e) => tracing::error!(error = ?e, "cannot end the free-space runs of before"),
    }
}
