//! Who may call what: every route of the API against nobody, a plain
//! user, an administrator without grants, the super administrator, an API
//! token, a session still waiting for its second factor, and users who
//! must change their password or set up a second factor first. The table
//! must name every route of the OpenAPI description, so a new route cannot
//! be added without saying who may call it.
//!
//! The super administrator signed in as someone else gets that person's
//! answers, but for the routes marked unavailable meanwhile
//! (`auth.impersonating`).
//!
//! Also: what principals see of each other (accounts, notifications,
//! sessions, badges).

mod common;

use std::collections::BTreeSet;

use common::*;
use icv_catalog::{AccessRole, AccountId, AccountStatus, Actor, NewApiToken, TokenScope, UserId};
use reqwest::Method;
use serde_json::{Value, json};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Who {
    /// Anyone, signed in or not.
    Public,
    /// The browser waiting for its second factor (and only it).
    Pending,
    /// Any signed-in user.
    User,
    /// Administrators (and the super administrator).
    Admin,
    /// The super administrator.
    SuperAdmin,
    /// Signed-in users and API tokens.
    UserOrToken,
    /// API tokens only.
    Token,
}

struct Route {
    method: Method,
    path: &'static str,
    who: Who,
    /// Also for users who must change their password or set up a second
    /// factor first (their way out).
    restricted_ok: bool,
    /// A request body that changes nothing important when allowed.
    body: Option<Value>,
}

fn route(method: Method, path: &'static str, who: Who, body: Option<Value>) -> Route {
    Route {
        method,
        path,
        who,
        restricted_ok: false,
        body,
    }
}

fn way_out(mut r: Route) -> Route {
    r.restricted_ok = true;
    r
}

/// A passkey answer that names no stored passkey.
fn assertion() -> Value {
    json!({"id": "AAAA", "type": "public-key", "response": {
        "clientDataJSON": "e30", "authenticatorData": "AAAA", "signature": "AAAA"}})
}

