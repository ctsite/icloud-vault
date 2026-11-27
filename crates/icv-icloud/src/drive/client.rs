//! HTTP client for iCloud Drive: the folder service (`drivews`), the
//! document service (`docws`) and the hosts that serve the files.
//!
//! Read only: there is deliberately no method that creates, renames,
//! moves, trashes or uploads anything.

use std::time::Duration;

use reqwest::header::{self, HeaderMap, HeaderValue};
use reqwest::{Method, StatusCode};
use serde::Serialize;
use serde_json::{Value, json};
use url::Url;

use super::error::DriveError;
use super::items::{DownloadToken, DriveDownload, DriveItem, Listing};
use crate::auth::{Exchange, Observer, USER_AGENT};
use crate::photos::{ByteRange, RequestParams};

/// The zone of the user's own iCloud Drive (as opposed to an app's).
pub const CLOUD_DOCS_ZONE: &str = "com.apple.CloudDocs";
/// The `drivewsid` of the root folder of the user's iCloud Drive.
pub const ROOT_ID: &str = "FOLDER::com.apple.CloudDocs::root";
/// The `drivewsid` of iCloud Drive's Recently Deleted folder.
pub const TRASH_ID: &str = "FOLDER::com.apple.CloudDocs::TRASH_ROOT";

/// One folder to list with [`DriveClient::folders`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FolderRequest {
    pub drivewsid: String,
    /// The `shareID` of a shared folder's items, as the listing gave it.
    pub share_id: Option<Value>,
}

impl FolderRequest {
    pub fn new(drivewsid: impl Into<String>) -> Self {
        Self {
            drivewsid: drivewsid.into(),
            share_id: None,
        }
    }
}

/// Client for iCloud Drive of one signed-in account.
///
/// Like [`crate::photos::PhotosClient`], it sends the session cookies
/// (including `X-APPLE-WEBAUTH-PCS-Documents`) through the HTTP client it is
/// given, and downloads files with a separate client without cookies.
pub struct DriveClient {
    api: reqwest::Client,
    downloads: reqwest::Client,
    drivews: String,
    docws: String,
    query: String,
    headers: HeaderMap,
    observer: Option<Observer>,
}

impl std::fmt::Debug for DriveClient {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DriveClient").finish_non_exhaustive()
    }
}

