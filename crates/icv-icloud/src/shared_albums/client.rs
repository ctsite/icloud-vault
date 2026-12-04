//! HTTP client for the shared albums service (`sharedstreams`) and for the
//! hosts that serve its files.
//!
//! Read only: there is deliberately no method that subscribes, likes,
//! comments, uploads or changes anything.

use std::time::Duration;

use reqwest::header::{self, HeaderMap, HeaderValue};
use reqwest::{Method, StatusCode};
use serde_json::{Value, json};
use url::Url;

use super::albums::{AlbumList, SharedAlbum};
use super::error::SharedAlbumsError;
use super::items::{AssetCursor, AssetPage, SharedItem};
use crate::auth::{Exchange, Observer, USER_AGENT};
use crate::photos::records::ResourceKind;
use crate::photos::{ByteRange, Download, RequestParams};

/// Client for the shared albums of one signed-in account.
///
/// Like [`crate::photos::PhotosClient`], it sends the session cookies
/// through the HTTP client it is given, which must share the cookie jar of
/// the [`crate::AuthClient`] that holds the session (an album's requests
/// may go to another host of the service; the cookies are Apple's and go
/// there too). Files are downloaded with a separate client without cookies.
pub struct SharedAlbumsClient {
    api: reqwest::Client,
    downloads: reqwest::Client,
    /// `{sharedstreams}/{dsid}/sharedstreams/`.
    account_base: String,
    query: String,
    headers: HeaderMap,
    observer: Option<Observer>,
}

impl std::fmt::Debug for SharedAlbumsClient {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SharedAlbumsClient").finish_non_exhaustive()
    }
}

