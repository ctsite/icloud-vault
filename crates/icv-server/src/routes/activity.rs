//! The audit log (administrators), the notification centre (each user
//! their own), and what needs attention (badges).

use std::collections::HashMap;

use axum::Json;
use axum::extract::State;
use http::StatusCode;
use icv_catalog::{
    AccountId, AccountStatus, AuditAction, AuditFilter, AuditId, AuditRecord, NotificationId,
    UserId,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use utoipa::{IntoParams, ToSchema};

use crate::auth::{Admin, SignedIn};
use crate::error::{ApiError, ApiResult, Problem};
use crate::extract::{ApiPath, ApiQuery, parse_id};
use crate::messages::{self as m, Key, Message, Notice};
use crate::state::AppState;
use crate::util::{parse_rfc3339, rfc3339, rfc3339_opt};

/// Which audit entries to list, newest first.
#[derive(Debug, Deserialize, IntoParams)]
#[serde(deny_unknown_fields)]
#[into_params(parameter_in = Query)]
pub struct AuditQuery {
    /// Only entries about this iCloud account.
    pub account: Option<i64>,
    /// Only these actions: up to 50, comma-separated, each exact
    /// (`user.create`) or a group ending in `.*` (`auth.*` is every
    /// `auth.` action), for example `token.*,integration.*`.
    pub action: Option<String>,
    /// Only what this user did (the super administrator's own actions
    /// include what they did signed in as someone else).
    pub actor: Option<i64>,
    /// Only what was done while the super administrator was signed in as
    /// this user.
    #[serde(rename = "actingAs")]
    #[param(rename = "actingAs")]
    pub acting_as: Option<i64>,
    /// Only entries about what this user did or what was done as them:
    /// `actor` or `actingAs` is them, and where signing in as them began and
    /// ended.
    pub person: Option<i64>,
    /// `true`: only entries of signing in as someone (done while signed in
    /// as someone, and where each stretch began and ended); `false`: only
    /// the others.
    pub acting: Option<bool>,
    /// Only entries at or after this time (RFC 3339).
    pub since: Option<String>,
    /// Entries older than this id (the `nextBefore` of the previous page).
    pub before: Option<i64>,
    /// At most this many (1 to 500, default 100).
    pub limit: Option<usize>,
}

/// One audit entry.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AuditEntryView {
    pub id: String,
    pub at: String,
    pub actor_user_id: Option<String>,
    pub actor_token_id: Option<String>,
    /// The actor's name when it was written (`system` for the service).
    /// What the super administrator did signed in as someone else names
    /// the super administrator here and the person in `actingAs*`.
    pub actor_name: Option<String>,
    /// The user it was done as, while the super administrator was signed
    /// in as them; null otherwise.
    pub acting_as_user_id: Option<String>,
    /// Their user name when it was written.
    pub acting_as_name: Option<String>,
    /// What happened, for example `user.create`.
    pub action: String,
    pub target_type: Option<String>,
    pub target_id: Option<String>,
    pub account_id: Option<String>,
    /// The client's address.
    pub ip: Option<String>,
    #[schema(value_type = Object)]
    pub detail: Value,
    /// A summary: an English message key.
    pub message: String,
    #[schema(value_type = Object)]
    pub args: serde_json::Map<String, Value>,
}

/// A page of the audit log.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AuditPage {
    pub items: Vec<AuditEntryView>,
    /// Pass as `before` for the next page; null at the end.
    pub next_before: Option<String>,
}