fn table() -> Vec<Route> {
    use Who::*;
    let pw = || Some(json!({"password": "not the password"}));
    vec![
        route(Method::GET, "/api/v1/session", Public, None),
        route(
            Method::POST,
            "/api/v1/session",
            Public,
            Some(json!({"username": "nobody", "password": "x"})),
        ),
        route(Method::DELETE, "/api/v1/session", Public, None),
        route(
            Method::POST,
            "/api/v1/session/totp",
            Pending,
            Some(json!({"code": "000000"})),
        ),
        way_out(route(Method::POST, "/api/v1/session/elevate", User, pw())),
        way_out(route(
            Method::DELETE,
            "/api/v1/session/impersonation",
            User,
            None,
        )),
        // Passkeys. The test server is reached at 127.0.0.1, where they
        // are unavailable (409): allowed, harmless.
        route(
            Method::POST,
            "/api/v1/session/passkey/options",
            Public,
            None,
        ),
        route(
            Method::POST,
            "/api/v1/session/passkey",
            Public,
            Some(json!({"credential": assertion()})),
        ),
        way_out(route(
            Method::POST,
            "/api/v1/session/elevate/options",
            User,
            None,
        )),
        route(Method::GET, "/api/v1/me/passkeys", User, None),
        route(
            Method::POST,
            "/api/v1/me/passkeys",
            User,
            Some(
                json!({"name": "x", "credential": {"id": "AAAA", "type": "public-key",
                "response": {"clientDataJSON": "e30", "attestationObject": "oA"}}}),
            ),
        ),
        route(Method::POST, "/api/v1/me/passkeys/options", User, pw()),
        route(
            Method::PATCH,
            "/api/v1/me/passkeys/{id}",
            User,
            Some(json!({"name": "x"})),
        ),
        route(Method::DELETE, "/api/v1/me/passkeys/{id}", User, None),
        route(Method::GET, "/api/v1/users/{id}/passkeys", Admin, None),
        route(Method::DELETE, "/api/v1/users/{id}/passkeys", Admin, None),
        route(Method::GET, "/api/v1/settings/passkeys", Admin, None),
        route(Method::GET, "/api/v1/settings/network/files", Admin, None),
        route(Method::GET, "/api/v1/setup", Public, None),
        route(
            Method::POST,
            "/api/v1/setup/code",
            Public,
            Some(json!({"code": "x"})),
        ),
        route(
            Method::POST,
            "/api/v1/setup/admin",
            Public,
            Some(json!({"username": "x", "displayName": "x", "password": "x"})),
        ),
        way_out(route(Method::GET, "/api/v1/me", User, None)),
        route(
            Method::PATCH,
            "/api/v1/me",
            User,
            Some(json!({"displayName": "Same"})),
        ),
        way_out(route(
            Method::PATCH,
            "/api/v1/me/preferences",
            User,
            Some(json!({})),
        )),
        way_out(route(
            Method::POST,
            "/api/v1/me/password",
            User,
            Some(json!({"currentPassword": "not it", "newPassword": "x"})),
        )),
        route(Method::GET, "/api/v1/me/sessions", User, None),
        route(Method::DELETE, "/api/v1/me/sessions", User, None),
        route(Method::DELETE, "/api/v1/me/sessions/{id}", User, None),
        way_out(route(Method::POST, "/api/v1/me/totp/setup", User, pw())),
        way_out(route(
            Method::POST,
            "/api/v1/me/totp/enable",
            User,
            Some(json!({"code": "000000"})),
        )),
        route(Method::POST, "/api/v1/me/totp/disable", User, pw()),
        route(Method::POST, "/api/v1/me/totp/recovery-codes", User, pw()),
        route(Method::GET, "/api/v1/users", Admin, None),
        route(
            Method::POST,
            "/api/v1/users",
            Admin,
            Some(json!({"username": "", "displayName": "x", "role": "user"})),
        ),
        route(Method::GET, "/api/v1/users/{id}", Admin, None),
        route(Method::PATCH, "/api/v1/users/{id}", Admin, Some(json!({}))),
        route(Method::DELETE, "/api/v1/users/{id}", Admin, None),
        route(
            Method::POST,
            "/api/v1/users/{id}/password",
            Admin,
            Some(json!({"password": "short"})),
        ),
        route(Method::DELETE, "/api/v1/users/{id}/totp", Admin, None),
        route(Method::DELETE, "/api/v1/users/{id}/sessions", Admin, None),
        route(
            Method::POST,
            "/api/v1/users/{id}/impersonate",
            SuperAdmin,
            None,
        ),
        way_out(route(Method::GET, "/api/v1/super-admin", User, None)),
        route(
            Method::POST,
            "/api/v1/super-admin/transfer",
            SuperAdmin,
            Some(json!({"userId": "999999", "password": "not the password"})),
        ),
        route(Method::GET, "/api/v1/settings", Admin, None),
        route(Method::PATCH, "/api/v1/settings", Admin, Some(json!({}))),
        route(Method::GET, "/api/v1/instance", Public, None),
        route(Method::GET, "/api/v1/settings/network", Admin, None),
        route(
            Method::PUT,
            "/api/v1/settings/network",
            Admin,
            Some(json!({"httpPort": 0, "redirectHttpToHttps": true})),
        ),
        route(
            Method::POST,
            "/api/v1/settings/network/validate",
            Admin,
            Some(json!({"certificatePath": "/nonexistent", "privateKeyPath": "/nonexistent"})),
        ),
        route(Method::GET, "/api/v1/settings/network/package", Admin, None),
        route(
            Method::POST,
            "/api/v1/settings/network/ports/check",
            Admin,
            Some(json!({"httpPort": 8484, "httpsPort": 8485})),
        ),
        route(
            Method::POST,
            "/api/v1/settings/network/ports",
            Admin,
            Some(json!({"httpPort": 8484, "httpsPort": 8485})),
        ),
        route(
            Method::GET,
            "/api/v1/settings/network/ports/{id}",
            Admin,
            None,
        ),
        route(Method::GET, "/api/v1/audit", Admin, None),
        route(Method::GET, "/api/v1/notifications", User, None),
        route(Method::POST, "/api/v1/notifications/{id}/read", User, None),
        route(Method::POST, "/api/v1/notifications/read-all", User, None),
        route(Method::GET, "/api/v1/attention", User, None),
        route(Method::GET, "/api/v1/events", User, None),
        route(Method::GET, "/api/v1/health", Public, None),
        route(Method::GET, "/api/v1/openapi.json", Public, None),
        route(Method::GET, "/api/v1/whoami", UserOrToken, None),
        route(
            Method::POST,
            "/api/v1/password/strength",
            Public,
            Some(json!({"password": "x"})),
        ),
        // iCloud accounts. Ids that do not exist keep the allowed calls
        // harmless (404); the link body fails validation before anything
        // could reach Apple.
        route(Method::GET, "/api/v1/accounts", User, None),
        route(Method::GET, "/api/v1/accounts/{id}", User, None),
        route(
            Method::PATCH,
            "/api/v1/accounts/{id}",
            User,
            Some(json!({})),
        ),
        route(
            Method::DELETE,
            "/api/v1/accounts/{id}",
            Admin,
            Some(json!({"files": "keep", "confirmName": "x"})),
        ),
        route(Method::GET, "/api/v1/accounts/{id}/removal", Admin, None),
        route(
            Method::PUT,
            "/api/v1/accounts/{id}/viewers/{userId}",
            User,
            None,
        ),
        route(
            Method::DELETE,
            "/api/v1/accounts/{id}/viewers/{userId}",
            User,
            None,
        ),
        route(Method::POST, "/api/v1/accounts/{id}/sync", User, None),
        route(Method::POST, "/api/v1/accounts/{id}/sync/pause", User, None),
        route(
            Method::POST,
            "/api/v1/accounts/{id}/sync/resume",
            User,
            None,
        ),
        route(
            Method::POST,
            "/api/v1/accounts/{id}/sync/cancel",
            User,
            None,
        ),
        route(Method::GET, "/api/v1/accounts/{id}/runs", User, None),
        route(
            Method::GET,
            "/api/v1/accounts/{id}/runs/{runId}",
            User,
            None,
        ),
        route(Method::GET, "/api/v1/accounts/{id}/failures", User, None),
        route(
            Method::POST,
            "/api/v1/accounts/{id}/failures/retry",
            User,
            None,
        ),
        route(
            Method::POST,
            "/api/v1/accounts/{id}/held/confirm",
            User,
            None,
        ),
        route(Method::POST, "/api/v1/accounts/{id}/held/keep", User, None),
        route(Method::GET, "/api/v1/accounts/{id}/held/items", User, None),
        route(
            Method::GET,
            "/api/v1/accounts/{id}/backup-health/unrecoverable",
            User,
            None,
        ),
        route(
            Method::POST,
            "/api/v1/accounts/{id}/backup-health/recheck",
            User,
            None,
        ),
        route(Method::POST, "/api/v1/accounts/{id}/sign-in", User, None),
        route(
            Method::GET,
            "/api/v1/accounts/{id}/viewer-candidates",
            User,
            None,
        ),
        route(Method::GET, "/api/v1/sync/schedule", Admin, None),
        route(Method::GET, "/api/v1/link", User, None),
        route(Method::GET, "/api/v1/storage", Admin, None),
        route(Method::GET, "/api/v1/activity", Admin, None),
        route(
            Method::POST,
            "/api/v1/apple/sessions",
            User,
            Some(json!({"appleId": "", "password": "x"})),
        ),
        route(Method::GET, "/api/v1/apple/sessions/{id}", User, None),
        route(Method::DELETE, "/api/v1/apple/sessions/{id}", User, None),
        route(
            Method::POST,
            "/api/v1/apple/sessions/{id}/verify",
            User,
            Some(json!({"code": "000000"})),
        ),
        route(Method::POST, "/api/v1/apple/sessions/{id}/code", User, None),
        route(
            Method::POST,
            "/api/v1/accounts",
            User,
            Some(json!({"session": "x", "name": "x", "ownerId": "1", "accountFolder": "/x"})),
        ),
        route(
            Method::POST,
            "/api/v1/accounts/layout-preview",
            User,
            Some(json!({"template": "{yyyy}/{filename}"})),
        ),
        route(Method::GET, "/api/v1/vault/summary", User, None),
        route(Method::GET, "/api/v1/backup-folders", User, None),
        route(Method::GET, "/api/v1/settings/roots", Admin, None),
        route(
            Method::POST,
            "/api/v1/settings/roots",
            Admin,
            Some(json!({"path": "relative"})),
        ),
        route(Method::DELETE, "/api/v1/settings/roots", Admin, None),
        route(Method::GET, "/api/v1/settings/security", Admin, None),
        route(
            Method::PUT,
            "/api/v1/accounts/{id}/owner",
            Admin,
            Some(json!({"userId": "999"})),
        ),
        route(
            Method::GET,
            "/api/v1/accounts/{id}/owner/preview",
            Admin,
            None,
        ),
        // The account folder (the owner or administrators; the account is
        // found first).
        route(
            Method::PUT,
            "/api/v1/accounts/{id}/folder",
            User,
            Some(json!({"folder": "/x"})),
        ),
        route(
            Method::POST,
            "/api/v1/accounts/{id}/folder/retry",
            User,
            None,
        ),
        route(
            Method::POST,
            "/api/v1/accounts/{id}/folder/dismiss",
            User,
            None,
        ),
        route(Method::GET, "/api/v1/link/folder", User, None),
        // External notification channels.
        route(
            Method::GET,
            "/api/v1/settings/notification-channels",
            Admin,
            None,
        ),
        route(
            Method::POST,
            "/api/v1/settings/notification-channels",
            Admin,
            Some(json!({"name": "x", "settings": {"kind": "carrier-pigeon"}})),
        ),
        route(
            Method::PATCH,
            "/api/v1/settings/notification-channels/{id}",
            Admin,
            Some(json!({})),
        ),
        route(
            Method::DELETE,
            "/api/v1/settings/notification-channels/{id}",
            Admin,
            None,
        ),
        route(
            Method::GET,
            "/api/v1/settings/notification-channels/{id}/deliveries",
            Admin,
            None,
        ),
        route(
            Method::POST,
            "/api/v1/settings/notification-channels/{id}/test",
            Admin,
            None,
        ),
        route(Method::GET, "/api/v1/me/notification-channels", User, None),
        route(
            Method::PATCH,
            "/api/v1/me/notification-channels/{id}",
            User,
            Some(json!({})),
        ),
        route(
            Method::POST,
            "/api/v1/me/notification-channels/{id}/test",
            User,
            None,
        ),
        route(Method::GET, "/api/v1/updates", Admin, None),
        route(Method::POST, "/api/v1/updates/check", Admin, None),
        route(
            Method::POST,
            "/api/v1/updates/skip",
            Admin,
            Some(json!({"version": "0.0.0-none"})),
        ),
        route(Method::DELETE, "/api/v1/updates/skip", Admin, None),
        route(Method::POST, "/api/v1/updates/remind-later", Admin, None),
        route(
            Method::POST,
            "/api/v1/upgrade",
            Admin,
            Some(json!({"version": "0.0.0-none"})),
        ),
        route(Method::GET, "/api/v1/upgrade", Admin, None),
        route(Method::GET, "/api/v1/upgrade/log", Admin, None),
        // The album site. Ids that do not exist keep the allowed calls
        // harmless (404).
        route(Method::GET, "/api/v1/library/assets", UserOrToken, None),
        route(Method::GET, "/api/v1/library/buckets", UserOrToken, None),
        route(Method::GET, "/api/v1/library/counts", UserOrToken, None),
        route(Method::GET, "/api/v1/library/facets", UserOrToken, None),
        route(
            Method::POST,
            "/api/v1/library/remove",
            User,
            Some(json!({"ids": ["999999"]})),
        ),
        route(
            Method::POST,
            "/api/v1/library/restore",
            User,
            Some(json!({"ids": ["999999"]})),
        ),
        route(
            Method::POST,
            "/api/v1/library/purge",
            User,
            Some(json!({"ids": ["999999"]})),
        ),
        route(
            Method::POST,
            "/api/v1/library/empty-trash",
            User,
            Some(json!({"accounts": ["999999"]})),
        ),
        // Freeing iCloud space: the owner's, with the web session only.
        route(Method::GET, "/api/v1/free-space/limits", User, None),
        route(
            Method::GET,
            "/api/v1/accounts/{id}/free-space/candidates",
            User,
            None,
        ),
        route(
            Method::POST,
            "/api/v1/accounts/{id}/free-space/dry-run",
            User,
            Some(json!({"selection": {"criteria": {}}})),
        ),
        route(
            Method::POST,
            "/api/v1/accounts/{id}/free-space/runs",
            User,
            Some(
                json!({"selection": {"criteria": {}}, "count": 1, "password": "not the password"}),
            ),
        ),
        route(Method::GET, "/api/v1/free-space/runs", User, None),
        route(Method::GET, "/api/v1/free-space/runs/{runId}", User, None),
        route(
            Method::POST,
            "/api/v1/free-space/runs/{runId}/cancel",
            User,
            None,
        ),
        route(
            Method::POST,
            "/api/v1/free-space/runs/{runId}/stop",
            User,
            None,
        ),
        route(
            Method::POST,
            "/api/v1/free-space/runs/{runId}/dismiss",
            User,
            None,
        ),
        route(Method::GET, "/api/v1/assets/{id}", UserOrToken, None),
        route(
            Method::GET,
            "/api/v1/assets/{id}/thumb/{v}",
            UserOrToken,
            None,
        ),
        route(
            Method::GET,
            "/api/v1/assets/{id}/preview",
            UserOrToken,
            None,
        ),
        route(Method::GET, "/api/v1/assets/{id}/video", UserOrToken, None),
        route(
            Method::GET,
            "/api/v1/assets/{id}/live-video",
            UserOrToken,
            None,
        ),
        route(Method::GET, "/api/v1/assets/{id}/poster", UserOrToken, None),
        route(Method::GET, "/api/v1/assets/{id}/web", UserOrToken, None),
        route(
            Method::GET,
            "/api/v1/assets/{id}/files/{fileId}",
            UserOrToken,
            None,
        ),
        route(
            Method::GET,
            "/api/v1/assets/{id}/original",
            UserOrToken,
            None,
        ),
        route(
            Method::GET,
            "/api/v1/assets/{id}/archive",
            UserOrToken,
            None,
        ),
        route(
            Method::POST,
            "/api/v1/library/downloads/estimate",
            UserOrToken,
            Some(json!({"ids": ["999999"]})),
        ),
        route(
            Method::POST,
            "/api/v1/library/downloads",
            UserOrToken,
            Some(json!({"ids": ["999999"]})),
        ),
        route(Method::GET, "/api/v1/downloads/{token}", UserOrToken, None),
        route(Method::GET, "/api/v1/albums", UserOrToken, None),
        route(Method::GET, "/api/v1/albums/{id}", UserOrToken, None),
        // Shared albums: tokens get an empty list and 404s.
        route(Method::GET, "/api/v1/shared-albums", UserOrToken, None),
        route(Method::GET, "/api/v1/shared-albums/{id}", UserOrToken, None),
        route(
            Method::POST,
            "/api/v1/shared-albums/{id}/remove",
            User,
            None,
        ),
        route(
            Method::POST,
            "/api/v1/shared-albums/{id}/held/confirm",
            User,
            None,
        ),
        route(
            Method::POST,
            "/api/v1/shared-albums/{id}/held/keep",
            User,
            None,
        ),
        route(Method::GET, "/api/v1/search/suggestions", UserOrToken, None),
        route(Method::GET, "/api/v1/search/options", UserOrToken, None),
        route(Method::GET, "/api/v1/people", UserOrToken, None),
        route(Method::GET, "/api/v1/people/{id}", UserOrToken, None),
        route(Method::GET, "/api/v1/people/{id}/avatar", UserOrToken, None),
        // Files (the backup of iCloud Drive): reads for users and tokens
        // with drive:read; changes for web sessions.
        route(Method::GET, "/api/v1/files/locations", UserOrToken, None),
        route(Method::GET, "/api/v1/files/folders/{id}", UserOrToken, None),
        route(Method::GET, "/api/v1/files/items/{id}", UserOrToken, None),
        route(
            Method::GET,
            "/api/v1/files/items/{id}/content",
            UserOrToken,
            None,
        ),
        route(
            Method::GET,
            "/api/v1/files/items/{id}/versions/{versionId}",
            UserOrToken,
            None,
        ),
        route(
            Method::GET,
            "/api/v1/files/items/{id}/view",
            UserOrToken,
            None,
        ),
        route(
            Method::GET,
            "/api/v1/files/items/{id}/thumb",
            UserOrToken,
            None,
        ),
        route(
            Method::GET,
            "/api/v1/files/items/{id}/text",
            UserOrToken,
            None,
        ),
        route(
            Method::POST,
            "/api/v1/files/zip/estimate",
            UserOrToken,
            Some(json!({"ids": ["999999"]})),
        ),
        route(
            Method::POST,
            "/api/v1/files/zip",
            UserOrToken,
            Some(json!({"ids": ["999999"]})),
        ),
        route(Method::GET, "/api/v1/files/zip/{token}", UserOrToken, None),
        route(
            Method::POST,
            "/api/v1/files/remove/preview",
            User,
            Some(json!({"ids": ["999999"]})),
        ),
        route(
            Method::POST,
            "/api/v1/files/remove",
            User,
            Some(json!({"ids": ["999999"]})),
        ),
        route(Method::GET, "/api/v1/files/trash", UserOrToken, None),
        route(
            Method::POST,
            "/api/v1/files/trash/restore",
            User,
            Some(json!({"ids": ["999999"]})),
        ),
        route(
            Method::POST,
            "/api/v1/files/trash/purge",
            User,
            Some(json!({"ids": ["999999"]})),
        ),
        route(
            Method::POST,
            "/api/v1/files/trash/empty",
            User,
            Some(json!({"accounts": ["999999"]})),
        ),
        route(Method::GET, "/api/v1/files/left-icloud", UserOrToken, None),
        route(Method::GET, "/api/v1/files/search", UserOrToken, None),
        route(Method::GET, "/api/v1/accounts/{id}/files", User, None),
        route(
            Method::PUT,
            "/api/v1/accounts/{id}/files",
            User,
            Some(json!({"enabled": false})),
        ),
        route(
            Method::GET,
            "/api/v1/accounts/{id}/files/estimate",
            User,
            None,
        ),
        route(
            Method::POST,
            "/api/v1/accounts/{id}/files/held/confirm",
            User,
            None,
        ),
        route(
            Method::POST,
            "/api/v1/accounts/{id}/files/held/keep",
            User,
            None,
        ),
        // Integrations.
        route(Method::GET, "/api/v1/tokens", Admin, None),
        route(
            Method::POST,
            "/api/v1/tokens",
            Admin,
            Some(json!({"name": "", "scopes": [], "accounts": []})),
        ),
        route(Method::DELETE, "/api/v1/tokens/{id}", Admin, None),
        route(
            Method::GET,
            "/api/v1/integrations/events",
            UserOrToken,
            None,
        ),
        route(Method::GET, "/api/v1/webhooks", Admin, None),
        route(
            Method::POST,
            "/api/v1/webhooks",
            Admin,
            Some(json!({"name": "", "url": "", "events": [], "accounts": []})),
        ),
        route(
            Method::PATCH,
            "/api/v1/webhooks/{id}",
            Admin,
            Some(json!({})),
        ),
        route(Method::DELETE, "/api/v1/webhooks/{id}", Admin, None),
        route(Method::POST, "/api/v1/webhooks/{id}/test", Admin, None),
        route(Method::GET, "/api/v1/webhooks/{id}/deliveries", Admin, None),
        route(
            Method::POST,
            "/api/v1/webhooks/{id}/deliveries/{deliveryId}/resend",
            Admin,
            None,
        ),
        route(
            Method::GET,
            "/api/v1/assets/{id}/annotations/{namespace}",
            UserOrToken,
            None,
        ),
        route(
            Method::PUT,
            "/api/v1/assets/{id}/annotations/{namespace}",
            Token,
            Some(json!({"labels": ["x"]})),
        ),
        route(
            Method::DELETE,
            "/api/v1/assets/{id}/annotations/{namespace}",
            Token,
            None,
        ),
    ]
}

