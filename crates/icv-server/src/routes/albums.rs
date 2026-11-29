//! Albums and folders as iCloud arranges them, the shared libraries, and
//! what search suggests and offers. Narrowed to the accounts the caller
//! sees: no name, label, camera or count comes from another account; an
//! album of an account the caller does not see answers `404 not_found`.
//! The items of an album, a shared library or a search are listed with the
//! list endpoints (`/library/assets`, `/library/buckets`).

use axum::Json;
use axum::extract::State;
use icv_catalog::{AlbumId, AlbumSummary, Narrowing, ThumbRef, time::Day};
use serde::{Deserialize, Serialize};
use utoipa::{IntoParams, ToSchema};

use crate::auth::Caller;
use crate::error::{ApiError, ApiResult, Problem};
use crate::extract::{ApiPath, ApiQuery};
use crate::routes::library::{
    AccountsParams, PLACEHOLDER_COLOR, ThumbView, parse_accounts, thumb_view, viewer_of,
};
use crate::routes::views::PlaceNameView;
use crate::state::AppState;
use crate::util::rfc3339_opt;

/// An album's cover, or a shared library's.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AlbumCover {
    /// The item.
    pub id: String,
    pub thumb: Option<ThumbView>,
    /// The thumbnail's dominant colour (a neutral grey for now).
    pub color: String,
}

fn cover(asset: icv_catalog::AssetId, thumb: Option<&ThumbRef>) -> AlbumCover {
    AlbumCover {
        id: asset.to_string(),
        thumb: thumb.map(|t| thumb_view(asset, t)),
        color: PLACEHOLDER_COLOR.into(),
    }
}

/// An album or folder.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AlbumSummaryView {
    pub id: String,
    pub account_id: String,
    /// As in iCloud.
    pub name: Option<String>,
    /// `album` or `folder`.
    pub kind: String,
    /// The folder it is in; null at the top.
    pub parent_id: Option<String>,
    /// iCloud's order among its siblings.
    pub position: i64,
    /// Items the caller sees (the library area); 0 for a folder.
    pub count: i64,
    /// iCloud's key photo (or the first item); empty for an empty album
    /// and for folders.
    pub covers: Vec<AlbumCover>,
    /// The capture days of its first and last items by date.
    pub first_day: Option<String>,
    pub last_day: Option<String>,
}

pub fn album_view(a: &AlbumSummary) -> AlbumSummaryView {
    AlbumSummaryView {
        id: a.id.to_string(),
        account_id: a.account.to_string(),
        name: a.name.clone(),
        kind: if a.is_folder { "folder" } else { "album" }.into(),
        parent_id: a.parent.map(|p| p.to_string()),
        position: a.position.unwrap_or(0),
        count: if a.is_folder { 0 } else { a.count },
        covers: if a.is_folder {
            Vec::new()
        } else {
            a.cover
                .map(|c| vec![cover(c, a.cover_thumb.as_ref())])
                .unwrap_or_default()
        },
        first_day: a.first_ms.map(|t| Day::of_local_ms(t).to_string()),
        last_day: a.last_ms.map(|t| Day::of_local_ms(t).to_string()),
    }
}

/// An iCloud Shared Library.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SharedLibraryView {
    pub id: String,
    /// The accounts the caller sees it through (one each until a shared
    /// library seen by several accounts is stored once).
    pub account_ids: Vec<String>,
    /// iCloud gives the catalog no name: always null.
    pub name: Option<String>,
    pub count: i64,
    pub last_added_at: Option<String>,
    /// Its newest items, up to five.
    pub covers: Vec<AlbumCover>,
}

#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AlbumList {
    /// By account, then iCloud's order.
    pub albums: Vec<AlbumSummaryView>,
    pub shared_libraries: Vec<SharedLibraryView>,
}

/// The albums and folders of the accounts the caller sees (also those
/// deleted in iCloud that still hold items kept only in the vault), and
/// their shared libraries.
#[utoipa::path(get, path = "/api/v1/albums", tag = "library", params(AccountsParams),
    responses((status = 200, body = AlbumList), (status = 401, body = Problem)),
    security(("session" = []), ("bearer" = [])))]