fn audit_key(action: &str) -> Key {
    match action {
        "auth.sign_in" => m::AUDIT_SIGN_IN,
        "auth.password_ok" => m::AUDIT_PASSWORD_OK,
        "auth.sign_in_failed" => m::AUDIT_SIGN_IN_FAILED,
        "auth.sign_in_refused" => m::AUDIT_SIGN_IN_REFUSED,
        "auth.locked" => m::AUDIT_LOCKED,
        "auth.mfa_failed" => m::AUDIT_MFA_FAILED,
        "auth.password_confirm_failed" => m::AUDIT_CONFIRM_FAILED,
        "auth.elevate" => m::AUDIT_ELEVATE,
        "auth.passkey_failed" => m::AUDIT_PASSKEY_FAILED,
        "passkey.add" => m::AUDIT_PASSKEY_ADD,
        "passkey.remove" => m::AUDIT_PASSKEY_REMOVE,
        "passkey.remove_all" => m::AUDIT_PASSKEY_REMOVE_ALL,
        "auth.sign_out" => m::AUDIT_SIGN_OUT,
        "auth.impersonation_start" => m::AUDIT_IMPERSONATION_START,
        "auth.sessions_revoke" => m::AUDIT_SESSIONS_REVOKE,
        "auth.session_revoke" => m::AUDIT_SESSION_REVOKE,
        "setup.complete" => m::AUDIT_SETUP_COMPLETE,
        "user.create" => m::AUDIT_USER_CREATE,
        "user.update" => m::AUDIT_USER_UPDATE,
        "user.role" => m::AUDIT_USER_ROLE,
        "user.disable" => m::AUDIT_USER_DISABLE,
        "user.enable" => m::AUDIT_USER_ENABLE,
        "user.delete" => m::AUDIT_USER_DELETE,
        "user.password_change" => m::AUDIT_PASSWORD_CHANGE,
        "user.password_reset" => m::AUDIT_PASSWORD_RESET,
        "user.super_admin_transfer" => m::AUDIT_SUPER_ADMIN_TRANSFER,
        "user.totp_enable" => m::AUDIT_TOTP_ENABLE,
        "user.totp_remove" => m::AUDIT_TOTP_REMOVE,
        "user.totp_used" => m::AUDIT_TOTP_USED,
        "user.recovery_code_used" => m::AUDIT_RECOVERY_CODE_USED,
        "user.recovery_codes_replace" => m::AUDIT_RECOVERY_CODES_REPLACE,
        "settings.update" => m::AUDIT_SETTINGS_UPDATE,
        "network.apply" => m::AUDIT_NETWORK_APPLY,
        "network.apply_failed" => m::AUDIT_NETWORK_APPLY_FAILED,
        "network.certificate_reloaded" => m::AUDIT_CERTIFICATE_RELOADED,
        "network.ports_change" => m::AUDIT_PORTS_CHANGE,
        "network.ports_changed" => m::AUDIT_PORTS_CHANGED,
        "network.ports_rolled_back" => m::AUDIT_PORTS_ROLLED_BACK,
        "token.create" => m::AUDIT_TOKEN_CREATE,
        "token.revoke" => m::AUDIT_TOKEN_REVOKE,
        "integration.create" => m::AUDIT_INTEGRATION_CREATE,
        "integration.update" => m::AUDIT_INTEGRATION_UPDATE,
        "integration.enable" => m::AUDIT_INTEGRATION_ENABLE,
        "integration.disable" => m::AUDIT_INTEGRATION_DISABLE,
        "integration.delete" => m::AUDIT_INTEGRATION_DELETE,
        "access.grant" => m::AUDIT_ACCESS_GRANT,
        "access.self_grant" => m::AUDIT_ACCESS_SELF_GRANT,
        "access.revoke" => m::AUDIT_ACCESS_REVOKE,
        "access.files_grant" => m::AUDIT_ACCESS_FILES_GRANT,
        "access.files_revoke" => m::AUDIT_ACCESS_FILES_REVOKE,
        "files.enable" => m::AUDIT_FILES_ENABLE,
        "files.disable" => m::AUDIT_FILES_DISABLE,
        "files.update" => m::AUDIT_FILES_UPDATE,
        "account.create" => m::AUDIT_ACCOUNT_CREATE,
        "account.update" | "account.vault_policy" => m::AUDIT_ACCOUNT_UPDATE,
        "account.delete" => m::AUDIT_ACCOUNT_DELETE,
        "account.enable" => m::AUDIT_ACCOUNT_ENABLE,
        "account.disable" => m::AUDIT_ACCOUNT_DISABLE,
        "account.sign_in" => m::AUDIT_ACCOUNT_SIGN_IN,
        "account.folder_move" => m::AUDIT_FOLDER_MOVE,
        "account.folder_move_failed" => m::AUDIT_FOLDER_MOVE_FAILED,
        "deletions.confirm" => m::AUDIT_DELETIONS_CONFIRM,
        "deletions.dismiss" => m::AUDIT_DELETIONS_DISMISS,
        "channel.create" => m::AUDIT_CHANNEL_CREATE,
        "channel.update" => m::AUDIT_CHANNEL_UPDATE,
        "channel.delete" => m::AUDIT_CHANNEL_DELETE,
        "roots.add" => m::AUDIT_ROOTS_ADD,
        "roots.remove" => m::AUDIT_ROOTS_REMOVE,
        "updates.skip" => m::AUDIT_UPDATES_SKIP,
        "updates.unskip" => m::AUDIT_UPDATES_UNSKIP,
        "upgrade.start" => m::AUDIT_UPGRADE_START,
        "upgrade.done" => m::AUDIT_UPGRADE_DONE,
        "upgrade.rolled_back" => m::AUDIT_UPGRADE_ROLLED_BACK,
        _ => m::AUDIT_OTHER,
    }
}

/// The users' names: (user name, display name) by id.
type Names = HashMap<i64, (String, String)>;

