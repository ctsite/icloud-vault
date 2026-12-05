//! Shared albums (iCloud Shared Albums, not the Shared Library): their
//! section of the album list, an album's page, and what waits for someone
//! when they follow iCloud's deletions. Narrowed to the accounts the caller
//! sees; an album seen through several of them is one card. API tokens see
//! none (`404`). The items of an album are listed with
//! `/library/assets?sharedAlbum=<id>` (in the order they were added), the
//! search's part for shared albums with `sharedAlbums=true`.

use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;
use icv_catalog::{AccountId, AssetId, LibraryId, SharedAlbumCard, SharedAlbumDetail, time::Day};
use serde::Serialize;
use utoipa::ToSchema;

use crate::auth::{Caller, SignedIn};
use crate::error::{ApiError, ApiResult, Problem};
use crate::extract::{ApiPath, ApiQuery};
use crate::routes::albums::AlbumCover;
use crate::routes::library::{
    AccountsParams, PLACEHOLDER_COLOR, parse_accounts, thumb_view, viewer_of,
};
use crate::state::AppState;
use crate::util::rfc3339_opt;

/// One copy of a shared album: the album as one account sees it.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SharedAlbumCopy {
    /// The copy's id (any of them opens the album).
    pub id: String,
    pub account_id: String,
}

/// A shared album in the album list.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SharedAlbumView {
    /// The copy that opens: one still shared, else the owner's, else that
    /// of the account linked first.
    pub id: String,
    pub account_id: String,
    /// Every copy the caller sees (the album is in several of their
    /// accounts), the one that opens first.
    pub copies: Vec<SharedAlbumCopy>,
    /// As in iCloud.
    pub name: Option<String>,
    /// The opening copy's account shares the album (else it subscribed).
    pub owned: bool,
    /// Who shares it, when known.
    pub owner_name: Option<String>,
    /// No copy the caller sees is shared with its account now (the website
    /// marks it as not shared now); its items stay. Null while one is.
    pub not_shared_since: Option<String>,
    /// Items in the vault (the opening copy's, not in the trash).
    pub count: i64,
    pub videos: i64,
    pub last_added_at: Option<String>,
    /// The capture days of its first and last items.
    pub first_day: Option<String>,
    pub last_day: Option<String>,
    /// The newest items, up to five.
    pub covers: Vec<AlbumCover>,
    /// The files are reduced copies (iCloud keeps the originals only in
    /// the newer kind of shared album).
    pub reduced: bool,
}

fn cover(asset: AssetId, thumb: Option<&icv_catalog::ThumbRef>) -> AlbumCover {
    AlbumCover {
        id: asset.to_string(),
        thumb: thumb.map(|t| thumb_view(asset, t)),
        color: PLACEHOLDER_COLOR.into(),
    }
}

fn card_view(c: &SharedAlbumCard) -> SharedAlbumView {
    SharedAlbumView {
        id: c.library.to_string(),
        account_id: c.account.to_string(),
        copies: c
            .copies
            .iter()
            .map(|(l, a)| SharedAlbumCopy {
                id: l.to_string(),
                account_id: a.to_string(),
            })
            .collect(),
        name: c.name.clone(),
        owned: c.owned,
        owner_name: c.owner_name.clone(),
        not_shared_since: rfc3339_opt(c.unshared_since),
        count: c.items,
        videos: c.videos,
        last_added_at: rfc3339_opt(c.last_added_at),
        first_day: c.first_ms.map(|t| Day::of_local_ms(t).to_string()),
        last_day: c.last_ms.map(|t| Day::of_local_ms(t).to_string()),
        covers: c
            .covers
            .iter()
            .map(|(a, t)| cover(*a, t.as_ref()))
            .collect(),
        reduced: c.reduced,
    }
}

#[derive(Debug, Serialize, ToSchema)]
pub struct SharedAlbumList {
    /// The most recently added to first.
    pub items: Vec<SharedAlbumView>,
}

