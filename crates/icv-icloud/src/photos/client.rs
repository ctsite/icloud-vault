//! HTTP client for the photo library in CloudKit (`ckdatabasews`) and for
//! the hosts that serve the files.

use std::time::Duration;

use reqwest::header::{self, HeaderMap, HeaderValue};
use reqwest::{Method, StatusCode};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use url::Url;

use super::error::PhotosError;
use super::sync::{QueryCursor, ZoneCursor};
use super::wire::{
    BatchQueryResponse, DatabaseChanges, DatabaseChangesRequest, LookupName, LookupRequest,
    LookupResponse, QueryRequest, QueryResponse, Record, ServerError, SyncToken, Zone, ZoneChanges,
    ZoneChangesQuery, ZoneChangesRequest, ZoneChangesResponse, ZoneId, ZoneList,
};
use crate::auth::{Exchange, Observer, USER_AGENT};

/// The CloudKit container of iCloud Photos.
pub const CONTAINER: &str = "com.apple.photos.cloud";

/// Build identifiers of the icloud.com web client. Apple embeds them in the
/// web client's scripts; these are the ones pyicloud sends.
pub const CLIENT_BUILD_NUMBER: &str = "2534Project66";
pub const CLIENT_MASTERING_NUMBER: &str = "2534B22";

/// Largest page `changes/zone` returns, whatever is asked for.
pub const MAX_CHANGES_PAGE: u32 = 200;

/// A CloudKit database of the container.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Database {
    /// Zones the user owns: the primary library and a shared library the
    /// user created.
    Private,
    /// Zones other users share with this user.
    Shared,
}

impl Database {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Private => "private",
            Self::Shared => "shared",
        }
    }
}

/// Query parameters sent with every CloudKit request.
#[derive(Clone, Default)]
pub struct RequestParams {
    pub client_build_number: Option<String>,
    pub client_mastering_number: Option<String>,
    /// A random id per session (see [`crate::SessionState::client_id`]).
    pub client_id: Option<String>,
    /// The account's `dsid`.
    pub dsid: Option<String>,
    /// Ask for enum values as names rather than numbers.
    pub remap_enums: bool,
    /// Ask `records/query` to include the zone's current sync token.
    pub get_current_sync_token: bool,
}

impl RequestParams {
    /// What the icloud.com web client sends.
    pub fn web_client(client_id: &str, dsid: Option<&str>) -> Self {
        Self {
            client_build_number: Some(CLIENT_BUILD_NUMBER.into()),
            client_mastering_number: Some(CLIENT_MASTERING_NUMBER.into()),
            client_id: Some(client_id.into()),
            dsid: dsid.map(str::to_owned),
            remap_enums: true,
            get_current_sync_token: true,
        }
    }

    pub(crate) fn encode(&self) -> String {
        let mut out = url::form_urlencoded::Serializer::new(String::new());
        let pairs = [
            ("clientBuildNumber", self.client_build_number.as_deref()),
            (
                "clientMasteringNumber",
                self.client_mastering_number.as_deref(),
            ),
            ("clientId", self.client_id.as_deref()),
            ("dsid", self.dsid.as_deref()),
            ("remapEnums", self.remap_enums.then_some("true")),
            (
                "getCurrentSyncToken",
                self.get_current_sync_token.then_some("true"),
            ),
        ];
        for (name, value) in pairs {
            if let Some(value) = value {
                out.append_pair(name, value);
            }
        }
        out.finish()
    }
}

impl std::fmt::Debug for RequestParams {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RequestParams")
            .field("client_build_number", &self.client_build_number)
            .field("client_mastering_number", &self.client_mastering_number)
            .field("client_id", &self.client_id.as_ref().map(|_| "<set>"))
            .field("dsid", &self.dsid.as_ref().map(|_| "<set>"))
            .field("remap_enums", &self.remap_enums)
            .field("get_current_sync_token", &self.get_current_sync_token)
            .finish()
    }
}

/// `CheckIndexingState`: whether Apple has finished indexing the library.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IndexingState {
    /// `FINISHED` or `RUNNING`.
    pub state: Option<String>,
    /// 0–100 while running.
    pub progress: Option<i64>,
}