/// The summary of an entry: its key, with the names it needs.
fn audit_message(r: &AuditRecord, names: &Names) -> Message {
    let actor = r.actor_name.clone().unwrap_or_else(|| "system".into());
    // The name written with the entry; older entries look it up now.
    let written = r.detail.get("targetName").and_then(Value::as_str);
    let target = match (r.target_type.as_deref(), r.target_id, written) {
        (_, Some(_), Some(w)) => w.to_owned(),
        (Some("user"), Some(id), None) => names
            .get(&id)
            .map_or_else(|| format!("#{id}"), |n| n.0.clone()),
        (Some(kind), Some(id), None) => format!("{kind} #{id}"),
        _ => r
            .detail
            .get("username")
            .and_then(Value::as_str)
            .map_or_else(|| "?".to_owned(), str::to_owned),
    };
    // Owner changes were written as `access.grant` (role `owner`) before
    // they had an action of their own.
    let owner = r.action == "account.owner_change"
        || (r.action == "access.grant"
            && r.detail.get("role").and_then(Value::as_str) == Some("owner"));
    // The owner before by the name people see: the user's display name
    // now, or the name written with the entry once they are gone (older
    // entries wrote the user name).
    let previous_owner = r
        .detail
        .get("previousOwnerId")
        .and_then(Value::as_i64)
        .and_then(|id| names.get(&id))
        .map(|n| n.1.clone())
        .filter(|n| !n.is_empty())
        .or_else(|| {
            r.detail
                .get("previousOwnerName")
                .and_then(Value::as_str)
                .map(str::to_owned)
        });
    let count = r.detail.get("count").and_then(Value::as_i64).unwrap_or(0);
    let one = count == 1;
    let pick = |many: Key, single: Key| if one { single } else { many };
    let key = if owner && previous_owner.is_some() {
        m::AUDIT_OWNER_CHANGE_FROM
    } else if owner {
        m::AUDIT_OWNER_CHANGE
    } else {
        match r.action.as_str() {
            "assets.trash" => pick(m::AUDIT_ASSETS_TRASH, m::AUDIT_ASSETS_TRASH_ONE),
            "assets.restore" => pick(m::AUDIT_ASSETS_RESTORE, m::AUDIT_ASSETS_RESTORE_ONE),
            "assets.purge" if r.detail.get("reason").and_then(Value::as_str) == Some("expired") => {
                pick(m::AUDIT_ASSETS_EXPIRED, m::AUDIT_ASSETS_EXPIRED_ONE)
            }
            "assets.purge" => pick(m::AUDIT_ASSETS_CLEAR, m::AUDIT_ASSETS_CLEAR_ONE),
            "files.trash" => pick(m::AUDIT_FILES_TRASH, m::AUDIT_FILES_TRASH_ONE),
            "files.restore" => pick(m::AUDIT_FILES_RESTORE, m::AUDIT_FILES_RESTORE_ONE),
            "files.purge" if r.detail.get("reason").and_then(Value::as_str) == Some("expired") => {
                pick(m::AUDIT_FILES_EXPIRED, m::AUDIT_FILES_EXPIRED_ONE)
            }
            "files.purge" => pick(m::AUDIT_FILES_CLEAR, m::AUDIT_FILES_CLEAR_ONE),
            // Mirror mode's holds of files share the photos' actions,
            // told apart by the detail.
            "deletions.confirm" | "deletions.dismiss"
                if r.detail.get("what").and_then(Value::as_str) == Some("files") =>
            {
                if r.action == "deletions.confirm" {
                    m::AUDIT_FILES_HELD_CONFIRM
                } else {
                    m::AUDIT_FILES_HELD_DISMISS
                }
            }
            "deletions.confirm" | "deletions.dismiss"
                if r.detail.get("what").and_then(Value::as_str) == Some("shared_album") =>
            {
                if r.action == "deletions.confirm" {
                    m::AUDIT_SHARED_HELD_CONFIRM
                } else {
                    m::AUDIT_SHARED_HELD_DISMISS
                }
            }
            "free_space.run" => pick(m::AUDIT_FREE_SPACE_RUN, m::AUDIT_FREE_SPACE_RUN_ONE),
            "free_space.cancel" => m::AUDIT_FREE_SPACE_CANCEL,
            // Taken back when nobody could give themself access any more.
            "access.revoke" | "access.files_revoke"
                if r.detail.get("reason").and_then(Value::as_str) == Some("self_grant") =>
            {
                if r.action == "access.revoke" {
                    m::AUDIT_ACCESS_SELF_GRANT_REMOVED
                } else {
                    m::AUDIT_ACCESS_SELF_FILES_REMOVED
                }
            }
            "auth.elevate" if r.detail.get("method").and_then(Value::as_str) == Some("passkey") => {
                m::AUDIT_ELEVATE_PASSKEY
            }
            "auth.impersonation_end" => match r.detail.get("reason").and_then(Value::as_str) {
                Some("idle") => m::AUDIT_IMPERSONATION_END_IDLE,
                Some("signed_out") => m::AUDIT_IMPERSONATION_END_SIGNED_OUT,
                Some("session_expired") => m::AUDIT_IMPERSONATION_END_EXPIRED,
                Some("role_transferred") => m::AUDIT_IMPERSONATION_END_ROLE,
                Some("user_disabled") => m::AUDIT_IMPERSONATION_END_DISABLED,
                Some("user_deleted") => m::AUDIT_IMPERSONATION_END_DELETED,
                _ => m::AUDIT_IMPERSONATION_END,
            },
            other => audit_key(other),
        }
    };
    let mut msg = Message::new(key);
    for p in key.placeholders() {
        let v: Value = match p {
            "actor" => actor.clone().into(),
            "target" => target.clone().into(),
            "setting" => r.detail.get("key").cloned().unwrap_or(Value::from("?")),
            "action" => r.action.clone().into(),
            "name" => target.clone().into(),
            "path" => r.detail.get("path").cloned().unwrap_or(Value::from("?")),
            "version" => r.detail.get("version").cloned().unwrap_or(Value::from("?")),
            "from" => r.detail.get("from").cloned().unwrap_or(Value::from("?")),
            "count" => Value::from(count),
            "account" => target.clone().into(),
            "days" => r.detail.get("days").cloned().unwrap_or(Value::from(30)),
            "minutes" => r.detail.get("minutes").cloned().unwrap_or(Value::from(60)),
            "previous" => previous_owner.clone().unwrap_or_else(|| "?".into()).into(),
            "folder" => moved_to(&r.detail),
            _ => Value::from("?"),
        };
        msg = msg.arg(p, v);
    }
    msg
}