/// The shared albums of the accounts the caller sees, one card per album.
#[utoipa::path(get, path = "/api/v1/shared-albums", tag = "library", params(AccountsParams),
    responses((status = 200, body = SharedAlbumList), (status = 401, body = Problem)),
    security(("session" = []), ("bearer" = [])))]
pub async fn list_shared_albums(
    State(state): State<AppState>,
    caller: Caller,
    ApiQuery(p): ApiQuery<AccountsParams>,
) -> ApiResult<Json<SharedAlbumList>> {
    let viewer = viewer_of(&caller)?;
    let accounts = parse_accounts(&p.accounts, &p.account);
    let cards = state
        .db(move |c| c.reader()?.shared_album_cards(&viewer, accounts.as_deref()))
        .await?;
    Ok(Json(SharedAlbumList {
        items: cards.iter().map(card_view).collect(),
    }))
}

/// A person of a shared album.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SharedMemberView {
    pub name: Option<String>,
    /// Shares the album.
    pub owner: bool,
    /// Accepted the invitation (or shares it).
    pub accepted: bool,
    /// The account itself.
    pub is_account: bool,
}

/// Items added together.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SharedBatchView {
    /// Who added them, when known.
    pub added_by: Option<String>,
    /// The account itself added them.
    pub by_account: bool,
    pub added_at: Option<String>,
    pub count: i64,
    /// `after` for `/library/assets?sharedAlbum=<id>`: the page that
    /// begins with the batch.
    pub after: String,
}

/// What waits for someone in a shared album that follows iCloud's
/// deletions.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SharedHeldView {
    pub since: String,
    pub count: i64,
    /// The whole album is no longer shared with the account.
    pub whole: bool,
}

/// A shared album's page.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SharedAlbumDetailView {
    #[serde(flatten)]
    pub album: SharedAlbumView,
    pub members: Vec<SharedMemberView>,
    pub allow_contributions: Option<bool>,
    pub public: Option<bool>,
    /// When it was made in iCloud.
    pub created_at: Option<String>,
    /// Where its files are, from the account folder
    /// (`shared-albums/<folder>`).
    pub folder: Option<String>,
    /// Newest first.
    pub batches: Vec<SharedBatchView>,
    /// The last sync could not read it (code `shared_album.sync_failed`);
    /// null otherwise.
    pub error: Option<crate::routes::accounts::MessageView>,
    /// Following iCloud's deletions, what waits for someone; null when
    /// nothing does.
    pub held: Option<SharedHeldView>,
}

fn library_id(id: &str) -> ApiResult<LibraryId> {
    id.trim()
        .parse::<i64>()
        .ok()
        .filter(|n| *n > 0)
        .map(LibraryId::new)
        .ok_or_else(ApiError::not_found)
}

async fn detail_view(
    state: &AppState,
    viewer: icv_catalog::Viewer,
    id: LibraryId,
) -> ApiResult<SharedAlbumDetailView> {
    let found = state
        .db(move |c| {
            let r = c.reader()?;
            let Some(d) = r.shared_album_detail(&viewer, id)? else {
                return Ok(None);
            };
            let row = r
                .shared_album_rows(d.card.account)?
                .into_iter()
                .find(|x| x.library == id);
            let held = r
                .shared_albums_figures(d.card.account)?
                .held
                .into_iter()
                .find(|h| h.library == id);
            Ok(Some((d, row.and_then(|x| x.error), held)))
        })
        .await?;
    let Some((d, error, held)) = found else {
        return Err(ApiError::not_found());
    };
    Ok(detail_of(&d, error, held))
}