/// Codes that mean "not you".
const DENIALS: &[&str] = &[
    "auth.unauthenticated",
    "auth.forbidden",
    "auth.token_not_accepted",
    "auth.token_invalid",
    "auth.password_change_required",
    "auth.totp_enrollment_required",
    "annotation.token_required",
    "auth.impersonating",
];

/// What the super administrator cannot do while signed in as someone else
/// (the routes the API description marks `x-while-impersonating`).
const WHILE_ACTING: &[(&str, &str)] = &[
    ("POST", "/api/v1/me/password"),
    ("GET", "/api/v1/me/sessions"),
    ("DELETE", "/api/v1/me/sessions"),
    ("DELETE", "/api/v1/me/sessions/{id}"),
    ("POST", "/api/v1/me/totp/setup"),
    ("POST", "/api/v1/me/totp/enable"),
    ("POST", "/api/v1/me/totp/disable"),
    ("POST", "/api/v1/me/totp/recovery-codes"),
    ("GET", "/api/v1/me/passkeys"),
    ("POST", "/api/v1/me/passkeys"),
    ("POST", "/api/v1/me/passkeys/options"),
    ("PATCH", "/api/v1/me/passkeys/{id}"),
    ("DELETE", "/api/v1/me/passkeys/{id}"),
    ("POST", "/api/v1/users/{id}/password"),
    ("DELETE", "/api/v1/users/{id}/totp"),
    ("DELETE", "/api/v1/users/{id}/sessions"),
    ("GET", "/api/v1/users/{id}/passkeys"),
    ("DELETE", "/api/v1/users/{id}/passkeys"),
    ("POST", "/api/v1/users/{id}/impersonate"),
    ("GET", "/api/v1/free-space/limits"),
    ("GET", "/api/v1/accounts/{id}/free-space/candidates"),
    ("POST", "/api/v1/accounts/{id}/free-space/dry-run"),
    ("POST", "/api/v1/accounts/{id}/free-space/runs"),
    ("GET", "/api/v1/free-space/runs"),
    ("GET", "/api/v1/free-space/runs/{runId}"),
    ("POST", "/api/v1/free-space/runs/{runId}/cancel"),
    ("POST", "/api/v1/free-space/runs/{runId}/stop"),
    ("POST", "/api/v1/free-space/runs/{runId}/dismiss"),
    ("POST", "/api/v1/tokens"),
    ("DELETE", "/api/v1/tokens/{id}"),
    ("POST", "/api/v1/webhooks"),
    ("PATCH", "/api/v1/webhooks/{id}"),
    ("DELETE", "/api/v1/webhooks/{id}"),
    ("POST", "/api/v1/webhooks/{id}/test"),
    (
        "POST",
        "/api/v1/webhooks/{id}/deliveries/{deliveryId}/resend",
    ),
    ("POST", "/api/v1/me/notification-channels/{id}/test"),
    ("POST", "/api/v1/settings/notification-channels/{id}/test"),
];