/// Where a move of an account's folders went: the account folder, or the
/// photos folder when it went back to the older layout.
fn moved_to(detail: &Value) -> Value {
    let to = detail.get("to");
    to.and_then(|t| t.get("base"))
        .filter(|b| !b.is_null())
        .or_else(|| to.and_then(|t| t.get("photos")))
        .cloned()
        .unwrap_or(Value::from("?"))
}

/// The audit log: administrative actions and sign-ins, newest first.
#[utoipa::path(get, path = "/api/v1/audit", tag = "audit", params(AuditQuery),
    responses((status = 200, body = AuditPage), (status = 401, body = Problem), (status = 403, body = Problem),
        (status = 422, body = Problem)),
    security(("session" = [])))]
pub async fn list_audit(
    State(state): State<AppState>,
    _admin: Admin,
    ApiQuery(q): ApiQuery<AuditQuery>,
) -> ApiResult<Json<AuditPage>> {
    let limit = q.limit.unwrap_or(100).clamp(1, 500);
    let mut err = ApiError::new(StatusCode::UNPROCESSABLE_ENTITY, "validation.failed");
    let actions = match q.action.as_deref().map(AuditAction::parse_list) {
        None => Vec::new(),
        Some(Some(list)) => list,
        Some(None) => {
            err = err.field("action", "value.invalid");
            Vec::new()
        }
    };
    let since = match q.since.as_deref().map(parse_rfc3339) {
        None => None,
        Some(Some(at)) => Some(at),
        Some(None) => {
            err = err.field("since", "value.invalid");
            None
        }
    };
    if !err.fields.is_empty() {
        return Err(err);
    }
    let (rows, names) = state
        .db(move |c| {
            let r = c.reader()?;
            let rows = r.audit_log(&AuditFilter {
                account: q.account.map(AccountId::new),
                actions: &actions,
                actor: q.actor.map(UserId::new),
                acting_as: q.acting_as.map(UserId::new),
                person: q.person.map(UserId::new),
                acting: q.acting,
                since,
                before: q.before.map(AuditId::new),
                limit,
            })?;
            let names: Names = r
                .users()?
                .into_iter()
                .map(|u| (u.id.get(), (u.username, u.display_name)))
                .collect();
            Ok((rows, names))
        })
        .await?;
    let next_before = (rows.len() == limit)
        .then(|| rows.last().map(|r| r.id.to_string()))
        .flatten();
    Ok(Json(AuditPage {
        items: rows
            .into_iter()
            .map(|r| {
                let msg = audit_message(&r, &names);
                AuditEntryView {
                    id: r.id.to_string(),
                    at: rfc3339(r.at),
                    actor_user_id: r.actor_user.map(|u| u.to_string()),
                    actor_token_id: r.actor_token.map(|t| t.to_string()),
                    actor_name: r.actor_name,
                    acting_as_user_id: r.acting_as_user.map(|u| u.to_string()),
                    acting_as_name: r.acting_as_name,
                    action: r.action,
                    target_type: r.target_type,
                    target_id: r.target_id.map(|t| t.to_string()),
                    account_id: r.account.map(|a| a.to_string()),
                    ip: r.ip,
                    detail: r.detail,
                    message: msg.message,
                    args: msg.args,
                }
            })
            .collect(),
        next_before,
    }))
}