pub async fn list_albums(
    State(state): State<AppState>,
    caller: Caller,
    ApiQuery(p): ApiQuery<AccountsParams>,
) -> ApiResult<Json<AlbumList>> {
    let viewer = viewer_of(&caller)?;
    let accounts = parse_accounts(&p.accounts, &p.account);
    let (albums, shared) = state
        .db(move |c| {
            let r = c.reader()?;
            let n = Narrowing {
                accounts: accounts.as_deref(),
                ..Narrowing::default()
            };
            Ok((r.albums(&viewer, &n)?, r.shared_libraries(&viewer, &n)?))
        })
        .await?;
    Ok(Json(AlbumList {
        albums: albums.iter().map(album_view).collect(),
        shared_libraries: shared
            .iter()
            .map(|l| SharedLibraryView {
                id: l.id.to_string(),
                account_ids: vec![l.account.to_string()],
                name: None,
                count: l.count,
                last_added_at: rfc3339_opt(l.last_added_at),
                covers: l
                    .covers
                    .iter()
                    .map(|(a, t)| cover(*a, t.as_ref()))
                    .collect(),
            })
            .collect(),
    }))
}

/// One album or folder.
#[utoipa::path(get, path = "/api/v1/albums/{id}", tag = "library", params(("id" = String, Path)),
    responses((status = 200, body = AlbumSummaryView), (status = 404, body = Problem)),
    security(("session" = []), ("bearer" = [])))]
pub async fn get_album(
    State(state): State<AppState>,
    caller: Caller,
    ApiPath(id): ApiPath<String>,
) -> ApiResult<Json<AlbumSummaryView>> {
    let viewer = viewer_of(&caller)?;
    let id = id
        .trim()
        .parse::<i64>()
        .ok()
        .filter(|n| *n > 0)
        .map(AlbumId::new)
        .ok_or_else(ApiError::not_found)?;
    let a = state
        .db(move |c| c.reader()?.album(&viewer, id))
        .await?
        .ok_or_else(ApiError::not_found)?;
    Ok(Json(album_view(&a)))
}

/// What was typed, and the accounts to narrow to.
#[derive(Debug, Default, Deserialize, IntoParams)]
#[serde(rename_all = "camelCase")]
#[into_params(parameter_in = Query)]
pub struct SuggestParams {
    /// What was typed; every word must start a word of a suggestion.
    pub q: Option<String>,
    pub accounts: Option<String>,
    pub account: Option<String>,
    /// `all` (default), `photos` or `files`: which suggestions.
    pub scope: Option<String>,
}

#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AlbumSuggestion {
    pub id: String,
    pub account_id: String,
    pub name: Option<String>,
    pub count: i64,
    pub cover: Option<AlbumCover>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct KeywordSuggestion {
    pub text: String,
    pub count: i64,
}

/// A place items were taken at.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PlaceSuggestion {
    /// In English (`placeName.short.en`); the `place` filter finds its
    /// items by it, or by the short name in another language.
    pub name: String,
    pub count: i64,
    pub place_name: PlaceNameView,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct CameraCount {
    pub model: String,
    pub count: i64,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct LabelSource {
    pub namespace: String,
    /// The name of the token that wrote it.
    pub name: String,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct LabelSuggestionView {
    pub name: String,
    pub source: LabelSource,
    pub count: i64,
}

/// Up to five of each, those with the most items first.
#[derive(Debug, Serialize, ToSchema)]
pub struct SearchSuggestions {
    pub albums: Vec<AlbumSuggestion>,
    pub keywords: Vec<KeywordSuggestion>,
    pub places: Vec<PlaceSuggestion>,
    pub cameras: Vec<CameraCount>,
    pub labels: Vec<LabelSuggestionView>,
    /// Named people, from iCloud (any form of their names); choosing one
    /// lists their photos (`person=<id>`).
    pub people: Vec<crate::routes::people::PersonView>,
    /// Files and folders of the drives the caller sees.
    pub files: Vec<crate::routes::files::FileSuggestion>,
}

/// Suggestions while typing a search: albums, keywords, places, people,
/// camera models, annotation labels, and files and folders.
#[utoipa::path(get, path = "/api/v1/search/suggestions", tag = "library", params(SuggestParams),
    responses((status = 200, body = SearchSuggestions), (status = 401, body = Problem)),
    security(("session" = []), ("bearer" = [])))]