impl IndexingState {
    pub fn is_finished(&self) -> bool {
        self.state.as_deref() == Some("FINISHED")
    }
}

/// A byte range for a download: `start` to `end` inclusive, or to the end
/// of the file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ByteRange {
    pub start: u64,
    pub end: Option<u64>,
}

impl ByteRange {
    pub fn from(start: u64) -> Self {
        Self { start, end: None }
    }

    fn header(self) -> String {
        match self.end {
            Some(end) => format!("bytes={}-{end}", self.start),
            None => format!("bytes={}-", self.start),
        }
    }
}

/// A download in progress. Read it with [`Download::chunk`].
pub struct Download {
    response: reqwest::Response,
    /// The HTTP status: 200 for the whole file, 206 for a range.
    pub status: u16,
    /// Where the returned bytes start in the file.
    pub offset: u64,
    /// The file's total size, from `Content-Range` or `Content-Length`.
    pub total_size: Option<u64>,
    /// How many bytes this response carries (`Content-Length`).
    pub content_length: Option<u64>,
    pub content_type: Option<String>,
    pub headers: HeaderMap,
}

impl Download {
    /// The next piece of the body, or `None` at the end.
    pub async fn chunk(&mut self) -> Result<Option<bytes::Bytes>, PhotosError> {
        Ok(self.response.chunk().await?)
    }
}

impl std::fmt::Debug for Download {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Download")
            .field("status", &self.status)
            .field("offset", &self.offset)
            .field("total_size", &self.total_size)
            .field("content_length", &self.content_length)
            .field("content_type", &self.content_type)
            .finish_non_exhaustive()
    }
}

/// Client for the iCloud Photos CloudKit container of one signed-in account.
///
/// It sends the session cookies (including `X-APPLE-WEBAUTH-PCS-Photos`)
/// through the HTTP client it is given, which must share the cookie jar of
/// the [`crate::AuthClient`] that holds the session. File downloads use a
/// separate client without cookies or an overall timeout: the download URLs
/// are pre-signed and the files can be large.
pub struct PhotosClient {
    api: reqwest::Client,
    downloads: reqwest::Client,
    /// `{ckdatabasews}/database/1/com.apple.photos.cloud/production`.
    base: String,
    query: String,
    headers: HeaderMap,
    observer: Option<Observer>,
}

impl std::fmt::Debug for PhotosClient {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PhotosClient").finish_non_exhaustive()
    }
}

impl PhotosClient {
    /// `api` must carry the session's cookies. `ckdatabasews` is the URL the
    /// account login returned; `home` is the icloud.com origin of the realm.
    pub fn new(
        api: reqwest::Client,
        ckdatabasews: &str,
        home: &str,
        params: RequestParams,
    ) -> Result<Self, PhotosError> {
        Self::for_container(api, ckdatabasews, CONTAINER, home, params)
    }

    /// The same client for another CloudKit container: the zone and change
    /// requests work the same way in any container.
    pub(crate) fn for_container(
        api: reqwest::Client,
        ckdatabasews: &str,
        container: &str,
        home: &str,
        params: RequestParams,
    ) -> Result<Self, PhotosError> {
        let root = Url::parse(ckdatabasews).map_err(|e| PhotosError::Protocol {
            step: "setup",
            detail: format!("bad ckdatabasews URL: {e}"),
        })?;
        let base = format!(
            "{}/database/1/{container}/production",
            root.as_str().trim_end_matches('/')
        );
        let downloads = reqwest::Client::builder()
            .user_agent(USER_AGENT)
            .connect_timeout(Duration::from_secs(30))
            .read_timeout(Duration::from_secs(120))
            .redirect(reqwest::redirect::Policy::limited(5))
            .build()?;
        let mut headers = HeaderMap::new();
        let origin = home.trim_end_matches('/');
        for (name, value) in [
            (header::ACCEPT, "application/json".to_owned()),
            (header::CONTENT_TYPE, "text/plain".to_owned()),
            (header::ORIGIN, origin.to_owned()),
            (header::REFERER, format!("{origin}/")),
        ] {
            if let Ok(value) = HeaderValue::from_str(&value) {
                headers.insert(name, value);
            }
        }
        Ok(Self {
            api,
            downloads,
            base,
            query: params.encode(),
            headers,
            observer: None,
        })
    }