fn unavailable_while_acting(r: &Route) -> bool {
    WHILE_ACTING
        .iter()
        .any(|(m, p)| *m == r.method.as_str() && *p == r.path)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum As {
    Anonymous,
    Pending,
    User,
    Admin,
    SuperAdmin,
    Token,
    /// A user who has to change their password first.
    MustChange,
    /// The super administrator signed in as a plain user.
    ActingUser,
    /// The super administrator signed in as an administrator.
    ActingAdmin,
}

fn allowed(r: &Route, as_: As) -> bool {
    if as_ == As::MustChange {
        return r.who == Who::Public || r.restricted_ok;
    }
    match as_ {
        As::ActingUser => return !unavailable_while_acting(r) && allowed(r, As::User),
        As::ActingAdmin => return !unavailable_while_acting(r) && allowed(r, As::Admin),
        _ => {}
    }
    match r.who {
        Who::Public => true,
        Who::Pending => as_ == As::Pending,
        Who::User => matches!(as_, As::User | As::Admin | As::SuperAdmin),
        Who::Admin => matches!(as_, As::Admin | As::SuperAdmin),
        Who::SuperAdmin => as_ == As::SuperAdmin,
        Who::UserOrToken => matches!(as_, As::User | As::Admin | As::SuperAdmin | As::Token),
        Who::Token => as_ == As::Token,
    }
}

async fn call(c: &Client, r: &Route, id: i64, bearer: Option<&str>) -> (u16, String) {
    let path = r
        .path
        .replace("{id}", &id.to_string())
        .replace("{userId}", &id.to_string())
        .replace("{runId}", &id.to_string())
        .replace("{fileId}", &id.to_string())
        .replace("{v}", "no-such-version")
        .replace("{token}", "no-such-ticket")
        .replace("{flow}", "no-such-flow")
        .replace("{namespace}", "matrix")
        .replace("{deliveryId}", &id.to_string());
    if r.method != Method::GET && c.csrf().is_none() {
        c.refresh().await;
    }
    let mut req = c.request(r.method.clone(), &path);
    if let Some(b) = &r.body {
        req = req.json(b);
    }
    if let Some(t) = bearer {
        req = req.bearer_auth(t);
    }
    if r.path == "/api/v1/events" {
        // Only the status: the stream itself does not end.
        let res = req.send().await.unwrap();
        let status = res.status().as_u16();
        let code = if status == 200 {
            String::new()
        } else {
            let v: Value = res.json().await.unwrap_or(Value::Null);
            v["code"].as_str().unwrap_or("").to_owned()
        };
        return (status, code);
    }
    let res = c.raw(req).await;
    (res.status, res.code().to_owned())
}

/// Checks every route for every caller; returns what went wrong.
async fn check(callers: &[(As, &Client, Option<&str>)]) -> Vec<String> {
    let routes = table();
    let mut failures = Vec::new();
    // Denials first (they change nothing), then the allowed calls. A target
    // id that does not exist keeps the allowed calls harmless.
    for pass_allowed in [false, true] {
        for r in &routes {
            // Signing out is checked last, by itself.
            if r.method == Method::DELETE && r.path == "/api/v1/session" && pass_allowed {
                continue;
            }
            for (as_, c, bearer) in callers {
                let acting = matches!(as_, As::ActingUser | As::ActingAdmin);
                // Going back to one's own account is checked last, too.
                if acting && r.method == Method::DELETE && r.path == "/api/v1/session/impersonation"
                {
                    continue;
                }
                let ok = allowed(r, *as_);
                if ok != pass_allowed {
                    continue;
                }
                let (status, code) = call(c, r, 999_999, *bearer).await;
                let denied = DENIALS.contains(&code.as_str()) || code == "csrf.invalid";
                if ok == denied {
                    failures.push(format!(
                        "{} {} as {as_:?}: {status} {code} (expected {})",
                        r.method,
                        r.path,
                        if ok { "allowed" } else { "denied" }
                    ));
                }
                // Unavailable while signed in as someone, whoever that is,
                // and only then.
                let unavailable = acting && unavailable_while_acting(r);
                if unavailable != (code == "auth.impersonating") {
                    failures.push(format!(
                        "{} {} as {as_:?}: {status} {code} (expected {})",
                        r.method,
                        r.path,
                        if unavailable {
                            "auth.impersonating"
                        } else {
                            "anything else"
                        }
                    ));
                }
            }
        }
    }
    failures
}

#[tokio::test]
async fn every_route_against_every_kind_of_caller() {
    let t = TestServer::start().await;
    let root = t.setup().await;
    let (admin, _) = t.user(&root, "ada", "admin").await;
    let (user, user_id) = t.user(&root, "ann", "user").await;
    // A user with a second factor, signed in only half way.
    let (bob, _) = t.user(&root, "bob", "user").await;
    let r = bob.post_empty("/api/v1/me/totp/setup").await;
    let secret = icv_server::totp::decode_secret(r.body["secret"].as_str().unwrap()).unwrap();
    let step = icv_server::totp::step_at(icv_catalog::time::now_ms());
    bob.post(
        "/api/v1/me/totp/enable",
        json!({"code": format!("{:06}", icv_server::totp::code_at(&secret, step))}),
    )
    .await;
    let pending = t.client();
    let r = pending
        .post(
            "/api/v1/session",
            json!({"username": "bob", "password": PASSWORD}),
        )
        .await;
    assert_eq!(r.body["state"], "totp_required");
    // A user who must change their password first.
    let r = root
        .post(
            "/api/v1/users",
            json!({"username": "cat", "displayName": "cat", "role": "user", "password": PASSWORD}),
        )
        .await;
    assert_eq!(r.body["user"]["mustChangePassword"], true);
    let must_change = t.client();
    must_change.sign_in("cat", PASSWORD).await;
    // An API token over one account.
    let acc = t.account(user_id, "family");
    let root_id: i64 = root.get("/api/v1/me").await.body["id"]
        .as_str()
        .unwrap()
        .parse()
        .unwrap();
    // Shared with the super administrator, who makes the token (only for
    // what they see, like anyone).
    let mut w = t.catalog.writer().unwrap();
    let owner = Actor::user(UserId::new(user_id));
    w.grant_access(
        &owner,
        AccountId::new(acc),
        UserId::new(root_id),
        AccessRole::Viewer,
        0,
    )
    .unwrap();
    w.set_viewer_files(&owner, AccountId::new(acc), UserId::new(root_id), true, 0)
        .unwrap();
    drop(w);
    let (token, hash, hint) = icv_server::auth::new_api_token();
    t.catalog
        .writer()
        .unwrap()
        .create_api_token(
            &Actor::user(UserId::new(root_id)),
            &NewApiToken {
                name: "tagger",
                token_hash: &hash,
                hint: Some(&hint),
                scopes: &[
                    TokenScope::CatalogRead,
                    TokenScope::FilesRead,
                    TokenScope::DriveRead,
                    TokenScope::AnnotationsWrite,
                ],
                accounts: &[AccountId::new(acc)],
                namespace: Some("matrix"),
                expires_at: None,
            },
            0,
        )
        .unwrap();
    let anonymous = t.client();
    let token_client = t.client();

    // Every route of the description is in the table, and only those.
    let doc: Value = anonymous.get("/api/v1/openapi.json").await.body;
    let mut documented = BTreeSet::new();
    for (path, ops) in doc["paths"].as_object().unwrap() {
        for method in ops.as_object().unwrap().keys() {
            if ["get", "post", "put", "patch", "delete"].contains(&method.as_str()) {
                documented.insert((method.to_uppercase(), path.clone()));
            }
        }
    }
    let tabled: BTreeSet<(String, String)> = table()
        .iter()
        .map(|r| (r.method.as_str().to_owned(), r.path.to_owned()))
        .collect();
    assert_eq!(
        documented, tabled,
        "the permission table and the API differ"
    );

    let callers: Vec<(As, &Client, Option<&str>)> = vec![
        (As::Anonymous, &anonymous, None),
        (As::Pending, &pending, None),
        (As::Token, &token_client, Some(token.as_str())),
        (As::MustChange, &must_change, None),
        (As::User, &user, None),
        (As::Admin, &admin, None),
        (As::SuperAdmin, &root, None),
    ];
    let failures = check(&callers).await;
    assert!(failures.is_empty(), "{}", failures.join("\n"));
    for (_, c, bearer) in &callers {
        let mut req = c.request(Method::DELETE, "/api/v1/session");
        if let Some(t) = bearer {
            req = req.bearer_auth(t);
        }
        assert_eq!(c.raw(req).await.status, 204);
    }
    // A bad bearer token is refused outright.
    let r = anonymous
        .raw(
            anonymous
                .request(Method::GET, "/api/v1/whoami")
                .bearer_auth("icv_not-a-token"),
        )
        .await;
    assert_eq!((r.status, r.code()), (401, "auth.token_invalid"));
}

/// Drops `keys` wherever they are in `v`.
fn forget(v: &mut Value, keys: &[&str]) {
    match v {
        Value::Object(o) => {
            for k in keys {
                o.remove(*k);
            }
            o.values_mut().for_each(|v| forget(v, keys));
        }
        Value::Array(a) => a.iter_mut().for_each(|v| forget(v, keys)),
        _ => {}
    }
}

/// Signs `c` in as root and then as user `id`.
async fn impersonating(t: &TestServer, id: i64) -> Client {
    let c = t.client();
    c.sign_in("root", ROOT_PASSWORD).await;
    let r = c
        .post_empty(&format!("/api/v1/users/{id}/impersonate"))
        .await;
    assert_eq!(r.status, 200, "{}", r.text);
    assert_eq!(r.body["user"]["id"], id.to_string());
    assert!(r.body["impersonator"]["id"].is_string());
    c
}

#[tokio::test]
async fn signed_in_as_someone_the_super_administrator_gets_their_answers() {
    // A server of its own: the super administrator's calls in the other
    // matrix would sign these sessions out.
    let t = TestServer::start().await;
    let root = t.setup().await;
    let (admin, admin_id) = t.user(&root, "ada", "admin").await;
    let (user, user_id) = t.user(&root, "ann", "user").await;
    t.account(user_id, "family");
    t.account(admin_id, "office");
    let as_user = impersonating(&t, user_id).await;
    let as_admin = impersonating(&t, admin_id).await;

    // The routes marked in the description are the ones listed here.
    let doc: Value = root.get("/api/v1/openapi.json").await.body;
    let mut marked = BTreeSet::new();
    for (path, ops) in doc["paths"].as_object().unwrap() {
        for (method, op) in ops.as_object().unwrap() {
            if op.get("x-while-impersonating").is_some() {
                assert_eq!(op["x-while-impersonating"], "unavailable");
                marked.insert((method.to_uppercase(), path.clone()));
            }
        }
    }
    let listed: BTreeSet<(String, String)> = WHILE_ACTING
        .iter()
        .map(|(m, p)| ((*m).to_owned(), (*p).to_owned()))
        .collect();
    assert_eq!(marked, listed);

    let callers: Vec<(As, &Client, Option<&str>)> = vec![
        (As::ActingUser, &as_user, None),
        (As::ActingAdmin, &as_admin, None),
    ];
    let failures = check(&callers).await;
    assert!(failures.is_empty(), "{}", failures.join("\n"));

    // What a plain user reads, signed in as them, is what they read
    // themselves (the session itself says who is at the keyboard).
    let mut differ = Vec::new();
    for r in table() {
        if r.method != Method::GET
            || unavailable_while_acting(&r)
            || matches!(r.path, "/api/v1/session" | "/api/v1/events")
        {
            continue;
        }
        for (own, acting) in [(&user, &as_user), (&admin, &as_admin)] {
            let path = r
                .path
                .replace("{id}", "999999")
                .replace("{runId}", "999999");
            let path = path
                .replace("{userId}", "999999")
                .replace("{fileId}", "999999")
                .replace("{v}", "no-such-version")
                .replace("{token}", "no-such-ticket")
                .replace("{flow}", "no-such-flow")
                .replace("{namespace}", "matrix")
                .replace("{deliveryId}", "999999");
            let mut a = own.get(&path).await;
            let mut b = acting.get(&path).await;
            // Each answer has its own request id, and a new account's next
            // run is "now".
            for r in [&mut a, &mut b] {
                forget(&mut r.body, &["requestId", "nextRunAt"]);
            }
            if (a.status, &a.body) != (b.status, &b.body) {
                differ.push(format!(
                    "GET {path}: {} {} / {} {}",
                    a.status, a.text, b.status, b.text
                ));
            }
        }
    }
    assert!(differ.is_empty(), "{}", differ.join("\n"));

    // Both are still signed in as them; going back works last.
    for c in [&as_user, &as_admin] {
        let r = c.get("/api/v1/session").await;
        assert!(r.body["impersonator"].is_object(), "{}", r.text);
        let r = c.delete("/api/v1/session/impersonation").await;
        assert_eq!(r.status, 200, "{}", r.text);
        assert!(r.body["impersonator"].is_null());
        assert_eq!(r.body["user"]["username"], "root");
    }
}

#[tokio::test]
async fn users_without_a_required_second_factor_reach_only_their_way_out() {
    let t = TestServer::start().await;
    let root = t.setup().await;
    let (user, _) = t.user(&root, "ann", "user").await;
    let r = root
        .patch("/api/v1/settings", json!({"requireTotp": true}))
        .await;
    assert_eq!(r.status, 200);
    let routes = table();
    let mut failures = Vec::new();
    for r in &routes {
        if r.method == Method::DELETE && r.path == "/api/v1/session" {
            continue;
        }
        let ok = (r.who == Who::Public || r.restricted_ok) && r.who != Who::Pending;
        let (status, code) = call(&user, r, 999_999, None).await;
        let denied = DENIALS.contains(&code.as_str());
        if ok == denied {
            failures.push(format!("{} {}: {status} {code}", r.method, r.path));
        }
        // The answer says what to do (the second step of a sign-in is not
        // this user's business at all).
        if denied && r.who != Who::Pending {
            assert_eq!(
                code, "auth.totp_enrollment_required",
                "{} {}",
                r.method, r.path
            );
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[tokio::test]
async fn principals_see_only_their_own_accounts_and_notifications() {
    let t = TestServer::start().await;
    let root = t.setup().await;
    let root_id: i64 = root.get("/api/v1/me").await.body["id"]
        .as_str()
        .unwrap()
        .parse()
        .unwrap();
    let (admin, admin_id) = t.user(&root, "ada", "admin").await;
    let (ann, ann_id) = t.user(&root, "ann", "user").await;
    let (bob, bob_id) = t.user(&root, "bob", "user").await;
    let a = t.account(ann_id, "ann-photos");
    let b = t.account(bob_id, "bob-photos");
    let accounts = |c: &Client| {
        let c = c.clone();
        async move {
            c.get("/api/v1/whoami").await.body["accounts"]
                .as_array()
                .unwrap()
                .iter()
                .map(|v| v.as_str().unwrap().parse::<i64>().unwrap())
                .collect::<Vec<_>>()
        }
    };
    assert_eq!(accounts(&ann).await, vec![a]);
    assert_eq!(accounts(&bob).await, vec![b]);
    // An administrator sees no photos without a grant of their own.
    assert_eq!(accounts(&admin).await, Vec::<i64>::new());
    // Nor the super administrator: only what is shared with them.
    assert_eq!(accounts(&root).await, Vec::<i64>::new());
    // A token reaches no further than its creator: an administrator
    // without a grant cannot make one for ann's account at all.
    let (_, hash, _) = icv_server::auth::new_api_token();
    let refused = t.catalog.writer().unwrap().create_api_token(
        &Actor::user(UserId::new(admin_id)),
        &NewApiToken {
            name: "x",
            token_hash: &hash,
            hint: None,
            scopes: &[TokenScope::CatalogRead],
            accounts: &[AccountId::new(a)],
            namespace: None,
            expires_at: None,
        },
        0,
    );
    assert!(refused.is_err());
    // Nor the super administrator, until ann shares it.
    let (_, hash, _) = icv_server::auth::new_api_token();
    let refused = t.catalog.writer().unwrap().create_api_token(
        &Actor::user(UserId::new(root_id)),
        &NewApiToken {
            name: "x",
            token_hash: &hash,
            hint: None,
            scopes: &[TokenScope::CatalogRead],
            accounts: &[AccountId::new(a)],
            namespace: None,
            expires_at: None,
        },
        0,
    );
    assert!(refused.is_err());
    t.catalog
        .writer()
        .unwrap()
        .grant_access(
            &Actor::user(UserId::new(ann_id)),
            AccountId::new(a),
            UserId::new(root_id),
            AccessRole::Viewer,
            0,
        )
        .unwrap();
    assert_eq!(accounts(&root).await, vec![a]);
    let (token, hash, _) = icv_server::auth::new_api_token();
    t.catalog
        .writer()
        .unwrap()
        .create_api_token(
            &Actor::user(UserId::new(root_id)),
            &NewApiToken {
                name: "tagger",
                token_hash: &hash,
                hint: None,
                scopes: &[TokenScope::CatalogRead],
                accounts: &[AccountId::new(a)],
                namespace: None,
                expires_at: None,
            },
            0,
        )
        .unwrap();
    let tc = t.client();
    let r = tc
        .raw(
            tc.request(Method::GET, "/api/v1/whoami")
                .bearer_auth(token.as_str()),
        )
        .await;
    assert_eq!(r.body["kind"], "token");
    assert_eq!(r.body["accounts"], json!([a.to_string()]));
    assert_eq!(r.body["token"]["scopes"], json!(["catalog:read"]));
    // Bearer tokens open no session routes.
    let r = tc
        .raw(
            tc.request(Method::GET, "/api/v1/me")
                .bearer_auth(token.as_str()),
        )
        .await;
    assert_eq!((r.status, r.code()), (403, "auth.token_not_accepted"));

    // A notification about ann's account reaches ann and the
    // administrators, not bob.
    t.catalog
        .writer()
        .unwrap()
        .set_account_status(
            AccountId::new(a),
            AccountStatus::NeedsReauth,
            Some("signed out"),
            0,
        )
        .unwrap();
    let list = |c: &Client| {
        let c = c.clone();
        async move { c.get("/api/v1/notifications").await.body }
    };
    let anns = list(&ann).await;
    let items = anns["items"].as_array().unwrap();
    assert_eq!(items.len(), 1);
    let n = &items[0];
    assert_eq!(n["code"], "account.needs_reauth");
    assert_eq!(n["needsAction"], true);
    assert_eq!(n["account"]["name"], "ann-photos");
    assert_eq!(n["title"], "{account} needs sign-in");
    assert_eq!(
        n["body"],
        "Apple's sign-in expired and syncing is paused. The code will go to {owner}'s trusted devices."
    );
    assert_eq!(n["args"]["account"], "ann-photos");
    assert_eq!(n["args"]["owner"], "ann");
    assert_eq!(
        n["link"],
        json!({"kind": "account", "accountId": a.to_string()})
    );
    let id = n["id"].as_str().unwrap().to_owned();
    // Counted by account: bob's own account may have notices of its own.
    let ann_account = a.to_string();
    let about_ann = |list: Value| {
        list["items"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|n| n["account"]["id"] == ann_account.as_str())
            .count()
    };
    assert_eq!(about_ann(list(&bob).await), 0);
    assert_eq!(about_ann(list(&admin).await), 1);
    // Bob cannot mark ann's as read.
    let r = bob
        .post_empty(&format!("/api/v1/notifications/{id}/read"))
        .await;
    assert_eq!(r.status, 404);
    assert_eq!(list(&ann).await["unreadCount"], 1);
    let r = ann
        .post_empty(&format!("/api/v1/notifications/{id}/read"))
        .await;
    assert_eq!(r.status, 204);
    assert_eq!(list(&ann).await["unreadCount"], 0);
    // The badges: the owner and the administrators see the account, others
    // do not.
    let badge = |c: &Client| {
        let c = c.clone();
        async move {
            c.get("/api/v1/attention").await.body["accounts"]
                .as_array()
                .unwrap()
                .iter()
                .map(|v| v["id"].as_str().unwrap().parse::<i64>().unwrap())
                .collect::<Vec<_>>()
        }
    };
    assert_eq!(badge(&ann).await, vec![a]);
    assert!(badge(&admin).await.contains(&a));
    assert!(!badge(&bob).await.contains(&a));
    let r = ann.get("/api/v1/attention").await;
    assert_eq!(r.body["accounts"][0]["status"], "needs_reauth");
    assert!(r.body["update"].is_null());
    // Users cannot read other users.
    assert_eq!(
        bob.get(&format!("/api/v1/users/{ann_id}")).await.status,
        403
    );
}
