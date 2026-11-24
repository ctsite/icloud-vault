//! Downloading several items at once: what each kind of archive weighs,
//! and a short-lived ticket whose URL streams the archive (the browser
//! navigates to it and saves the archive as it arrives).
//!
//! A ticket belongs to the user (or token) that asked for it: anyone else
//! gets `404`, as for an expired one. The items are checked when the
//! ticket is made (`404` when any is not visible) and again when the
//! archive is written (items no longer visible are left out).

use std::collections::HashMap;
use std::time::{Duration, Instant};

use axum::Json;
use axum::extract::State;
use axum::response::{IntoResponse, Response};
use http::StatusCode;
use icv_catalog::AssetId;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::auth::Caller;
use crate::error::{ApiError, ApiResult, Problem};
use crate::extract::{ApiJson, ApiPath};
use crate::routes::library::viewer_of;
use crate::routes::photos::{estimate, selection_entries};
use crate::state::AppState;
use crate::util::{now_ms, random_token, rfc3339};

/// Items an archive may hold.
pub const MAX_ITEMS: usize = 5_000;
/// How long a ticket lasts.
pub const TICKET_LIFETIME: Duration = Duration::from_secs(10 * 60);
/// Tickets a caller may hold at a time.
const TICKETS_PER_CALLER: usize = 20;

/// A ticket for an archive of several items.
#[derive(Debug, Clone)]
pub struct Ticket {
    owner: String,
    ids: Vec<AssetId>,
    web: bool,
    live_videos: bool,
    filename: String,
    expires: Instant,
}

/// The tickets handed out, by their secret.
#[derive(Default)]
pub struct Tickets {
    map: std::sync::Mutex<HashMap<String, Ticket>>,
}

impl Tickets {
    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<String, Ticket>> {
        self.map
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

/// Items to download.
#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct EstimateRequest {
    /// 1 to 5,000 item ids.
    pub ids: Vec<String>,
}

/// The bytes of each kind of archive.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct DownloadEstimate {
    pub count: i64,
    /// The web versions (JPEG, or what the NAS made, and MP4).
    pub web: i64,
    /// The originals (with RAW + JPEG pairs' other half).
    pub original: i64,
    /// What including the Live Photo videos adds.
    pub live_videos: i64,
}

fn parse_ids(ids: &[String]) -> ApiResult<Vec<AssetId>> {
    if ids.is_empty() || ids.len() > MAX_ITEMS {
        return Err(ApiError::validation("ids", "value.invalid"));
    }
    let mut out = Vec::with_capacity(ids.len());
    let mut seen = std::collections::HashSet::with_capacity(ids.len());
    for t in ids {
        let n = t
            .trim()
            .parse::<i64>()
            .ok()
            .filter(|n| *n > 0)
            .ok_or_else(ApiError::not_found)?;
        if seen.insert(n) {
            out.push(AssetId::new(n));
        }
    }
    Ok(out)
}

async fn visible_items(
    state: &AppState,
    caller: &Caller,
    ids: Vec<AssetId>,
) -> ApiResult<Vec<icv_catalog::MediaItem>> {
    let viewer = viewer_of(caller)?;
    let n = ids.len();
    let items = state
        .db(move |c| c.reader()?.media_items(&viewer, &ids))
        .await?;
    if items.len() != n {
        return Err(ApiError::not_found());
    }
    Ok(items)
}

/// What each kind of archive of these items weighs, before choosing.
#[utoipa::path(post, path = "/api/v1/library/downloads/estimate", tag = "library",
    request_body = EstimateRequest,
    responses((status = 200, body = DownloadEstimate), (status = 404, body = Problem), (status = 422, body = Problem)),
    security(("session" = []), ("csrf" = []), ("bearer" = [])))]
pub async fn estimate_download(
    State(state): State<AppState>,
    caller: Caller,
    ApiJson(req): ApiJson<EstimateRequest>,
) -> ApiResult<Json<DownloadEstimate>> {
    let ids = parse_ids(&req.ids)?;
    let items = visible_items(&state, &caller, ids).await?;
    let e = estimate(&items);
    Ok(Json(DownloadEstimate {
        count: i64::try_from(items.len()).unwrap_or(0),
        web: e.web,
        original: e.original,
        live_videos: e.live_videos,
    }))
}

