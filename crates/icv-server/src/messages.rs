//! Every sentence the server can send to people, as an English message
//! key with named `{placeholders}`.
//!
//! The server never sends a finished sentence: it sends the key and its
//! `args`, and the website looks the key up in the reader's language,
//! showing the English (with the arguments filled in) when it has no
//! translation. Errors also carry a stable `code` for programs.
//!
//! Keys can only be made here ([`Key`] has no public constructor), so
//! [`ALL`] is the complete list; `messages.json` next to this crate is the
//! same list, checked by a test, for the website's translation check.
//! Log lines are English prose and are not keys.

use std::collections::BTreeMap;

use serde::Serialize;
use serde_json::{Map, Value};
use utoipa::ToSchema;

/// A message key: English text with `{placeholders}`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Key(&'static str);

impl Key {
    pub fn text(self) -> &'static str {
        self.0
    }

    /// The names of the placeholders, in order of appearance.
    pub fn placeholders(self) -> Vec<&'static str> {
        let mut out = Vec::new();
        let mut rest = self.0;
        while let Some(start) = rest.find('{') {
            let after = &rest[start + 1..];
            let Some(end) = after.find('}') else { break };
            let name = &after[..end];
            if !out.contains(&name) {
                out.push(name);
            }
            rest = &after[end + 1..];
        }
        out
    }
}

macro_rules! messages {
    ($($name:ident = $text:literal;)*) => {
        $(pub const $name: Key = Key($text);)*
        /// Every message key the server can send.
        pub const ALL: &[Key] = &[$($name),*];
    };
}

