//! People in photos, from iCloud: the named people of the libraries the
//! caller sees, one of them, and their avatars (face crops from iCloud).
//! The website does not recognise faces itself: the people, their names
//! and where their faces are come from the account's iCloud library, as the
//! owner's devices found them and the owner confirmed or named them. A
//! person of an account the caller does not see answers `404 not_found`.
//! Their photos are listed with the list endpoints and `person=<id>`.

use axum::Json;
use axum::extract::State;
use axum::http::HeaderMap;
use axum::response::Response;
use icv_catalog::{FaceBox, Narrowing, PersonId, PersonInPhoto, PersonSummary};
use serde::Serialize;
use utoipa::ToSchema;

use crate::auth::Caller;
use crate::error::{ApiError, ApiResult, Problem};
use crate::extract::{ApiPath, ApiQuery};
use crate::files::{self, Caching, Serve};
use crate::routes::library::{AccountsParams, parse_accounts, viewer_of};
use crate::routes::photos::VersionParams;
use crate::state::AppState;

/// A person's id from the path or a parameter.
pub(crate) fn person_id(text: &str) -> ApiResult<PersonId> {
    text.trim()
        .parse::<i64>()
        .ok()
        .filter(|n| *n > 0)
        .map(PersonId::new)
        .ok_or_else(ApiError::not_found)
}

fn avatar_url(id: PersonId, version: Option<&str>) -> Option<String> {
    version.map(|v| format!("/api/v1/people/{id}/avatar?v={v}"))
}

/// A named person, from iCloud.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PersonView {
    pub id: String,
    pub account_id: String,
    /// The full name, else the name shown in iCloud.
    pub name: String,
    /// Items of the library area showing them.
    pub count: i64,
    /// Their face from iCloud (a small JPEG); absent until a sync fetched it.
    pub avatar: Option<String>,
}

pub(crate) fn person_view(p: &PersonSummary) -> PersonView {
    PersonView {
        id: p.id.to_string(),
        account_id: p.account.to_string(),
        name: p.name.clone(),
        count: p.count,
        avatar: avatar_url(p.id, p.avatar.as_deref()),
    }
}

/// Where a face is on the photo as shown, from its top-left corner, in
/// fractions of its width and height (as the boxes of annotations).
#[derive(Debug, Serialize, ToSchema)]
pub struct FaceBoxView {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

fn round(v: f64) -> f64 {
    (v * 10_000.0).round() / 10_000.0
}

/// A named person in a photo, from iCloud.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PhotoPersonView {
    pub id: String,
    pub name: String,
    /// Their face on the photo as shown; absent when iCloud gives no
    /// position, or the faces were found on another version of the photo
    /// (before an edit, say).
    #[serde(rename = "box")]
    pub face: Option<FaceBoxView>,
    pub avatar: Option<String>,
}

pub(crate) fn photo_person_view(p: &PersonInPhoto) -> PhotoPersonView {
    PhotoPersonView {
        id: p.person.to_string(),
        name: p.name.clone(),
        face: p.face.map(
            |FaceBox {
                 x,
                 y,
                 width,
                 height,
             }| FaceBoxView {
                x: round(x),
                y: round(y),
                width: round(width),
                height: round(height),
            },
        ),
        avatar: avatar_url(p.person, p.avatar.as_deref()),
    }
}

/// The named people of the caller's libraries.
#[derive(Debug, Serialize, ToSchema)]
pub struct PeopleList {
    /// Those shown by the most items first.
    pub people: Vec<PersonView>,
}

/// The named people of the libraries the caller sees (narrowed to some
/// accounts), with how many items of the library area show each. People
/// without a name, and those only in hidden photos, are not listed.
#[utoipa::path(get, path = "/api/v1/people", tag = "library", params(AccountsParams),
    responses((status = 200, body = PeopleList), (status = 401, body = Problem)),
    security(("session" = []), ("bearer" = [])))]
pub async fn list_people(
    State(state): State<AppState>,
    caller: Caller,
    ApiQuery(p): ApiQuery<AccountsParams>,
) -> ApiResult<Json<PeopleList>> {
    let viewer = viewer_of(&caller)?;
    let accounts = parse_accounts(&p.accounts, &p.account);
    let people = state
        .db(move |c| {
            c.reader()?.people_shown(
                &viewer,
                &Narrowing {
                    accounts: accounts.as_deref(),
                    ..Narrowing::default()
                },
            )
        })
        .await?;
    Ok(Json(PeopleList {
        people: people.iter().map(person_view).collect(),
    }))
}

/// One named person.
#[utoipa::path(get, path = "/api/v1/people/{id}", tag = "library",
    params(("id" = String, Path)),
    responses((status = 200, body = PersonView), (status = 404, body = Problem)),
    security(("session" = []), ("bearer" = [])))]
pub async fn get_person(
    State(state): State<AppState>,
    caller: Caller,
    ApiPath(id): ApiPath<String>,
) -> ApiResult<Json<PersonView>> {
    let viewer = viewer_of(&caller)?;
    let id = person_id(&id)?;
    let p = state
        .db(move |c| c.reader()?.person(&viewer, id))
        .await?
        .ok_or_else(ApiError::not_found)?;
    Ok(Json(person_view(&p)))
}

/// A person's avatar: their face as iCloud keeps it (a JPEG of about
/// 256 × 256), cached for good when `v` names the current one.
#[utoipa::path(get, path = "/api/v1/people/{id}/avatar", tag = "library",
    params(("id" = String, Path), VersionParams),
    responses((status = 200, description = "The image"), (status = 304, description = "Not modified"),
        (status = 404, body = Problem)),
    security(("session" = []), ("bearer" = [])))]
pub async fn get_avatar(
    State(state): State<AppState>,
    caller: Caller,
    headers: HeaderMap,
    ApiPath(id): ApiPath<String>,
    ApiQuery(v): ApiQuery<VersionParams>,
) -> ApiResult<Response> {
    let viewer = viewer_of(&caller)?;
    let id = person_id(&id)?;
    let file = state
        .db(move |c| c.reader()?.person_avatar(&viewer, id))
        .await?
        .ok_or_else(ApiError::not_found)?;
    let caching = if v.v.as_deref() == Some(file.version.as_str()) {
        Caching::Immutable
    } else {
        Caching::Revalidate
    };
    let root = crate::routes::photos::root_of(&state, "");
    files::serve_file(
        &headers,
        root,
        file.path,
        Serve {
            content_type: "image/jpeg".into(),
            etag: file.version,
            caching,
            attachment: None,
        },
    )
    .await
}