/// An archive to make.
#[derive(Debug, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DownloadRequest {
    /// 1 to 5,000 item ids.
    pub ids: Vec<String>,
    /// `original` (default) or `web`.
    pub variant: Option<String>,
    /// With the Live Photo videos (default true).
    pub live_videos: Option<bool>,
}

/// Where to fetch the archive.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct DownloadTicket {
    pub url: String,
    pub filename: String,
    pub expires_at: String,
}

/// A short-lived URL of a ZIP archive of the chosen items: their originals
/// (a RAW comes with its paired JPEG) or web versions, with or without the
/// Live Photo videos.
#[utoipa::path(post, path = "/api/v1/library/downloads", tag = "library", request_body = DownloadRequest,
    responses((status = 201, body = DownloadTicket), (status = 404, body = Problem), (status = 422, body = Problem)),
    security(("session" = []), ("csrf" = []), ("bearer" = [])))]
pub async fn create_download(
    State(state): State<AppState>,
    caller: Caller,
    ApiJson(req): ApiJson<DownloadRequest>,
) -> ApiResult<Response> {
    let web = match req.variant.as_deref() {
        None | Some("original") => false,
        Some("web") => true,
        Some(_) => return Err(ApiError::validation("variant", "value.invalid")),
    };
    let ids = parse_ids(&req.ids)?;
    visible_items(&state, &caller, ids.clone()).await?;
    let owner = crate::archive::principal_key(&caller);
    let token = random_token();
    let date = rfc3339(now_ms());
    let filename = format!("Vault for iCloud {}.zip", &date[..10]);
    let lifetime_ms = i64::try_from(TICKET_LIFETIME.as_millis()).unwrap_or(600_000);
    {
        let mut t = state.inner.tickets.lock();
        let now = Instant::now();
        t.retain(|_, v| v.expires > now);
        if t.values().filter(|v| v.owner == owner).count() >= TICKETS_PER_CALLER {
            return Err(ApiError::rate_limited(60));
        }
        t.insert(
            token.clone(),
            Ticket {
                owner,
                ids,
                web,
                live_videos: req.live_videos.unwrap_or(true),
                filename: filename.clone(),
                expires: now + TICKET_LIFETIME,
            },
        );
    }
    Ok((
        StatusCode::CREATED,
        Json(DownloadTicket {
            url: format!("/api/v1/downloads/{token}"),
            filename,
            expires_at: rfc3339(now_ms() + lifetime_ms),
        }),
    )
        .into_response())
}

/// The archive of a ticket, streamed as it is made. `404` once the ticket
/// has expired, and for anyone but the one who asked for it.
#[utoipa::path(get, path = "/api/v1/downloads/{token}", tag = "library",
    params(("token" = String, Path)),
    responses((status = 200, description = "application/zip"), (status = 404, body = Problem),
        (status = 429, body = Problem)),
    security(("session" = []), ("bearer" = [])))]
pub async fn get_download(
    State(state): State<AppState>,
    caller: Caller,
    ApiPath(token): ApiPath<String>,
) -> ApiResult<Response> {
    let ticket = {
        let mut t = state.inner.tickets.lock();
        let now = Instant::now();
        t.retain(|_, v| v.expires > now);
        t.get(&token).cloned()
    };
    let Some(ticket) = ticket.filter(|t| t.owner == crate::archive::principal_key(&caller)) else {
        return Err(ApiError::not_found());
    };
    let viewer = viewer_of(&caller)?;
    let ids = ticket.ids.clone();
    // Checked again: what the caller no longer sees is left out.
    let items = state
        .db(move |c| c.reader()?.media_items(&viewer, &ids))
        .await?;
    let entries = selection_entries(&state, &items, ticket.web, ticket.live_videos);
    crate::archive::respond(&state, &caller, entries, &ticket.filename)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_are_bounded() {
        assert!(parse_ids(&[]).is_err());
        let many: Vec<String> = (1..=5001).map(|n| n.to_string()).collect();
        assert_eq!(parse_ids(&many).unwrap_err().code, "validation.failed");
        assert_eq!(parse_ids(&["x".into()]).unwrap_err().code, "not_found");
        assert_eq!(parse_ids(&["3".into(), "3".into()]).unwrap().len(), 1);
    }
}