messages! {
    // Errors.
    UNAUTHENTICATED = "Sign in to continue.";
    FORBIDDEN = "You do not have permission to do this.";
    INVALID_CREDENTIALS = "The user name or password is not right. Attempts left before a {lockMinutes}-minute lock: {remainingAttempts}.";
    LOCKED = "Signing in is locked after too many failed attempts. Try again in {retryAfterSeconds} seconds.";
    RATE_LIMITED = "Too many attempts. Try again in {retryAfterSeconds} seconds.";
    ACCOUNT_DISABLED = "This user is disabled. Ask an administrator to enable it.";
    TOTP_INVALID = "The code is not right or was already used. Enter the current code from your authenticator app.";
    RECOVERY_CODE_INVALID = "The recovery code is not right or was already used.";
    PASSWORD_INCORRECT = "The password is not right.";
    REAUTH_REQUIRED = "Enter your password again to continue.";
    ELEVATION_REQUIRED = "Enter your password again to see hidden photos.";
    PASSWORD_CHANGE_REQUIRED = "Choose a new password before you continue.";
    TOTP_ENROLLMENT_REQUIRED = "Set up two-step verification before you continue.";
    TOKEN_NOT_ACCEPTED = "API tokens cannot be used for this request. Sign in on the website instead.";
    TOKEN_INVALID = "The API token is not valid. It may have expired or been revoked.";
    CSRF_INVALID = "The request could not be verified. Reload the page and try again.";
    SETUP_CODE_INVALID = "The setup code is not right. Check the code in the service's log and try again.";
    SETUP_CODE_REQUIRED = "Enter the setup code first.";
    SETUP_ALREADY_COMPLETE = "Setup is already complete. Sign in instead.";
    VALIDATION_FAILED = "Some fields need attention.";
    TOTP_NOT_ENABLED = "Two-step verification is not set up.";
    TOTP_ALREADY_ENABLED = "Two-step verification is already set up. Turn it off first to set it up again.";
    TOTP_SETUP_EXPIRED = "Two-step verification setup has not started or has ended. Start again.";
    SUPER_ADMIN_PROTECTED = "Only the super administrator can do this to their own user.";
    LAST_ADMIN = "At least one administrator must remain.";
    CANNOT_CHANGE_SELF = "You cannot do this to your own user. Ask another administrator.";
    CERTIFICATE_INVALID = "The certificate cannot be used. See the fields for the reason.";
    NETWORK_APPLY_FAILED = "The new network settings could not be applied. The previous settings are still in use.";
    TOO_MANY_STREAMS = "Too many live connections are open. Close some browser tabs and try again.";
    METHOD_NOT_ALLOWED = "This request is not supported.";
    INVALID_JSON = "The request could not be read.";
    UNSUPPORTED_MEDIA_TYPE = "The request must be sent as JSON.";
    TOO_LARGE = "The request is too large.";
    NOT_FOUND = "The item was not found.";
    CONFLICT = "The request conflicts with the current state. Reload and try again.";
    SERVER_ERROR = "Something went wrong on the server. Try again later.";
    UNAVAILABLE = "The service is not available right now. Try again in a moment.";

    // Field errors.
    FIELD_INVALID = "This value is not valid.";
    USERNAME_INVALID = "Use 2 to 32 characters: lowercase letters, digits, dots, dashes or underscores, starting with a letter or digit.";
    USERNAME_TAKEN = "This user name is already taken.";
    DISPLAY_NAME_REQUIRED = "Enter a name of 1 to 100 characters.";
    PASSWORD_TOO_SHORT = "Use at least {min} characters.";
    PASSWORD_TOO_LONG = "The password is too long.";
    PASSWORD_SAME = "Choose a password different from the current one.";
    LANGUAGE_INVALID = "Choose a supported language.";
    INSTANCE_NAME_INVALID = "Enter a name of 1 to 100 characters.";
    ROLE_INVALID = "Choose administrator or user. The super administrator role moves only by a transfer.";
    SAME_USER = "You already hold this role.";
    PORT_INVALID = "Use a port between 1 and 65535.";
    PORTS_EQUAL = "HTTP and HTTPS need different ports.";
    PATH_REQUIRED = "HTTPS needs a certificate file and a private key file.";
    PATH_NOT_ABSOLUTE = "Give the full path inside the container, starting with /.";
    REDIRECT_NEEDS_HTTPS = "Turn on HTTPS before redirecting to it.";
    PROXY_INVALID = "{value} is not an address or a network.";
    PORT_IN_USE = "Port {port} is already in use. Choose another port or stop what uses it.";
    CANNOT_LISTEN = "The service cannot listen on port {port}.";
    FILE_MISSING = "The file {path} does not exist.";
    FILE_NOT_PERMITTED = "The service may not read {path}. Check the file's owner and permissions.";
    FILE_UNREADABLE = "The file {path} cannot be read.";
    NOT_A_FILE = "{path} is not a file.";
    FILE_TOO_LARGE = "{path} is too large to be a certificate or a key.";
    CERTIFICATE_MISSING = "No certificate was found in {path}. Use a PEM file.";
    CERTIFICATE_UNPARSABLE = "The certificate in {path} cannot be read.";
    KEY_MISSING = "No private key was found in {path}. Use a PEM file.";
    KEY_UNUSABLE = "The private key in {path} cannot be used.";
    KEY_MISMATCH = "The private key does not belong to the certificate. Use the two files of the same pair.";
    CERTIFICATE_EXPIRED = "The certificate expired on {date}.";
    CERTIFICATE_NOT_YET_VALID = "The certificate is valid only from {date}.";

    // Notifications and problems on the settings pages.
    TLS_EXPIRING = "The HTTPS certificate for {domain} expires in {days} days, on {expiresAt}. Replace it before then.";
    TLS_RELOAD_FAILED = "The changed certificate files cannot be used, so the previous certificate is still in use. Check the files.";
    NETWORK_CHANGE_FAILED = "Network settings changed outside the website could not be applied. The previous settings are still in use.";
    NETWORK_STARTUP_FAILED = "The saved network settings could not start, so a fallback is in use. Check the network settings.";
    ACCOUNT_NEEDS_REAUTH = "Sign in to the iCloud account {account} again. Its session has ended.";
    ACCOUNT_DELETIONS_HELD = "{count} photos in {account} left iCloud at once. Removing them here waits for your decision.";
    NOTIFICATION_OTHER = "Something needs your attention: {kind}.";

    // Audit log entries.
    AUDIT_SIGN_IN = "{actor} signed in.";
    AUDIT_PASSWORD_OK = "{actor} entered the right password; two-step verification was still due.";
    AUDIT_SIGN_IN_FAILED = "A sign-in as {target} failed.";
    AUDIT_SIGN_IN_REFUSED = "{target} tried to sign in but is disabled.";
    AUDIT_LOCKED = "Signing in as {target} was locked after too many failed attempts.";
    AUDIT_MFA_FAILED = "A two-step verification code for {target} was not right.";
    AUDIT_CONFIRM_FAILED = "{target} entered a wrong password to confirm an action.";
    AUDIT_ELEVATE = "{actor} confirmed their password.";
    AUDIT_SIGN_OUT = "{actor} signed out.";
    AUDIT_SESSIONS_REVOKE = "{actor} signed {target} out of every browser.";
    AUDIT_SESSION_REVOKE = "{actor} signed out one of their browsers.";
    AUDIT_SETUP_COMPLETE = "First-run setup made {target} the super administrator.";
    AUDIT_USER_CREATE = "{actor} added the user {target}.";
    AUDIT_USER_UPDATE = "{actor} changed the user {target}.";
    AUDIT_USER_ROLE = "{actor} changed the role of {target}.";
    AUDIT_USER_DISABLE = "{actor} disabled the user {target}.";
    AUDIT_USER_ENABLE = "{actor} enabled the user {target}.";
    AUDIT_USER_DELETE = "{actor} deleted the user {target}.";
    AUDIT_PASSWORD_CHANGE = "{actor} changed their password.";
    AUDIT_PASSWORD_RESET = "{actor} set a new password for {target}.";
    AUDIT_SUPER_ADMIN_TRANSFER = "{actor} made {target} the super administrator.";
    AUDIT_TOTP_ENABLE = "{actor} set up two-step verification.";
    AUDIT_TOTP_REMOVE = "{actor} turned off two-step verification for {target}.";
    AUDIT_TOTP_USED = "{actor} used a two-step verification code.";
    AUDIT_RECOVERY_CODE_USED = "{actor} used a recovery code.";
    AUDIT_RECOVERY_CODES_REPLACE = "{actor} made new recovery codes.";
    AUDIT_SETTINGS_UPDATE = "{actor} changed the setting {setting}.";
    AUDIT_NETWORK_APPLY = "{actor} applied new network settings.";
    AUDIT_NETWORK_APPLY_FAILED = "{actor} tried network settings that could not be applied.";
    AUDIT_CERTIFICATE_RELOADED = "The service loaded a renewed HTTPS certificate.";
    AUDIT_TOKEN_CREATE = "{actor} created an API token.";
    AUDIT_TOKEN_REVOKE = "{actor} revoked an API token.";
    AUDIT_ACCESS_GRANT = "{actor} gave {target} access to an iCloud account.";
    AUDIT_ACCESS_SELF_GRANT = "{actor} gave themself access to an iCloud account.";
    AUDIT_ACCESS_REVOKE = "{actor} removed the access of {target} to an iCloud account.";
    AUDIT_ACCOUNT_CREATE = "{actor} added an iCloud account.";
    AUDIT_ACCOUNT_UPDATE = "{actor} changed an iCloud account.";
    AUDIT_ACCOUNT_DELETE = "{actor} removed an iCloud account.";
    AUDIT_OTHER = "{actor}: {action}.";
}

