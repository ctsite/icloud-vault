//! Notifications on their way: whatever lands in the catalog's
//! notification table (from the server, the engine or the catalog itself)
//! goes to its user's open event streams and to the external channels
//! the user chose, worded in the user's language when it is sent.
//!
//! The dispatcher reads the table from a position it keeps in the
//! catalog, so a restart neither repeats nor loses messages; one that
//! fails to go out is recorded with the reason and not retried. The
//! catalog never gives a notification's id out again, also once the
//! notification is gone with its user or account, so whatever is written
//! comes after the position.
//!
//! Who is told what:
//! * an account's problems (sign in again, held deletions, a sync that
//!   stopped): its owner and the administrators, in the notification
//!   centre always, outside it when they want account problems;
//! * finished syncs and first syncs: those who want sync reports;
//! * the system's (certificates, network): administrators, outside the
//!   centre when they want system notices.

use std::collections::{HashMap, HashSet};

use icv_catalog::{AccountId, NotificationId, RunKind, RunStatus, SyncRunId, UserId};
use serde_json::Value;

use crate::channels::{self, Outgoing};
use crate::i18n::{self, Lang};
use crate::messages::{self as m, Notice};
use crate::routes::activity::{NotificationView, names_of, view_of};
use crate::routes::views::{NotificationPreferences, StoredPreferences};
use crate::state::{AppState, Audience, ServerEvent};

/// Where the dispatcher is.
const CURSOR: &str = "notify.cursor";

/// A passkey was added to a person's sign-in (to them).
pub const PASSKEY_ADDED: &str = "security.passkey_added";
/// A person changed their own password and still has passkeys.
pub const PASSWORD_CHANGED: &str = "security.password_changed";
/// An administrator or the host set a person's password, and they still
/// have passkeys.
pub const PASSWORD_RESET: &str = "security.password_reset";

/// The notice of a passkey added for `user` (their display name).
pub fn passkey_added(user: &str, name: &str, host: &str) -> Notice {
    Notice::new(
        m::NOTE_PASSKEY_ADDED_TITLE,
        Some(m::NOTE_PASSKEY_ADDED_BODY),
    )
    .arg("user", user)
    .arg("name", name)
    .arg("host", host)
}

/// The notice that `count` passkeys still sign in as `user` after their
/// password was changed (or, with `reset`, set by someone else).
pub fn passkeys_kept(user: &str, count: usize, reset: bool) -> Notice {
    let title = if reset {
        m::NOTE_PASSWORD_RESET_TITLE
    } else {
        m::NOTE_PASSWORD_CHANGED_TITLE
    };
    let body = if count == 1 {
        m::NOTE_PASSKEY_KEPT_BODY
    } else {
        m::NOTE_PASSKEYS_KEPT_BODY
    };
    Notice::new(title, Some(body))
        .arg("user", user)
        .arg("count", count)
}

/// After a password was changed or set: tells the person, when passkeys
/// still sign in as them, how many and where to remove them. Returns how
/// many there are.
pub fn after_password_change(
    c: &icv_catalog::Catalog,
    user: &icv_catalog::User,
    reset: bool,
    now: i64,
) -> icv_catalog::Result<usize> {
    let count = c.reader()?.passkeys(user.id)?.len();
    if count > 0 {
        let mut w = c.writer()?;
        let notice = passkeys_kept(&user.display_name, count, reset);
        let kind = if reset {
            PASSWORD_RESET
        } else {
            PASSWORD_CHANGED
        };
        w.notify_user(user.id, kind, "info", &notice.to_value(), now)?;
    }
    Ok(count)
}

/// What a notification is about, for people's choices.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Category {
    AccountProblems,
    SyncReports,
    System,
    /// About the person's own sign-in (a passkey added, a password
    /// changed): always sent, to their own addresses only.
    Security,
}

pub fn category(kind: &str) -> Category {
    match kind {
        "sync.completed" | "sync.started" | "free_space.finished" => Category::SyncReports,
        k if k.starts_with("security.") => Category::Security,
        k if k.starts_with("tls.")
            || k.starts_with("network.")
            || k.starts_with("update.")
            || k.starts_with("upgrade.")
            || k.starts_with("storage.") =>
        {
            Category::System
        }
        _ => Category::AccountProblems,
    }
}