impl DriveClient {
    /// `api` must carry the session's cookies. `drivews` and `docws` are the
    /// URLs the account login returned; `home` is the icloud.com origin of
    /// the realm. Of `params`, the CloudKit-only flags are not sent.
    pub fn new(
        api: reqwest::Client,
        drivews: &str,
        docws: &str,
        home: &str,
        params: RequestParams,
    ) -> Result<Self, DriveError> {
        let root = |s: &str| {
            Url::parse(s)
                .map(|u| u.as_str().trim_end_matches('/').to_owned())
                .map_err(|e| DriveError::Protocol {
                    step: "setup",
                    detail: format!("bad service URL: {e}"),
                })
        };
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
            drivews: root(drivews)?,
            docws: root(docws)?,
            query: params.encode(),
            headers,
            observer: None,
        })
    }

    pub fn with_observer(mut self, observer: Observer) -> Self {
        self.observer = Some(observer);
        self
    }

    /// `retrieveItemDetailsInFolders`: each folder with its children, paired
    /// with what was asked (Apple answers in the order asked, but leaves the
    /// id out for a folder that is not there).
    pub async fn folders(&self, folders: &[FolderRequest]) -> Result<Vec<Listing>, DriveError> {
        let answers = self.folders_json(folders).await?;
        if answers.len() != folders.len() {
            return Err(DriveError::Protocol {
                step: "folders",
                detail: format!("asked for {} folders, got {}", folders.len(), answers.len()),
            });
        }
        Ok(folders
            .iter()
            .zip(answers)
            .map(|(f, v)| Listing::from_value(f.drivewsid.clone(), v))
            .collect())
    }

    /// `retrieveItemDetailsInFolders` as Apple answers it.
    pub async fn folders_json(&self, folders: &[FolderRequest]) -> Result<Vec<Value>, DriveError> {
        let body: Vec<Value> = folders
            .iter()
            .map(|f| {
                let mut v = json!({
                    "drivewsid": f.drivewsid,
                    "partialData": false,
                    "includeHierarchy": false,
                });
                if let Some(share) = &f.share_id {
                    v["shareID"] = share.clone();
                }
                v
            })
            .collect();
        let url = format!("{}/retrieveItemDetailsInFolders", self.drivews);
        let v = self
            .send("folders", Method::POST, &url, Some(&body))
            .await?;
        array(v, "folders")
    }

    /// `retrieveItemDetails`: items without their children. Apple answers in
    /// its own order and leaves out ids it does not know.
    pub async fn details(&self, ids: &[&str]) -> Result<Vec<DriveItem>, DriveError> {
        Ok(self
            .details_json(ids)
            .await?
            .into_iter()
            .map(DriveItem::from_value)
            .collect())
    }

    /// `retrieveItemDetails` as Apple answers it.
    pub async fn details_json(&self, ids: &[&str]) -> Result<Vec<Value>, DriveError> {
        let items: Vec<Value> = ids
            .iter()
            .map(|id| json!({"drivewsid": id, "partialData": false, "includeHierarchy": false}))
            .collect();
        let body = json!({ "items": items });
        let url = format!("{}/retrieveItemDetails", self.drivews);
        let v = self
            .send("details", Method::POST, &url, Some(&body))
            .await?;
        match v {
            Value::Object(mut o) => match o.remove("items") {
                Some(items) => array(items, "details"),
                None => Err(DriveError::Protocol {
                    step: "details",
                    detail: "no items in the response".into(),
                }),
            },
            other => array(other, "details"),
        }
    }

    /// `retrieveAppLibraries`: every app's folder in iCloud Drive, also the
    /// hidden ones (the root lists only those with something to show).
    pub async fn app_libraries(&self) -> Result<Vec<DriveItem>, DriveError> {
        match self.app_libraries_json().await? {
            Value::Object(mut o) => match o.remove("items") {
                Some(Value::Array(items)) => {
                    Ok(items.into_iter().map(DriveItem::from_value).collect())
                }
                _ => Err(DriveError::Protocol {
                    step: "app libraries",
                    detail: "no items in the response".into(),
                }),
            },
            _ => Err(DriveError::Protocol {
                step: "app libraries",
                detail: "expected an object".into(),
            }),
        }
    }

    /// `retrieveAppLibraries` as Apple answers it.
    pub async fn app_libraries_json(&self) -> Result<Value, DriveError> {
        let url = format!("{}/retrieveAppLibraries", self.drivews);
        self.send::<()>("app libraries", Method::GET, &url, None)
            .await
    }

    /// `download/by_id`: the download token of a file (its `data_token`) or
    /// of a package (`package_token`), each with a pre-signed URL. Files in
    /// a folder someone else shares live in the owner's zone: pass the
    /// owner's record name.
    pub async fn download_token(
        &self,
        zone: &str,
        document_id: &str,
        owner: Option<&str>,
    ) -> Result<DownloadToken, DriveError> {
        Ok(DownloadToken::from_value(
            self.download_token_json(zone, document_id, owner).await?,
        ))
    }

    /// The download token of a listed file (in its zone, with its owner for
    /// a shared folder's file).
    pub async fn token_for(&self, item: &DriveItem) -> Result<DownloadToken, DriveError> {
        let (Some(zone), Some(doc)) = (item.zone_name(), item.document_id()) else {
            return Err(DriveError::Protocol {
                step: "download token",
                detail: "the item has no zone or document id".into(),
            });
        };
        self.download_token(&zone, &doc, item.shared_owner()).await
    }

    /// `download/by_id` as Apple answers it.
    pub async fn download_token_json(
        &self,
        zone: &str,
        document_id: &str,
        owner: Option<&str>,
    ) -> Result<Value, DriveError> {
        let mut path = format!("{}/ws/{}/download/by_id", self.docws, segment(zone));
        if let Some(owner) = owner {
            path.push('/');
            path.push_str(&segment(owner));
        }
        let doc = url::form_urlencoded::Serializer::new(String::new())
            .append_pair("document_id", document_id)
            .finish();
        let url = format!("{path}?{doc}");
        self.send::<()>("download token", Method::GET, &url, None)
            .await
    }

    /// Starts downloading from a token's URL, optionally a range of it. See
    /// [`crate::photos::PhotosClient::download`] for how ranges come back.
    /// The URL of an empty file answers HTTP 400 (seen on a real account):
    /// make an empty file instead of downloading one whose size is 0.
    pub async fn download(
        &self,
        url: &str,
        range: Option<ByteRange>,
    ) -> Result<DriveDownload, DriveError> {
        Ok(DriveDownload::new(
            crate::photos::client::fetch(&self.downloads, self.observer.as_ref(), url, range)
                .await?,
        ))
    }

    /// A GET on the folder service (`drivews`) or the document service
    /// (`docws`), for diagnostics. `path` starts with `/`.
    pub async fn get_raw(&self, service: Service, path: &str) -> Result<Value, DriveError> {
        let url = format!("{}{path}", self.base(service));
        self.send::<()>("raw", Method::GET, &url, None).await
    }

    fn base(&self, service: Service) -> &str {
        match service {
            Service::Drivews => &self.drivews,
            Service::Docws => &self.docws,
        }
    }

    async fn send<B: Serialize + ?Sized>(
        &self,
        step: &'static str,
        method: Method,
        url: &str,
        body: Option<&B>,
    ) -> Result<Value, DriveError> {
        let sep = if url.contains('?') { '&' } else { '?' };
        let url = if self.query.is_empty() {
            url.to_owned()
        } else {
            format!("{url}{sep}{}", self.query)
        };
        let mut req = self
            .api
            .request(method.clone(), &url)
            .headers(self.headers.clone());
        let body = match body {
            Some(b) => Some(serde_json::to_string(b).map_err(|e| DriveError::Protocol {
                step,
                detail: format!("cannot encode the request: {e}"),
            })?),
            None => None,
        };
        if let Some(b) = &body {
            req = req
                .header(
                    header::CONTENT_TYPE,
                    HeaderValue::from_static("application/json"),
                )
                .body(b.clone());
        }
        let response = req.send().await?;
        let status = response.status();
        let headers = response.headers().clone();
        let final_url = response.url().clone();
        let text = response.text().await?;
        if let Some(observer) = &self.observer {
            observer(&Exchange {
                step,
                method: &method,
                url: &final_url,
                request_body: body.as_deref(),
                status,
                headers: &headers,
                body: &text,
            });
        }
        let json: Option<Value> = serde_json::from_str(&text).ok();
        if let Some(e) = classify(step, status, &headers, json.as_ref()) {
            return Err(e);
        }
        json.ok_or_else(|| DriveError::Protocol {
            step,
            detail: format!("the response is not JSON ({} bytes)", text.len()),
        })
    }
}

