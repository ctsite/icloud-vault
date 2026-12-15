//! Freeing iCloud space (`docs/api/free-space.md`): the limits, choosing
//! photos, the dry run, and the runs (start, read, cancel, stop, dismiss).
//! Only the account's owner, with the web session (never an API token);
//! every account endpoint checks, in order: signed in, may see the account
//! (else 404), is its owner (403), the account allows it (409).

use std::collections::HashMap;

use axum::Json;
use axum::extract::State;
use axum::response::{IntoResponse, Response};
use http::StatusCode;
use icv_catalog::{Account, AccountId, FreeSpaceRunId, NewFreeSpaceRun, NewRunItem, run_state};
use serde::{Deserialize, Serialize};
use utoipa::{IntoParams, ToSchema};

use crate::auth::{SessionAuth, SignedIn};
use crate::error::{ApiError, ApiResult, Problem};
use crate::extract::{ApiJson, ApiPath, ApiQuery, parse_id};
use crate::free_space::{self as fs, Criteria, CriteriaInput, Evaluation, RunView, Selection};
use crate::passkeys::Confirmation;
use crate::routes::accounts;
use crate::state::AppState;
use crate::util::rfc3339;
use crate::webauthn::AssertionResponse;

/// The limits of freeing iCloud space.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct LimitsView {
    /// Items in one run.
    pub max_per_run: usize,
    /// Items per request to iCloud; each waits for iCloud's answer.
    pub batch_size: usize,
    /// Before anything moves; the run can be cancelled meanwhile.
    pub countdown_seconds: u64,
    /// How long iCloud keeps Recently Deleted.
    pub recently_deleted_days: i64,
    /// "Only larger than".
    pub large_bytes: i64,
    /// Every file an item keeps must have been confirmed this recently.
    pub recheck_days: i64,
    /// Addition: whether items of a shared library can be chosen (not yet:
    /// `includeShared` changes nothing).
    pub shared_library: bool,
    /// Addition: kinds never offered yet, while what moving them does is
    /// checked: `live_photo`, `raw` (RAW + JPEG pairs), `burst`.
    pub unsupported_kinds: Vec<String>,
}

/// The limits.
#[utoipa::path(get, path = "/api/v1/free-space/limits", tag = "accounts",
    responses((status = 200, body = LimitsView), (status = 401, body = Problem)),
    extensions(("x-while-impersonating" = json!("unavailable"))),
    security(("session" = [])))]
pub async fn free_space_limits(
    State(state): State<AppState>,
    SignedIn(_s): SignedIn,
) -> ApiResult<Json<LimitsView>> {
    let o = &state.options().free_space;
    Ok(Json(LimitsView {
        max_per_run: o.max_per_run,
        batch_size: o.batch_size,
        countdown_seconds: o.countdown.as_secs(),
        recently_deleted_days: o.recently_deleted_days,
        large_bytes: o.large_bytes,
        recheck_days: o.recheck_days,
        shared_library: false,
        unsupported_kinds: vec!["live_photo".into(), "raw".into(), "burst".into()],
    }))
}

/// Loads the account and checks that the user may free its space now.
async fn gate(state: &AppState, s: &SessionAuth, id: &str) -> ApiResult<Account> {
    let l = accounts::load(state, s, id).await?;
    let owner = l
        .account
        .owner
        .and_then(|o| l.users.get(&o))
        .map(|u| u.display_name.clone());
    if let Some(e) = fs::refusal(&l.account, s.user.id, owner.as_deref()) {
        return Err(e);
    }
    Ok(l.account)
}

/// The conditions, a page cursor and its length.
#[derive(Debug, Default, Deserialize, IntoParams)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[into_params(parameter_in = Query)]
pub struct CandidateQuery {
    /// `year` (default), `two_years`, `range`.
    pub taken: Option<String>,
    /// `range` only: `YYYY-MM-DD`, inclusive.
    pub from: Option<String>,
    /// `range` only: `YYYY-MM-DD`, inclusive.
    pub to: Option<String>,
    /// `all` (default), `videos`, `photos`.
    pub kind: Option<String>,
    pub large_only: Option<String>,
    pub include_favorites: Option<String>,
    pub include_shared: Option<String>,
    /// The `next` of the page before.
    pub cursor: Option<String>,
    /// 1 to 96, default 48.
    pub limit: Option<usize>,
}

/// What can be chosen with these conditions.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Matching {
    pub count: i64,
    pub bytes: i64,
    pub taken_from: Option<String>,
    pub taken_to: Option<String>,
}

/// Items left out by the favourites and shared-library switches.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct LeftOut {
    pub favorites: i64,
    pub shared: i64,
}