/// What a notification is about, from its code and arguments: a disk
/// running low is a system notice for administrators and an account
/// problem for the owners told of it.
pub fn category_of(code: &str, args: &serde_json::Map<String, Value>) -> Category {
    if code == crate::storage::RUNNING_LOW && crate::storage::audience_of(args).0 == "owner" {
        return Category::AccountProblems;
    }
    category(code)
}

fn wants(p: &NotificationPreferences, c: Category) -> bool {
    match c {
        Category::AccountProblems => p.account_problems,
        Category::SyncReports => p.sync_reports,
        Category::System => p.system,
        Category::Security => true,
    }
}

fn prefs_of(u: &icv_catalog::User) -> NotificationPreferences {
    serde_json::from_value::<StoredPreferences>(u.preferences.clone())
        .unwrap_or_default()
        .notifications
}

/// Where the dispatcher starts: where it stopped, or on the first start
/// the newest notification already there (which is not sent), kept at
/// once. The server settles it before it can be reached and before
/// anything in it can write a notification, so whatever is written once
/// it runs goes out, even before the dispatcher's first round.
pub(crate) fn starting_point(
    c: &icv_catalog::Catalog,
    now: i64,
) -> icv_catalog::Result<NotificationId> {
    if let Some(at) = c.reader()?.server_state::<i64>(CURSOR)? {
        return Ok(NotificationId::new(at));
    }
    let latest = c.reader()?.latest_notification_id()?;
    c.writer()?.set_server_state(CURSOR, &latest.get(), now)?;
    Ok(latest)
}

/// Sends what arrives in the notification table after `cursor` (see
/// [`starting_point`]) on, until shutdown.
pub(crate) async fn dispatch_loop(state: AppState, mut cursor: NotificationId) {
    let stop = state.inner.stop.clone();
    let mut tick = tokio::time::interval(state.options().notify_interval);
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        tokio::select! {
            _ = tick.tick() => {}
            () = stop.cancelled() => return,
        }
        let after = cursor;
        let Ok((rows, names)) = state
            .db(move |c| {
                let r = c.reader()?;
                let rows = r.notifications_after(after, 100)?;
                let names = names_of(&r, rows.iter().filter_map(|(_, n)| n.account))?;
                Ok((rows, names))
            })
            .await
        else {
            continue;
        };
        if rows.is_empty() {
            continue;
        }
        // One message per place: the same text for several people at a
        // shared address goes there once.
        let mut sent = HashSet::new();
        for (user, n) in rows {
            let id = n.id;
            let view = view_of(n, &names);
            state.publish(ServerEvent {
                audience: Audience::User(user),
                event: "notification".into(),
                data: serde_json::to_value(&view).unwrap_or(Value::Null),
            });
            deliver(&state, user, &view, &mut sent).await;
            cursor = id;
            let now = state.now_ms();
            let _ = state
                .db(move |c| c.writer()?.set_server_state(CURSOR, &id.get(), now))
                .await;
        }
    }
}

/// Sends notifications that changed (marked read when what they asked for
/// was done) to their users' event streams again.
pub(crate) async fn republish(state: &AppState, changed: Vec<(UserId, NotificationId)>) {
    if changed.is_empty() {
        return;
    }
    let Ok((rows, names)) = state
        .db(move |c| {
            let r = c.reader()?;
            let mut rows = Vec::new();
            for (user, id) in changed {
                if let Some(n) = r.notification(user, id)? {
                    rows.push((user, n));
                }
            }
            let names = names_of(&r, rows.iter().filter_map(|(_, n)| n.account))?;
            Ok((rows, names))
        })
        .await
    else {
        return;
    };
    for (user, n) in rows {
        let view = view_of(n, &names);
        state.publish(ServerEvent {
            audience: Audience::User(user),
            event: "notification".into(),
            data: serde_json::to_value(&view).unwrap_or(Value::Null),
        });
    }
}

