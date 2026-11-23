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
        "totp.not_enabled",
        "totp.already_enabled",
        "totp.setup_expired",
        "user.super_admin_protected",
        "user.last_admin",
        "user.cannot_change_self",
        "tls.certificate_invalid",
        "network.apply_failed",
        "events.too_many_streams",
        "request.method_not_allowed",
        "request.invalid_json",
        "request.unsupported_media_type",
        "request.too_large",
        "not_found",
        "conflict",
        "rate_limited",
        "server.unavailable",
        "username.invalid",
        "username.taken",
        "display_name.required",
        "password.too_short",
        "password.too_long",
        "password.same_as_current",
        "language.invalid",
        "name.invalid",
        "role.invalid",
        "user.same",
        "value.invalid",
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