impl SharedAlbumsClient {
    /// `api` must carry the session's cookies. `sharedstreams` is the URL
    /// the account login returned, `dsid` the account's id; `home` is the
    /// icloud.com origin of the realm. Of `params`, the CloudKit-only flags
    /// are not sent (another client leaves them out on purpose).
    pub fn new(
        api: reqwest::Client,
        sharedstreams: &str,
        dsid: &str,
        home: &str,
        params: RequestParams,
    ) -> Result<Self, SharedAlbumsError> {
        let root = Url::parse(sharedstreams).map_err(|e| SharedAlbumsError::Protocol {
            step: "setup",
            detail: format!("bad sharedstreams URL: {e}"),
        })?;
        let dsid_segment: String = url::form_urlencoded::byte_serialize(dsid.as_bytes()).collect();
        let account_base = format!(
            "{}/{dsid_segment}/sharedstreams/",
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
        let params = RequestParams {
            remap_enums: false,
            get_current_sync_token: false,
            ..params
        };
        Ok(Self {
            api,
            downloads,
            account_base,
            query: params.encode(),
            headers,
            observer: None,
        })
    }

    pub fn with_observer(mut self, observer: Observer) -> Self {
        self.observer = Some(observer);
        self
    }

    /// The account's base URL of the service (`…/<dsid>/sharedstreams/`).
    pub fn account_base(&self) -> &str {
        &self.account_base
    }

    /// `webgetalbumslist`: the albums the account owns or subscribed to.
    pub async fn albums(&self) -> Result<AlbumList, SharedAlbumsError> {
        Ok(AlbumList::from_value(self.albums_json().await?))
    }

    /// `webgetalbumslist` as Apple answers it.
    pub async fn albums_json(&self) -> Result<Value, SharedAlbumsError> {
        let url = format!("{}webgetalbumslist", self.account_base);
        self.post("albums", &url, &json!({})).await
    }

    /// `webgetassetcount`: how many items an album holds.
    pub async fn asset_count(&self, album: &SharedAlbum) -> Result<u64, SharedAlbumsError> {
        let v = self.asset_count_json(album).await?;
        v.get("albumassetcount")
            .and_then(super::albums::int)
            .and_then(|n| u64::try_from(n).ok())
            .ok_or_else(|| SharedAlbumsError::Protocol {
                step: "asset count",
                detail: "no albumassetcount in the response".into(),
            })
    }

    /// `webgetassetcount` as Apple answers it.
    pub async fn asset_count_json(&self, album: &SharedAlbum) -> Result<Value, SharedAlbumsError> {
        let url = album_url(album, "webgetassetcount")?;
        self.post("asset count", &url, &json!({ "albumguid": album.guid }))
            .await
    }

    /// `webgetassets`: the items at positions `start` up to, not including,
    /// `end`. A range past the album's end is cut short; one that starts
    /// at the end is empty.
    pub async fn assets(
        &self,
        album: &SharedAlbum,
        start: u64,
        end: u64,
    ) -> Result<AssetPage, SharedAlbumsError> {
        let v = self.assets_json(album, start, end).await?;
        Ok(AssetPage::from_value(v, start, end, unix_now()))
    }

    /// `webgetassets` as Apple answers it. Apple answers a range that ends
    /// before it starts with an error, so such a range is not sent.
    pub async fn assets_json(
        &self,
        album: &SharedAlbum,
        start: u64,
        end: u64,
    ) -> Result<Value, SharedAlbumsError> {
        if end < start {
            return Err(SharedAlbumsError::Protocol {
                step: "assets",
                detail: "the range ends before it starts".into(),
            });
        }
        let url = album_url(album, "webgetassets")?;
        let mut body = json!({
            "albumguid": album.guid,
            "offset": start.to_string(),
            "limit": end.to_string(),
        });
        if let Some(ctag) = &album.ctag {
            body["albumctag"] = json!(ctag);
        }
        self.post("assets", &url, &body).await
    }

    /// Fetches the next page of `cursor`; `None` once the walk is over.
    pub async fn next_assets(
        &self,
        album: &SharedAlbum,
        cursor: &mut AssetCursor,
    ) -> Result<Option<AssetPage>, SharedAlbumsError> {
        let Some((start, end)) = cursor.next_range() else {
            return Ok(None);
        };
        let page = self.assets(album, start, end).await?;
        cursor.apply(&page);
        Ok(Some(page))
    }

    /// `getchanges` with a root change tag (or none), as Apple answers it.
    /// The icloud.com web client lists the albums this way (seen in another
    /// client's code); it reads, it does not change anything.
    pub async fn changes_json(&self, root_ctag: Option<&str>) -> Result<Value, SharedAlbumsError> {
        let url = format!("{}getchanges", self.account_base);
        self.post("changes", &url, &json!({ "rootctag": root_ctag }))
            .await
    }

    /// `webgetalbumview` for some albums, as Apple answers it: their names
    /// and attributes (seen in another client's code, which found batches
    /// of more than about 15 albums unreliable). It reads only.
    pub async fn album_view_json(&self, guids: &[&str]) -> Result<Value, SharedAlbumsError> {
        let url = format!("{}webgetalbumview", self.account_base);
        self.post("album view", &url, &json!({ "albumguids": guids }))
            .await
    }

    /// Starts downloading a file from a record's `downloadURL`, optionally
    /// a range of it. See [`crate::photos::PhotosClient::download`] for how
    /// ranges come back.
    pub async fn download(
        &self,
        url: &str,
        range: Option<ByteRange>,
    ) -> Result<Download, SharedAlbumsError> {
        Ok(
            crate::photos::client::fetch(&self.downloads, self.observer.as_ref(), url, range)
                .await?,
        )
    }

    /// Reads an item again for fresh download URLs: the page at its last
    /// known position, then, if it moved, the whole album. The item is found
    /// by its asset's record name.
    pub async fn refresh(
        &self,
        album: &SharedAlbum,
        item: &SharedItem,
    ) -> Result<SharedItem, SharedAlbumsError> {
        let wanted = item.asset.record_name.as_str();
        let page = self.assets(album, item.position, item.position + 1).await?;
        if let Some(found) = page
            .items
            .into_iter()
            .find(|i| i.asset.record_name == wanted)
        {
            return Ok(found);
        }
        let total = self.asset_count(album).await?;
        let mut cursor = AssetCursor::new(total);
        while let Some(page) = self.next_assets(album, &mut cursor).await? {
            if let Some(found) = page
                .items
                .into_iter()
                .find(|i| i.asset.record_name == wanted)
            {
                return Ok(found);
            }
        }
        Err(SharedAlbumsError::NotFound { step: "refresh" })
    }

    /// Starts downloading one of an item's files. A URL that has expired
    /// (by its own word or by [`super::URL_LIFETIME_S`]), or that the
    /// download host refuses, is replaced once by reading the item again;
    /// `item` then holds the fresh copy.
    pub async fn download_item(
        &self,
        album: &SharedAlbum,
        item: &mut SharedItem,
        kind: ResourceKind,
        range: Option<ByteRange>,
    ) -> Result<Download, SharedAlbumsError> {
        if item
            .url_expires_at(kind)
            .is_some_and(|e| e <= unix_now() + 30)
        {
            *item = self.refresh(album, item).await?;
        }
        match self.download(&url_of(item, kind)?, range).await {
            Err(e) if e.is_stale_url() => {
                *item = self.refresh(album, item).await?;
                self.download(&url_of(item, kind)?, range).await
            }
            other => other,
        }
    }

    async fn post(
        &self,
        step: &'static str,
        url: &str,
        body: &Value,
    ) -> Result<Value, SharedAlbumsError> {
        let url = if self.query.is_empty() {
            url.to_owned()
        } else {
            format!("{url}?{}", self.query)
        };
        let body = body.to_string();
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
        if let Some(e) = classify(step, status, &headers, json.as_ref()) {
            return Err(e);
        }
        json.ok_or_else(|| SharedAlbumsError::Protocol {
            step,
            detail: format!("the response is not JSON ({} bytes)", text.len()),
        })
    }
}

/// The URL of a request about an album: its own base URL and the
/// endpoint. Only web URLs are accepted.
fn album_url(album: &SharedAlbum, endpoint: &str) -> Result<String, SharedAlbumsError> {
    match Url::parse(&album.location) {
        Ok(u) if matches!(u.scheme(), "https" | "http") && u.host_str().is_some() => {
            Ok(format!("{}{endpoint}", album.location))
        }
        _ => Err(SharedAlbumsError::Protocol {
            step: "album",
            detail: "the album's location is not a web URL".into(),
        }),
    }
}

fn url_of(item: &SharedItem, kind: ResourceKind) -> Result<String, SharedAlbumsError> {
    item.resource(kind)
        .and_then(|r| r.file.download_url)
        .ok_or(SharedAlbumsError::NotFound { step: "download" })
}

fn unix_now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// A string under one of the keys services use for error codes.
fn error_field(body: Option<&Value>, keys: &[&str]) -> Option<String> {
    let body = body?;
    keys.iter().find_map(|k| match body.get(*k)? {
        Value::String(s) => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()),
        _ => None,
    })
}