/// Which notifications to list.
#[derive(Debug, Deserialize, IntoParams)]
#[serde(deny_unknown_fields)]
#[into_params(parameter_in = Query)]
pub struct NotificationQuery {
    /// `all` (default) or `needs_action`.
    pub filter: Option<String>,
    /// At most this many (1 to 500, default 100).
    pub limit: Option<usize>,
}

/// The account a notification is about.
#[derive(Debug, Serialize, ToSchema)]
pub struct NotificationAccount {
    pub id: String,
    pub name: String,
}

/// Where a notification's action leads.
#[derive(Debug, Serialize, ToSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum NotificationLink {
    Account {
        #[serde(rename = "accountId")]
        account_id: String,
    },
    System {
        /// `network`, `security`, `storage` or `notifications`.
        section: String,
    },
    About,
    /// The administrators' overview, at a section.
    Overview {
        /// `storage`.
        section: String,
    },
    /// The vault page (Settings and administration › Vault).
    Vault,
}

/// A notification. `title` and `body` are English message keys whose
/// placeholders `args` fills (it includes `account`, the account's name,
/// when there is one); `code` is for program logic.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct NotificationView {
    pub id: String,
    /// `account.needs_reauth`, `tls.expiring`, `network.change_failed`, …
    pub code: String,
    pub title: String,
    pub body: Option<String>,
    #[schema(value_type = Object)]
    pub args: serde_json::Map<String, Value>,
    /// `info`, `success`, `warning` or `error`.
    pub severity: String,
    /// Needs a person to do something (counted on the bell).
    pub needs_action: bool,
    pub created_at: String,
    pub read_at: Option<String>,
    pub account: Option<NotificationAccount>,
    pub link: Option<NotificationLink>,
}

/// The notification centre.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct NotificationList {
    /// Unread items that need action first, oldest first; then the rest,
    /// newest first.
    pub items: Vec<NotificationView>,
    pub unread_count: u64,
    /// Unread items that need action (the number on the bell).
    pub needs_action_count: u64,
}

fn needs_action(code: &str, args: &serde_json::Map<String, Value>) -> bool {
    // A disk running low: only under 7 days.
    if code == crate::storage::RUNNING_LOW {
        return crate::storage::audience_of(args).1 == "week";
    }
    matches!(
        code,
        "account.needs_reauth"
            | "account.deletions_held"
            | "shared_album.deletions_held"
            | "account.folder_move_failed"
            | "files.deletions_held"
            | "sync.failed"
            | "tls.expiring"
            | "tls.reload_failed"
            | "network.change_failed"
    )
}

fn link(
    code: &str,
    account: Option<AccountId>,
    args: &serde_json::Map<String, Value>,
) -> Option<NotificationLink> {
    if code == crate::storage::RUNNING_LOW {
        return Some(match crate::storage::audience_of(args).0 {
            "owner" => NotificationLink::Vault,
            _ => NotificationLink::Overview {
                section: "storage".into(),
            },
        });
    }
    if code.starts_with("tls.") || code.starts_with("network.") {
        return Some(NotificationLink::System {
            section: "network".into(),
        });
    }
    if code.starts_with("update.") || code.starts_with("upgrade.") {
        return Some(NotificationLink::About);
    }
    account.map(|a| NotificationLink::Account {
        account_id: a.to_string(),
    })
}

/// The account a notification names: its name and its owner's name.
pub(crate) struct Named {
    pub name: String,
    pub owner: String,
}

/// The names of the accounts some notifications are about.
pub(crate) fn names_of(
    r: &icv_catalog::Reader<'_>,
    accounts: impl Iterator<Item = AccountId>,
) -> icv_catalog::Result<HashMap<AccountId, Named>> {
    let mut names: HashMap<AccountId, Named> = HashMap::new();
    for a in accounts {
        if names.contains_key(&a) {
            continue;
        }
        if let Some(acc) = r.account(a)? {
            let owner = match acc.owner {
                Some(o) => r.user(o)?.map(|u| u.display_name).unwrap_or_default(),
                None => String::new(),
            };
            names.insert(
                a,
                Named {
                    name: acc.display_name,
                    owner,
                },
            );
        }
    }
    Ok(names)
}

/// A stored notification as the website sees it.
pub(crate) fn view_of(
    n: icv_catalog::Notification,
    names: &HashMap<AccountId, Named>,
) -> NotificationView {
    let named = n.account.and_then(|a| names.get(&a));
    let text = notice(&n.kind, &n.payload, named);
    NotificationView {
        id: n.id.to_string(),
        needs_action: needs_action(&n.kind, &text.args),
        severity: n.severity,
        created_at: rfc3339(n.created_at),
        read_at: rfc3339_opt(n.read_at),
        account: n.account.map(|a| NotificationAccount {
            id: a.to_string(),
            name: named.map(|x| x.name.clone()).unwrap_or_default(),
        }),
        link: link(&n.kind, n.account, &text.args),
        code: n.kind,
        title: text.title,
        body: text.body,
        args: text.args,
    }
}