/// Items matching the conditions that are not safely backed up.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Blocked {
    pub not_downloaded: i64,
    pub verify_failed: i64,
    pub not_rechecked: i64,
    pub oldest_check_at: Option<String>,
    /// Addition: kinds not offered yet (`limits.unsupportedKinds`).
    pub unsupported: i64,
    /// Addition: the account does not keep their original.
    pub not_kept: i64,
}

/// One item that can be chosen.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Candidate {
    pub id: String,
    pub file_name: String,
    pub taken_at: Option<String>,
    /// `photo` or `video`.
    pub kind: String,
    pub bytes: i64,
    pub duration_ms: Option<i64>,
    pub favorite: bool,
    pub shared: bool,
    /// The album's grid thumbnail; null until there is one.
    pub thumbnail: Option<String>,
}

/// A page of the choice.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct CandidatePage {
    pub criteria: Criteria,
    pub taken_before: Option<String>,
    pub matching: Matching,
    pub left_out: LeftOut,
    pub blocked: Blocked,
    /// Oldest first.
    pub items: Vec<Candidate>,
    pub next: Option<String>,
    /// The backup health of the account's photos and videos, as its
    /// summary gives it: shown before choosing; it does not replace the
    /// checks of each item.
    pub health: crate::routes::backup_health::BackupHealthView,
}

fn kind_word(k: icv_catalog::MediaKind) -> &'static str {
    if k == icv_catalog::MediaKind::Video {
        "video"
    } else {
        "photo"
    }
}

fn span(items: &[icv_catalog::FreeSpaceItem]) -> (Option<String>, Option<String>) {
    let taken: Vec<i64> = items.iter().filter_map(|i| i.taken_at).collect();
    (
        taken.iter().min().copied().map(rfc3339),
        taken.iter().max().copied().map(rfc3339),
    )
}

/// The items that can be chosen with the conditions, oldest first, with
/// how many and how large, and what the conditions match that cannot be
/// chosen (left out by a switch, or not safely backed up).
#[utoipa::path(get, path = "/api/v1/accounts/{id}/free-space/candidates", tag = "accounts",
    params(("id" = String, Path), CandidateQuery),
    responses((status = 200, body = CandidatePage), (status = 401, body = Problem),
              (status = 403, body = Problem), (status = 404, body = Problem),
              (status = 409, body = Problem), (status = 422, body = Problem)),
    extensions(("x-while-impersonating" = json!("unavailable"))),
    security(("session" = [])))]
pub async fn free_space_candidates(
    State(state): State<AppState>,
    SignedIn(s): SignedIn,
    ApiPath(id): ApiPath<String>,
    ApiQuery(q): ApiQuery<CandidateQuery>,
) -> ApiResult<Json<CandidatePage>> {
    let account = gate(&state, &s, &id).await?;
    let flag = |v: &Option<String>| v.as_deref().map(|t| t == "true");
    let criteria = CriteriaInput {
        taken: q.taken.clone(),
        from: q.from.clone(),
        to: q.to.clone(),
        kind: q.kind.clone(),
        large_only: flag(&q.large_only),
        include_favorites: flag(&q.include_favorites),
        include_shared: flag(&q.include_shared),
    }
    .read()?;
    let limit = q.limit.unwrap_or(48);
    if !(1..=96).contains(&limit) {
        return Err(ApiError::validation("limit", "value.invalid"));
    }
    let start: usize = match q.cursor.as_deref() {
        None | Some("") => 0,
        Some(c) => c
            .parse()
            .map_err(|_| ApiError::validation("cursor", "value.invalid"))?,
    };
    let e: Evaluation = fs::evaluate(&state, s.user.id, account.id, criteria).await?;
    let page: Vec<&icv_catalog::FreeSpaceItem> = e.items.iter().skip(start).take(limit).collect();
    let ids: Vec<icv_catalog::AssetId> = page.iter().map(|i| i.asset).collect();
    let me = s.user.id;
    let thumbs: HashMap<icv_catalog::AssetId, Option<icv_catalog::ThumbRef>> = state
        .db(move |c| c.reader()?.free_space_thumbs(me, &ids))
        .await?
        .into_iter()
        .collect();
    let recent = crate::routes::backup_health::recent_since(&state);
    let id = account.id;
    let health = state
        .db(move |c| c.reader()?.account_health(id, recent))
        .await?;
    let (from, to) = span(&e.items);
    let next = (start + limit < e.items.len()).then(|| (start + limit).to_string());
    Ok(Json(CandidatePage {
        criteria: e.criteria.clone(),
        taken_before: e.taken_before.clone(),
        matching: Matching {
            count: i64::try_from(e.items.len()).unwrap_or(i64::MAX),
            bytes: e.items.iter().map(|i| i.bytes).sum(),
            taken_from: from,
            taken_to: to,
        },
        left_out: LeftOut {
            favorites: e.favorites,
            shared: e.shared,
        },
        blocked: Blocked {
            not_downloaded: e.not_downloaded,
            verify_failed: e.verify_failed,
            not_rechecked: e.not_rechecked,
            oldest_check_at: e.oldest_check.map(rfc3339),
            unsupported: e.unsupported,
            not_kept: e.not_kept,
        },
        items: page
            .iter()
            .map(|i| Candidate {
                id: i.asset.to_string(),
                file_name: i.filename.clone().unwrap_or_default(),
                taken_at: i.taken_at.map(rfc3339),
                kind: kind_word(i.media_kind).into(),
                bytes: i.bytes,
                duration_ms: i.duration_ms,
                favorite: i.favorite,
                shared: i.shared,
                thumbnail: thumbs
                    .get(&i.asset)
                    .and_then(Option::as_ref)
                    .map(|t| crate::routes::library::thumb_view(i.asset, t).url),
            })
            .collect(),
        next,
        health: crate::routes::backup_health::health_view(&state, &account, &health.photos),
    }))
}