fn detail_of(
    d: &SharedAlbumDetail,
    error: Option<String>,
    held: Option<icv_catalog::HeldAlbum>,
) -> SharedAlbumDetailView {
    SharedAlbumDetailView {
        album: card_view(&d.card),
        members: d
            .members
            .iter()
            .map(|m| SharedMemberView {
                name: m.name.clone(),
                owner: m.owner,
                accepted: m.accepted,
                is_account: m.me,
            })
            .collect(),
        allow_contributions: d.allow_contributions,
        public: d.public,
        created_at: rfc3339_opt(d.icloud_created_at),
        folder: d.folder.clone(),
        batches: d
            .batches
            .iter()
            .map(|b| SharedBatchView {
                added_by: b.contributor_name.clone(),
                by_account: b.by_account,
                added_at: rfc3339_opt(b.added_at),
                count: b.count,
                after: b.start.encode(),
            })
            .collect(),
        error: error.map(|code| {
            crate::routes::accounts::MessageView::new(
                &code,
                crate::messages::Message::new(crate::messages::of_code(&code)),
            )
        }),
        held: held.map(|h| SharedHeldView {
            since: crate::util::rfc3339(h.since),
            count: h.items,
            whole: h.whole,
        }),
    }
}

/// One shared album (any copy's id; the copy asked for is shown).
#[utoipa::path(get, path = "/api/v1/shared-albums/{id}", tag = "library",
    params(("id" = String, Path)),
    responses((status = 200, body = SharedAlbumDetailView), (status = 404, body = Problem)),
    security(("session" = []), ("bearer" = [])))]
pub async fn get_shared_album(
    State(state): State<AppState>,
    caller: Caller,
    ApiPath(id): ApiPath<String>,
) -> ApiResult<Json<SharedAlbumDetailView>> {
    let viewer = viewer_of(&caller)?;
    let id = library_id(&id)?;
    Ok(Json(detail_view(&state, viewer, id).await?))
}

/// What a removal did.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SharedRemoveResult {
    /// Items moved to the vault's trash, over every copy.
    pub removed: i64,
    /// Copies the album was removed from.
    pub copies: i64,
}

/// Removes a shared album from the vault: the items of every copy the
/// caller sees go to the vault's trash (for each account's trash period;
/// iCloud is not touched, and new items still come while it is shared).
/// The owner of each copy's account; a copy the caller may not change
/// refuses the whole request (`403 library.remove_forbidden`).
#[utoipa::path(post, path = "/api/v1/shared-albums/{id}/remove", tag = "library",
    params(("id" = String, Path)),
    responses((status = 200, body = SharedRemoveResult), (status = 403, body = Problem),
        (status = 404, body = Problem)),
    security(("session" = []), ("csrf" = [])))]
pub async fn remove_shared_album(
    State(state): State<AppState>,
    SignedIn(s): SignedIn,
    ApiPath(id): ApiPath<String>,
) -> ApiResult<Json<SharedRemoveResult>> {
    let viewer = s.viewer.clone().ok_or_else(ApiError::unauthenticated)?;
    let id = library_id(&id)?;
    let user = s.user.id;
    let found = state
        .db(move |c| {
            let r = c.reader()?;
            let Some(d) = r.shared_album_detail(&viewer, id)? else {
                return Ok(None);
            };
            let mut copies: Vec<(AccountId, Vec<AssetId>, bool)> = Vec::new();
            for (library, account) in &d.card.copies {
                let owner = r
                    .account_grants(*account)?
                    .iter()
                    .any(|g| g.user == user && g.role == icv_catalog::AccessRole::Owner);
                copies.push((*account, r.shared_album_items_kept(*library)?, owner));
            }
            Ok(Some(copies))
        })
        .await?;
    let Some(copies) = found else {
        return Err(ApiError::not_found());
    };
    if copies.iter().any(|(_, _, owner)| !owner) {
        return Err(ApiError::new(
            StatusCode::FORBIDDEN,
            "library.remove_forbidden",
        ));
    }
    let actor = s.actor();
    let mut removed = 0i64;
    let mut done = 0i64;
    for (account, ids, _) in copies {
        done += 1;
        if ids.is_empty() {
            continue;
        }
        let n = state
            .engine()
            .trash(&actor, account, ids)
            .await
            .map_err(engine_error)?;
        removed += i64::try_from(n).unwrap_or(0);
    }
    Ok(Json(SharedRemoveResult {
        removed,
        copies: done,
    }))
}