/// The text of a stored notification: as stored, or (for kinds stored
/// with data only) made from the data.
fn notice(code: &str, payload: &Value, account: Option<&Named>) -> Notice {
    let mut n = Notice::from_value(payload).unwrap_or_else(|| match code {
        "account.needs_reauth" => Notice::new(m::NOTE_REAUTH_TITLE, Some(m::NOTE_REAUTH_BODY)),
        "account.deletions_held" => Notice::new(m::NOTE_HELD_TITLE, Some(m::NOTE_HELD_BODY)).arg(
            "count",
            payload.get("due").cloned().unwrap_or(Value::from(0)),
        ),
        "files.deletions_held" => Notice::new(m::NOTE_HELD_TITLE, Some(m::NOTE_FILES_HELD_BODY))
            .arg(
                "count",
                payload.get("due").cloned().unwrap_or(Value::from(0)),
            ),
        // No album name: administrators who do not see the account get
        // it too.
        "shared_album.deletions_held" => {
            let whole = payload.get("whole").and_then(Value::as_bool) == Some(true);
            Notice::new(
                m::NOTE_HELD_TITLE,
                Some(if whole {
                    m::NOTE_SHARED_GONE_BODY
                } else {
                    m::NOTE_SHARED_HELD_BODY
                }),
            )
            .arg(
                "count",
                payload.get("items").cloned().unwrap_or(Value::from(0)),
            )
        }
        "account.folder_moved" => {
            Notice::new(m::NOTE_FOLDER_MOVED_TITLE, Some(m::NOTE_FOLDER_MOVED_BODY))
                .arg("folder", moved_to(payload))
        }
        "account.folder_move_failed" => {
            let reason = payload.get("reason").and_then(Value::as_str).unwrap_or("");
            let stuck = payload
                .get("stuck")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let body = match reason {
                _ if stuck => m::NOTE_FOLDER_STUCK,
                "target_exists" => m::NOTE_FOLDER_TARGET_EXISTS,
                "cross_device" => m::NOTE_FOLDER_CROSS_DEVICE,
                "symlink" => m::NOTE_FOLDER_SYMLINK,
                "name_taken" => m::NOTE_FOLDER_NAME_TAKEN,
                "source_missing" => m::NOTE_FOLDER_SOURCE_MISSING,
                "target_in_use" => m::NOTE_FOLDER_TARGET_IN_USE,
                _ => m::NOTE_FOLDER_IO,
            };
            let args = payload.get("args");
            let get = |k: &str| {
                args.and_then(|a| a.get(k))
                    .cloned()
                    .unwrap_or(Value::from("?"))
            };
            Notice::new(m::NOTE_FOLDER_NOT_MOVED_TITLE, Some(body))
                .arg("path", get("path"))
                .arg("name", get("name"))
                .arg("reason", reason)
        }
        _ => Notice::new(m::NOTE_OTHER_TITLE, None),
    });
    if let Some(a) = account {
        n = n.arg("account", a.name.as_str());
        if !n.args.contains_key("owner") {
            n = n.arg("owner", a.owner.as_str());
        }
    }
    // Whatever a stored text still lacks shows as its placeholder name.
    for p in n.missing() {
        n = n.arg(&p, "?");
    }
    n
}

/// The own notifications.
#[utoipa::path(get, path = "/api/v1/notifications", tag = "notifications", params(NotificationQuery),
    responses((status = 200, body = NotificationList), (status = 401, body = Problem)),
    security(("session" = [])))]
pub async fn list_notifications(
    State(state): State<AppState>,
    SignedIn(s): SignedIn,
    ApiQuery(q): ApiQuery<NotificationQuery>,
) -> ApiResult<Json<NotificationList>> {
    let only_action = match q.filter.as_deref() {
        None | Some("all") => false,
        Some("needs_action") => true,
        Some(_) => return Err(ApiError::validation("filter", "value.invalid")),
    };
    let limit = q.limit.unwrap_or(100).clamp(1, 500);
    let user = s.user.id;
    let (rows, names) = state
        .db(move |c| {
            let r = c.reader()?;
            let rows = r.notifications(user, false, None, limit)?;
            let names = names_of(&r, rows.iter().filter_map(|n| n.account))?;
            Ok((rows, names))
        })
        .await?;
    let mut items: Vec<NotificationView> = rows.into_iter().map(|n| view_of(n, &names)).collect();
    let waiting = |n: &NotificationView| n.needs_action && n.read_at.is_none();
    let unread = items.iter().filter(|n| n.read_at.is_none()).count() as u64;
    let action = items.iter().filter(|n| waiting(n)).count() as u64;
    // Items come newest first; waiting ones go first, oldest first.
    let (mut first, rest): (Vec<_>, Vec<_>) = items.drain(..).partition(waiting);
    first.reverse();
    items = first.into_iter().chain(rest).collect();
    if only_action {
        items.retain(|n| n.needs_action);
    }
    Ok(Json(NotificationList {
        items,
        unread_count: unread,
        needs_action_count: action,
    }))
}