/// A message: its key and the values for its placeholders.
#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
pub struct Message {
    /// English text with `{placeholders}`; also the translation key.
    pub message: String,
    /// Values for the placeholders.
    #[schema(value_type = Object)]
    pub args: Map<String, Value>,
}

impl Message {
    pub fn new(key: Key) -> Self {
        Self {
            message: key.text().to_owned(),
            args: Map::new(),
        }
    }

    /// Sets a value: a placeholder's, or one more the reader may use (such
    /// as `retryAfterSeconds`).
    pub fn arg(mut self, name: &str, value: impl Into<Value>) -> Self {
        self.args.insert(name.to_owned(), value.into());
        self
    }

    /// The placeholders without a value (should be none).
    pub fn missing(&self) -> Vec<String> {
        placeholders(&self.message)
            .into_iter()
            .filter(|p| !self.args.contains_key(p))
            .collect()
    }

    /// The English sentence with the values filled in (for logs and the
    /// command line).
    pub fn english(&self) -> String {
        let mut out = self.message.clone();
        for (k, v) in &self.args {
            let text = match v {
                Value::String(s) => s.clone(),
                other => other.to_string(),
            };
            out = out.replace(&format!("{{{k}}}"), &text);
        }
        out
    }

    /// From a stored `{"message": ..., "args": ...}` object.
    pub fn from_value(v: &Value) -> Option<Self> {
        Some(Self {
            message: v.get("message")?.as_str()?.to_owned(),
            args: v
                .get("args")
                .and_then(Value::as_object)
                .cloned()
                .unwrap_or_default(),
        })
    }