/// The language messages to `user` are written in.
async fn language_of(state: &AppState, u: &icv_catalog::User) -> Lang {
    if let Some(l) = u.locale.as_deref() {
        return Lang::of(Some(l));
    }
    let default: Option<String> = state
        .db(|c| {
            Ok(c.reader()?
                .setting::<serde_json::Value>("instance")?
                .and_then(|v| {
                    v.get("default_locale")
                        .and_then(Value::as_str)
                        .map(str::to_owned)
                }))
        })
        .await
        .ok()
        .flatten();
    Lang::of(default.as_deref())
}

/// How messages leave the server now.
pub(crate) async fn send_context(state: &AppState) -> channels::SendContext {
    let instance = crate::routes::settings::instance_name(state)
        .await
        .unwrap_or_else(|_| crate::routes::settings::DEFAULT_NAME.into());
    let o = state.options();
    let stand_in = o
        .channel_stand_in
        .as_ref()
        .filter(|_| cfg!(debug_assertions));
    channels::SendContext {
        timeout: o.channel_timeout,
        instance,
        telegram_api: stand_in.map_or_else(
            || channels::TELEGRAM_API.to_owned(),
            |s| s.telegram_api.clone(),
        ),
        smtp_tls: match stand_in.filter(|s| !s.smtp_roots.is_empty()) {
            Some(s) => {
                let mut roots = rustls::RootCertStore::empty();
                for c in &s.smtp_roots {
                    let _ = roots.add(c.clone());
                }
                Ok(crate::smtp::tls_config_with_roots(roots))
            }
            None => channels::system_smtp_tls(),
        },
    }
}

/// What the generic webhook channel posts about a notification.
fn webhook_data(
    id: &str,
    view: &NotificationView,
    user: &icv_catalog::User,
    lang: Lang,
    title: &str,
    body: Option<&str>,
) -> Value {
    serde_json::json!({
        "id": id,
        "type": "notification",
        "createdAt": view.created_at,
        "user": { "id": user.id.to_string(), "username": user.username },
        "notification": {
            "id": view.id,
            "code": view.code,
            "severity": view.severity,
            "language": lang.tag(),
            "title": title,
            "body": body,
            "message": { "title": view.title, "body": view.body, "args": view.args },
            "account": view.account,
        },
    })
}

/// Sends a notification to the user's external channels. `sent` holds the
/// places and texts already sent in this round.
async fn deliver(
    state: &AppState,
    user: UserId,
    view: &NotificationView,
    sent: &mut HashSet<(i64, String, String)>,
) {
    let found = state
        .db(move |c| {
            let r = c.reader()?;
            Ok((r.user(user)?, r.channels()?, r.channel_subscriptions(user)?))
        })
        .await;
    let Ok((Some(u), channels, subs)) = found else {
        return;
    };
    if u.disabled || !wants(&prefs_of(&u), category_of(&view.code, &view.args)) {
        return;
    }
    let lang = language_of(state, &u).await;
    let (title, body) = i18n::render(lang, &view.title, view.body.as_deref(), &view.args);
    let priority = match view.severity.as_str() {
        "error" => 4,
        "warning" => 4,
        _ => 3,
    };
    let tags = match view.severity.as_str() {
        "error" => "rotating_light",
        "warning" => "warning",
        "success" => "white_check_mark",
        _ => "information_source",
    };
    let notification = view.id.parse::<i64>().ok().map(NotificationId::new);
    let cx = send_context(state).await;
    let message_id = format!("ntf_{}", view.id);
    // Notices about the person's own sign-in go only where only they read.
    let personal = category_of(&view.code, &view.args) == Category::Security;
    for ch in channels.into_iter().filter(|c| c.enabled) {
        let Ok(cfg) = channels::open(state.keys(), &ch) else {
            continue;
        };
        let sub = subs.iter().find(|s| s.channel == ch.id);
        let address = if personal {
            channels::own_address(&cfg, sub)
        } else {
            channels::address_for(&cfg, sub)
        };
        let Some(address) = address else {
            continue;
        };
        // The webhook gets each person's copy (it says whose it is).
        if !matches!(cfg, channels::Config::Webhook(_)) {
            let text = format!("{title}\n{}", body.as_deref().unwrap_or(""));
            if !sent.insert((ch.id.get(), address.clone(), text)) {
                continue;
            }
        }
        let msg = Outgoing {
            title: &title,
            body: body.as_deref().unwrap_or(""),
            priority,
            tags,
            id: &message_id,
            data: webhook_data(&message_id, view, &u, lang, &title, body.as_deref()),
        };
        let r = channels::send(&cx, &cfg, &address, &msg).await;
        let (ok, error) = match &r {
            Ok(()) => (true, None),
            Err(e) => (false, Some(e.clone())),
        };
        if let Err(e) = &r {
            tracing::warn!(channel = ch.id.get(), error = %e, "a notification could not be sent");
        }
        let (cid, now) = (ch.id, state.now_ms());
        let _ = state
            .db(move |c| {
                c.writer()?.record_channel_delivery(
                    notification,
                    cid,
                    Some(user),
                    false,
                    ok,
                    1,
                    error.as_deref(),
                    now,
                )
            })
            .await;
    }
}