    pub fn with_observer(mut self, observer: Observer) -> Self {
        self.observer = Some(observer);
        self
    }

    /// Replaces the query parameters (for diagnostics).
    pub fn set_params(&mut self, params: RequestParams) {
        self.query = params.encode();
    }

    /// `zones/list`: every zone of the database.
    pub async fn list_zones(&self, db: Database) -> Result<Vec<Zone>, PhotosError> {
        let list: ZoneList = self
            .post("zones/list", db, "zones/list", &json!({}))
            .await?;
        Ok(list.zones)
    }

    /// `changes/database`: the zones that changed since `token`, or every
    /// zone when there is no token. The response carries the next database
    /// token.
    pub async fn database_changes(
        &self,
        db: Database,
        token: Option<&SyncToken>,
    ) -> Result<DatabaseChanges, PhotosError> {
        let body = DatabaseChangesRequest {
            sync_token: token.cloned(),
        };
        self.post("changes/database", db, "changes/database", &body)
            .await
            .map_err(|e| token_error(e, token.is_some()))
    }

    /// `changes/zone` for one zone: one page of changes after `query.sync_token`.
    pub async fn zone_changes(
        &self,
        db: Database,
        query: ZoneChangesQuery,
    ) -> Result<ZoneChanges, PhotosError> {
        let had_token = query.sync_token.is_some();
        let zone_name = query.zone_id.zone_name.clone();
        let body = ZoneChangesRequest { zones: vec![query] };
        let resp: ZoneChangesResponse = self
            .post("changes/zone", db, "changes/zone", &body)
            .await
            .map_err(|e| token_error(e, had_token))?;
        let zone = resp
            .zones
            .into_iter()
            .next()
            .ok_or_else(|| PhotosError::Protocol {
                step: "changes/zone",
                detail: "no zone in the response".into(),
            })?;
        if let Some(code) = &zone.error.server_error_code {
            return Err(token_error(
                zone_error("changes/zone", code, &zone.error),
                had_token,
            ));
        }
        if zone.zone_id.zone_name != zone_name {
            return Err(PhotosError::Protocol {
                step: "changes/zone",
                detail: "the response is for another zone".into(),
            });
        }
        Ok(zone)
    }

    /// Fetches and takes in the next page of `cursor`; `None` once it is
    /// caught up.
    pub async fn next_changes(
        &self,
        db: Database,
        cursor: &mut ZoneCursor,
    ) -> Result<Option<Vec<Record>>, PhotosError> {
        let Some(query) = cursor.next_query() else {
            return Ok(None);
        };
        let page = self.zone_changes(db, query).await?;
        cursor.apply(page).map(Some)
    }

    /// Fetches and takes in the next page of `cursor`; `None` once the query
    /// is done.
    pub async fn next_page(
        &self,
        db: Database,
        cursor: &mut QueryCursor,
    ) -> Result<Option<Vec<Record>>, PhotosError> {
        let Some(request) = cursor.next_request() else {
            return Ok(None);
        };
        let page = self.query(db, request).await?;
        cursor.apply(page).map(Some)
    }

    /// `records/query`: one page.
    pub async fn query(
        &self,
        db: Database,
        request: &QueryRequest,
    ) -> Result<QueryResponse, PhotosError> {
        let resp: QueryResponse = self
            .post("records/query", db, "records/query", request)
            .await?;
        Ok(resp)
    }

    /// `records/lookup`: records by name. A name that does not exist comes
    /// back as a record with `server_error_code` set.
    pub async fn lookup(
        &self,
        db: Database,
        zone: &ZoneId,
        names: &[&str],
        desired_keys: Option<Vec<String>>,
    ) -> Result<Vec<Record>, PhotosError> {
        let body = LookupRequest {
            records: names
                .iter()
                .map(|n| LookupName {
                    record_name: (*n).to_owned(),
                })
                .collect(),
            zone_id: zone.clone(),
            desired_keys,
        };
        let resp: LookupResponse = self
            .post("records/lookup", db, "records/lookup", &body)
            .await?;
        Ok(resp.records)
    }