fn engine_error(e: icv_engine::EngineError) -> ApiError {
    match e {
        icv_engine::EngineError::Busy => {
            ApiError::new(StatusCode::CONFLICT, "sync.already_running")
        }
        icv_engine::EngineError::Catalog(c) => c.into(),
        other => ApiError::internal(other),
    }
}

/// Following iCloud's deletions: lets what a shared album holds back go to
/// the vault's trash (it can be restored from there for the trash period).
/// Those who manage the album's account: its owner and administrators.
#[utoipa::path(post, path = "/api/v1/shared-albums/{id}/held/confirm", tag = "library",
    params(("id" = String, Path)),
    responses((status = 200, body = SharedAlbumHeldResult), (status = 403, body = Problem),
        (status = 404, body = Problem), (status = 409, body = Problem)),
    security(("session" = []), ("csrf" = [])))]
pub async fn confirm_shared_held(
    State(state): State<AppState>,
    SignedIn(s): SignedIn,
    ApiPath(id): ApiPath<String>,
) -> ApiResult<Json<SharedAlbumHeldResult>> {
    resolve_held(&state, &s, &id, false).await
}

/// Following iCloud's deletions: keeps what a shared album holds back for
/// good instead (a whole album then stays even though it is not shared).
#[utoipa::path(post, path = "/api/v1/shared-albums/{id}/held/keep", tag = "library",
    params(("id" = String, Path)),
    responses((status = 200, body = SharedAlbumHeldResult), (status = 403, body = Problem),
        (status = 404, body = Problem), (status = 409, body = Problem)),
    security(("session" = []), ("csrf" = [])))]
pub async fn keep_shared_held(
    State(state): State<AppState>,
    SignedIn(s): SignedIn,
    ApiPath(id): ApiPath<String>,
) -> ApiResult<Json<SharedAlbumHeldResult>> {
    resolve_held(&state, &s, &id, true).await
}

/// What deciding did.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SharedAlbumHeldResult {
    /// Items moved to the vault's trash (confirming).
    pub removed: i64,
    /// Items kept for good (keeping).
    pub kept: i64,
}

/// Held deletions are decided by those who manage the account, also
/// administrators who do not see its photos (the settings list them
/// without names); others get `404`.
async fn resolve_held(
    state: &AppState,
    s: &crate::auth::SessionAuth,
    id: &str,
    keep: bool,
) -> ApiResult<Json<SharedAlbumHeldResult>> {
    let id = library_id(id)?;
    let account = state
        .db(move |c| c.reader()?.shared_album_account(id))
        .await?
        .ok_or_else(ApiError::not_found)?;
    let l = crate::routes::accounts::load_managed(state, s, &account.to_string()).await?;
    let held = state
        .db(move |c| {
            Ok(c.reader()?
                .shared_albums_figures(account)?
                .held
                .into_iter()
                .any(|h| h.library == id))
        })
        .await?;
    if !held {
        return Err(ApiError::new(StatusCode::CONFLICT, "account.nothing_held"));
    }
    let actor = s.actor();
    let engine = state.engine();
    let out = if keep {
        let kept = engine
            .dismiss_shared_deletions(&actor, id)
            .await
            .map_err(engine_error)?;
        SharedAlbumHeldResult {
            removed: 0,
            kept: i64::try_from(kept).unwrap_or(0),
        }
    } else {
        let removed = engine
            .confirm_shared_deletions(&actor, id)
            .await
            .map_err(engine_error)?;
        SharedAlbumHeldResult {
            removed: i64::try_from(removed).unwrap_or(0),
            kept: 0,
        }
    };
    state.account_updated(l.account.id);
    Ok(Json(out))
}
