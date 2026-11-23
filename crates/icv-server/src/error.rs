//! Errors of the API: problem documents (RFC 9457) with stable codes and
//! message keys.
//!
//! Every error the API returns is `application/problem+json`:
//!
//! ```json
//! {"type": "about:blank", "status": 409, "code": "network.apply_failed",
//!  "title": "The new network settings could not be applied. ...",
//!  "message": "The new network settings could not be applied. ...", "args": {},
//!  "fields": {"httpPort": {"code": "network.port_in_use",
//!             "message": "Port {port} is already in use. ...", "args": {"port": 8443}}},
//!  "requestId": "..."}
//! ```
//!
//! `code` is stable and meant for programs. `message` is an English message
//! key with `{placeholders}` filled from `args` (see [`crate::messages`]);
//! the website translates it. `fields` names the inputs that were not
//! accepted, each with its own code and message. `detail`, when present,
//! is technical English for the "details" of an error. Every 429 has
//! `args.retryAfterSeconds` and `Retry-After`.

use std::collections::BTreeMap;

use axum::Json;
use axum::response::{IntoResponse, Response};
use http::{HeaderValue, StatusCode, header};
use serde::Serialize;
use serde_json::{Map, Value};
use utoipa::ToSchema;

use crate::messages::{self as m, Key, Message};

/// One input that was not accepted.
#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
pub struct FieldError {
    /// A stable code, for example `password.too_short`.
    pub code: String,
    /// An English message key.
    pub message: String,
    #[schema(value_type = Object)]
    pub args: Map<String, Value>,
}

/// A problem document.
#[derive(Debug, Clone, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Problem {
    /// Always `about:blank`.
    #[serde(rename = "type")]
    pub kind: String,
    /// The message key (as RFC 9457 wants a title).
    pub title: String,
    /// The HTTP status.
    pub status: u16,
    /// A stable, machine-readable code, for example `auth.invalid_credentials`.
    pub code: String,
    /// An English message key with `{placeholders}`.
    pub message: String,
    /// Values for the placeholders (and `retryAfterSeconds` with a 429).
    #[schema(value_type = Object)]
    pub args: Map<String, Value>,
    /// Technical English details, if any.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    /// For `validation.failed` and similar: request field → its error.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fields: Option<BTreeMap<String, FieldError>>,
    /// The request's id (also in the `X-Request-Id` header).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub request_id: Option<String>,
}

/// An error answered as a problem document.
#[derive(Debug, Clone)]
pub struct ApiError {
    pub status: StatusCode,
    pub code: &'static str,
    pub message: Message,
    pub detail: Option<String>,
    pub fields: BTreeMap<String, FieldError>,
}

pub type ApiResult<T> = Result<T, ApiError>;