    /// The number of items in a server-side index (`HyperionIndexCountLookup`
    /// on `internal/records/query/batch`), for example
    /// `CPLAssetByAssetDateWithoutHiddenOrDeleted`.
    pub async fn count(
        &self,
        db: Database,
        zone: &ZoneId,
        index: &str,
    ) -> Result<u64, PhotosError> {
        let body = json!({
            "batch": [{
                "resultsLimit": 1,
                "query": {
                    "recordType": "HyperionIndexCountLookup",
                    "filterBy": {
                        "fieldName": "indexCountID",
                        "comparator": "IN",
                        "fieldValue": {"type": "STRING_LIST", "value": [index]},
                    },
                },
                "zoneWide": true,
                "zoneID": zone,
            }]
        });
        let resp: BatchQueryResponse = self
            .post("count", db, "internal/records/query/batch", &body)
            .await?;
        let entry = resp
            .batch
            .into_iter()
            .next()
            .ok_or_else(|| PhotosError::Protocol {
                step: "count",
                detail: "empty batch response".into(),
            })?;
        if let Some(code) = &entry.error.server_error_code {
            return Err(zone_error("count", code, &entry.error));
        }
        entry
            .records
            .first()
            .and_then(|r| r.int("itemCount"))
            .and_then(|n| u64::try_from(n).ok())
            .ok_or_else(|| PhotosError::Protocol {
                step: "count",
                detail: "no itemCount in the response".into(),
            })
    }

    /// `CheckIndexingState` of a zone.
    pub async fn indexing_state(
        &self,
        db: Database,
        zone: &ZoneId,
    ) -> Result<IndexingState, PhotosError> {
        let resp = self
            .query(db, &QueryRequest::new(zone.clone(), "CheckIndexingState"))
            .await?;
        let record = resp.records.first();
        Ok(IndexingState {
            state: record.and_then(|r| r.string("state")).map(str::to_owned),
            progress: record.and_then(|r| r.int("progress")),
        })
    }

    /// Starts downloading a file from a record's `downloadURL`. With a range
    /// the server answers 206 with `Content-Range`; the caller resumes a
    /// partial file this way. A range that starts at 0 is answered with 200
    /// and the whole file. If [`Download::offset`] is 0 although a later
    /// start was asked for, the server sent the whole file: start over.
    pub async fn download(
        &self,
        url: &str,
        range: Option<ByteRange>,
    ) -> Result<Download, PhotosError> {
        fetch(&self.downloads, self.observer.as_ref(), url, range).await
    }

    pub(super) async fn post<B: Serialize + ?Sized, R: DeserializeOwned>(
        &self,
        step: &'static str,
        db: Database,
        path: &str,
        body: &B,
    ) -> Result<R, PhotosError> {
        let url = format!("{}/{}/{path}?{}", self.base, db.as_str(), self.query);
        let body = serde_json::to_string(body).map_err(|e| PhotosError::Protocol {
            step,
            detail: format!("cannot encode the request: {e}"),
        })?;
        let response = self
            .api
            .post(&url)
            .headers(self.headers.clone())
            .body(body.clone())
            .send()
            .await?;
        let status = response.status();
        let headers = response.headers().clone();
        let final_url = response.url().clone();
        let text = response.text().await?;
        if let Some(observer) = &self.observer {
            observer(&Exchange {
                step,
                method: &Method::POST,
                url: &final_url,
                request_body: Some(&body),
                status,
                headers: &headers,
                body: &text,
            });
        }
        let json: Option<Value> = serde_json::from_str(&text).ok();
        let error = json
            .as_ref()
            .and_then(|v| ServerError::deserialize(v).ok())
            .unwrap_or_default();
        if let Some(e) = classify_status(step, status, &headers, &error) {
            return Err(e);
        }
        let json = json.ok_or_else(|| PhotosError::Protocol {
            step,
            detail: format!("the response is not JSON ({} bytes)", text.len()),
        })?;
        if let Some(code) = &error.server_error_code {
            return Err(zone_error(step, code, &error));
        }
        serde_json::from_value(json).map_err(|e| PhotosError::Protocol {
            step,
            detail: format!("unexpected response: {e}"),
        })
    }
}