/// A selection to work out.
#[derive(Debug, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DryRunRequest {
    pub selection: Selection,
}

/// One year of a plan.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct YearPlan {
    /// Null: no date.
    pub year: Option<i32>,
    pub count: i64,
    pub bytes: i64,
}

/// What a run would do.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Plan {
    pub count: i64,
    pub bytes: i64,
    pub batches: i64,
    pub taken_from: Option<String>,
    pub taken_to: Option<String>,
    /// Newest first.
    pub by_year: Vec<YearPlan>,
}

/// Works the run out without moving anything (not audited).
#[utoipa::path(post, path = "/api/v1/accounts/{id}/free-space/dry-run", tag = "accounts",
    params(("id" = String, Path)), request_body = DryRunRequest,
    responses((status = 200, body = Plan), (status = 401, body = Problem),
              (status = 403, body = Problem), (status = 404, body = Problem),
              (status = 409, body = Problem), (status = 422, body = Problem)),
    extensions(("x-while-impersonating" = json!("unavailable"))),
    security(("session" = []), ("csrf" = [])))]
pub async fn free_space_dry_run(
    State(state): State<AppState>,
    SignedIn(s): SignedIn,
    ApiPath(id): ApiPath<String>,
    ApiJson(req): ApiJson<DryRunRequest>,
) -> ApiResult<Json<Plan>> {
    let account = gate(&state, &s, &id).await?;
    let (items, _) = fs::resolve(&state, account.id, s.user.id, &req.selection).await?;
    fs::check_size(&state, items.len())?;
    let mut years: std::collections::BTreeMap<Option<i32>, (i64, i64)> = Default::default();
    for i in &items {
        let year = i
            .taken_at
            .map(|_| icv_catalog::time::Day::of_local_ms(i.local_ms).year);
        let e = years.entry(year).or_default();
        e.0 += 1;
        e.1 += i.bytes;
    }
    let size = i64::try_from(state.options().free_space.batch_size.max(1)).unwrap_or(1);
    let count = i64::try_from(items.len()).unwrap_or(i64::MAX);
    let (from, to) = span(&items);
    Ok(Json(Plan {
        count,
        bytes: items.iter().map(|i| i.bytes).sum(),
        batches: (count + size - 1) / size,
        taken_from: from,
        taken_to: to,
        by_year: years
            .into_iter()
            .rev()
            .map(|(year, (count, bytes))| YearPlan { year, count, bytes })
            .collect(),
    }))
}

/// Starting a run: the selection, the number typed, and the password (or
/// a passkey's answer instead).
#[derive(Debug, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct StartRun {
    pub selection: Selection,
    pub count: i64,
    pub password: Option<String>,
    pub passkey: Option<AssertionResponse>,
}

/// Starts a run: it counts down first, then moves the items to iCloud's
/// Recently Deleted, oldest first, in batches. The password every time
/// (never a two-step verification code); a wrong one counts towards the
/// sign-in lock.
#[utoipa::path(post, path = "/api/v1/accounts/{id}/free-space/runs", tag = "accounts",
    params(("id" = String, Path)), request_body = StartRun,
    responses((status = 201, body = RunView), (status = 401, body = Problem),
              (status = 403, body = Problem), (status = 404, body = Problem),
              (status = 409, body = Problem), (status = 422, body = Problem),
              (status = 429, body = Problem)),
    extensions(("x-while-impersonating" = json!("unavailable"))),
    security(("session" = []), ("csrf" = [])))]