/// The message of an error code.
pub fn key_of(code: &str) -> Key {
    match code {
        "auth.unauthenticated" => m::UNAUTHENTICATED,
        "auth.forbidden" => m::FORBIDDEN,
        "auth.invalid_credentials" => m::INVALID_CREDENTIALS,
        "auth.locked" => m::LOCKED,
        "auth.account_disabled" => m::ACCOUNT_DISABLED,
        "auth.totp_invalid" => m::TOTP_INVALID,
        "auth.recovery_code_invalid" => m::RECOVERY_CODE_INVALID,
        "auth.password_incorrect" => m::PASSWORD_INCORRECT,
        "auth.reauth_required" => m::REAUTH_REQUIRED,
        "auth.elevation_required" => m::ELEVATION_REQUIRED,
        "auth.password_change_required" => m::PASSWORD_CHANGE_REQUIRED,
        "auth.totp_enrollment_required" => m::TOTP_ENROLLMENT_REQUIRED,
        "auth.token_not_accepted" => m::TOKEN_NOT_ACCEPTED,
        "auth.token_invalid" => m::TOKEN_INVALID,
        "csrf.invalid" => m::CSRF_INVALID,
        "setup.code_invalid" => m::SETUP_CODE_INVALID,
        "setup.code_required" => m::SETUP_CODE_REQUIRED,
        "setup.already_complete" => m::SETUP_ALREADY_COMPLETE,
        "validation.failed" => m::VALIDATION_FAILED,
        "totp.not_enabled" => m::TOTP_NOT_ENABLED,
        "totp.already_enabled" => m::TOTP_ALREADY_ENABLED,
        "totp.setup_expired" => m::TOTP_SETUP_EXPIRED,
        "user.super_admin_protected" => m::SUPER_ADMIN_PROTECTED,
        "user.last_admin" => m::LAST_ADMIN,
        "user.cannot_change_self" => m::CANNOT_CHANGE_SELF,
        "tls.certificate_invalid" => m::CERTIFICATE_INVALID,
        "network.apply_failed" => m::NETWORK_APPLY_FAILED,
        "events.too_many_streams" => m::TOO_MANY_STREAMS,
        "request.method_not_allowed" => m::METHOD_NOT_ALLOWED,
        "request.invalid_json" => m::INVALID_JSON,
        "request.unsupported_media_type" => m::UNSUPPORTED_MEDIA_TYPE,
        "request.too_large" => m::TOO_LARGE,
        "not_found" => m::NOT_FOUND,
        "conflict" => m::CONFLICT,
        "rate_limited" => m::RATE_LIMITED,
        "server.unavailable" => m::UNAVAILABLE,
        "link.in_progress" => m::LINK_IN_PROGRESS,
        "link.too_many" => m::LINK_TOO_MANY,
        "link.expired" => m::LINK_EXPIRED,
        "link.wrong_step" => m::LINK_WRONG_STEP,
        "link.resend_too_soon" => m::LINK_RESEND_TOO_SOON,
        "link.resend_limit" => m::LINK_RESEND_LIMIT,
        "link.disabled" => m::LINK_DISABLED,
        "account.apple_id_taken" => m::APPLE_ID_TAKEN,
        "apple.password_incorrect" => m::APPLE_PASSWORD_INCORRECT,
        "apple.password_required" => m::APPLE_PASSWORD_REQUIRED,
        "apple.account_locked" => m::APPLE_ACCOUNT_LOCKED,
        "apple.throttled" => m::APPLE_THROTTLED,
        "apple.sign_in_limit" => m::APPLE_SIGN_IN_LIMIT,
        "apple.sign_in_busy" => m::APPLE_SIGN_IN_BUSY,
        "apple.password_limit" => m::APPLE_PASSWORD_LIMIT,
        "apple.security_key" => m::APPLE_SECURITY_KEY,
        "apple.sms_only" => m::APPLE_SMS_ONLY,
        "apple.code_limit" => m::APPLE_CODE_LIMIT,
        "apple.adp" => m::APPLE_ADP,
        "apple.web_access_off" => m::APPLE_WEB_ACCESS_OFF,
        "apple.repair_needed" => m::APPLE_REPAIR_NEEDED,
        "apple.other_realm" => m::APPLE_OTHER_REALM,
        "apple.unavailable" => m::APPLE_UNAVAILABLE,
        "apple.code_format" => m::APPLE_CODE_FORMAT,
        "apple.code_incorrect" => m::APPLE_CODE_INCORRECT_LAST,
        "apple.code_expired" => m::APPLE_CODE_EXPIRED,
        "apple.code_attempts" => m::APPLE_CODE_ATTEMPTS,
        "sync.already_running" => m::SYNC_ALREADY_RUNNING,
        "sync.not_running" => m::SYNC_NOT_RUNNING,
        "account.needs_reauth" => m::ACCOUNT_NEEDS_REAUTH,
        "account.disabled" => m::ACCOUNT_TURNED_OFF,
        "account.no_session" => m::ACCOUNT_NO_SESSION,
        "account.owner_is_not_viewer" => m::OWNER_IS_NOT_VIEWER,
        "account.mirror_confirmation_required" => m::MIRROR_CONFIRMATION,
        "account.remove_confirmation" => m::REMOVE_CONFIRMATION,
        "account.not_held" => m::NOT_HELD,
        "backup.path_invalid" => m::BACKUP_PATH_INVALID,
        "backup.no_roots" => m::BACKUP_NO_ROOTS,
        "backup.in_use" => m::BACKUP_IN_USE,
        "layout.invalid" => m::LAYOUT_INVALID,
        "filters.invalid" => m::FILTERS_INVALID,
        "channel.url_invalid" => m::CHANNEL_URL_INVALID,
        "channel.topic_invalid" => m::CHANNEL_TOPIC_INVALID,
        "channel.kind_unsupported" => m::CHANNEL_KIND_UNSUPPORTED,
        "channel.no_address" => m::CHANNEL_NO_ADDRESS,
        "channel.send_failed" => m::CHANNEL_SEND_FAILED,
        // Field codes.
        "username.invalid" => m::USERNAME_INVALID,
        "username.taken" => m::USERNAME_TAKEN,
        "display_name.required" => m::DISPLAY_NAME_REQUIRED,
        "password.too_short" => m::PASSWORD_TOO_SHORT,
        "password.too_long" => m::PASSWORD_TOO_LONG,
        "password.same_as_current" => m::PASSWORD_SAME,
        "language.invalid" => m::LANGUAGE_INVALID,
        "name.invalid" => m::INSTANCE_NAME_INVALID,
        "role.invalid" => m::ROLE_INVALID,
        "user.same" => m::SAME_USER,
        "value.invalid" => m::FIELD_INVALID,
        _ => m::SERVER_ERROR,
    }
}