/// Starts a download from a pre-signed URL (photos and iCloud Drive alike):
/// see [`PhotosClient::download`].
pub(crate) async fn fetch(
    downloads: &reqwest::Client,
    observer: Option<&Observer>,
    url: &str,
    range: Option<ByteRange>,
) -> Result<Download, PhotosError> {
    let mut req = downloads.get(url);
    if let Some(range) = range {
        req = req.header(header::RANGE, range.header());
    }
    let response = req.send().await?;
    let status = response.status();
    let headers = response.headers().clone();
    if let Some(observer) = observer {
        observer(&Exchange {
            step: "download",
            method: &Method::GET,
            url: response.url(),
            request_body: None,
            status,
            headers: &headers,
            body: "",
        });
    }
    let header_str = |name: header::HeaderName| {
        headers
            .get(name)
            .and_then(|v| v.to_str().ok())
            .map(str::to_owned)
    };
    let content_length = header_str(header::CONTENT_LENGTH).and_then(|v| v.parse().ok());
    let content_type = header_str(header::CONTENT_TYPE);
    match status {
        StatusCode::OK => Ok(Download {
            response,
            status: 200,
            offset: 0,
            total_size: content_length,
            content_length,
            content_type,
            headers,
        }),
        StatusCode::PARTIAL_CONTENT => {
            let (start, total) = header_str(header::CONTENT_RANGE)
                .as_deref()
                .and_then(parse_content_range)
                .ok_or_else(|| PhotosError::Protocol {
                    step: "download",
                    detail: "206 without a usable Content-Range".into(),
                })?;
            if range.is_some_and(|r| r.start != start) {
                return Err(PhotosError::Protocol {
                    step: "download",
                    detail: "the server returned another range".into(),
                });
            }
            Ok(Download {
                response,
                status: 206,
                offset: start,
                total_size: total,
                content_length,
                content_type,
                headers,
            })
        }
        StatusCode::GONE => Err(PhotosError::UrlExpired),
        StatusCode::TOO_MANY_REQUESTS | StatusCode::SERVICE_UNAVAILABLE => {
            Err(PhotosError::Throttled {
                step: "download",
                retry_after: retry_after_header(&headers),
            })
        }
        other => Err(PhotosError::Server {
            step: "download",
            status: other.as_u16(),
            code: None,
            reason: None,
        }),
    }
}

/// Maps an error status to an error; `None` for success.
fn classify_status(
    step: &'static str,
    status: StatusCode,
    headers: &HeaderMap,
    error: &ServerError,
) -> Option<PhotosError> {
    match status.as_u16() {
        200..=299 => None,
        401 | 421 | 450 => Some(PhotosError::SessionRejected {
            step,
            status: status.as_u16(),
            code: error.server_error_code.clone(),
        }),
        429 | 503 => Some(PhotosError::Throttled {
            step,
            retry_after: error.retry_after.or_else(|| retry_after_header(headers)),
        }),
        other => Some(match error.server_error_code.as_deref() {
            Some(code) if is_throttle_code(code) => PhotosError::Throttled {
                step,
                retry_after: error.retry_after.or_else(|| retry_after_header(headers)),
            },
            Some(code) if is_auth_code(code) => PhotosError::SessionRejected {
                step,
                status: other,
                code: Some(code.to_owned()),
            },
            Some("ZONE_NOT_FOUND") => PhotosError::ZoneNotFound { step },
            _ => PhotosError::Server {
                step,
                status: other,
                code: error.server_error_code.clone(),
                reason: error.reason.clone(),
            },
        }),
    }
}

/// Maps a server error code found in a 200 response.
fn zone_error(step: &'static str, code: &str, error: &ServerError) -> PhotosError {
    if is_throttle_code(code) {
        PhotosError::Throttled {
            step,
            retry_after: error.retry_after,
        }
    } else if is_auth_code(code) {
        PhotosError::SessionRejected {
            step,
            status: 200,
            code: Some(code.to_owned()),
        }
    } else if code == "ZONE_NOT_FOUND" {
        PhotosError::ZoneNotFound { step }
    } else {
        PhotosError::Server {
            step,
            status: 200,
            code: Some(code.to_owned()),
            reason: error.reason.clone(),
        }
    }
}