    pub fn to_value(&self) -> Value {
        serde_json::json!({ "message": self.message, "args": self.args })
    }
}

/// Looks up the key of a message text (keys are `'static`).
fn leak_free(text: &str) -> &'static str {
    ALL.iter().find(|k| k.0 == text).map_or("", |k| k.0)
}

fn placeholders(text: &str) -> Vec<String> {
    Key(leak_free(text))
        .placeholders()
        .into_iter()
        .map(str::to_owned)
        .collect()
}

/// The list written to `messages.json`: every key and its placeholders.
pub fn catalog_json() -> String {
    let list: Vec<BTreeMap<&str, Value>> = {
        let mut keys: Vec<Key> = ALL.to_vec();
        keys.sort();
        keys.dedup();
        keys.into_iter()
            .map(|k| {
                BTreeMap::from([
                    ("message", Value::from(k.text())),
                    (
                        "args",
                        Value::from(
                            k.placeholders()
                                .into_iter()
                                .map(Value::from)
                                .collect::<Vec<_>>(),
                        ),
                    ),
                ])
            })
            .collect()
    };
    let mut text = serde_json::to_string_pretty(&list).unwrap_or_default();
    text.push('\n');
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn placeholders_and_filling_in() {
        assert_eq!(PORT_IN_USE.placeholders(), vec!["port"]);
        assert_eq!(
            INVALID_CREDENTIALS.placeholders(),
            vec!["lockMinutes", "remainingAttempts"]
        );
        let m = Message::new(PORT_IN_USE).arg("port", 8443);
        assert!(m.missing().is_empty());
        assert_eq!(
            m.english(),
            "Port 8443 is already in use. Choose another port or stop what uses it."
        );
        assert_eq!(Message::new(PORT_IN_USE).missing(), vec!["port"]);
        let back = Message::from_value(&m.to_value()).unwrap();
        assert_eq!(back, m);
    }

    #[test]
    fn keys_are_well_formed() {
        for k in ALL {
            let t = k.text();
            assert!(
                t.ends_with('.') || t.ends_with('?'),
                "{t:?} is not a sentence"
            );
            assert!(
                t.chars()
                    .next()
                    .is_some_and(|c| c.is_uppercase() || c == '{'),
                "{t:?}"
            );
            assert_eq!(t.matches('{').count(), t.matches('}').count(), "{t:?}");
            for p in k.placeholders() {
                assert!(
                    !p.is_empty() && p.chars().all(|c| c.is_ascii_alphanumeric()),
                    "{t:?}: placeholder {p:?}"
                );
            }
        }
    }
}