impl ApiError {
    /// An error with the message of its code.
    pub fn new(status: StatusCode, code: &'static str) -> Self {
        Self {
            status,
            code,
            message: Message::new(key_of(code)),
            detail: None,
            fields: BTreeMap::new(),
        }
    }

    pub fn with_message(mut self, message: Message) -> Self {
        self.message = message;
        self
    }

    pub fn detail(mut self, detail: impl Into<String>) -> Self {
        self.detail = Some(detail.into());
        self
    }

    /// Sets a value of the message.
    pub fn arg(mut self, name: &str, value: impl Into<Value>) -> Self {
        self.message = self.message.arg(name, value);
        self
    }

    /// `args.minutes` (for the message), `args.retryAfterSeconds` and the
    /// `Retry-After` header.
    pub fn retry_after(self, seconds: u64) -> Self {
        let seconds = seconds.max(1);
        self.arg("minutes", seconds.div_ceil(60))
            .arg("retryAfterSeconds", seconds)
    }

    /// A field with the message of its code.
    pub fn field(self, field: &str, code: &str) -> Self {
        self.field_message(field, code, Message::new(key_of(code)))
    }

    /// A field with its own message.
    pub fn field_message(mut self, field: &str, code: &str, message: Message) -> Self {
        self.fields.insert(
            field.to_owned(),
            FieldError {
                code: code.to_owned(),
                message: message.message,
                args: message.args,
            },
        );
        self
    }

    pub fn unauthenticated() -> Self {
        Self::new(StatusCode::UNAUTHORIZED, "auth.unauthenticated")
    }

    pub fn forbidden() -> Self {
        Self::new(StatusCode::FORBIDDEN, "auth.forbidden")
    }

    pub fn not_found() -> Self {
        Self::new(StatusCode::NOT_FOUND, "not_found")
    }

    /// `422 validation.failed` with one field's code.
    pub fn validation(field: &str, code: &str) -> Self {
        Self::new(StatusCode::UNPROCESSABLE_ENTITY, "validation.failed").field(field, code)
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
        Self::new(StatusCode::INTERNAL_SERVER_ERROR, "server.error")
    }

    pub fn to_problem(&self) -> Problem {
        debug_assert!(
            self.message.missing().is_empty(),
            "{}: {:?} lacks {:?}",
            self.code,
            self.message.message,
            self.message.missing()
        );
        #[cfg(debug_assertions)]
        for (name, f) in &self.fields {
            let msg = Message {
                message: f.message.clone(),
                args: f.args.clone(),
            };
            debug_assert!(
                msg.missing().is_empty(),
                "field {name}: {:?} lacks {:?}",
                f.message,
                msg.missing()
            );
        }
        Problem {
            kind: "about:blank".into(),
            title: self.message.message.clone(),
            status: self.status.as_u16(),
            code: self.code.to_owned(),
            message: self.message.message.clone(),
            args: self.message.args.clone(),
            detail: self.detail.clone(),
            fields: (!self.fields.is_empty()).then(|| self.fields.clone()),
            request_id: None,
        }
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
        if let Some(s) = self
            .message
            .args
            .get("retryAfterSeconds")
            .and_then(Value::as_u64)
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
            E::HiddenLocked => Self::new(StatusCode::FORBIDDEN, "auth.elevation_required"),
            E::Forbidden(why) => Self::forbidden().detail(why),
            E::NotFound(what) => Self::not_found().detail(format!("{what} not found")),
            E::Conflict(why) => Self::conflict("conflict", why),
            E::Invalid(why) => {
                Self::new(StatusCode::UNPROCESSABLE_ENTITY, "validation.failed").detail(why)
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