/// A `BAD_REQUEST` on a request that carried a sync token means the token
/// was refused.
fn token_error(error: PhotosError, had_token: bool) -> PhotosError {
    match error {
        PhotosError::Server {
            step,
            code: Some(code),
            reason,
            ..
        } if had_token && code == "BAD_REQUEST" => PhotosError::InvalidSyncToken { step, reason },
        other => other,
    }
}

fn is_throttle_code(code: &str) -> bool {
    matches!(
        code,
        "THROTTLED" | "TRY_AGAIN_LATER" | "REQUEST_RATE_LIMITED"
    )
}

fn is_auth_code(code: &str) -> bool {
    matches!(
        code,
        "AUTHENTICATION_FAILED" | "AUTHENTICATION_REQUIRED" | "NOT_AUTHENTICATED"
    )
}

pub(crate) fn retry_after_header(headers: &HeaderMap) -> Option<u64> {
    headers
        .get(header::RETRY_AFTER)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.trim().parse().ok())
}

/// Parses `bytes <start>-<end>/<total>` into the start and the total (which
/// may be `*`).
fn parse_content_range(value: &str) -> Option<(u64, Option<u64>)> {
    let rest = value.trim().strip_prefix("bytes ")?;
    let (range, total) = rest.split_once('/')?;
    let (start, _end) = range.split_once('-')?;
    let total = match total.trim() {
        "*" => None,
        t => Some(t.parse().ok()?),
    };
    Some((start.trim().parse().ok()?, total))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_web_client_params() {
        let p = RequestParams::web_client("abc-123", Some("42"));
        assert_eq!(
            p.encode(),
            "clientBuildNumber=2534Project66&clientMasteringNumber=2534B22&clientId=abc-123\
             &dsid=42&remapEnums=true&getCurrentSyncToken=true"
        );
        assert_eq!(RequestParams::default().encode(), "");
    }

    #[test]
    fn builds_the_container_url() {
        let c = PhotosClient::new(
            reqwest::Client::new(),
            "https://ckdatabasews.example.invalid:443",
            "https://www.icloud.com",
            RequestParams::default(),
        )
        .unwrap();
        assert_eq!(
            c.base,
            "https://ckdatabasews.example.invalid/database/1/com.apple.photos.cloud/production"
        );
    }

    #[test]
    fn parses_content_range() {
        assert_eq!(parse_content_range("bytes 0-99/250"), Some((0, Some(250))));
        assert_eq!(parse_content_range("bytes 100-199/*"), Some((100, None)));
        assert_eq!(parse_content_range("items 0-1/2"), None);
        assert_eq!(parse_content_range("bytes x-1/2"), None);
    }

    #[test]
    fn classifies_errors() {
        let none = ServerError::default();
        let h = HeaderMap::new();
        assert!(matches!(
            classify_status("t", StatusCode::MISDIRECTED_REQUEST, &h, &none),
            Some(PhotosError::SessionRejected { status: 421, .. })
        ));
        let throttled = ServerError {
            server_error_code: Some("THROTTLED".into()),
            reason: None,
            retry_after: Some(30),
        };
        assert!(matches!(
            classify_status("t", StatusCode::SERVICE_UNAVAILABLE, &h, &throttled),
            Some(PhotosError::Throttled {
                retry_after: Some(30),
                ..
            })
        ));
        assert!(classify_status("t", StatusCode::OK, &h, &throttled).is_none());
        assert!(matches!(
            zone_error("t", "THROTTLED", &throttled),
            PhotosError::Throttled { .. }
        ));
        let bad = PhotosError::Server {
            step: "changes/zone",
            status: 200,
            code: Some("BAD_REQUEST".into()),
            reason: Some("Unknown sync continuation type".into()),
        };
        assert!(matches!(
            token_error(bad, true),
            PhotosError::InvalidSyncToken { .. }
        ));
    }
}
