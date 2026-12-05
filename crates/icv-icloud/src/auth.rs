//! Apple ID sign-in: SRP, two-factor authentication, session trust and the
//! iCloud account login.
//!
//! The flow, as the icloud.com web client runs it:
//!
//! 1. [`AuthClient::sign_in`]: SRP against idmsa. With a valid trust token
//!    Apple accepts the session directly; otherwise it asks for a second
//!    factor, or (on some accounts) for an "escrow" proof of the password.
//! 2. For a second factor: [`AuthClient::request_device_code`] makes the
//!    trusted devices show a code, and [`AuthClient::submit_device_code`]
//!    sends it back. Then [`AuthClient::trust`] asks for a trust token so the
//!    next sign-in can skip this step.
//! 3. [`AuthClient::account_login`] exchanges the session token for the iCloud
//!    web session (cookies) and the service URLs.
//!
//! Later runs try [`AuthClient::validate`] and [`AuthClient::account_login`]
//! with the saved state before signing in again: Apple limits how often SRP
//! may be attempted.

use std::sync::Arc;
use std::time::Duration;

use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64;
use reqwest::header::{HeaderMap, HeaderName, HeaderValue};
use reqwest::{Method, RequestBuilder, StatusCode};
use serde::Deserialize;
use serde_json::{Value, json};
use url::Url;

use crate::cookies::CookieJar;
use crate::drive::{DriveClient, DriveError, DriveRecordsClient};
use crate::photos::{PhotosClient, PhotosError, RequestParams};
use crate::session::SessionState;
use crate::shared_albums::{SharedAlbumsClient, SharedAlbumsError};
use crate::srp::{self, Protocol, SrpError};

/// The OAuth client id and widget key of the icloud.com web client.
pub const WIDGET_KEY: &str = "d39ba9916b7251055b22c7f910e2ea796ee65e98b2ddecea8f5dde8d9d1a815d";

pub const USER_AGENT: &str = "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/130.0.0.0 Safari/537.36";

/// Service errors Apple reports in response bodies.
const ERR_ACCOUNT_LOCKED: &str = "-20209";
const ERR_CREDENTIALS_REJECTED: &str = "-20101";
const ERR_WRONG_CODE: &str = "-21669";

/// The hosts of one Apple realm.
#[derive(Debug, Clone)]
pub struct Realm {
    /// idmsa's auth endpoint, without a trailing slash.
    pub auth: String,
    /// The web origin of icloud.com.
    pub home: String,
    /// The setup service, without a trailing slash.
    pub setup: String,
}

impl Realm {
    pub fn global() -> Self {
        Self {
            auth: "https://idmsa.apple.com/appleauth/auth".into(),
            home: "https://www.icloud.com".into(),
            setup: "https://setup.icloud.com/setup/ws/1".into(),
        }
    }