/// Marks one of the own notifications read.
#[utoipa::path(post, path = "/api/v1/notifications/{id}/read", tag = "notifications",
    params(("id" = String, Path)),
    responses((status = 204), (status = 404, body = Problem)),
    security(("session" = []), ("csrf" = [])))]
pub async fn mark_notification_read(
    State(state): State<AppState>,
    SignedIn(s): SignedIn,
    ApiPath(id): ApiPath<String>,
) -> ApiResult<StatusCode> {
    let id = NotificationId::new(parse_id("id", &id).map_err(|_| ApiError::not_found())?);
    let user = s.user.id;
    let now = state.now_ms();
    let found = state
        .db(move |c| {
            // Only the user's own: the newest of theirs at or below the id.
            let mine = c.reader()?.notifications(
                user,
                false,
                Some(NotificationId::new(id.get() + 1)),
                1,
            )?;
            if mine.first().map(|n| n.id) != Some(id) {
                return Ok(false);
            }
            c.writer()?
                .mark_notifications_read(user, Some(&[id]), now)?;
            Ok(true)
        })
        .await?;
    if found {
        Ok(StatusCode::NO_CONTENT)
    } else {
        Err(ApiError::not_found())
    }
}

/// Marks all own notifications read.
#[utoipa::path(post, path = "/api/v1/notifications/read-all", tag = "notifications",
    responses((status = 204), (status = 401, body = Problem)),
    security(("session" = []), ("csrf" = [])))]
pub async fn mark_all_notifications_read(
    State(state): State<AppState>,
    SignedIn(s): SignedIn,
) -> ApiResult<StatusCode> {
    let user = s.user.id;
    let now = state.now_ms();
    state
        .db(move |c| c.writer()?.mark_notifications_read(user, None, now))
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

/// An account that needs attention.
#[derive(Debug, Serialize, ToSchema)]
pub struct AttentionAccount {
    pub id: String,
    pub name: String,
    /// `needs_reauth` or `error`.
    pub status: String,
}

/// An account in mirror mode waiting for a decision about deletions.
#[derive(Debug, Serialize, ToSchema)]
pub struct HeldAccount {
    pub id: String,
    pub name: String,
}

/// An account whose folders did not move (or stopped half way).
#[derive(Debug, Serialize, ToSchema)]
pub struct FolderAttention {
    pub id: String,
    pub name: String,
    /// `failed` (it syncs in its old place) or `stuck` (it does not sync
    /// until a person looks).
    pub state: String,
    /// Why: `target_exists`, `cross_device`, `symlink`, `name_taken`,
    /// `source_missing`, `target_in_use`, `io` or `undo_failed`.
    pub reason: Option<String>,
}

/// A newer release to remind administrators of.
#[derive(Debug, Serialize, ToSchema)]
pub struct AvailableUpdate {
    pub version: String,
}

/// What needs the signed-in user's attention, for the badges.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Attention {
    /// Accounts the user may act on (administrators: all; users: those
    /// they own) that need signing in again or stopped after errors.
    pub accounts: Vec<AttentionAccount>,
    /// Administrators: system warnings (network problems, a certificate
    /// about to expire). Others: 0.
    pub system_warnings: u64,
    /// Administrators: a newer release to remind of (not skipped, not
    /// postponed), if any.
    pub update: Option<AvailableUpdate>,
    /// Accounts the user may act on whose deletions are held in mirror
    /// mode.
    pub held: Vec<HeldAccount>,
    /// Accounts the user may act on whose folders did not move (until the
    /// notice is put away) or stopped half way.
    pub folders: Vec<FolderAttention>,
    /// Administrators: disks that will be full in under 7 days at the
    /// pace of the last 30 days, as of the last look at the disks. Others:
    /// empty.
    pub storage: Vec<DiskAttention>,
}

/// A disk that will be full soon.
#[derive(Debug, Serialize, ToSchema)]
pub struct DiskAttention {
    /// The disk's first path (as its notice names it).
    pub path: String,
    pub paths: Vec<String>,
    /// Whole days until it is full.
    pub days: i64,
}

/// What needs attention, for the navigation's badges.
#[utoipa::path(get, path = "/api/v1/attention", tag = "notifications",
    responses((status = 200, body = Attention), (status = 401, body = Problem)),
    security(("session" = [])))]