/// Which of the two services a raw request goes to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Service {
    Drivews,
    Docws,
}

/// A path segment, percent-encoded.
fn segment(s: &str) -> String {
    url::form_urlencoded::byte_serialize(s.as_bytes())
        .collect::<String>()
        .replace('+', "%20")
}

fn array(v: Value, step: &'static str) -> Result<Vec<Value>, DriveError> {
    match v {
        Value::Array(a) => Ok(a),
        _ => Err(DriveError::Protocol {
            step,
            detail: "expected a list in the response".into(),
        }),
    }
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
) -> Option<DriveError> {
    let code = error_field(body, CODE_KEYS);
    let throttle_code = code
        .as_deref()
        .is_some_and(|c| matches!(c, "THROTTLED" | "TRY_AGAIN_LATER" | "REQUEST_RATE_LIMITED"));
    let retry_after = || {
        body.and_then(|b| b.get("retryAfter"))
            .and_then(Value::as_u64)
            .or_else(|| crate::photos::client::retry_after_header(headers))
    };
    match status.as_u16() {
        200..=299 if throttle_code => Some(DriveError::Throttled {
            step,
            retry_after: retry_after(),
        }),
        200..=299 => None,
        401 | 421 | 450 => Some(DriveError::SessionRejected {
            step,
            status: status.as_u16(),
        }),
        423 => Some(DriveError::ConsentRequired { step }),
        429 | 503 => Some(DriveError::Throttled {
            step,
            retry_after: retry_after(),
        }),
        _ if throttle_code => Some(DriveError::Throttled {
            step,
            retry_after: retry_after(),
        }),
        404 => Some(DriveError::NotFound { step }),
        other => Some(DriveError::Server {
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

    fn client() -> DriveClient {
        DriveClient::new(
            reqwest::Client::new(),
            "https://drivews.example.invalid:443",
            "https://docws.example.invalid:443/",
            "https://www.icloud.com",
            RequestParams::web_client("abc", Some("42")),
        )
        .unwrap()
    }

    #[test]
    fn builds_service_urls_and_params() {
        let c = client();
        assert_eq!(c.drivews, "https://drivews.example.invalid");
        assert_eq!(c.docws, "https://docws.example.invalid");
        assert_eq!(
            c.query,
            "clientBuildNumber=2534Project66&clientMasteringNumber=2534B22&clientId=abc&dsid=42"
        );
    }

    #[test]
    fn encodes_path_segments() {
        assert_eq!(segment("com.apple.CloudDocs"), "com.apple.CloudDocs");
        assert_eq!(segment("_a b/c"), "_a%20b%2Fc");
    }

    #[test]
    fn classifies_errors() {
        let h = HeaderMap::new();
        let ok = StatusCode::OK;
        assert!(classify("t", ok, &h, Some(&json!([{"status": "OK"}]))).is_none());
        assert!(matches!(
            classify(
                "t",
                ok,
                &h,
                Some(&json!({"errorCode": "THROTTLED", "retryAfter": 9}))
            ),
            Some(DriveError::Throttled {
                retry_after: Some(9),
                ..
            })
        ));
        assert!(matches!(
            classify("t", StatusCode::MISDIRECTED_REQUEST, &h, None),
            Some(DriveError::SessionRejected { status: 421, .. })
        ));
        assert!(matches!(
            classify("t", StatusCode::LOCKED, &h, None),
            Some(DriveError::ConsentRequired { .. })
        ));
        let mut h503 = HeaderMap::new();
        h503.insert(header::RETRY_AFTER, HeaderValue::from_static("30"));
        assert!(matches!(
            classify("t", StatusCode::SERVICE_UNAVAILABLE, &h503, None),
            Some(DriveError::Throttled {
                retry_after: Some(30),
                ..
            })
        ));
        let e = classify(
            "t",
            StatusCode::BAD_REQUEST,
            &h,
            Some(&json!({"errorCode": "INVALID_ARGUMENT", "errorReason": "bad id"})),
        );
        assert!(matches!(
            e,
            Some(DriveError::Server { status: 400, code: Some(ref c), reason: Some(ref r), .. })
                if c == "INVALID_ARGUMENT" && r == "bad id"
        ));
        assert!(matches!(
            classify("t", StatusCode::NOT_FOUND, &h, None),
            Some(DriveError::NotFound { .. })
        ));
    }
}