pub async fn start_free_space_run(
    State(state): State<AppState>,
    SignedIn(s): SignedIn,
    ApiPath(id): ApiPath<String>,
    ApiJson(req): ApiJson<StartRun>,
) -> ApiResult<Response> {
    let account = gate(&state, &s, &id).await?;
    let acct = account.id;
    if state
        .db(move |c| c.reader()?.active_free_space_run(acct))
        .await?
        .is_some()
    {
        return Err(ApiError::new(StatusCode::CONFLICT, "free_space.run_active"));
    }
    crate::passkeys::confirm(
        &state,
        &s,
        "password",
        Confirmation {
            password: req.password.clone(),
            passkey: req.passkey.clone(),
        },
    )
    .await?;
    let (items, retry_of) = fs::resolve(&state, acct, s.user.id, &req.selection).await?;
    fs::check_size(&state, items.len())?;
    let count = i64::try_from(items.len()).unwrap_or(i64::MAX);
    if req.count != count {
        return Err(
            ApiError::new(StatusCode::CONFLICT, "free_space.count_mismatch").arg("count", count),
        );
    }
    let opts = state.options().free_space.clone();
    let now = state.now_ms();
    let starts_at = now + i64::try_from(opts.countdown.as_millis()).unwrap_or(0);
    let new_items: Vec<NewRunItem> = items
        .iter()
        .map(|i| NewRunItem {
            asset: i.asset,
            library: i.library,
            record_name: i.record_name.clone(),
            bytes: i.bytes,
            taken_at: i.taken_at,
        })
        .collect();
    let actor = s.actor();
    let created = state
        .db(move |c| {
            c.writer()?.create_free_space_run(
                &actor,
                &NewFreeSpaceRun {
                    account: acct,
                    items: &new_items,
                    batch_size: opts.batch_size.max(1),
                    starts_at,
                    retry_of,
                },
                now,
            )
        })
        .await;
    let run_id = match created {
        Ok(r) => r,
        // Another run started meanwhile, or the account changed.
        Err(e) if e.code == "conflict" => {
            return Err(ApiError::new(StatusCode::CONFLICT, "free_space.run_active"));
        }
        Err(e) => return Err(e),
    };
    fs::spawn(&state, run_id, acct);
    state.account_updated(acct);
    let v = fs::load_view(&state, run_id)
        .await?
        .ok_or_else(ApiError::not_found)?;
    Ok((StatusCode::CREATED, Json(v)).into_response())
}

/// Which runs to list.
#[derive(Debug, Deserialize, IntoParams)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[into_params(parameter_in = Query)]
pub struct RunsQuery {
    /// Only this account's.
    pub account: Option<String>,
}

/// The user's runs.
#[derive(Debug, Serialize, ToSchema)]
pub struct RunList {
    pub items: Vec<RunView>,
}

/// The user's own runs, newest first (at most 20).
#[utoipa::path(get, path = "/api/v1/free-space/runs", tag = "accounts", params(RunsQuery),
    responses((status = 200, body = RunList), (status = 401, body = Problem)),
    extensions(("x-while-impersonating" = json!("unavailable"))),
    security(("session" = [])))]
pub async fn list_free_space_runs(
    State(state): State<AppState>,
    SignedIn(s): SignedIn,
    ApiQuery(q): ApiQuery<RunsQuery>,
) -> ApiResult<Json<RunList>> {
    let account = match q.account.as_deref() {
        None | Some("") => None,
        Some(a) => match parse_id("account", a) {
            Ok(n) => Some(AccountId::new(n)),
            Err(_) => return Ok(Json(RunList { items: Vec::new() })),
        },
    };
    let me = s.user.id;
    let runs = state
        .db(move |c| c.reader()?.free_space_runs(me, account, 20))
        .await?;
    let mut items = Vec::with_capacity(runs.len());
    for r in &runs {
        items.push(fs::view(&state, r).await?);
    }
    Ok(Json(RunList { items }))
}

/// A run of the user's own (anyone else's: 404).
async fn own_run(
    state: &AppState,
    s: &SessionAuth,
    id: &str,
) -> ApiResult<icv_catalog::FreeSpaceRun> {
    let id = parse_id("runId", id)
        .map(FreeSpaceRunId::new)
        .map_err(|_| ApiError::not_found())?;
    let run = state.db(move |c| c.reader()?.free_space_run(id)).await?;
    match run {
        Some(r) if r.user == Some(s.user.id) => Ok(r),
        _ => Err(ApiError::not_found()),
    }
}