/// Sends a test message to one person through one channel; the error is
/// technical English (`no address` when there is nowhere to send it). A
/// test goes to the person's address even when they turned the channel
/// off, so they can try before turning it on; an administrator's test of
/// email without an address of theirs goes to the sender's address.
pub async fn send_test(
    state: &AppState,
    channel: icv_catalog::ChannelId,
    user: UserId,
    admin: bool,
) -> Result<(), String> {
    let found = state
        .db(move |c| {
            let r = c.reader()?;
            let sub = r
                .channel_subscriptions(user)?
                .into_iter()
                .find(|s| s.channel == channel);
            Ok((r.channel(channel)?, r.user(user)?, sub))
        })
        .await
        .map_err(|e| e.code.to_owned())?;
    let (Some(ch), Some(u), sub) = found else {
        return Err("no such channel".into());
    };
    let cfg = channels::open(state.keys(), &ch).map_err(|e| e.code.to_owned())?;
    let address = sub
        .as_ref()
        .and_then(|s| s.address.clone())
        .or_else(|| cfg.default_address())
        .or_else(|| match &cfg {
            channels::Config::Email(e) if admin => Some(e.from.clone()),
            _ => None,
        })
        .ok_or_else(|| "no address".to_owned())?;
    let lang = language_of(state, &u).await;
    let cx = send_context(state).await;
    let n = Notice::new(m::NOTE_TEST_TITLE, Some(m::NOTE_TEST_BODY))
        .arg("instance", cx.instance.clone());
    let (title, body) = i18n::render(lang, &n.title, n.body.as_deref(), &n.args);
    let id = format!("test_{}", crate::util::random_alphanumeric(16));
    let msg = Outgoing {
        title: &title,
        body: body.as_deref().unwrap_or(""),
        priority: 3,
        tags: "test_tube",
        id: &id,
        data: serde_json::json!({
            "id": id,
            "type": "notification.test",
            "createdAt": crate::util::rfc3339(state.now_ms()),
            "user": { "id": u.id.to_string(), "username": u.username },
            "notification": {
                "code": "channel.test",
                "severity": "info",
                "language": lang.tag(),
                "title": title,
                "body": body,
                "message": { "title": n.title, "body": n.body, "args": n.args },
            },
        }),
    };
    let r = channels::send(&cx, &cfg, &address, &msg).await;
    let now = state.now_ms();
    let err = r.as_ref().err().cloned();
    let _ = state
        .db(move |c| {
            c.writer()?.record_channel_delivery(
                None,
                channel,
                Some(user),
                true,
                err.is_none(),
                1,
                err.as_deref(),
                now,
            )
        })
        .await;
    r
}

/// Codes of failed runs that someone has to look at (others clear by
/// themselves, or have their own notice).
fn alerting(code: &str) -> bool {
    matches!(
        code,
        "sync.paused_failures"
            | "sync.disk_full"
            | "sync.write_failed"
            | "sync.config_invalid"
            | "sync.session_rejected"
    )
}

