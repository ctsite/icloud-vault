//! The list of message keys the server can send, checked in as
//! `messages.json` for the website's translation check. A new or changed
//! message shows up in review as a change of that file.
//!
//! To update it: `ICV_UPDATE_MESSAGES=1 cargo test -p icv-server --test messages`.

use std::path::Path;

use icv_server::error::key_of;
use icv_server::messages::{self, ALL};

#[test]
fn the_checked_in_list_matches_the_messages() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("messages.json");
    let want = messages::catalog_json();
    if std::env::var_os("ICV_UPDATE_MESSAGES").is_some() {
        std::fs::write(&path, &want).unwrap();
        return;
    }
    let have = std::fs::read_to_string(&path).unwrap_or_default();
    assert!(
        have == want,
        "{} is out of date; run ICV_UPDATE_MESSAGES=1 cargo test -p icv-server --test messages",
        path.display()
    );
    let parsed: serde_json::Value = serde_json::from_str(&have).unwrap();
    let keys: Vec<&str> = parsed
        .as_array()
        .unwrap()
        .iter()
        .map(|m| m["message"].as_str().unwrap())
        .collect();
    for k in ALL {
        assert!(keys.contains(&k.text()), "{:?} missing", k.text());
    }
}

/// Every error code the server answers with has its own message.
#[test]
fn every_error_code_has_a_message() {
    let codes = [
        "auth.unauthenticated",
        "auth.forbidden",
        "auth.invalid_credentials",
        "auth.locked",
        "auth.account_disabled",
        "auth.totp_invalid",
        "auth.recovery_code_invalid",
        "auth.password_incorrect",
        "auth.reauth_required",
        "auth.elevation_required",
        "auth.password_change_required",
        "auth.totp_enrollment_required",
        "auth.token_not_accepted",
        "auth.token_invalid",
        "csrf.invalid",
        "setup.code_invalid",
        "setup.code_required",
        "setup.already_complete",
        "validation.failed",
        "account.freeing_space",
        "files.remove_forbidden",
        "files.trash_forbidden",
        "files.zip_large",
        "files.no_preview",
        "files.unavailable",
        "files.icloud_busy",
        "files.folder_fixed",
        "free_space.not_owner",
        "free_space.mirror_mode",
        "free_space.account_disabled",
        "free_space.needs_reauth",
        "free_space.range_invalid",
        "free_space.count_mismatch",
        "free_space.empty",
        "free_space.too_many",
        "free_space.run_active",
        "free_space.retry_nothing",
        "free_space.started",
        "free_space.counting_down",
        "free_space.not_running",
        "totp.not_enabled",
        "totp.already_enabled",
        "totp.setup_expired",
        "user.super_admin_protected",
        "user.last_admin",
        "user.cannot_change_self",
        "tls.certificate_invalid",
        "network.apply_failed",
        "network.not_packaged",
        "network.ports_unsupported",
        "network.manager_unreachable",
        "network.manager_busy",
        "network.ports_unchanged",
        "network.port_unavailable",
        "network.nas_port_in_use",
        "network.nas_port_reserved",
        "events.too_many_streams",
        "request.method_not_allowed",
        "request.invalid_json",
        "request.unsupported_media_type",
        "request.too_large",
        "not_found",
        "conflict",
        "rate_limited",
        "server.unavailable",
        "update.version_unavailable",
        "upgrade.manual_only",
        "upgrade.in_progress",
        "upgrade.folders_moving",
        "upgrade.runner_unreachable",
        "upgrade.no_image",
        "upgrade.package_too_old",
        "username.invalid",
        "username.taken",
        "display_name.required",
        "password.required",
        "password.too_long",
        "password.same_as_current",
        "language.invalid",
        "name.invalid",
        "role.invalid",
        "user.same",
        "value.invalid",
        "files.outside_allowed",
        "passkey.challenge_expired",
        "passkey.not_registered",
        "passkey.invalid",
        "passkey.already_registered",
        "passkey.none",
        "passkey.limit",
        "passkey.name_invalid",
        "passkey.algorithm",
        "passkey.unavailable",
        "link.in_progress",
        "link.too_many",
        "link.paused",
        "link.wrong_step",
        "link.resend_limit",
        "link.not_allowed",
        "link.session_expired",
        "link.session_not_verified",
        "apple.already_linked",
        "apple.wrong_password",
        "apple.stored_password_wrong",
        "apple.password_required",
        "apple_id.required",
        "apple_id.invalid",
        "apple.account_locked",
        "apple.throttled",
        "apple.security_key",
        "apple.sms_only",
        "apple.adp",
        "apple.web_access_off",
        "apple.repair_needed",
        "apple.wrong_region",
        "apple.unavailable",
        "apple.refused",
        "apple.code_wrong",
        "apple.too_many_codes",
        "apple.code_too_soon",
        "user.owns_accounts",
        "root.in_use",
        "root.last",
        "account.name_required",
        "owner.required",
        "folder.outside_roots",
        "folder.name_invalid",
        "folder.in_use",
        "folder.not_empty",
        "folder.unchanged",
        "folder.field_replaced",
        "folder.nothing_to_retry",
        "account.folder_moving",
        "template.invalid",
        "sync.already_running",
        "sync.not_running",
        "sync.too_soon",
        "account.needs_reauth",
        "account.disabled",
        "account.no_session",
        "account.owner_is_not_viewer",
        "account.mirror_unconfirmed",
        "account.remove_confirmation",
        "account.nothing_held",
        "backup.path_invalid",
        "backup.no_roots",
        "backup.in_use",
        "schedule.interval_invalid",
        "schedule.window_invalid",
        "schedule.cron_invalid",
        "policy.days_invalid",
        "filters.date_invalid",
        "filters.range_invalid",
        "filters.recent_invalid",
        "filters.media_invalid",
        "channel.url_invalid",
        "channel.topic_invalid",
        "channel.kind_unsupported",
        "channel.no_address",
        "channel.send_failed",
        "integration.account_not_visible",
        "token.scope_missing",
        "annotation.namespace_forbidden",
        "annotation.token_required",
        "name.required",
        "token.scopes_required",
        "integration.accounts_required",
        "token.namespace_required",
        "token.namespace_invalid",
        "token.expiry_past",
        "webhook.url_invalid",
        "webhook.events_required",
        "annotation.not_object",
        "annotation.too_large",
        "annotation.shape_invalid",
        "channel.email_invalid",
        "channel.chat_invalid",
        "network.port_invalid",
    ];
    for c in codes {
        assert_ne!(
            key_of(c),
            messages::SERVER_ERROR,
            "{c} has no message of its own"
        );
    }
    assert_eq!(key_of("server.error"), messages::SERVER_ERROR);
}