/// A run.
#[utoipa::path(get, path = "/api/v1/free-space/runs/{runId}", tag = "accounts",
    params(("runId" = String, Path)),
    responses((status = 200, body = RunView), (status = 401, body = Problem),
              (status = 404, body = Problem)),
    extensions(("x-while-impersonating" = json!("unavailable"))),
    security(("session" = [])))]
pub async fn get_free_space_run(
    State(state): State<AppState>,
    SignedIn(s): SignedIn,
    ApiPath(id): ApiPath<String>,
) -> ApiResult<Json<RunView>> {
    let run = own_run(&state, &s, &id).await?;
    Ok(Json(fs::view(&state, &run).await?))
}

/// Cancels a run during its countdown: nothing moves.
#[utoipa::path(post, path = "/api/v1/free-space/runs/{runId}/cancel", tag = "accounts",
    params(("runId" = String, Path)),
    responses((status = 200, body = RunView), (status = 401, body = Problem),
              (status = 404, body = Problem), (status = 409, body = Problem)),
    extensions(("x-while-impersonating" = json!("unavailable"))),
    security(("session" = []), ("csrf" = [])))]
pub async fn cancel_free_space_run(
    State(state): State<AppState>,
    SignedIn(s): SignedIn,
    ApiPath(id): ApiPath<String>,
) -> ApiResult<Json<RunView>> {
    let run = own_run(&state, &s, &id).await?;
    if run.state != run_state::COUNTDOWN || state.now_ms() >= run.starts_at {
        return Err(ApiError::new(StatusCode::CONFLICT, "free_space.started"));
    }
    let rid = run.id;
    let now = state.now_ms();
    let batches = fs::recovered_batches(&run);
    let ended = state
        .db(move |c| {
            c.writer()?
                .finish_free_space_run(rid, true, &batches, None, now)
        })
        .await;
    let ended = match ended {
        Ok(r) => r,
        // The countdown ended meanwhile.
        Err(e) if e.code == "conflict" => {
            return Err(ApiError::new(StatusCode::CONFLICT, "free_space.started"));
        }
        Err(e) => return Err(e),
    };
    state.inner.free_space.cancel(rid);
    fs::after_end(&state, &ended).await;
    Ok(Json(fs::view(&state, &ended).await?))
}

/// Stops a run after the batch in flight; the rest is "stopped".
#[utoipa::path(post, path = "/api/v1/free-space/runs/{runId}/stop", tag = "accounts",
    params(("runId" = String, Path)),
    responses((status = 200, body = RunView), (status = 401, body = Problem),
              (status = 404, body = Problem), (status = 409, body = Problem)),
    extensions(("x-while-impersonating" = json!("unavailable"))),
    security(("session" = []), ("csrf" = [])))]
pub async fn stop_free_space_run(
    State(state): State<AppState>,
    SignedIn(s): SignedIn,
    ApiPath(id): ApiPath<String>,
) -> ApiResult<Json<RunView>> {
    let run = own_run(&state, &s, &id).await?;
    match run.state.as_str() {
        run_state::COUNTDOWN => {
            return Err(ApiError::new(
                StatusCode::CONFLICT,
                "free_space.counting_down",
            ));
        }
        run_state::RUNNING | run_state::STOPPING => {}
        _ => {
            return Err(ApiError::new(
                StatusCode::CONFLICT,
                "free_space.not_running",
            ));
        }
    }
    let rid = run.id;
    let now = state.now_ms();
    state
        .db(move |c| c.writer()?.request_free_space_stop(rid, now))
        .await?;
    state.inner.free_space.stop(rid);
    let v = fs::load_view(&state, rid)
        .await?
        .ok_or_else(ApiError::not_found)?;
    Ok(Json(v))
}

/// The owner has read the result.
#[utoipa::path(post, path = "/api/v1/free-space/runs/{runId}/dismiss", tag = "accounts",
    params(("runId" = String, Path)),
    responses((status = 204, description = "Dismissed"), (status = 401, body = Problem),
              (status = 404, body = Problem)),
    extensions(("x-while-impersonating" = json!("unavailable"))),
    security(("session" = []), ("csrf" = [])))]
pub async fn dismiss_free_space_run(
    State(state): State<AppState>,
    SignedIn(s): SignedIn,
    ApiPath(id): ApiPath<String>,
) -> ApiResult<StatusCode> {
    let run = own_run(&state, &s, &id).await?;
    let rid = run.id;
    state
        .db(move |c| c.writer()?.dismiss_free_space_run(rid))
        .await?;
    Ok(StatusCode::NO_CONTENT)
}