pub async fn search_suggestions(
    State(state): State<AppState>,
    caller: Caller,
    ApiQuery(p): ApiQuery<SuggestParams>,
) -> ApiResult<Json<SearchSuggestions>> {
    let viewer = viewer_of(&caller)?;
    let accounts = parse_accounts(&p.accounts, &p.account);
    let q: String = p.q.unwrap_or_default().chars().take(200).collect();
    let (photos, files) = match p.scope.as_deref() {
        None | Some("") | Some("all") => (true, true),
        Some("photos") => (true, false),
        Some("files") => (false, true),
        Some(_) => return Err(ApiError::validation("scope", "value.invalid")),
    };
    let file_hits = if files && !q.trim().is_empty() {
        crate::routes::files::suggestions(&state, viewer.clone(), q.clone(), accounts.clone())
            .await?
    } else {
        Vec::new()
    };
    let s = if photos {
        state
            .db(move |c| {
                c.reader()?.suggestions(
                    &viewer,
                    &Narrowing {
                        accounts: accounts.as_deref(),
                        ..Narrowing::default()
                    },
                    &q,
                )
            })
            .await?
    } else {
        icv_catalog::Suggestions::default()
    };
    Ok(Json(SearchSuggestions {
        files: file_hits,
        people: s
            .people
            .iter()
            .map(crate::routes::people::person_view)
            .collect(),
        albums: s
            .albums
            .iter()
            .map(|a| AlbumSuggestion {
                id: a.id.to_string(),
                account_id: a.account.to_string(),
                name: a.name.clone(),
                count: a.count,
                cover: a.cover.map(|c| cover(c, a.cover_thumb.as_ref())),
            })
            .collect(),
        keywords: s
            .keywords
            .into_iter()
            .map(|(text, count)| KeywordSuggestion { text, count })
            .collect(),
        places: s
            .places
            .into_iter()
            .map(|(p, count)| PlaceSuggestion {
                name: p.short.en.clone(),
                count,
                place_name: PlaceNameView::from(&p),
            })
            .collect(),
        cameras: s
            .cameras
            .into_iter()
            .map(|(model, count)| CameraCount { model, count })
            .collect(),
        labels: s
            .labels
            .into_iter()
            .map(|l| LabelSuggestionView {
                source: LabelSource {
                    name: l.source_name.unwrap_or_else(|| l.namespace.clone()),
                    namespace: l.namespace,
                },
                name: l.name,
                count: l.count,
            })
            .collect(),
    }))
}

#[derive(Debug, Serialize, ToSchema)]
pub struct SourceCount {
    pub namespace: String,
    /// The name of the token that writes it (the namespace when unknown).
    pub name: String,
    pub count: i64,
}

/// The values the search filters offer.
#[derive(Debug, Serialize, ToSchema)]
pub struct SearchOptions {
    /// Every camera model, by name.
    pub cameras: Vec<CameraCount>,
    /// Annotation sources with items.
    pub sources: Vec<SourceCount>,
}

/// The values the search filters offer: camera models and annotation
/// sources.
#[utoipa::path(get, path = "/api/v1/search/options", tag = "library", params(AccountsParams),
    responses((status = 200, body = SearchOptions), (status = 401, body = Problem)),
    security(("session" = []), ("bearer" = [])))]
pub async fn search_options(
    State(state): State<AppState>,
    caller: Caller,
    ApiQuery(p): ApiQuery<AccountsParams>,
) -> ApiResult<Json<SearchOptions>> {
    let viewer = viewer_of(&caller)?;
    let accounts = parse_accounts(&p.accounts, &p.account);
    let o = state
        .db(move |c| {
            c.reader()?.search_options(
                &viewer,
                &Narrowing {
                    accounts: accounts.as_deref(),
                    ..Narrowing::default()
                },
            )
        })
        .await?;
    Ok(Json(SearchOptions {
        cameras: o
            .cameras
            .into_iter()
            .map(|(model, count)| CameraCount { model, count })
            .collect(),
        sources: o
            .sources
            .into_iter()
            .map(|s| SourceCount {
                name: s.name.unwrap_or_else(|| s.namespace.clone()),
                namespace: s.namespace,
                count: s.count,
            })
            .collect(),
    }))
}
