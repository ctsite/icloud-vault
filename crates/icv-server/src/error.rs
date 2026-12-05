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
    /// A stable code, for example `password.too_long`.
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
        "auth.impersonating" => m::IMPERSONATING,
        "auth.user_changed" => m::USER_CHANGED,
        "user.impersonate_self" => m::IMPERSONATE_SELF,
        "user.impersonate_disabled" => m::IMPERSONATE_DISABLED,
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
        "network.not_packaged" => m::NETWORK_NOT_PACKAGED,
        "network.ports_unsupported" => m::NETWORK_PORTS_UNSUPPORTED,
        "network.manager_unreachable" => m::NETWORK_MANAGER_UNREACHABLE,
        "network.manager_busy" => m::NETWORK_MANAGER_BUSY,
        "network.ports_unchanged" => m::NETWORK_PORTS_UNCHANGED,
        "network.port_unavailable" => m::NETWORK_PORT_UNAVAILABLE,
        "network.nas_port_in_use" => m::NAS_PORT_IN_USE,
        "network.nas_port_reserved" => m::NAS_PORT_RESERVED,
        "events.too_many_streams" => m::TOO_MANY_STREAMS,
        "request.method_not_allowed" => m::METHOD_NOT_ALLOWED,
        "request.invalid_json" => m::INVALID_JSON,
        "request.unsupported_media_type" => m::UNSUPPORTED_MEDIA_TYPE,
        "request.too_large" => m::TOO_LARGE,
        "not_found" => m::NOT_FOUND,
        "library.remove_forbidden" => m::LIBRARY_REMOVE_FORBIDDEN,
        "library.trash_forbidden" => m::LIBRARY_TRASH_FORBIDDEN,
        "files.remove_forbidden" => m::FILES_REMOVE_FORBIDDEN,
        "files.trash_forbidden" => m::FILES_TRASH_FORBIDDEN,
        "files.zip_large" => m::FILES_ZIP_LARGE,
        "files.no_preview" => m::FILES_NO_PREVIEW,
        "files.unavailable" => m::FILES_UNAVAILABLE,
        "files.icloud_busy" => m::FILES_ICLOUD_BUSY,
        "files.folder_fixed" => m::FILES_FOLDER_FIXED,
        "conflict" => m::CONFLICT,
        "rate_limited" => m::RATE_LIMITED,
        "server.unavailable" => m::UNAVAILABLE,
        "files.outside_allowed" => m::FILES_OUTSIDE_ALLOWED,
        "passkey.challenge_expired" => m::PASSKEY_CHALLENGE_EXPIRED,
        "passkey.not_registered" => m::PASSKEY_NOT_REGISTERED,
        "passkey.invalid" => m::PASSKEY_INVALID,
        "passkey.already_registered" => m::PASSKEY_ALREADY_REGISTERED,
        "passkey.none" => m::PASSKEY_NONE,
        "passkey.limit" => m::PASSKEY_LIMIT,
        "passkey.name_invalid" => m::PASSKEY_NAME_INVALID,
        "passkey.algorithm" => m::PASSKEY_ALGORITHM,
        "passkey.unavailable" => m::PASSKEY_UNAVAILABLE,
        "link.in_progress" => m::LINK_IN_PROGRESS,
        "link.too_many" => m::LINK_TOO_MANY,
        // One sentence per reason (see `apple_limits`); this is the first.
        "link.paused" => m::LINK_PAUSED_PASSWORDS,
        "link.wrong_step" => m::LINK_WRONG_STEP,
        "link.resend_limit" => m::LINK_RESEND_LIMIT,
        "link.not_allowed" => m::LINK_NOT_ALLOWED,
        "link.session_expired" => m::LINK_SESSION_EXPIRED,
        "link.session_not_verified" => m::LINK_SESSION_NOT_VERIFIED,
        "apple.already_linked" => m::APPLE_ALREADY_LINKED_ELSEWHERE,
        "apple.wrong_password" => m::APPLE_WRONG_PASSWORD,
        "apple.stored_password_wrong" => m::APPLE_STORED_PASSWORD_WRONG,
        "apple.password_required" => m::APPLE_PASSWORD_REQUIRED,
        "apple_id.required" => m::APPLE_ID_REQUIRED,
        "apple_id.invalid" => m::APPLE_ID_INVALID,
        "apple.account_locked" => m::APPLE_ACCOUNT_LOCKED,
        "apple.throttled" => m::APPLE_THROTTLED,
        "apple.security_key" => m::APPLE_SECURITY_KEY,
        "apple.sms_only" => m::APPLE_SMS_ONLY,
        "apple.adp" => m::APPLE_ADP,
        "apple.web_access_off" => m::APPLE_WEB_ACCESS_OFF,
        "apple.repair_needed" => m::APPLE_REPAIR_NEEDED,
        "apple.wrong_region" => m::APPLE_WRONG_REGION_GLOBAL,
        "apple.unavailable" => m::APPLE_UNAVAILABLE,
        "apple.refused" => m::APPLE_REFUSED,
        "apple.code_wrong" => m::APPLE_CODE_WRONG,
        "apple.too_many_codes" => m::APPLE_TOO_MANY_CODES,
        "apple.code_too_soon" => m::APPLE_CODE_TOO_SOON,
        "user.owns_accounts" => m::USER_OWNS_ACCOUNTS,
        "root.in_use" => m::ROOT_IN_USE,
        "root.last" => m::ROOT_LAST,
        "account.name_required" => m::ACCOUNT_NAME_REQUIRED,
        "owner.required" => m::OWNER_REQUIRED,
        "access.self_grant_forbidden" => m::SELF_GRANT_FORBIDDEN,
        "folder.outside_roots" => m::FOLDER_OUTSIDE_ROOTS,
        "folder.name_invalid" => m::FOLDER_NAME_INVALID,
        "folder.in_use" => m::FOLDER_IN_USE,
        "folder.not_empty" => m::FOLDER_NOT_EMPTY,
        "folder.unchanged" => m::FOLDER_UNCHANGED,
        "folder.field_replaced" => m::FOLDER_FIELD_REPLACED,
        "folder.nothing_to_retry" => m::FOLDER_NOTHING_TO_RETRY,
        "account.folder_moving" => m::ACCOUNT_FOLDER_MOVING,
        "template.invalid" => m::TEMPLATE_INVALID,
        "sync.already_running" => m::SYNC_ALREADY_RUNNING,
        "sync.not_running" => m::SYNC_NOT_RUNNING,
        "sync.too_soon" => m::SYNC_TOO_SOON,
        "account.needs_reauth" => m::ACCOUNT_NEEDS_REAUTH,
        "account.disabled" => m::ACCOUNT_TURNED_OFF,
        "account.no_session" => m::ACCOUNT_NO_SESSION,
        "account.owner_is_not_viewer" => m::OWNER_IS_NOT_VIEWER,
        "account.mirror_unconfirmed" => m::MIRROR_UNCONFIRMED,
        "account.remove_confirmation" => m::REMOVE_CONFIRMATION,
        "account.nothing_held" => m::NOTHING_HELD,
        "account.freeing_space" => m::ACCOUNT_FREEING_SPACE,
        "free_space.not_owner" => m::FREE_SPACE_NOT_OWNER,
        "free_space.mirror_mode" => m::FREE_SPACE_MIRROR,
        "free_space.account_disabled" => m::ACCOUNT_TURNED_OFF,
        "free_space.needs_reauth" => m::ACCOUNT_NEEDS_REAUTH,
        "free_space.range_invalid" => m::FREE_SPACE_RANGE_INVALID,
        "free_space.count_mismatch" => m::FREE_SPACE_COUNT_MISMATCH,
        "free_space.empty" => m::FREE_SPACE_EMPTY,
        "free_space.too_many" => m::FREE_SPACE_TOO_MANY,
        "free_space.run_active" => m::FREE_SPACE_RUN_ACTIVE,
        "free_space.retry_nothing" => m::FREE_SPACE_RETRY_NOTHING,
        "free_space.started" => m::FREE_SPACE_STARTED,
        "free_space.counting_down" => m::FREE_SPACE_COUNTING_DOWN,
        "free_space.not_running" => m::FREE_SPACE_NOT_RUNNING,
        "backup.path_invalid" => m::BACKUP_PATH_INVALID,
        "backup.no_roots" => m::BACKUP_NO_ROOTS,
        "backup.in_use" => m::BACKUP_IN_USE,
        "schedule.interval_invalid" => m::SCHEDULE_INTERVAL_INVALID,
        "schedule.window_invalid" => m::SCHEDULE_WINDOW_INVALID,
        "schedule.cron_invalid" => m::SCHEDULE_CRON_INVALID,
        "policy.days_invalid" => m::POLICY_DAYS_INVALID,
        "filters.date_invalid" => m::FILTERS_DATE_INVALID,
        "filters.range_invalid" => m::FILTERS_RANGE_INVALID,
        "filters.recent_invalid" => m::FILTERS_RECENT_INVALID,
        "filters.media_invalid" => m::FILTERS_MEDIA_INVALID,
        "channel.name_required" => m::CHANNEL_NAME_REQUIRED,
        "channel.required" => m::CHANNEL_REQUIRED,
        "channel.test_failed" => m::CHANNEL_TEST_FAILED,
        "channel.url_invalid" => m::CHANNEL_URL_INVALID,
        "channel.topic_invalid" => m::CHANNEL_TOPIC_INVALID,
        "channel.kind_unsupported" => m::CHANNEL_KIND_UNSUPPORTED,
        "channel.no_address" => m::CHANNEL_NO_ADDRESS,
        "channel.send_failed" => m::CHANNEL_SEND_FAILED,
        "channel.email_invalid" => m::CHANNEL_EMAIL_INVALID,
        "network.port_invalid" => m::PORT_INVALID,
        "channel.chat_invalid" => m::CHANNEL_CHAT_INVALID,
        "integration.account_not_visible" => m::INTEGRATION_ACCOUNT_NOT_VISIBLE,
        "token.scope_missing" => m::TOKEN_SCOPE_MISSING,
        "annotation.namespace_forbidden" => m::ANNOTATION_NAMESPACE_FORBIDDEN,
        "annotation.token_required" => m::ANNOTATION_TOKEN_REQUIRED,
        "update.version_unavailable" => m::UPDATE_VERSION_UNAVAILABLE,
        "upgrade.manual_only" => m::UPGRADE_MANUAL_ONLY,
        "upgrade.in_progress" => m::UPGRADE_IN_PROGRESS,
        "upgrade.folders_moving" => m::UPGRADE_FOLDERS_MOVING,
        "upgrade.runner_unreachable" => m::UPGRADE_RUNNER_UNREACHABLE,
        "upgrade.no_image" => m::UPGRADE_NO_IMAGE,
        "upgrade.package_too_old" => m::UPGRADE_PACKAGE_TOO_OLD,
        // Field codes.
        "username.invalid" => m::USERNAME_INVALID,
        "username.taken" => m::USERNAME_TAKEN,
        "display_name.required" => m::DISPLAY_NAME_REQUIRED,
        "password.required" => m::PASSWORD_REQUIRED,
        "password.too_long" => m::PASSWORD_TOO_LONG,
        "password.same_as_current" => m::PASSWORD_SAME,
        "language.invalid" => m::LANGUAGE_INVALID,
        "name.invalid" => m::INSTANCE_NAME_INVALID,
        "role.invalid" => m::ROLE_INVALID,
        "user.same" => m::SAME_USER,
        "value.invalid" => m::FIELD_INVALID,
        "name.required" => m::CHANNEL_NAME_REQUIRED,
        "token.scopes_required" => m::TOKEN_SCOPES_REQUIRED,
        "integration.accounts_required" => m::INTEGRATION_ACCOUNTS_REQUIRED,
        "token.namespace_required" => m::TOKEN_NAMESPACE_REQUIRED,
        "token.namespace_invalid" => m::TOKEN_NAMESPACE_INVALID,
        "token.expiry_past" => m::TOKEN_EXPIRY_PAST,
        "webhook.url_invalid" => m::WEBHOOK_URL_INVALID,
        "webhook.events_required" => m::WEBHOOK_EVENTS_REQUIRED,
        "annotation.not_object" => m::ANNOTATION_NOT_OBJECT,
        "annotation.too_large" => m::ANNOTATION_TOO_LARGE,
        "annotation.shape_invalid" => m::ANNOTATION_SHAPE_INVALID,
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
    /// The message is worded for the time (one minute, hours or days; see
    /// [`m::waiting`]).
    pub fn retry_after(self, seconds: u64) -> Self {
        let seconds = seconds.max(1);
        let mut e = self
            .arg("minutes", seconds.div_ceil(60))
            .arg("retryAfterSeconds", seconds);
        if let Some((key, extra)) = m::waiting(&e.message.message, seconds) {
            e.message.message = key.text().to_owned();
            if let Some((name, value)) = extra {
                e = e.arg(name, value);
            }
        }
        e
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
            // The hidden photos: the website asks for the password again.
            E::HiddenLocked => Self::new(StatusCode::FORBIDDEN, "auth.reauth_required"),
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