    /// Accounts in mainland China. idmsa is the global host; the newer
    /// clients found that the `.com.cn` one no longer works for sign-in.
    pub fn china() -> Self {
        Self {
            auth: "https://idmsa.apple.com/appleauth/auth".into(),
            home: "https://www.icloud.com.cn".into(),
            setup: "https://setup.icloud.com.cn/setup/ws/1".into(),
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum AuthError {
    #[error("request failed: {0}")]
    Http(#[from] reqwest::Error),
    #[error(transparent)]
    Srp(#[from] SrpError),
    /// `codes` are Apple's service error codes in the answer (often
    /// `-20101`, or none).
    #[error("Apple rejected the password")]
    WrongPassword { codes: Vec<String> },
    #[error("the Apple account is locked; it has to be unlocked at iforgot.apple.com")]
    AccountLocked { codes: Vec<String> },
    /// The sign-in was refused with service error codes whose meaning is
    /// not known; not a wrong password.
    #[error("{step}: Apple refused the sign-in (HTTP {status}, service errors {codes:?})")]
    SignInRefused {
        step: &'static str,
        status: u16,
        codes: Vec<String>,
    },
    #[error("Apple is throttling requests (retry after {retry_after:?} s)")]
    Throttled { retry_after: Option<u64> },
    #[error("the session has expired")]
    SessionExpired,
    #[error("no session token; sign in first")]
    NoSession,
    #[error("{step}: unexpected HTTP {status} (service errors {codes:?}, message {message:?})")]
    Rejected {
        step: &'static str,
        status: u16,
        codes: Vec<String>,
        message: Option<String>,
    },
    #[error("{step}: {detail}")]
    Protocol { step: &'static str, detail: String },
}

impl AuthError {
    /// Apple's service error codes in the answer, if any. Unlike Apple's
    /// messages they name nothing personal, so they may be logged.
    pub fn apple_codes(&self) -> &[String] {
        match self {
            Self::WrongPassword { codes }
            | Self::AccountLocked { codes }
            | Self::SignInRefused { codes, .. }
            | Self::Rejected { codes, .. } => codes,
            _ => &[],
        }
    }
}

/// Result of [`AuthClient::sign_in`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SignInOutcome {
    /// The session is accepted (the trust token was valid).
    Authenticated,
    /// The trust token was accepted but Apple wants a second proof of the
    /// password: call [`AuthClient::complete_escrow`].
    EscrowRequired,
    /// A second factor is needed. `security_keys` means the account uses
    /// FIDO security keys, which are not supported.
    SecondFactorRequired { security_keys: bool },
}

/// Result of [`AuthClient::submit_device_code`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CodeOutcome {
    /// The code was accepted. If `escrow_required`, call
    /// [`AuthClient::complete_escrow`] before [`AuthClient::trust`].
    Accepted { escrow_required: bool },
    /// The code was wrong or expired.
    Rejected,
}

/// What Apple said when asked to show a code on the trusted devices. The
/// body is often empty; every field is then unknown.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CodeRequest {
    /// How many trusted devices were asked; 0 means none (an account that
    /// gets codes only by text message).
    pub trusted_devices: Option<i64>,
    pub code_length: Option<u64>,
    /// Apple's own limits on codes: too many sent or tried, or locked for
    /// a while.
    pub too_many_sent: bool,
    pub too_many_tried: bool,
    pub locked: bool,
}

impl CodeRequest {
    fn from_value(body: &Value) -> Self {
        let flag = |k: &str| {
            body.pointer(&format!("/securityCode/{k}"))
                .and_then(Value::as_bool)
                .unwrap_or(false)
        };
        Self {
            trusted_devices: body.get("trustedDeviceCount").and_then(Value::as_i64),
            code_length: body.pointer("/securityCode/length").and_then(Value::as_u64),
            too_many_sent: flag("tooManyCodesSent"),
            too_many_tried: flag("tooManyCodesValidated"),
            locked: flag("securityCodeLocked"),
        }
    }
}

/// What `GET /appleauth/auth` says about the second factor.
#[derive(Debug, Clone)]
pub struct TwoFactorOptions {
    /// For example `auth/verify/trusteddevice`, `auth/verify/phone` or
    /// `auth/bridge/step`.
    pub initial_route: Option<String>,
    pub has_trusted_devices: Option<bool>,
    pub code_length: Option<u64>,
    pub phone_numbers: Vec<PhoneNumber>,
    pub security_keys: bool,
    pub raw: Value,
}

#[derive(Debug, Clone)]
pub struct PhoneNumber {
    pub id: i64,
    pub obfuscated: Option<String>,
    pub push_mode: Option<String>,
}

/// The parts of the accountLogin / validate response that matter here.
#[derive(Debug, Clone)]
pub struct AccountLogin {
    pub dsid: Option<String>,
    pub hsa_version: Option<i64>,
    pub hsa_challenge_required: bool,
    pub hsa_trusted_browser: bool,
    /// "Access iCloud Data on the Web".
    pub web_access_allowed: Option<bool>,
    /// Advanced Data Protection (`iCDPEnabled`).
    pub adp_enabled: bool,
    /// The account needs an action (terms, repair) on icloud.com first.
    pub repair_needed: bool,
    /// Set when the account belongs to the other realm.
    pub domain_to_use: Option<String>,
    /// CloudKit (`ckdatabasews`), which serves Photos.
    pub ckdatabasews: Option<ServiceEndpoint>,
    /// iCloud Drive's folder service (`drivews`): listings and item details.
    pub drivews: Option<ServiceEndpoint>,
    /// iCloud Drive's document service (`docws`): download tokens.
    pub docws: Option<ServiceEndpoint>,
    /// The service of shared albums (`sharedstreams`).
    pub sharedstreams: Option<ServiceEndpoint>,
    /// Whether the jar now holds `X-APPLE-WEBAUTH-TOKEN`, which Apple only
    /// issues to a trusted session.
    pub webauth_token: bool,
    pub raw: Value,
}

#[derive(Debug, Clone)]
pub struct ServiceEndpoint {
    pub url: String,
    pub status: Option<String>,
    pub pcs_required: Option<bool>,
}

impl AccountLogin {
    /// Whether the session is fully signed in (no second factor pending).
    pub fn is_trusted(&self) -> bool {
        self.hsa_trusted_browser && !self.hsa_challenge_required
    }
}

/// One HTTP exchange, handed to an [`Observer`] for diagnostics. The body
/// and headers are raw and contain credentials.
pub struct Exchange<'a> {
    pub step: &'static str,
    pub method: &'a Method,
    pub url: &'a Url,
    /// The request body, when the caller chose to expose it. Sign-in
    /// requests leave it out because they carry password proofs.
    pub request_body: Option<&'a str>,
    pub status: StatusCode,
    pub headers: &'a HeaderMap,
    pub body: &'a str,
}

pub type Observer = Arc<dyn Fn(&Exchange<'_>) + Send + Sync>;

pub struct AuthClient {
    http: reqwest::Client,
    jar: Arc<CookieJar>,
    realm: Realm,
    state: SessionState,
    observer: Option<Observer>,
}

struct Response {
    status: StatusCode,
    headers: HeaderMap,
    body: String,
}

impl Response {
    fn json(&self) -> Option<Value> {
        serde_json::from_str(&self.body).ok()
    }

    fn header(&self, name: &str) -> Option<&str> {
        self.headers.get(name).and_then(|v| v.to_str().ok())
    }

    fn has_header(&self, name: &str) -> bool {
        self.headers.contains_key(name)
    }

    fn is_success(&self) -> bool {
        self.status.is_success()
    }
}

#[derive(Deserialize)]
struct SrpInit {
    iteration: u32,
    salt: String,
    protocol: String,
    b: String,
    c: Value,
}

impl AuthClient {
    pub fn new(realm: Realm, state: SessionState) -> Result<Self, AuthError> {
        let jar = Arc::new(CookieJar::new(state.cookies.clone()));
        let http = reqwest::Client::builder()
            .user_agent(USER_AGENT)
            .cookie_provider(jar.clone())
            .redirect(reqwest::redirect::Policy::none())
            .timeout(Duration::from_secs(60))
            .build()?;
        Ok(Self {
            http,
            jar,
            realm,
            state,
            observer: None,
        })
    }

    pub fn with_observer(mut self, observer: Observer) -> Self {
        self.observer = Some(observer);
        self
    }

    /// The state to persist, including the current cookies.
    pub fn state(&self) -> SessionState {
        let mut state = self.state.clone();
        state.cookies = self.jar.snapshot();
        state
    }

    pub fn has_trust_token(&self) -> bool {
        self.state.trust_token.is_some()
    }

    /// Runs SRP for `account_name` (the Apple ID as the user typed it). A
    /// saved trust token is offered so Apple can skip the second factor.
    pub async fn sign_in(
        &mut self,
        account_name: &str,
        password: &str,
    ) -> Result<SignInOutcome, AuthError> {
        self.start_flow();
        let client = srp::Client::new(account_name)?;
        let init = self
            .post_idmsa(
                "signin/init",
                "/signin/init",
                &json!({
                    "a": client.public_ephemeral(),
                    "accountName": account_name,
                    "protocols": ["s2k", "s2k_fo"],
                }),
            )
            .await?;
        if init.status != StatusCode::OK {
            return Err(classify("signin/init", &init));
        }
        let init = parse_srp_init("signin/init", &init)?;
        let proofs = srp_proofs("signin/init", &client, password, &init)?;

        let trust_tokens: Vec<String> = self.state.trust_token.clone().into_iter().collect();
        let offered_trust = !trust_tokens.is_empty();
        let complete = self
            .post_idmsa(
                "signin/complete",
                "/signin/complete?isRememberMeEnabled=true",
                &json!({
                    "accountName": account_name,
                    "c": init.c,
                    "m1": proofs.m1_base64(),
                    "m2": proofs.m2_base64(),
                    "rememberMe": true,
                    "trustTokens": trust_tokens,
                }),
            )
            .await?;
        match complete.status.as_u16() {
            200 => Ok(SignInOutcome::Authenticated),
            // Escrow instead of a second factor happens only when the trust
            // token was accepted.
            409 if offered_trust && escrow_requested(&complete) => {
                Ok(SignInOutcome::EscrowRequired)
            }
            409 => {
                let body = complete.json().unwrap_or(Value::Null);
                Ok(SignInOutcome::SecondFactorRequired {
                    security_keys: uses_security_keys(&body),
                })
            }
            401 => Err(sign_in_refused(&complete)),
            _ => Err(classify("signin/complete", &complete)),
        }
    }

    /// The second proof of the password that some accounts need after the
    /// trust token or the 2FA code was accepted. It is SRP again, with an
    /// empty account name, and the session key is sent along.
    pub async fn complete_escrow(&mut self, password: &str) -> Result<(), AuthError> {
        let client = srp::Client::new("")?;
        let init = self
            .post_idmsa(
                "escrow/init",
                "/escrow/init",
                &json!({
                    "a": client.public_ephemeral(),
                    "accountName": "",
                    "protocols": ["s2k", "s2k_fo"],
                }),
            )
            .await?;
        if !init.is_success() {
            return Err(classify("escrow/init", &init));
        }
        let init = parse_srp_init("escrow/init", &init)?;
        let proofs = srp_proofs("escrow/init", &client, password, &init)?;
        let complete = self
            .post_idmsa(
                "escrow/complete",
                "/escrow/complete",
                &json!({
                    "m1": proofs.m1_base64(),
                    "m2": proofs.m2_base64(),
                    "c": init.c,
                    "k": proofs.session_key_base64(),
                }),
            )
            .await?;
        if !complete.is_success() {
            return Err(classify("escrow/complete", &complete));
        }
        Ok(())
    }

    /// Reads the second-factor options. `html` asks for the page the browser
    /// gets (its `boot_args` carry the most detail); otherwise JSON.
    pub async fn two_factor_options(&mut self, html: bool) -> Result<TwoFactorOptions, AuthError> {
        let accept = if html {
            "text/html"
        } else {
            "application/json"
        };
        let url = self.realm.auth.clone();
        let req = self.http.get(&url).headers(self.idmsa_headers(accept));
        let resp = self.send("auth/options", Method::GET, req).await?;
        // The page can come with status 409.
        if !resp.is_success() && resp.status != StatusCode::CONFLICT {
            return Err(classify("auth/options", &resp));
        }
        let raw = if html {
            extract_boot_args(&resp.body).ok_or_else(|| AuthError::Protocol {
                step: "auth/options",
                detail: "no boot_args in the page".into(),
            })?
        } else {
            resp.json().ok_or_else(|| AuthError::Protocol {
                step: "auth/options",
                detail: "the response is not JSON".into(),
            })?
        };
        Ok(TwoFactorOptions::from_value(raw))
    }

    /// Makes the trusted devices show a verification code. Since iOS 26.4
    /// Apple no longer pushes one by itself after the sign-in. Do not call
    /// this again while the user is typing a code: it invalidates that code.
    pub async fn request_device_code(&mut self) -> Result<CodeRequest, AuthError> {
        let url = format!("{}/verify/trusteddevice/securitycode", self.realm.auth);
        let req = self
            .http
            .put(&url)
            .headers(self.idmsa_headers("application/json"));
        let resp = self.send("verify/request", Method::PUT, req).await?;
        if resp.is_success() {
            Ok(CodeRequest::from_value(&resp.json().unwrap_or(Value::Null)))
        } else {
            Err(classify("verify/request", &resp))
        }
    }

    /// Sends the code shown on a trusted device.
    pub async fn submit_device_code(&mut self, code: &str) -> Result<CodeOutcome, AuthError> {
        let resp = self
            .post_idmsa(
                "verify/submit",
                "/verify/trusteddevice/securitycode",
                &json!({ "securityCode": { "code": code } }),
            )
            .await?;
        let body = resp.json().unwrap_or(Value::Null);
        if service_error_codes(&body)
            .iter()
            .any(|c| c == ERR_WRONG_CODE)
        {
            return Ok(CodeOutcome::Rejected);
        }
        match resp.status.as_u16() {
            // 204 was the answer before iOS 26.4; 409 with `valid` is the
            // answer since.
            200 | 204 if !has_error(&body) => Ok(CodeOutcome::Accepted {
                escrow_required: escrow_requested(&resp),
            }),
            409 if body.pointer("/securityCode/valid") == Some(&Value::Bool(true))
                || resp.has_header("x-apple-session-token") =>
            {
                Ok(CodeOutcome::Accepted {
                    escrow_required: escrow_requested(&resp),
                })
            }
            400 | 409 => Ok(CodeOutcome::Rejected),
            _ => Err(classify("verify/submit", &resp)),
        }
    }

    /// Asks idmsa to trust this session. Returns whether a trust token came
    /// back (it is kept in the state).
    pub async fn trust(&mut self) -> Result<bool, AuthError> {
        let url = format!("{}/2sv/trust", self.realm.auth);
        let req = self
            .http
            .get(&url)
            .headers(self.idmsa_headers("application/json"));
        let resp = self.send("2sv/trust", Method::GET, req).await?;
        if !resp.is_success() {
            return Err(classify("2sv/trust", &resp));
        }
        Ok(resp.has_header("x-apple-twosv-trust-token"))
    }

    /// Exchanges the session token for the iCloud web session.
    pub async fn account_login(&mut self) -> Result<AccountLogin, AuthError> {
        let token = self
            .state
            .session_token
            .clone()
            .ok_or(AuthError::NoSession)?;
        let url = format!("{}/accountLogin", self.realm.setup);
        let body = json!({
            "accountCountryCode": self.state.account_country.clone().unwrap_or_default(),
            "dsWebAuthToken": token,
            "extended_login": true,
            "trustToken": self.state.trust_token.clone().unwrap_or_default(),
        });
        let req = self
            .http
            .post(&url)
            .headers(self.setup_headers())
            .body(body.to_string());
        let resp = self.send("accountLogin", Method::POST, req).await?;
        match resp.status.as_u16() {
            200 => self.parse_account_login("accountLogin", &resp),
            421 | 450 => Err(AuthError::SessionExpired),
            _ => Err(classify("accountLogin", &resp)),
        }
    }

    /// Checks whether the saved web session is still valid, without
    /// touching idmsa. `None` means it is not.
    pub async fn validate(&mut self) -> Result<Option<AccountLogin>, AuthError> {
        let url = format!("{}/validate", self.realm.setup);
        let req = self
            .http
            .post(&url)
            .headers(self.setup_headers())
            .body("null");
        let resp = self.send("validate", Method::POST, req).await?;
        match resp.status.as_u16() {
            200 => self.parse_account_login("validate", &resp).map(Some),
            401 | 403 | 421 | 450 => Ok(None),
            _ => Err(classify("validate", &resp)),
        }
    }

    /// A client for iCloud Photos on this session. It sends this session's
    /// cookies, so take [`Self::state`] afterwards to keep any cookie that
    /// CloudKit renewed. Gives the session a CloudKit `clientId` if it has
    /// none yet.
    pub fn photos_client(&mut self, login: &AccountLogin) -> Result<PhotosClient, PhotosError> {
        let endpoint = login.ckdatabasews.as_ref().ok_or(PhotosError::NoService)?;
        let client_id = self
            .state
            .client_id
            .get_or_insert_with(|| uuid::Uuid::new_v4().to_string())
            .clone();
        PhotosClient::new(
            self.http.clone(),
            &endpoint.url,
            &self.realm.home,
            RequestParams::web_client(&client_id, login.dsid.as_deref()),
        )
    }

    /// A client for iCloud Drive's records in CloudKit (read only), on this
    /// session.
    pub fn drive_records_client(
        &mut self,
        login: &AccountLogin,
    ) -> Result<DriveRecordsClient, DriveError> {
        let endpoint = login.ckdatabasews.as_ref().ok_or(DriveError::NoService)?;
        let client_id = self
            .state
            .client_id
            .get_or_insert_with(|| uuid::Uuid::new_v4().to_string())
            .clone();
        let inner = PhotosClient::for_container(
            self.http.clone(),
            &endpoint.url,
            crate::drive::CLOUDKIT_CONTAINER,
            &self.realm.home,
            RequestParams::web_client(&client_id, login.dsid.as_deref()),
        )?;
        Ok(DriveRecordsClient::new(inner))
    }

    /// A client for iCloud Drive on this session (read only). Like
    /// [`Self::photos_client`], it sends this session's cookies and gives the
    /// session a `clientId` if it has none yet.
    pub fn drive_client(&mut self, login: &AccountLogin) -> Result<DriveClient, DriveError> {
        let (Some(drivews), Some(docws)) = (login.drivews.as_ref(), login.docws.as_ref()) else {
            return Err(DriveError::NoService);
        };
        let client_id = self
            .state
            .client_id
            .get_or_insert_with(|| uuid::Uuid::new_v4().to_string())
            .clone();
        DriveClient::new(
            self.http.clone(),
            &drivews.url,
            &docws.url,
            &self.realm.home,
            RequestParams::web_client(&client_id, login.dsid.as_deref()),
        )
    }

    /// A client for shared albums on this session (read only). Like
    /// [`Self::photos_client`], it sends this session's cookies, so take
    /// [`Self::state`] afterwards to keep any cookie the service renewed,
    /// and gives the session a `clientId` if it has none yet.
    pub fn shared_albums_client(
        &mut self,
        login: &AccountLogin,
    ) -> Result<SharedAlbumsClient, SharedAlbumsError> {
        let endpoint = login
            .sharedstreams
            .as_ref()
            .ok_or(SharedAlbumsError::NoService)?;
        let dsid = login.dsid.as_deref().ok_or(SharedAlbumsError::Protocol {
            step: "setup",
            detail: "the account login has no dsid".into(),
        })?;
        let client_id = self
            .state
            .client_id
            .get_or_insert_with(|| uuid::Uuid::new_v4().to_string())
            .clone();
        SharedAlbumsClient::new(
            self.http.clone(),
            &endpoint.url,
            dsid,
            &self.realm.home,
            RequestParams::web_client(&client_id, Some(dsid)),
        )
    }

    fn start_flow(&mut self) {
        self.state.frame_id = Some(uuid::Uuid::new_v4().to_string());
        self.state.scnt = None;
        self.state.session_id = None;
        self.state.auth_attributes = None;
    }

    fn parse_account_login(
        &self,
        step: &'static str,
        resp: &Response,
    ) -> Result<AccountLogin, AuthError> {
        let raw = resp.json().ok_or_else(|| AuthError::Protocol {
            step,
            detail: "the response is not JSON".into(),
        })?;
        if has_error(&raw) {
            return Err(classify(step, resp));
        }
        let setup = Url::parse(&self.realm.setup).map_err(|e| AuthError::Protocol {
            step,
            detail: e.to_string(),
        })?;
        Ok(AccountLogin::from_value(
            raw,
            self.jar.has_cookie_for(&setup, "X-APPLE-WEBAUTH-TOKEN"),
        ))
    }

    async fn post_idmsa(
        &mut self,
        step: &'static str,
        path: &str,
        body: &Value,
    ) -> Result<Response, AuthError> {
        let url = format!("{}{}", self.realm.auth, path);
        let req = self
            .http
            .post(&url)
            .headers(self.idmsa_headers("application/json"))
            .body(body.to_string());
        self.send(step, Method::POST, req).await
    }

    async fn send(
        &mut self,
        step: &'static str,
        method: Method,
        req: RequestBuilder,
    ) -> Result<Response, AuthError> {
        let resp = req.send().await?;
        let url = resp.url().clone();
        let status = resp.status();
        let headers = resp.headers().clone();
        let body = resp.text().await?;
        self.capture(&headers);
        if let Some(observer) = &self.observer {
            observer(&Exchange {
                step,
                method: &method,
                url: &url,
                request_body: None,
                status,
                headers: &headers,
                body: &body,
            });
        }
        Ok(Response {
            status,
            headers,
            body,
        })
    }

    /// Keeps the routing and session headers idmsa hands out.
    fn capture(&mut self, headers: &HeaderMap) {
        let fields: [(&str, &mut Option<String>); 6] = [
            ("scnt", &mut self.state.scnt),
            ("x-apple-id-session-id", &mut self.state.session_id),
            ("x-apple-auth-attributes", &mut self.state.auth_attributes),
            ("x-apple-session-token", &mut self.state.session_token),
            ("x-apple-twosv-trust-token", &mut self.state.trust_token),
            (
                "x-apple-id-account-country",
                &mut self.state.account_country,
            ),
        ];
        for (name, field) in fields {
            if let Some(value) = headers.get(name).and_then(|v| v.to_str().ok())
                && !value.is_empty()
            {
                *field = Some(value.to_owned());
            }
        }
    }

    fn idmsa_headers(&self, accept: &str) -> HeaderMap {
        let frame_id = self.state.frame_id.clone().unwrap_or_default();
        let fd_client_info = json!({
            "U": USER_AGENT,
            "L": "en-US",
            "Z": "GMT+00:00",
            "V": "1.1",
            "F": "",
        })
        .to_string();
        let origin = origin_of(&self.realm.auth);
        let mut h = HeaderMap::new();
        let mut set = |name: &'static str, value: &str| {
            if let Ok(v) = HeaderValue::from_str(value) {
                h.insert(HeaderName::from_static(name), v);
            }
        };
        set("accept", accept);
        set("content-type", "application/json");
        set("origin", &origin);
        set("referer", &format!("{origin}/"));
        set("x-apple-widget-key", WIDGET_KEY);
        set("x-apple-oauth-client-id", WIDGET_KEY);
        set("x-apple-oauth-client-type", "firstPartyAuth");
        set("x-apple-oauth-redirect-uri", &self.realm.home);
        set("x-apple-oauth-require-grant-code", "true");
        set("x-apple-oauth-response-mode", "web_message");
        set("x-apple-oauth-response-type", "code");
        set("x-apple-oauth-state", &frame_id);
        set("x-apple-frame-id", &frame_id);
        set("x-apple-i-fd-client-info", &fd_client_info);
        set("x-apple-domain-id", "3");
        set("x-apple-offer-security-upgrade", "1");
        if let Some(v) = &self.state.scnt {
            set("scnt", v);
        }
        if let Some(v) = &self.state.session_id {
            set("x-apple-id-session-id", v);
        }
        if let Some(v) = &self.state.auth_attributes {
            set("x-apple-auth-attributes", v);
        }
        h
    }

    fn setup_headers(&self) -> HeaderMap {
        let mut h = HeaderMap::new();
        let home = &self.realm.home;
        for (name, value) in [
            ("accept", "application/json".to_owned()),
            ("content-type", "application/json".to_owned()),
            ("origin", home.clone()),
            ("referer", format!("{home}/")),
        ] {
            if let Ok(v) = HeaderValue::from_str(&value) {
                h.insert(HeaderName::from_static(name), v);
            }
        }
        h
    }
}

impl TwoFactorOptions {
    fn from_value(raw: Value) -> Self {
        let direct = raw.get("direct").unwrap_or(&raw);
        let two_sv = direct.get("twoSV");
        let candidates: Vec<&Value> = [
            Some(&raw),
            Some(direct),
            two_sv,
            raw.get("phoneNumberVerification"),
            two_sv.and_then(|v| v.get("phoneNumberVerification")),
            two_sv.and_then(|v| v.pointer("/bridgeInitiateData/phoneNumberVerification")),
        ]
        .into_iter()
        .flatten()
        .collect();

        let initial_route = candidates
            .iter()
            .find_map(|v| v.get("authInitialRoute").and_then(Value::as_str))
            .map(str::to_owned);
        let has_trusted_devices = candidates
            .iter()
            .find_map(|v| v.get("hasTrustedDevices").and_then(Value::as_bool))
            .or_else(|| {
                candidates
                    .iter()
                    .find_map(|v| v.get("trustedDeviceCount").and_then(Value::as_i64))
                    .map(|n| n > 0)
            });
        let code_length = candidates
            .iter()
            .find_map(|v| v.pointer("/securityCode/length").and_then(Value::as_u64));
        let phone_numbers = candidates
            .iter()
            .find_map(|v| {
                v.get("trustedPhoneNumbers")
                    .and_then(Value::as_array)
                    .filter(|a| !a.is_empty())
            })
            .map(|list| {
                list.iter()
                    .filter_map(|p| {
                        Some(PhoneNumber {
                            id: p.get("id")?.as_i64()?,
                            obfuscated: p
                                .get("obfuscatedNumber")
                                .and_then(Value::as_str)
                                .map(str::to_owned),
                            push_mode: p.get("pushMode").and_then(Value::as_str).map(str::to_owned),
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();
        let security_keys = candidates.iter().any(|v| uses_security_keys(v));
        Self {
            initial_route,
            has_trusted_devices,
            code_length,
            phone_numbers,
            security_keys,
            raw,
        }
    }
}

impl AccountLogin {
    fn from_value(raw: Value, webauth_token: bool) -> Self {
        let ds = raw.get("dsInfo");
        let flag =
            |v: Option<&Value>, key: &str| v.and_then(|v| v.get(key)).and_then(Value::as_bool);
        let dsid = ds.and_then(|d| d.get("dsid")).and_then(|v| match v {
            Value::String(s) => Some(s.clone()),
            Value::Number(n) => Some(n.to_string()),
            _ => None,
        });
        let service = |name: &str| {
            let ws = raw.get("webservices")?.get(name)?;
            Some(ServiceEndpoint {
                url: ws.get("url")?.as_str()?.to_owned(),
                status: ws.get("status").and_then(Value::as_str).map(str::to_owned),
                pcs_required: ws.get("pcsRequired").and_then(Value::as_bool),
            })
        };
        let ckdatabasews = service("ckdatabasews");
        let drivews = service("drivews");
        let docws = service("docws");
        let sharedstreams = service("sharedstreams");
        Self {
            dsid,
            hsa_version: ds.and_then(|d| d.get("hsaVersion")).and_then(Value::as_i64),
            hsa_challenge_required: flag(Some(&raw), "hsaChallengeRequired").unwrap_or(false),
            hsa_trusted_browser: flag(Some(&raw), "hsaTrustedBrowser").unwrap_or(false),
            web_access_allowed: flag(ds, "isWebAccessAllowed"),
            adp_enabled: flag(Some(&raw), "iCDPEnabled")
                .or_else(|| flag(ds, "iCDPEnabled"))
                .unwrap_or(false),
            repair_needed: flag(Some(&raw), "isRepairNeeded").unwrap_or(false)
                || flag(Some(&raw), "termsUpdateNeeded").unwrap_or(false),
            domain_to_use: raw
                .get("domainToUse")
                .and_then(Value::as_str)
                .map(str::to_owned),
            ckdatabasews,
            drivews,
            docws,
            sharedstreams,
            webauth_token,
            raw,
        }
    }
}

fn parse_srp_init(step: &'static str, resp: &Response) -> Result<SrpInit, AuthError> {
    serde_json::from_str(&resp.body).map_err(|e| AuthError::Protocol {
        step,
        detail: format!("unexpected SRP init response: {e}"),
    })
}

fn srp_proofs(
    step: &'static str,
    client: &srp::Client,
    password: &str,
    init: &SrpInit,
) -> Result<srp::Proofs, AuthError> {
    let decode = |what: &str, v: &str| {
        BASE64.decode(v).map_err(|e| AuthError::Protocol {
            step,
            detail: format!("bad base64 in {what}: {e}"),
        })
    };
    let salt = decode("salt", &init.salt)?;
    let server_public = decode("b", &init.b)?;
    let key = srp::derive_password(
        password,
        Protocol::from_name(&init.protocol)?,
        &salt,
        init.iteration,
    )?;
    Ok(client.proofs(&key, &salt, &server_public)?)
}

fn escrow_requested(resp: &Response) -> bool {
    resp.has_header("x-apple-edp") || resp.has_header("x-apple-pdp")
}

fn uses_security_keys(body: &Value) -> bool {
    body.get("fsaChallenge").is_some_and(|v| !v.is_null())
        || body
            .get("keyNames")
            .and_then(Value::as_array)
            .is_some_and(|a| !a.is_empty())
}

fn has_error(body: &Value) -> bool {
    body.get("hasError")
        .and_then(Value::as_bool)
        .unwrap_or(false)
        || body
            .get("has_error")
            .and_then(Value::as_bool)
            .unwrap_or(false)
        || !service_error_codes(body).is_empty()
}

fn service_errors(body: &Value) -> Vec<&Value> {
    ["serviceErrors", "service_errors"]
        .iter()
        .filter_map(|k| body.get(*k).and_then(Value::as_array))
        .flatten()
        .collect()
}

fn service_error_codes(body: &Value) -> Vec<String> {
    service_errors(body)
        .into_iter()
        .filter_map(|e| match e.get("code")? {
            Value::String(s) => Some(s.clone()),
            Value::Number(n) => Some(n.to_string()),
            _ => None,
        })
        .collect()
}

/// A 401 from `signin/complete`: a wrong password when the body says so or
/// names no reason, locked for `-20209`, and otherwise a refusal that
/// carries Apple's codes (so it is not counted as a wrong password).
fn sign_in_refused(resp: &Response) -> AuthError {
    let codes = service_error_codes(&resp.json().unwrap_or(Value::Null));
    if codes.iter().any(|c| c == ERR_ACCOUNT_LOCKED) {
        AuthError::AccountLocked { codes }
    } else if codes.is_empty() || codes.iter().any(|c| c == ERR_CREDENTIALS_REJECTED) {
        AuthError::WrongPassword { codes }
    } else {
        AuthError::SignInRefused {
            step: "signin/complete",
            status: resp.status.as_u16(),
            codes,
        }
    }
}

fn classify(step: &'static str, resp: &Response) -> AuthError {
    let body = resp.json().unwrap_or(Value::Null);
    let codes = service_error_codes(&body);
    if codes.iter().any(|c| c == ERR_ACCOUNT_LOCKED) {
        return AuthError::AccountLocked { codes };
    }
    if codes.iter().any(|c| c == ERR_CREDENTIALS_REJECTED) {
        return AuthError::WrongPassword { codes };
    }
    if matches!(resp.status.as_u16(), 429 | 503) {
        return AuthError::Throttled {
            retry_after: resp
                .header("retry-after")
                .and_then(|v| v.trim().parse().ok()),
        };
    }
    let message = service_errors(&body)
        .into_iter()
        .find_map(|e| e.get("message").and_then(Value::as_str))
        .map(str::to_owned);
    AuthError::Rejected {
        step,
        status: resp.status.as_u16(),
        codes,
        message,
    }
}

fn origin_of(url: &str) -> String {
    Url::parse(url)
        .map(|u| u.origin().ascii_serialization())
        .unwrap_or_default()
}

/// Pulls the JSON out of `<script type="application/json" class="boot_args">`.
fn extract_boot_args(html: &str) -> Option<Value> {
    let marker = html.find("class=\"boot_args\"")?;
    let start = marker + html[marker..].find('>')? + 1;
    let end = start + html[start..].find("</script>")?;
    serde_json::from_str(html[start..end].trim()).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_boot_args() {
        let html = r#"<html><script type="application/json" class="boot_args">
            {"direct":{"authInitialRoute":"auth/verify/trusteddevice","hasTrustedDevices":true,
             "twoSV":{"phoneNumberVerification":{"trustedPhoneNumbers":[{"id":1,"obfuscatedNumber":"(•••) •••-••12","pushMode":"sms"}],
             "securityCode":{"length":6}}}}}
            </script></html>"#;
        let opts = TwoFactorOptions::from_value(extract_boot_args(html).unwrap());
        assert_eq!(
            opts.initial_route.as_deref(),
            Some("auth/verify/trusteddevice")
        );
        assert_eq!(opts.has_trusted_devices, Some(true));
        assert_eq!(opts.code_length, Some(6));
        assert_eq!(opts.phone_numbers.len(), 1);
        assert_eq!(opts.phone_numbers[0].id, 1);
        assert!(!opts.security_keys);
    }

    #[test]
    fn reads_bridge_era_phone_numbers() {
        let raw = json!({"direct": {"authInitialRoute": "auth/bridge/step", "twoSV": {
            "bridgeInitiateData": {"phoneNumberVerification": {
                "trustedPhoneNumbers": [{"id": 3, "pushMode": "sms"}]}}}}});
        let opts = TwoFactorOptions::from_value(raw);
        assert_eq!(opts.initial_route.as_deref(), Some("auth/bridge/step"));
        assert_eq!(opts.phone_numbers[0].id, 3);
    }

    #[test]
    fn parses_account_login() {
        let raw = json!({
            "dsInfo": {"dsid": 1234, "hsaVersion": 2, "isWebAccessAllowed": true},
            "hsaChallengeRequired": false,
            "hsaTrustedBrowser": true,
            "iCDPEnabled": false,
            "webservices": {"ckdatabasews": {"url": "https://p61-ckdatabasews.icloud.com:443", "status": "active", "pcsRequired": true}}
        });
        let login = AccountLogin::from_value(raw, true);
        assert_eq!(login.dsid.as_deref(), Some("1234"));
        assert!(login.is_trusted());
        assert_eq!(login.web_access_allowed, Some(true));
        assert!(!login.adp_enabled);
        assert_eq!(
            login.ckdatabasews.unwrap().status.as_deref(),
            Some("active")
        );
        assert!(login.drivews.is_none() && login.docws.is_none());
        assert!(login.sharedstreams.is_none());
    }

    #[test]
    fn reads_the_shared_albums_service() {
        let raw = json!({"dsInfo": {"dsid": "42"}, "webservices": {
            "sharedstreams": {"url": "https://p01-sharedstreams.example.invalid:443", "status": "active"}
        }});
        let login = AccountLogin::from_value(raw, true);
        let ss = login.sharedstreams.unwrap();
        assert_eq!(ss.url, "https://p01-sharedstreams.example.invalid:443");
        assert_eq!(ss.status.as_deref(), Some("active"));
        assert_eq!(ss.pcs_required, None);
    }

    #[test]
    fn reads_the_drive_services() {
        let raw = json!({"webservices": {
            "drivews": {"url": "https://drivews.example.invalid:443", "status": "active", "pcsRequired": true},
            "docws": {"url": "https://docws.example.invalid:443", "status": "active", "pcsRequired": true},
            "ubiquity": {"url": "https://ubiquity.example.invalid:443", "status": "active"}
        }});
        let login = AccountLogin::from_value(raw, true);
        let drivews = login.drivews.unwrap();
        assert_eq!(drivews.url, "https://drivews.example.invalid:443");
        assert_eq!(drivews.pcs_required, Some(true));
        assert_eq!(login.docws.unwrap().status.as_deref(), Some("active"));
    }

    #[test]
    fn reads_service_errors_in_both_spellings() {
        let a = json!({"serviceErrors": [{"code": "-20209", "message": "locked"}]});
        let b = json!({"service_errors": [{"code": -21669}]});
        assert_eq!(service_error_codes(&a), vec!["-20209"]);
        assert_eq!(service_error_codes(&b), vec!["-21669"]);
        assert!(has_error(&a));
        assert!(!has_error(&json!({"authType": "hsa2"})));
    }

    fn answer(status: u16, body: &str) -> Response {
        Response {
            status: StatusCode::from_u16(status).unwrap(),
            headers: HeaderMap::new(),
            body: body.to_owned(),
        }
    }

    fn refused_401(body: &str) -> AuthError {
        sign_in_refused(&answer(401, body))
    }

    #[test]
    fn a_401_without_a_reason_is_a_wrong_password() {
        for body in ["", "{}", "not json", r#"{"serviceErrors": []}"#] {
            let e = refused_401(body);
            assert!(
                matches!(&e, AuthError::WrongPassword { codes } if codes.is_empty()),
                "{body:?}: {e:?}"
            );
        }
        let e = refused_401(
            r#"{"serviceErrors": [{"code": "-20101", "message": "made up", "suppressDismissal": false}]}"#,
        );
        assert!(matches!(e, AuthError::WrongPassword { .. }), "{e:?}");
        assert_eq!(e.apple_codes(), ["-20101"]);
    }

    #[test]
    fn a_401_that_says_locked_is_locked() {
        let e = refused_401(r#"{"serviceErrors": [{"code": "-20209", "message": "made up"}]}"#);
        assert!(matches!(e, AuthError::AccountLocked { .. }), "{e:?}");
        assert_eq!(e.apple_codes(), ["-20209"]);
        // Also among other codes, and as a number in the other spelling.
        let e = refused_401(r#"{"service_errors": [{"code": -20101}, {"code": -20209}]}"#);
        assert!(matches!(e, AuthError::AccountLocked { .. }), "{e:?}");
    }

    #[test]
    fn a_401_with_an_unknown_code_keeps_the_code_and_not_the_message() {
        let e = refused_401(
            r#"{"serviceErrors": [{"code": "-20999", "message": "a message naming someone@example.invalid"}]}"#,
        );
        match &e {
            AuthError::SignInRefused {
                step,
                status,
                codes,
            } => {
                assert_eq!((*step, *status), ("signin/complete", 401));
                assert_eq!(codes, &["-20999"]);
            }
            other => panic!("{other:?}"),
        }
        assert_eq!(e.apple_codes(), ["-20999"]);
        assert!(!e.to_string().contains("someone"), "{e}");
    }

    #[test]
    fn other_answers_are_classified_as_before() {
        let e = classify(
            "escrow/complete",
            &answer(403, r#"{"serviceErrors": [{"code": "-20209"}]}"#),
        );
        assert!(matches!(e, AuthError::AccountLocked { .. }), "{e:?}");
        let e = classify(
            "signin/complete",
            &answer(403, r#"{"serviceErrors": [{"code": "-20999"}]}"#),
        );
        assert!(
            matches!(e, AuthError::Rejected { status: 403, .. }),
            "{e:?}"
        );
        assert_eq!(e.apple_codes(), ["-20999"]);
        assert!(AuthError::NoSession.apple_codes().is_empty());
    }
}
