//! Errors of the API: problem documents (RFC 9457) with stable codes.
//!
//! Every error the API returns is `application/problem+json`:
//!
//! ```json
//! {"status": 403, "code": "csrf_failed", "title": "The request lacks a valid CSRF token",
//!  "detail": "...", "request_id": "..."}
//! ```
//!
//! `code` is stable and meant for programs (the website translates it);
//! `title` and `detail` are English text for people and logs. `fields` names
//! the inputs that were not accepted. `retry_after` (seconds) comes with
//! `rate_limited` and `account_locked`, which also set `Retry-After`.

use axum::Json;
use axum::response::{IntoResponse, Response};
use http::{HeaderValue, StatusCode, header};
use serde::Serialize;
use utoipa::ToSchema;

/// A problem document.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct Problem {
    /// The HTTP status.
    pub status: u16,
    /// A stable, machine-readable code, for example `invalid_credentials`.
    pub code: String,
    /// A short English summary of the code.
    pub title: String,
    /// English details for this occurrence, if any.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    /// The request's id (also in the `X-Request-Id` header).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub request_id: Option<String>,
    /// Seconds to wait before trying again.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub retry_after: Option<u64>,
    /// Inputs that were not accepted.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub fields: Vec<FieldProblem>,
}

/// One input that was not accepted.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct FieldProblem {
    /// The input's name in the request body or query.
    pub field: String,
    /// A stable code, for example `too_short`.
    pub code: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
}

/// An error answered as a problem document.
#[derive(Debug, Clone)]
pub struct ApiError {
    pub status: StatusCode,
    pub code: &'static str,
    pub detail: Option<String>,
    pub retry_after: Option<u64>,
    pub fields: Vec<FieldProblem>,
}

pub type ApiResult<T> = Result<T, ApiError>;

impl ApiError {
    pub fn new(status: StatusCode, code: &'static str) -> Self {
        Self {
            status,
            code,
            detail: None,
            retry_after: None,
            fields: Vec::new(),
        }
    }

    pub fn detail(mut self, detail: impl Into<String>) -> Self {
        self.detail = Some(detail.into());
        self
    }

    pub fn retry_after(mut self, seconds: u64) -> Self {
        self.retry_after = Some(seconds.max(1));
        self
    }

    pub fn field(mut self, field: &str, code: &str, message: Option<String>) -> Self {
        self.fields.push(FieldProblem {
            field: field.to_owned(),
            code: code.to_owned(),
            message,
        });
        self
    }

    pub fn unauthenticated() -> Self {
        Self::new(StatusCode::UNAUTHORIZED, "unauthenticated")
    }

    pub fn forbidden() -> Self {
        Self::new(StatusCode::FORBIDDEN, "forbidden")
    }

    pub fn not_found() -> Self {
        Self::new(StatusCode::NOT_FOUND, "not_found")
    }

    pub fn invalid(field: &str, code: &str, message: impl Into<String>) -> Self {
        let message = message.into();
        Self::new(StatusCode::UNPROCESSABLE_ENTITY, "invalid_input")
            .detail(message.clone())
            .field(field, code, Some(message))
    }

    pub fn conflict(code: &'static str, detail: impl Into<String>) -> Self {
        Self::new(StatusCode::CONFLICT, code).detail(detail)
    }

    pub fn rate_limited(seconds: u64) -> Self {
        Self::new(StatusCode::TOO_MANY_REQUESTS, "rate_limited").retry_after(seconds)
    }

    /// Something went wrong inside. The cause is logged, not returned.
    pub fn internal(cause: impl std::fmt::Display) -> Self {
        tracing::error!(error = %cause, "internal error");
        Self::new(StatusCode::INTERNAL_SERVER_ERROR, "internal")
    }

    pub fn to_problem(&self) -> Problem {
        Problem {
            status: self.status.as_u16(),
            code: self.code.to_owned(),
            title: title(self.code).to_owned(),
            detail: self.detail.clone(),
            request_id: None,
            retry_after: self.retry_after,
            fields: self.fields.clone(),
        }
    }
}

/// The English title of a code.
pub fn title(code: &str) -> &'static str {
    match code {
        "unauthenticated" => "Sign in first",
        "forbidden" => "Not allowed",
        "not_found" => "Not found",
        "method_not_allowed" => "Method not allowed",
        "invalid_input" => "Some input was not accepted",
        "invalid_json" => "The request body is not valid JSON for this operation",
        "unsupported_media_type" => "The request body must be JSON",
        "payload_too_large" => "The request body is too large",
        "conflict" => "The request conflicts with the current state",
        "csrf_failed" => "The request lacks a valid CSRF token or comes from another site",
        "rate_limited" => "Too many attempts; wait before trying again",
        "account_locked" => "Too many failed sign-ins; the user is locked for a while",
        "invalid_credentials" => "The username or password is wrong",
        "account_disabled" => "The user is disabled",
        "mfa_required" => "The second factor is still due",
        "invalid_code" => "The code is wrong or was used already",
        "totp_not_enabled" => "The second factor is not set up",
        "totp_already_enabled" => "The second factor is already set up",
        "totp_enrollment_required" => "Set up the second factor first",
        "password_change_required" => "Change the password first",
        "wrong_password" => "The password is wrong",
        "weak_password" => "The password is too weak",
        "token_not_accepted" => "API tokens cannot be used for this operation",
        "invalid_token" => "The API token is not valid",
        "setup_required" => "First-run setup has not been done",
        "setup_done" => "First-run setup is already done",
        "invalid_setup_code" => "The setup code is wrong",
        "super_admin_protected" => "Only the super administrator may do this to their own user",
        "last_admin" => "The last administrator must stay",
        "cannot_change_self" => "Administrators cannot do this to their own user",
        "username_taken" => "The username is already taken",
        "hidden_locked" => "Confirm the password to open the hidden area",
        "too_many_streams" => "Too many open event streams",
        "certificate_invalid" => "The certificate or private key cannot be used",
        "network_apply_failed" => "The network settings could not be applied",
        "setting_overridden" => "The setting is fixed by an environment variable",
        "unavailable" => "The service is not available",
        "internal" => "Internal error",
        _ => "Error",
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let problem = self.to_problem();
        let mut res = (self.status, Json(problem)).into_response();
        res.headers_mut().insert(
            header::CONTENT_TYPE,
            HeaderValue::from_static("application/problem+json"),
        );
        if let Some(s) = self.retry_after
            && let Ok(v) = HeaderValue::from_str(&s.to_string())
        {
            res.headers_mut().insert(header::RETRY_AFTER, v);
        }
        res
    }
}

impl From<icv_catalog::Error> for ApiError {
    fn from(e: icv_catalog::Error) -> Self {
        use icv_catalog::Error as E;
        match e {
            E::Unauthenticated => Self::unauthenticated(),
            E::HiddenLocked => Self::new(StatusCode::FORBIDDEN, "hidden_locked"),
            E::Forbidden(why) => Self::forbidden().detail(why),
            E::NotFound(what) => Self::not_found().detail(format!("{what} not found")),
            E::Conflict(why) => Self::conflict("conflict", why),
            E::Invalid(why) => {
                Self::new(StatusCode::UNPROCESSABLE_ENTITY, "invalid_input").detail(why)
            }
            other => Self::internal(other),
        }
    }
}

impl From<tokio::task::JoinError> for ApiError {
    fn from(e: tokio::task::JoinError) -> Self {
        Self::internal(e)
    }
}