pub async fn get_attention(
    State(state): State<AppState>,
    SignedIn(s): SignedIn,
) -> ApiResult<Json<Attention>> {
    let admin = s.user.role.is_admin();
    let user = s.user.id;
    let (accounts, files_held) = state
        .db(move |c| {
            let r = c.reader()?;
            let list = if admin {
                r.accounts()?
            } else {
                let mut out = Vec::new();
                for id in r.owned_accounts(user)? {
                    if let Some(a) = r.account(id)? {
                        out.push(a);
                    }
                }
                out
            };
            // Mirror mode's holds of files count as holds too.
            let mut held = std::collections::HashSet::new();
            let mut moves = Vec::new();
            for a in &list {
                if r.files_config(a.id)?.is_some_and(|f| f.held_at.is_some()) {
                    held.insert(a.id);
                }
                if let Some(m) = r.latest_folder_move(a.id)?.filter(|m| {
                    m.state == icv_catalog::MoveState::Stuck
                        || (m.state == icv_catalog::MoveState::Failed && m.dismissed_at.is_none())
                }) {
                    moves.push(FolderAttention {
                        id: a.id.to_string(),
                        name: a.display_name.clone(),
                        state: m.state.as_str().into(),
                        reason: m.reason,
                    });
                }
            }
            Ok((list, (held, moves)))
        })
        .await?;
    let (files_held, folders) = files_held;
    let system_warnings = if admin {
        let snap = state.network().snapshot();
        let cert = snap
            .certificate
            .as_ref()
            .is_some_and(|c| c.days_left <= state.options().certificate_warning_days);
        snap.problems.len() as u64 + u64::from(cert)
    } else {
        0
    };
    let update = if admin {
        crate::updates::check_if_due(&state).await;
        crate::updates::reminder(&state)
            .await
            .map(|version| AvailableUpdate { version })
    } else {
        None
    };
    let storage = if admin {
        crate::storage::urgent(&state)
            .await
            .into_iter()
            .map(|d| DiskAttention {
                path: d.paths.first().cloned().unwrap_or_default(),
                paths: d.paths,
                days: d.days,
            })
            .collect()
    } else {
        Vec::new()
    };
    let held = accounts
        .iter()
        .filter(|a| a.deletions_held_at.is_some() || files_held.contains(&a.id))
        .map(|a| HeldAccount {
            id: a.id.to_string(),
            name: a.display_name.clone(),
        })
        .collect();
    Ok(Json(Attention {
        accounts: accounts
            .into_iter()
            .filter(|a| {
                a.enabled && matches!(a.status, AccountStatus::NeedsReauth | AccountStatus::Error)
            })
            .map(|a| AttentionAccount {
                id: a.id.to_string(),
                name: a.display_name,
                status: a.status.as_str().to_owned(),
            })
            .collect(),
        system_warnings,
        update,
        held,
        folders,
        storage,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn entry(action: &str, detail: Value) -> AuditRecord {
        AuditRecord {
            id: AuditId::new(1),
            at: 0,
            actor_user: Some(UserId::new(1)),
            actor_token: None,
            actor_name: Some("ann".into()),
            acting_as_user: None,
            acting_as_name: None,
            action: action.into(),
            target_type: Some("account".into()),
            target_id: Some(1),
            account: Some(AccountId::new(1)),
            ip: None,
            detail,
        }
    }

    #[test]
    fn held_files_and_shared_albums_are_worded_as_such() {
        let names = Names::new();
        let cases = [
            (
                "deletions.dismiss",
                json!({"kept": 3}),
                m::AUDIT_DELETIONS_DISMISS,
            ),
            (
                "deletions.confirm",
                json!({"kept": 0}),
                m::AUDIT_DELETIONS_CONFIRM,
            ),
            (
                "deletions.dismiss",
                json!({"kept": 3, "what": "files"}),
                m::AUDIT_FILES_HELD_DISMISS,
            ),
            (
                "deletions.confirm",
                json!({"kept": 0, "what": "files"}),
                m::AUDIT_FILES_HELD_CONFIRM,
            ),
            (
                "deletions.dismiss",
                json!({"kept": 2, "what": "shared_album", "shared_album": 7, "whole": true}),
                m::AUDIT_SHARED_HELD_DISMISS,
            ),
            (
                "deletions.confirm",
                json!({"kept": 0, "what": "shared_album", "shared_album": 7, "whole": false}),
                m::AUDIT_SHARED_HELD_CONFIRM,
            ),
        ];
        for (action, detail, want) in cases {
            let msg = audit_message(&entry(action, detail.clone()), &names);
            assert_eq!(msg.message, want.text(), "{action} {detail}");
            assert_eq!(msg.args["actor"], "ann");
            assert!(msg.missing().is_empty(), "{action}: {:?}", msg.missing());
        }
    }
}