/// What the server words itself (notifications to external channels) has
/// a Traditional Chinese text, and where the website's translation file
/// has the same sentence, both say the same (spaces next to placeholders
/// aside: the website sets values apart itself).
#[test]
fn the_servers_translations_are_complete_and_agree_with_the_website() {
    use icv_server::i18n::{Lang, translate};
    let needed = [
        messages::NOTE_REAUTH_TITLE,
        messages::NOTE_REAUTH_BODY,
        messages::NOTE_HELD_TITLE,
        messages::NOTE_HELD_BODY,
        messages::NOTE_FILES_HELD_BODY,
        messages::NOTE_SHARED_HELD_BODY,
        messages::NOTE_SHARED_GONE_BODY,
        messages::NOTE_TLS_EXPIRING_TITLE,
        messages::NOTE_TLS_EXPIRING_ONE_TITLE,
        messages::NOTE_TLS_EXPIRING_TODAY_TITLE,
        messages::NOTE_TLS_EXPIRED_TITLE,
        messages::NOTE_TLS_EXPIRING_BODY,
        messages::NOTE_TLS_RELOAD_TITLE,
        messages::TLS_RELOAD_FAILED,
        messages::NOTE_NETWORK_TITLE,
        messages::NETWORK_CHANGE_FAILED,
        messages::NOTE_OTHER_TITLE,
        messages::NOTE_SYNC_FAILED_TITLE,
        messages::NOTE_SYNC_FAILED_BODY,
        messages::NOTE_SYNC_DISK_FULL_BODY,
        messages::NOTE_SYNC_STOPPED_TITLE,
        messages::NOTE_SYNC_DONE_TITLE,
        messages::NOTE_SYNC_DONE_BODY,
        messages::NOTE_SYNC_STARTED_TITLE,
        messages::NOTE_SYNC_STARTED_BODY,
        messages::NOTE_TEST_TITLE,
        messages::NOTE_TEST_BODY,
        messages::NOTE_UPDATE_TITLE,
        messages::NOTE_UPDATE_BODY,
        messages::NOTE_UPGRADED_TITLE,
        messages::NOTE_UPGRADED_BODY,
        messages::NOTE_UPGRADE_FAILED_TITLE,
        messages::NOTE_UPGRADE_FAILED_BODY,
        messages::NOTE_PORTS_CHANGED_TITLE,
        messages::NOTE_PORTS_CHANGED_BODY,
        messages::NOTE_PORTS_ROLLED_BACK_TITLE,
        messages::NOTE_PORTS_ROLLED_BACK_BODY,
        messages::SYNC_WRITE_FAILED,
        messages::SYNC_CONFIG_INVALID,
        messages::SYNC_SESSION_REJECTED,
        messages::NOTE_PASSKEY_ADDED_TITLE,
        messages::NOTE_PASSKEY_ADDED_BODY,
        messages::NOTE_PASSWORD_CHANGED_TITLE,
        messages::NOTE_PASSWORD_RESET_TITLE,
        messages::NOTE_PASSKEYS_KEPT_BODY,
        messages::NOTE_PASSKEY_KEPT_BODY,
        messages::NOTE_FREE_SPACE_DONE_TITLE,
        messages::NOTE_FREE_SPACE_DONE_BODY,
        messages::NOTE_FREE_SPACE_DONE_ONE_BODY,
        messages::NOTE_FREE_SPACE_PARTIAL_TITLE,
        messages::NOTE_FREE_SPACE_PARTIAL_BODY,
        messages::NOTE_FOLDER_MOVED_TITLE,
        messages::NOTE_FOLDER_MOVED_BODY,
        messages::NOTE_FOLDER_NOT_MOVED_TITLE,
        messages::NOTE_FOLDER_TARGET_EXISTS,
        messages::NOTE_FOLDER_CROSS_DEVICE,
        messages::NOTE_FOLDER_SYMLINK,
        messages::NOTE_FOLDER_NAME_TAKEN,
        messages::NOTE_FOLDER_SOURCE_MISSING,
        messages::NOTE_FOLDER_TARGET_IN_USE,
        messages::NOTE_FOLDER_IO,
        messages::NOTE_FOLDER_STUCK,
        messages::NOTE_STORAGE_DAYS_TITLE,
        messages::NOTE_STORAGE_ONE_DAY_TITLE,
        messages::NOTE_STORAGE_TODAY_TITLE,
        messages::NOTE_STORAGE_PERCENT_TITLE,
        messages::NOTE_STORAGE_ALMOST_FULL_TITLE,
        messages::NOTE_STORAGE_ADMIN_BODY,
        messages::NOTE_STORAGE_ADMIN_STILL_BODY,
        messages::NOTE_STORAGE_OWNER_BODY,
        messages::NOTE_STORAGE_OWNER_STILL_BODY,
        messages::NOTE_STORAGE_OWNER_MANY_BODY,
        messages::NOTE_STORAGE_OWNER_MANY_STILL_BODY,
        messages::NOTE_STORAGE_ADMIN_PERCENT_BODY,
        messages::NOTE_STORAGE_OWNER_PERCENT_BODY,
        messages::NOTE_STORAGE_OWNER_MANY_PERCENT_BODY,
    ];
    for k in needed {
        assert_ne!(
            translate(Lang::ZhTw, k.text()),
            k.text(),
            "{:?} has no translation",
            k.text()
        );
    }
    // Every key of the copy is a message the server has.
    for k in icv_server::i18n::zh_tw_keys() {
        assert!(
            ALL.iter().any(|m| m.text() == k),
            "{k:?} is not a server message"
        );
    }
    let web = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../web/src/i18n/locales/zh-TW.json");
    let Ok(text) = std::fs::read_to_string(&web) else {
        return;
    };
    let site: std::collections::HashMap<String, serde_json::Value> =
        serde_json::from_str(&text).unwrap();
    let norm = |s: &str| {
        let mut out = String::new();
        let mut chars = s.chars().peekable();
        while let Some(c) = chars.next() {
            if c == ' ' && (out.ends_with('}') || chars.peek() == Some(&'{')) {
                continue;
            }
            out.push(c);
        }
        out
    };
    if std::env::var_os("ICV_UPDATE_MESSAGES").is_some() {
        // Take the website's wording wherever it has the sentence.
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("locales/zh-TW.json");
        let mine: std::collections::BTreeMap<String, String> =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        let merged: std::collections::BTreeMap<String, String> = mine
            .into_iter()
            .map(|(k, v)| {
                let v = site.get(&k).and_then(|t| t.as_str()).map_or(v, norm);
                (k, v)
            })
            .collect();
        let mut text = serde_json::to_string_pretty(&merged).unwrap();
        text.push('\n');
        std::fs::write(&path, text).unwrap();
        return;
    }
    for k in icv_server::i18n::zh_tw_keys() {
        if let Some(theirs) = site.get(k).and_then(|v| v.as_str()) {
            assert_eq!(
                norm(translate(Lang::ZhTw, k)),
                norm(theirs),
                "the server and the website translate {k:?} differently"
            );
        }
    }
}