const CODE_KEYS: &[&str] = &["serverErrorCode", "errorCode", "error", "code"];
const REASON_KEYS: &[&str] = &["reason", "errorReason", "message", "errorMessage"];

/// Maps an error status (or a throttling code in a successful body) to an
/// error; `None` for success.
fn classify(
    step: &'static str,
    status: StatusCode,
    headers: &HeaderMap,
    body: Option<&Value>,
) -> Option<SharedAlbumsError> {
    let code = error_field(body, CODE_KEYS);
    let throttle_code = code
        .as_deref()
        .is_some_and(|c| matches!(c, "THROTTLED" | "TRY_AGAIN_LATER" | "REQUEST_RATE_LIMITED"));
    let retry_after = || {
        body.and_then(|b| b.get("retryAfter"))
            .and_then(super::albums::int)
            .and_then(|v| u64::try_from(v).ok())
            .or_else(|| crate::photos::client::retry_after_header(headers))
    };
    match status.as_u16() {
        200..=299 if throttle_code => Some(SharedAlbumsError::Throttled {
            step,
            retry_after: retry_after(),
        }),
        200..=299 => None,
        330 => Some(SharedAlbumsError::WrongPartition {
            step,
            host: body
                .and_then(|b| b.get("X-Apple-MMe-Host"))
                .and_then(Value::as_str)
                .map(str::to_owned),
        }),
        401 | 421 | 450 => Some(SharedAlbumsError::SessionRejected {
            step,
            status: status.as_u16(),
        }),
        429 | 503 => Some(SharedAlbumsError::Throttled {
            step,
            retry_after: retry_after(),
        }),
        _ if throttle_code => Some(SharedAlbumsError::Throttled {
            step,
            retry_after: retry_after(),
        }),
        404 => Some(SharedAlbumsError::NotFound { step }),
        other => Some(SharedAlbumsError::Server {
            step,
            status: other,
            code,
            reason: error_field(body, REASON_KEYS),
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn client() -> SharedAlbumsClient {
        SharedAlbumsClient::new(
            reqwest::Client::new(),
            "https://p01-sharedstreams.example.invalid:443",
            "1234567",
            "https://www.icloud.com",
            RequestParams::web_client("abc", Some("1234567")),
        )
        .unwrap()
    }

    #[test]
    fn builds_the_account_url_and_params() {
        let c = client();
        assert_eq!(
            c.account_base,
            "https://p01-sharedstreams.example.invalid/1234567/sharedstreams/"
        );
        assert_eq!(
            c.query,
            "clientBuildNumber=2534Project66&clientMasteringNumber=2534B22&clientId=abc\
             &dsid=1234567"
        );
    }

    #[test]
    fn album_requests_go_to_the_albums_location() {
        let album = SharedAlbum::from_value(json!({
            "albumguid": "G",
            "albumlocation": "https://other-partition.example.invalid:443/Tok/sharedstreams/"
        }))
        .unwrap();
        assert_eq!(
            album_url(&album, "webgetassets").unwrap(),
            "https://other-partition.example.invalid:443/Tok/sharedstreams/webgetassets"
        );
        let odd =
            SharedAlbum::from_value(json!({"albumguid": "G", "albumlocation": "file:///etc/"}))
                .unwrap();
        assert!(album_url(&odd, "webgetassets").is_err());
    }

    #[test]
    fn classifies_errors() {
        let h = HeaderMap::new();
        let ok = StatusCode::OK;
        assert!(classify("t", ok, &h, Some(&json!({"albums": []}))).is_none());
        assert!(matches!(
            classify(
                "t",
                ok,
                &h,
                Some(&json!({"errorCode": "THROTTLED", "retryAfter": "9"}))
            ),
            Some(SharedAlbumsError::Throttled {
                retry_after: Some(9),
                ..
            })
        ));
        for status in [401, 421, 450] {
            let e = classify("t", StatusCode::from_u16(status).unwrap(), &h, None).unwrap();
            assert!(e.is_session_problem(), "{status}");
        }
        let mut h503 = HeaderMap::new();
        h503.insert(header::RETRY_AFTER, HeaderValue::from_static("30"));
        assert!(matches!(
            classify("t", StatusCode::SERVICE_UNAVAILABLE, &h503, None),
            Some(SharedAlbumsError::Throttled {
                retry_after: Some(30),
                ..
            })
        ));
        assert!(matches!(
            classify(
                "t",
                StatusCode::TOO_MANY_REQUESTS,
                &h,
                Some(&json!({"retryAfter": 5}))
            ),
            Some(SharedAlbumsError::Throttled {
                retry_after: Some(5),
                ..
            })
        ));
        assert!(matches!(
            classify(
                "t",
                StatusCode::from_u16(330).unwrap(),
                &h,
                Some(&json!({"X-Apple-MMe-Host": "other-partition.example.invalid"}))
            ),
            Some(SharedAlbumsError::WrongPartition { host: Some(ref h), .. })
                if h == "other-partition.example.invalid"
        ));
        assert!(matches!(
            classify("t", StatusCode::NOT_FOUND, &h, None),
            Some(SharedAlbumsError::NotFound { .. })
        ));
        let e = classify(
            "t",
            StatusCode::INTERNAL_SERVER_ERROR,
            &h,
            Some(&json!({"errorCode": "500", "errorReason": "unexpected runtime exception"})),
        );
        assert!(matches!(
            e,
            Some(SharedAlbumsError::Server { status: 500, code: Some(ref c), reason: Some(_), .. })
                if c == "500"
        ));
    }

    #[test]
    fn stale_download_urls_are_told_apart() {
        assert!(SharedAlbumsError::UrlExpired.is_stale_url());
        let e = |step, status| SharedAlbumsError::Server {
            step,
            status,
            code: None,
            reason: None,
        };
        assert!(e("download", 400).is_stale_url());
        assert!(!e("download", 500).is_stale_url());
        assert!(!e("assets", 400).is_stale_url());
    }
}