/// After a run: tells those who want it that it finished, and the owner
/// and the administrators when it stopped on a problem they must solve.
pub(crate) async fn after_run(state: &AppState, account: AccountId, run: SyncRunId, ok: bool) {
    // What the sync wrote or removed counts for the disks' forecast.
    crate::storage::nudge(state);
    let found = state
        .db(move |c| {
            let r = c.reader()?;
            Ok((r.sync_run(run)?, r.account(account)?, r.users()?))
        })
        .await;
    let Ok((Some(run), Some(acct), users)) = found else {
        return;
    };
    let now = state.now_ms();
    if ok && run.kind != RunKind::DryRun && run.status == RunStatus::Succeeded {
        let apply = &run.counts["apply"];
        let n = Notice::new(m::NOTE_SYNC_DONE_TITLE, Some(m::NOTE_SYNC_DONE_BODY))
            .arg("added", apply["assets_new"].as_u64().unwrap_or(0))
            .arg("updated", apply["assets_changed"].as_u64().unwrap_or(0));
        let payload = n.to_value();
        let recipients: Vec<UserId> = users
            .iter()
            .filter(|u| !u.disabled && (u.role.is_admin() || Some(u.id) == acct.owner))
            .filter(|u| prefs_of(u).sync_reports)
            .map(|u| u.id)
            .collect();
        let _ = state
            .db(move |c| {
                let mut w = c.writer()?;
                for u in recipients {
                    w.notify_user_about(u, "sync.completed", "success", account, &payload, now)?;
                }
                Ok(())
            })
            .await;
        return;
    }
    let Some(code) = run.error_code.clone().filter(|c| alerting(c)) else {
        return;
    };
    let failures = run.counts["downloads"]["failed"].as_u64().unwrap_or(0);
    let n = match code.as_str() {
        "sync.paused_failures" => {
            Notice::new(m::NOTE_SYNC_FAILED_TITLE, Some(m::NOTE_SYNC_FAILED_BODY)).arg(
                "failures",
                run.error_args["failures"].as_u64().unwrap_or(failures),
            )
        }
        "sync.disk_full" => {
            Notice::new(m::NOTE_SYNC_FAILED_TITLE, Some(m::NOTE_SYNC_DISK_FULL_BODY))
                .arg(
                    "freeBytes",
                    crate::backup::free_bytes(std::path::Path::new(&acct.backup_dir)).unwrap_or(0),
                )
                .arg("failures", failures.max(1))
        }
        other => Notice::new(m::NOTE_SYNC_STOPPED_TITLE, Some(m::of_code(other))),
    };
    let payload = n.to_value();
    let _ = state
        .db(move |c| {
            c.writer()?
                .notify_account(account, "sync.failed", "error", &payload, now)
        })
        .await;
}

/// The account was linked: the administrators other than the one who
/// linked it, if they want sync reports, hear of its first sync.
pub(crate) async fn first_sync(state: &AppState, account: AccountId, by: UserId, owner: String) {
    let Ok(users) = state.db(|c| c.reader()?.users()).await else {
        return;
    };
    let payload = Notice::new(m::NOTE_SYNC_STARTED_TITLE, Some(m::NOTE_SYNC_STARTED_BODY))
        .arg("owner", owner)
        .to_value();
    let recipients: HashMap<UserId, ()> = users
        .iter()
        .filter(|u| !u.disabled && u.role.is_admin() && u.id != by && prefs_of(u).sync_reports)
        .map(|u| (u.id, ()))
        .collect();
    let now = state.now_ms();
    let _ = state
        .db(move |c| {
            let mut w = c.writer()?;
            for u in recipients.keys() {
                w.notify_user_about(*u, "sync.started", "info", account, &payload, now)?;
            }
            Ok(())
        })
        .await;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn categories() {
        assert_eq!(category("account.needs_reauth"), Category::AccountProblems);
        assert_eq!(category("sync.failed"), Category::AccountProblems);
        assert_eq!(category("sync.completed"), Category::SyncReports);
        assert_eq!(category("tls.expiring"), Category::System);
        assert_eq!(category("free_space.finished"), Category::SyncReports);
        assert_eq!(category("free_space.partial"), Category::AccountProblems);
        let args = |audience: &str| {
            serde_json::json!({ "audience": audience, "threshold": "month" })
                .as_object()
                .cloned()
                .unwrap()
        };
        assert_eq!(
            category_of("storage.running_low", &args("administrators")),
            Category::System
        );
        assert_eq!(
            category_of("storage.running_low", &args("owner")),
            Category::AccountProblems
        );
    }
}
