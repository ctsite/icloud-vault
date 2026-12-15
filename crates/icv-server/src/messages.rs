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
    UNAUTHENTICATED = "Your sign-in has expired. Please sign in again.";
    FORBIDDEN = "You don't have permission to do that.";
    INVALID_CREDENTIALS = "The user name or password is not right.";
    INVALID_CREDENTIALS_ONE_LEFT = "The user name or password is not right. One more failed try locks sign-in for {lockMinutes} minutes.";
    INVALID_CREDENTIALS_SOME_LEFT = "The user name or password is not right. {remainingAttempts} more failed tries lock sign-in for {lockMinutes} minutes.";
    LOCKED = "Too many failed sign-ins, so sign-in is locked for now. Try again in {minutes} minutes, or ask an administrator.";
    LOCKED_ONE = "Too many failed sign-ins, so sign-in is locked for now. Try again in {minutes} minute, or ask an administrator.";
    RATE_LIMITED = "Too many tries. Try again in {minutes} minutes.";
    RATE_LIMITED_ONE = "Too many tries. Try again in {minutes} minute.";
    ACCOUNT_DISABLED = "This user is disabled. Ask an administrator to enable it.";
    TOTP_INVALID = "That code is wrong or has expired. Check the current digits in the app and try again.";
    RECOVERY_CODE_INVALID = "That recovery code is wrong or has been used.";
    PASSWORD_INCORRECT = "That password is not right.";
    REAUTH_REQUIRED = "Enter your password again to continue.";
    ELEVATION_REQUIRED = "Enter your password again to see hidden photos.";
    LIBRARY_REMOVE_FORBIDDEN = "Only the account's owner can remove its photos from the vault.";
    LIBRARY_TRASH_FORBIDDEN = "Only the account's owner can restore or clear its photos in the trash.";
    FILES_REMOVE_FORBIDDEN = "Only the account's owner can remove its files from the vault.";
    FILES_TRASH_FORBIDDEN = "Only the account's owner can restore or clear its files in the trash.";
    FILES_ZIP_LARGE = "This archive holds {count} files, {sizeBytes} in all. Confirm to download it.";
    FILES_NO_PREVIEW = "This kind of file can't be previewed on the website.";
    FILES_UNAVAILABLE = "iCloud Drive can't be read on the web for this account. Advanced Data Protection may be on.";
    FILES_ICLOUD_BUSY = "iCloud is busy. Try again in a few minutes.";
    FILES_FOLDER_FIXED = "The files folder can't be changed once it is set.";
    PASSWORD_CHANGE_REQUIRED = "Choose a new password before you continue.";
    IMPERSONATING = "You're signed in as {name}, so this isn't available. Return to your account to do it.";
    USER_CHANGED = "This browser is now signed in as {name}. Reload the page to continue.";
    IMPERSONATE_SELF = "You can't sign in as yourself.";
    IMPERSONATE_DISABLED = "You can't sign in as a disabled user. Enable it first.";
    TOTP_ENROLLMENT_REQUIRED = "Set up two-step verification before you continue.";
    TOKEN_NOT_ACCEPTED = "API tokens cannot be used for this request. Sign in on the website instead.";
    TOKEN_INVALID = "The API token is not valid. It may have expired or been revoked.";
    CSRF_INVALID = "This page has expired. Reload it and try again.";
    SETUP_CODE_INVALID = "That setup code is not right. Copy it again from the container log or the QTS page.";
    SETUP_CODE_REQUIRED = "Enter the setup code first.";
    SETUP_ALREADY_COMPLETE = "This host is already set up. Sign in instead.";
    VALIDATION_FAILED = "Some fields need fixing.";
    TOTP_NOT_ENABLED = "Two-step verification is off.";
    TOTP_ALREADY_ENABLED = "Two-step verification is already on.";
    TOTP_SETUP_EXPIRED = "Setup timed out. Start again.";
    SUPER_ADMIN_PROTECTED = "Only the super administrator can do this to their own user.";
    LAST_ADMIN = "At least one administrator must remain.";
    CANNOT_CHANGE_SELF = "You cannot do this to your own user. Ask another administrator.";
    CERTIFICATE_INVALID = "The certificate cannot be used. See the fields for the reason.";
    NETWORK_APPLY_FAILED = "The new network settings could not be applied. The previous settings are still in use.";
    NETWORK_NOT_PACKAGED = "This installation was not set up by the QNAP package; change the ports where the container is made.";
    NETWORK_PORTS_UNSUPPORTED = "To change the ports, upgrade the QNAP package first.";
    NETWORK_MANAGER_UNREACHABLE = "The QNAP package can't be reached, so the port did not change. Make sure the NAS's management page opens, then press Apply again.";
    NETWORK_MANAGER_BUSY = "The QNAP package is busy with another task (an upgrade, for example), so the port did not change. Press Apply again when it is done.";
    NETWORK_PORTS_UNCHANGED = "Both ports are as they are now.";
    NETWORK_PORT_UNAVAILABLE = "The port did not change. See the field for the reason.";
    NAS_PORT_IN_USE = "Something on the NAS uses port {port}. Choose another port.";
    NAS_PORT_RESERVED = "The NAS keeps the ports below {min} for itself. Choose one from {min} to {max}.";
    FILES_OUTSIDE_ALLOWED = "Certificates must be under /data or a certificate folder mounted into the container.";
    TOO_MANY_STREAMS = "Too many live connections are open. Close some browser tabs and try again.";
    METHOD_NOT_ALLOWED = "This request is not supported.";
    INVALID_JSON = "The request could not be read.";
    UNSUPPORTED_MEDIA_TYPE = "The request must be sent as JSON.";
    TOO_LARGE = "The request is too large.";
    NOT_FOUND = "That item wasn't found.";
    CONFLICT = "The request conflicts with the current state. Reload and try again.";
    SERVER_ERROR = "The server ran into an error. Try again later; if it keeps happening, check the service log.";
    UNAVAILABLE = "The service is unavailable for the moment, perhaps restarting. Try again shortly.";

    // Passkeys.
    PASSKEY_CHALLENGE_EXPIRED = "The passkey request timed out. Try again.";
    PASSKEY_NOT_REGISTERED = "This passkey isn't registered here. It may have been removed; use your password instead.";
    PASSKEY_INVALID = "The passkey's answer couldn't be verified. Try again, or use your password.";
    PASSKEY_ALREADY_REGISTERED = "This passkey is already added.";
    PASSKEY_NONE = "You have no passkeys here yet.";
    PASSKEY_LIMIT = "You have {max} passkeys, the most allowed. Remove one first.";
    PASSKEY_NAME_INVALID = "Give the passkey a name of 1 to 64 characters.";
    PASSKEY_ALGORITHM = "This kind of passkey isn't accepted here. Try another device or password manager.";
    PASSKEY_UNAVAILABLE = "Passkeys work only when this site is opened by its host name over HTTPS, or at localhost.";

    // Linking an Apple ID and signing in to Apple again.
    LINK_IN_PROGRESS = "Someone is already signing in to this Apple ID here. Finish or cancel that first.";
    LINK_TOO_MANY = "Too many sign-ins to Apple are under way. Try again in {minutes} minutes.";
    LINK_TOO_MANY_ONE = "Too many sign-ins to Apple are under way. Try again in {minutes} minute.";
    // This service's own pauses, before Apple is asked (`link.paused`).
    LINK_PAUSED_REFUSED = "Vault for iCloud paused signing in to this Apple ID after Apple refused {count} sign-ins to it in the last 24 hours. Check the password by signing in at icloud.com, then try again in {minutes} minutes. The wait keeps Apple from locking the Apple ID.";
    LINK_PAUSED_REFUSED_MINUTE = "Vault for iCloud paused signing in to this Apple ID after Apple refused {count} sign-ins to it in the last 24 hours. Check the password by signing in at icloud.com, then try again in {minutes} minute. The wait keeps Apple from locking the Apple ID.";
    LINK_PAUSED_REFUSED_HOUR = "Vault for iCloud paused signing in to this Apple ID after Apple refused {count} sign-ins to it in the last 24 hours. Check the password by signing in at icloud.com, then try again in {hours} hour. The wait keeps Apple from locking the Apple ID.";
    LINK_PAUSED_REFUSED_HOURS = "Vault for iCloud paused signing in to this Apple ID after Apple refused {count} sign-ins to it in the last 24 hours. Check the password by signing in at icloud.com, then try again in {hours} hours. The wait keeps Apple from locking the Apple ID.";
    LINK_PAUSED_APPLE_ID = "Vault for iCloud paused signing in to this Apple ID after {count} sign-ins to it in the last hour. Try again in {minutes} minutes. The wait keeps Apple from locking the Apple ID.";
    LINK_PAUSED_APPLE_ID_MINUTE = "Vault for iCloud paused signing in to this Apple ID after {count} sign-ins to it in the last hour. Try again in {minutes} minute. The wait keeps Apple from locking the Apple ID.";
    LINK_PAUSED_HOST = "Vault for iCloud paused signing in to Apple after {count} sign-ins in the last hour, for all Apple IDs together. Try again in {minutes} minutes. The wait keeps Apple from limiting sign-ins from here.";
    LINK_PAUSED_HOST_MINUTE = "Vault for iCloud paused signing in to Apple after {count} sign-ins in the last hour, for all Apple IDs together. Try again in {minutes} minute. The wait keeps Apple from limiting sign-ins from here.";
    LINK_WRONG_STEP = "This step does not fit where the sign-in is now. Reload and continue.";
    LINK_RESEND_LIMIT = "No more codes can be sent for this sign-in. Cancel it and start again later.";
    LINK_NOT_ALLOWED = "Only administrators can link iCloud accounts on this site. Ask an administrator to add yours.";
    LINK_SESSION_EXPIRED = "Apple's sign-in for this account timed out. Sign in again to continue.";
    LINK_SESSION_NOT_VERIFIED = "Enter the code from the trusted device first.";
    APPLE_ALREADY_LINKED = "This Apple ID is already linked as {account}.";
    APPLE_ALREADY_LINKED_ELSEWHERE = "This Apple ID is already linked to Vault for iCloud. Ask an administrator about it.";
    APPLE_WRONG_PASSWORD = "Apple didn't accept this Apple ID and password. Check them by signing in at icloud.com, then try again.";
    APPLE_STORED_PASSWORD_WRONG = "Apple didn't accept the stored password; it may have been changed. Enter the current password.";
    APPLE_PASSWORD_REQUIRED = "Enter the Apple ID's password.";
    APPLE_ID_REQUIRED = "Enter the Apple ID.";
    APPLE_ID_INVALID = "Enter the Apple ID as an email address or a phone number.";
    APPLE_ACCOUNT_LOCKED = "Apple has locked this Apple ID for security. Unlock it at iforgot.apple.com, then try again.";
    APPLE_THROTTLED = "Apple is limiting sign-ins for this Apple ID. Wait {minutes} minutes before trying again; trying sooner can lock it.";
    APPLE_THROTTLED_MINUTE = "Apple is limiting sign-ins for this Apple ID. Wait {minutes} minute before trying again; trying sooner can lock it.";
    APPLE_THROTTLED_HOUR = "Apple is limiting sign-ins for this Apple ID. Wait {hours} hour before trying again; trying sooner can lock it.";
    APPLE_THROTTLED_HOURS = "Apple is limiting sign-ins for this Apple ID. Wait {hours} hours before trying again; trying sooner can lock it.";
    APPLE_THROTTLED_DAYS = "Apple is limiting sign-ins for this Apple ID. Wait {days} days before trying again; trying sooner can lock it.";
    APPLE_SECURITY_KEY = "This Apple ID signs in with a security key, which Vault for iCloud can't use yet, so it can't be linked.";
    APPLE_SMS_ONLY = "This Apple ID gets its codes only by text message, which Vault for iCloud can't use yet. Sign in to it on an iPhone, iPad or Mac first, so that device can show the code.";
    APPLE_ADP = "This Apple ID has Advanced Data Protection on, so its photos can't be read through iCloud on the web. Vault for iCloud can't back it up while that is on.";
    APPLE_WEB_ACCESS_OFF = "Access to iCloud data on the web is off for this Apple ID. Turn it on in the iCloud settings of an iPhone, iPad or Mac, then link again.";
    APPLE_REPAIR_NEEDED = "This Apple ID needs attention at icloud.com first, for example new terms to accept. Sign in there, then try again.";
    APPLE_WRONG_REGION_CHINA = "This Apple ID uses iCloud in China mainland. Choose China mainland as the region and sign in again.";
    APPLE_WRONG_REGION_GLOBAL = "This Apple ID uses iCloud outside China mainland. Choose Global as the region and sign in again.";
    APPLE_UNAVAILABLE = "Apple's sign-in service didn't answer. Try again in a few minutes.";
    APPLE_REFUSED = "Apple refused this sign-in with code {appleCode}, which Vault for iCloud doesn't know. Sign in at icloud.com to see why, then try again.";
    APPLE_CODE_WRONG = "That code is not right. Check the digits shown on the device and enter them again.";
    APPLE_TOO_MANY_CODES = "Too many wrong codes, so Apple stopped this sign-in. Wait a few minutes, then sign in again for a new code.";
    APPLE_CODE_TOO_SOON = "Wait {seconds} seconds before asking for another code.";
    APPLE_CODE_TOO_SOON_ONE = "Wait {seconds} second before asking for another code.";
    ACCOUNT_NAME_REQUIRED = "Enter a name for this iCloud account.";
    OWNER_REQUIRED = "Choose who owns this iCloud account.";
    SELF_GRANT_FORBIDDEN = "You can't give yourself access to an iCloud account. Its owner can share it with you.";
    FOLDER_OUTSIDE_ROOTS = "Choose a folder inside one of the allowed folders.";
    FOLDER_NAME_INVALID = "Use a folder name without slashes, and not only dots.";
    FOLDER_IN_USE = "This folder overlaps another iCloud account's backup folder. Choose another.";
    FOLDER_NOT_EMPTY = "This folder already exists and is not empty. Choose a new or empty folder.";
    FOLDER_UNCHANGED = "The account already uses this folder.";
    FOLDER_FIELD_REPLACED = "The backup folder is now the account folder. Send it as accountFolder.";
    FOLDER_NOTHING_TO_RETRY = "No move of this account's folders failed, so there is nothing to try again.";
    ACCOUNT_FOLDER_MOVING = "This account's folders are moving. It syncs again when they are in their new place.";
    TEMPLATE_INVALID = "This file layout template can't be used. Check it against the fields listed under it.";

    // iCloud accounts and their syncs.
    SYNC_ALREADY_RUNNING = "A sync is already running for this account.";
    SYNC_NOT_RUNNING = "No sync is running for this account.";
    SYNC_TOO_SOON = "Apple asked to slow down. Wait {minutes} minutes before syncing this account again; trying sooner only makes the wait longer.";
    SYNC_TOO_SOON_MINUTE = "Apple asked to slow down. Wait {minutes} minute before syncing this account again; trying sooner only makes the wait longer.";
    SYNC_TOO_SOON_HOUR = "Apple asked to slow down. Wait {hours} hour before syncing this account again; trying sooner only makes the wait longer.";
    SYNC_TOO_SOON_HOURS = "Apple asked to slow down. Wait {hours} hours before syncing this account again; trying sooner only makes the wait longer.";
    SYNC_TOO_SOON_DAYS = "Apple asked to slow down. Wait {days} days before syncing this account again; trying sooner only makes the wait longer.";
    ACCOUNT_NEEDS_REAUTH = "Sign in to Apple again before this account can sync.";
    ACCOUNT_TURNED_OFF = "This account is turned off. Turn it on first.";
    ACCOUNT_NO_SESSION = "No Apple sign-in is kept for this account. Sign in to Apple again.";
    OWNER_IS_NOT_VIEWER = "The owner sees the account already.";
    MIRROR_UNCONFIRMED = "Confirm turning on mirror mode: photos deleted in iCloud will then be deleted here too.";
    REMOVE_CONFIRMATION = "Type the account's name to confirm.";
    NOTHING_HELD = "Nothing is waiting for a decision on this account.";
    SESSION_EXPIRED = "Apple's sign-in expired on {expiredAt} and syncing is paused. The code will go to {owner}'s trusted devices.";
    SYNC_DISK_FULL = "Only {freeBytes} is left on the backup folder's disk; {failures} writes in a row failed. Free up space or choose another backup folder, then retry.";
    SYNC_THROTTLED = "Apple asked to slow down, so this sync stopped. The next one tries again.";
    SYNC_SESSION_REJECTED = "The iCloud service kept refusing the session. Sign in to Apple again if this happens again.";
    SYNC_PAUSED_FAILURES = "{failures} files failed in a row, so this sync stopped. See the failures, then retry.";
    SYNC_WRITE_FAILED = "Files could not be written to the backup folder. Check the folder and its disk, then retry.";
    SYNC_CONFIG_INVALID = "This account's settings cannot be used. Check the backup folder and the options.";
    SYNC_ICLOUD_ERROR = "The answer from iCloud was unexpected. The next sync tries again.";
    SHARED_ALBUMS_NEED_ACCOUNT_FOLDER = "Shared albums are kept only in an account folder. Move this account's folders into one to sync them.";
    SHARED_ALBUM_SYNC_FAILED = "The last sync could not read this shared album. The next one tries again.";
    SYNC_FAILED = "The sync stopped because of an error. See the details, then retry.";
    SYNC_CANCELLED = "The sync was cancelled.";
    SYNC_INTERRUPTED = "The service stopped during this sync; the next one went on from there.";
    SYNC_DOWNLOAD_TIMEOUT = "Download: the connection timed out, retried {attempts} times.";
    SYNC_SIZE_MISMATCH = "Verify: the size differs from iCloud's, so the file was not written.";
    SYNC_DOWNLOAD_FAILED = "Download: the file could not be fetched, tried {attempts} times.";
    SYNC_VERIFY_FAILED = "Verify: the file did not match iCloud's, so it was not written.";
    SYNC_FILE_WRITE_FAILED = "Write: the file could not be saved in the backup folder.";
    SYNC_MEDIA_FAILED = "Previews: making the previews failed; the next sync tries again.";
    SYNC_STEP_FAILED = "The step {stage} failed.";
    FREE_SPACE_NOT_OWNER = "Only the owner, {owner}, can free iCloud space; the photos stay in the vault.";
    FREE_SPACE_MIRROR = "Not in mirror mode: photos taken out of iCloud would be deleted from the vault too.";
    FREE_SPACE_RANGE_INVALID = "The end date is before the start date.";
    FREE_SPACE_COUNT_MISMATCH = "The choice now has {count} photos, not the number you typed. Check the choice and type the number again.";
    FREE_SPACE_EMPTY = "Choose at least one photo.";
    FREE_SPACE_TOO_MANY = "At most {max} photos can be moved in one run. Narrow the conditions.";
    FREE_SPACE_RUN_ACTIVE = "iCloud storage is already being freed for this account.";
    FREE_SPACE_RETRY_NOTHING = "Nothing is left to try again from that run.";
    FREE_SPACE_STARTED = "The countdown is over and photos are moving. Stop the run instead.";
    FREE_SPACE_COUNTING_DOWN = "The run hasn't started yet. Cancel it instead.";
    FREE_SPACE_NOT_RUNNING = "This run has already ended.";
    ACCOUNT_FREEING_SPACE = "This account is freeing up iCloud storage. Turn on mirror mode once that has finished.";
    NOTE_FREE_SPACE_DONE_TITLE = "iCloud storage freed for {account}";
    NOTE_FREE_SPACE_DONE_BODY = "{count} photos are in Recently Deleted in iCloud, which clears them after {days} days. The vault keeps them.";
    NOTE_FREE_SPACE_DONE_ONE_BODY = "{count} photo is in Recently Deleted in iCloud, which clears it after {days} days. The vault keeps it.";
    NOTE_FREE_SPACE_PARTIAL_TITLE = "Freeing iCloud storage for {account} ended early";
    NOTE_FREE_SPACE_PARTIAL_BODY = "{moved} of {total} photos are in Recently Deleted in iCloud. Try the rest again on the account's page.";

    // Backup folders.
    BACKUP_PATH_INVALID = "Give the full path inside the container, starting with /, without . or .. parts.";
    BACKUP_SYMLINK = "{path} is a symbolic link. Choose a real folder inside the allowed folders.";
    BACKUP_NOT_A_FOLDER = "{path} is a file, not a folder.";
    BACKUP_UNREADABLE = "{path} cannot be read.";
    BACKUP_OUTSIDE_MOUNTS = "Choose a folder inside the backup folders mounted into the container: {roots}.";
    BACKUP_ROOT_MISSING = "{path} does not exist or is not a folder.";
    BACKUP_NO_ROOTS = "No backup folder is allowed yet. An administrator chooses them under System settings.";
    BACKUP_OUTSIDE_ROOTS = "Choose a folder inside one of the allowed backup folders: {roots}.";
    BACKUP_IN_USE = "Another iCloud account already uses this folder, or one inside or around it.";

    // Account settings.
    SCHEDULE_INTERVAL_INVALID = "Sync at most every 15 minutes and at least once a week.";
    SCHEDULE_WINDOW_INVALID = "Use a start and an end time such as 02:00 and 06:00, not the same time.";
    SCHEDULE_CRON_INVALID = "Use a cron expression of five fields, such as 30 2 * * *.";
    POLICY_DAYS_INVALID = "Use 0 to 365 days.";
    FILTERS_DATE_INVALID = "Use a date such as 2024-01-31.";
    FILTERS_RANGE_INVALID = "The first day must come before the last day.";
    FILTERS_RECENT_INVALID = "Use a whole number above 0.";
    FILTERS_MEDIA_INVALID = "Choose photos, videos or Live Photos.";
    RANGE_INVALID = "Use a number from {min} to {max}.";

    // Notification channels.
    CHANNEL_URL_INVALID = "Enter a full address starting with https:// or http://.";
    CHANNEL_NAME_REQUIRED = "Enter a name.";
    CHANNEL_REQUIRED = "Fill this in.";
    CHANNEL_TEST_FAILED = "The test message could not be sent. Check the settings and try again.";
    CHANNEL_TOPIC_INVALID = "Use 1 to 64 letters, digits, dashes or underscores.";
    CHANNEL_KIND_UNSUPPORTED = "This kind of channel is not supported. Choose ntfy, email, Telegram, Discord or a webhook.";
    CHANNEL_NO_ADDRESS = "Choose a topic for this channel first.";
    CHANNEL_NO_ADDRESS_EMAIL = "Enter your email address for this channel first.";
    CHANNEL_NO_ADDRESS_CHAT = "Enter a Telegram chat for this channel first.";
    CHANNEL_EMAIL_INVALID = "Enter an email address such as name@example.com.";
    CHANNEL_CHAT_INVALID = "Use a chat ID such as 123456789 or -1001234567890, or a channel such as @family_photos.";
    CHANNEL_SEND_FAILED = "The test message could not be sent. See the details.";

    // API tokens, webhooks and annotations.
    INTEGRATION_ACCOUNT_NOT_VISIBLE = "You can only choose iCloud accounts you can see.";
    TOKEN_SCOPES_REQUIRED = "Choose at least one permission.";
    INTEGRATION_ACCOUNTS_REQUIRED = "Choose at least one iCloud account.";
    TOKEN_NAMESPACE_REQUIRED = "Writing annotations needs a namespace.";
    TOKEN_NAMESPACE_INVALID = "Use 1 to 64 letters, digits, dots, dashes or underscores.";
    TOKEN_EXPIRY_PAST = "Choose a date in the future.";
    WEBHOOK_URL_INVALID = "Enter a web address that starts with https:// or http://.";
    WEBHOOK_EVENTS_REQUIRED = "Choose at least one event.";
    TOKEN_SCOPE_MISSING = "This API token lacks the permission {scope}.";
    ANNOTATION_NAMESPACE_FORBIDDEN = "This API token writes annotations only in its own namespace, {namespace}.";
    ANNOTATION_TOKEN_REQUIRED = "Annotations are written by integrations, with an API token.";
    ANNOTATION_NOT_OBJECT = "An annotation must be a JSON object.";
    ANNOTATION_TOO_LARGE = "An annotation can be at most {max} bytes of JSON.";
    ANNOTATION_SHAPE_INVALID = "{key} does not have the agreed shape; see the details.";

    // Field errors.
    FIELD_INVALID = "This value is not valid.";
    USERNAME_INVALID = "Use 2 to 32 lowercase letters, digits, dots, underscores or hyphens.";
    USERNAME_TAKEN = "That user name is taken.";
    DISPLAY_NAME_REQUIRED = "Enter a display name.";
    PASSWORD_REQUIRED = "Enter a password.";
    PASSWORD_TOO_LONG = "That password is too long.";
    PASSWORD_SAME = "The new password is the same as the current one.";
    LANGUAGE_INVALID = "Use a language tag such as en or zh-TW.";
    INSTANCE_NAME_INVALID = "Enter a name of 1 to 100 characters.";
    ROLE_INVALID = "Choose administrator or user. The super administrator role moves only by a transfer.";
    SAME_USER = "You already hold this role.";
    PORT_INVALID = "Use a port between 1 and 65535.";
    PORTS_EQUAL = "HTTP and HTTPS need different ports.";
    PATH_REQUIRED = "HTTPS needs a certificate file and a private key file.";
    PATH_NOT_ABSOLUTE = "Give the full path inside the container, starting with /.";
    CERTIFICATE_VERSION = "This is an X.509 version {version} certificate, which cannot be used. Issue a version 3 certificate (one with a subjectAltName extension).";
    CERTIFICATE_EXPLICIT_CURVE = "The certificate's key spells out its elliptic curve instead of naming it, which browsers refuse. Make the key with a named curve (with OpenSSL: -pkeyopt ec_param_enc:named_curve).";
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

    // Problems on the settings pages.
    TLS_RELOAD_FAILED = "The changed certificate files cannot be used, so the previous certificate is still in use. Check the files.";
    NETWORK_CHANGE_FAILED = "Network settings changed outside the website could not be applied. The previous settings are still in use.";
    NETWORK_STARTUP_FAILED = "The saved network settings could not start, so a fallback is in use. Check the network settings.";

    // Notifications: titles and bodies.
    NOTE_REAUTH_TITLE = "{account} needs sign-in";
    NOTE_REAUTH_BODY = "Apple's sign-in expired and syncing is paused. The code will go to {owner}'s trusted devices.";
    NOTE_HELD_TITLE = "{account} is on hold";
    NOTE_HELD_BODY = "{count} photos were deleted in iCloud at once, so mirror mode paused until you decide.";
    NOTE_FILES_HELD_BODY = "{count} files were deleted in iCloud at once, so mirror mode paused until you decide.";
    NOTE_SHARED_HELD_BODY = "{count} items left a shared album in iCloud at once, so they stay in the vault until you decide.";
    NOTE_SHARED_GONE_BODY = "A shared album is no longer shared with this account. Its {count} items stay in the vault until you decide.";
    NOTE_TLS_EXPIRING_TITLE = "HTTPS certificate expires in {days} days";
    NOTE_TLS_EXPIRING_ONE_TITLE = "HTTPS certificate expires in {days} day";
    NOTE_TLS_EXPIRING_TODAY_TITLE = "HTTPS certificate expires today";
    NOTE_TLS_EXPIRED_TITLE = "HTTPS certificate has expired";
    NOTE_TLS_EXPIRING_BODY = "The certificate for {domain} expires on {expiresAt}. Replace the files and it reloads by itself.";
    NOTE_TLS_RELOAD_TITLE = "The new HTTPS certificate files cannot be used";
    NOTE_NETWORK_TITLE = "Network settings could not be applied";
    NOTE_OTHER_TITLE = "Something needs your attention";
    NOTE_SYNC_FAILED_TITLE = "{account} stopped after repeated failures";
    NOTE_SYNC_FAILED_BODY = "Syncing failed {failures} times in a row and is paused. See the reason on the account, then retry.";
    NOTE_SYNC_DISK_FULL_BODY = "Only {freeBytes} is left on the backup folder's disk; {failures} writes in a row failed.";
    NOTE_SYNC_STOPPED_TITLE = "{account} could not sync";
    NOTE_FOLDER_MOVED_TITLE = "The folders of {account} moved";
    NOTE_FOLDER_MOVED_BODY = "They are now in {folder}. Update backup jobs or other programs that used the old place.";
    NOTE_FOLDER_NOT_MOVED_TITLE = "The folders of {account} did not move";
    NOTE_FOLDER_TARGET_EXISTS = "{path} already exists and is not this account's folder, so nothing moved. The account syncs in its old place. Rename or move that folder, or choose another account folder.";
    NOTE_FOLDER_CROSS_DEVICE = "The folders are not on the same volume, so they cannot just be renamed. Nothing moved; the account syncs in its old place. Choose an account folder on the same volume as the photos.";
    NOTE_FOLDER_SYMLINK = "There is a symbolic link on the path ({path}), so the real place is not certain. Nothing moved; the account syncs in its old place. Use the real path for the account folder.";
    NOTE_FOLDER_NAME_TAKEN = "The old folder already holds {name}, the name the move needs, so nothing moved. The account syncs in its old place. Rename that entry, or choose another account folder.";
    NOTE_FOLDER_SOURCE_MISSING = "{path} is not there, so nothing moved. Check that its volume is mounted, then try again.";
    NOTE_FOLDER_TARGET_IN_USE = "{path} overlaps another account's folders, so nothing moved. The account syncs in its old place. Choose another account folder.";
    NOTE_FOLDER_IO = "The file system refused a step of the move, so nothing moved. The account syncs in its old place. Try again, or choose another account folder.";
    NOTE_FOLDER_STUCK = "Moving the folders stopped half way and could not be undone. The account does not sync until its folders are put right; see the account's page.";
    NOTE_SYNC_DONE_TITLE = "{account} finished syncing";
    NOTE_SYNC_DONE_BODY = "{added} added, {updated} updated.";
    NOTE_SYNC_STARTED_TITLE = "{account} started its first sync";
    NOTE_SYNC_STARTED_BODY = "{owner} just linked this account. Photos will appear as they arrive.";
    NOTE_STORAGE_DAYS_TITLE = "{path} is on a disk that will be full in about {days} days";
    NOTE_STORAGE_ONE_DAY_TITLE = "{path} is on a disk that will be full in about {days} day";
    NOTE_STORAGE_TODAY_TITLE = "{path} is on a disk that may be full within a day";
    NOTE_STORAGE_PERCENT_TITLE = "{path} is on a disk with only {percent}% free";
    NOTE_STORAGE_ALMOST_FULL_TITLE = "{path} is on a disk that is almost full";
    NOTE_STORAGE_ADMIN_BODY = "{freeBytes} free, growing {dailyBytes} a day on average over the last 30 days. You can empty the trash, move thumbnails and previews to another disk, or use a larger disk.";
    NOTE_STORAGE_ADMIN_PERCENT_BODY = "{freeBytes} free, growing {dailyBytes} a day on average over the last 30 days; at this pace the disk is full in about {days} days. You can empty the trash, move thumbnails and previews to another disk, or use a larger disk.";
    NOTE_STORAGE_ADMIN_STILL_BODY = "{freeBytes} free. You can empty the trash, move thumbnails and previews to another disk, or use a larger disk.";
    NOTE_STORAGE_OWNER_BODY = "Your account \"{account}\" is on this disk and uses {usedBytes}. The disk has {freeBytes} free and grows {dailyBytes} a day on average over the last 30 days. Once it is full, new photos cannot be backed up. What you can do is empty your own trash. The rest is up to the administrators, who were notified too.";
    NOTE_STORAGE_OWNER_PERCENT_BODY = "Your account \"{account}\" is on this disk and uses {usedBytes}. The disk has {freeBytes} free and grows {dailyBytes} a day on average over the last 30 days; at this pace it is full in about {days} days. Once it is full, new photos cannot be backed up. What you can do is empty your own trash. The rest is up to the administrators, who were notified too.";
    NOTE_STORAGE_OWNER_STILL_BODY = "Your account \"{account}\" is on this disk and uses {usedBytes}. The disk has {freeBytes} free. Once it is full, new photos cannot be backed up. What you can do is empty your own trash. The rest is up to the administrators, who were notified too.";
    NOTE_STORAGE_OWNER_MANY_BODY = "{count} of your accounts are on this disk and use {usedBytes} together. The disk has {freeBytes} free and grows {dailyBytes} a day on average over the last 30 days. Once it is full, new photos cannot be backed up. What you can do is empty your own trash. The rest is up to the administrators, who were notified too.";
    NOTE_STORAGE_OWNER_MANY_PERCENT_BODY = "{count} of your accounts are on this disk and use {usedBytes} together. The disk has {freeBytes} free and grows {dailyBytes} a day on average over the last 30 days; at this pace it is full in about {days} days. Once it is full, new photos cannot be backed up. What you can do is empty your own trash. The rest is up to the administrators, who were notified too.";
    NOTE_STORAGE_OWNER_MANY_STILL_BODY = "{count} of your accounts are on this disk and use {usedBytes} together. The disk has {freeBytes} free. Once it is full, new photos cannot be backed up. What you can do is empty your own trash. The rest is up to the administrators, who were notified too.";
    USER_OWNS_ACCOUNTS = "This user owns {count} iCloud accounts. Give them another owner or remove them first, or disable the user instead.";
    USER_OWNS_ACCOUNT = "This user owns {count} iCloud account. Give it another owner or remove it first, or disable the user instead.";
    // The overview's recent activity (lines, without a full stop).
    ACTIVITY_SYNC_DONE = "{account} finished syncing: {added} added, {updated} updated";
    ACTIVITY_DISK_FULL = "{account} failed to sync: not enough disk space";
    ACTIVITY_SYNC_FAILED = "{account} failed to sync";
    ACTIVITY_VIEWER = "{actor} made {target} a viewer of {account}";
    NOTE_PASSKEY_ADDED_TITLE = "New passkey for {user}";
    NOTE_PASSKEY_ADDED_BODY = "The passkey {name} can now sign in as {user} at {host}. If you didn't add it, remove it in Settings and administration › Sign-in and security and change your password.";
    NOTE_PASSWORD_CHANGED_TITLE = "Password changed for {user}";
    NOTE_PASSWORD_RESET_TITLE = "New password for {user}";
    NOTE_PASSKEYS_KEPT_BODY = "{count} passkeys still sign in as {user}. Remove any you don't recognise in Settings and administration › Sign-in and security.";
    NOTE_PASSKEY_KEPT_BODY = "{count} passkey still signs in as {user}. If you don't recognise it, remove it in Settings and administration › Sign-in and security.";
    NOTE_TEST_TITLE = "Test message from {instance}";
    NOTE_TEST_BODY = "Notifications from this service reach you here.";

    // Audit log entries.
    AUDIT_SIGN_IN = "{actor} signed in.";
    AUDIT_PASSWORD_OK = "{actor} entered the right password; two-step verification was still due.";
    AUDIT_SIGN_IN_FAILED = "A sign-in as {target} failed.";
    AUDIT_SIGN_IN_REFUSED = "{target} tried to sign in but is disabled.";
    AUDIT_LOCKED = "Signing in as {target} was locked after too many failed attempts.";
    AUDIT_MFA_FAILED = "A two-step verification code for {target} was not right.";
    AUDIT_CONFIRM_FAILED = "{target} entered a wrong password to confirm an action.";
    AUDIT_ELEVATE = "{actor} confirmed their password.";
    AUDIT_ELEVATE_PASSKEY = "{actor} confirmed it's them with a passkey.";
    AUDIT_PASSKEY_FAILED = "A passkey sign-in as {target} failed.";
    AUDIT_PASSKEY_ADD = "{actor} added a passkey.";
    AUDIT_PASSKEY_REMOVE = "{actor} removed a passkey.";
    AUDIT_PASSKEY_REMOVE_ALL = "{actor} removed the passkeys of {target}.";
    AUDIT_SIGN_OUT = "{actor} signed out.";
    AUDIT_IMPERSONATION_START = "{actor} signed in as {target}.";
    AUDIT_IMPERSONATION_END = "{actor} stopped signing in as {target}.";
    AUDIT_IMPERSONATION_END_IDLE = "{actor} stopped signing in as {target} after {minutes} minutes without activity.";
    AUDIT_IMPERSONATION_END_SIGNED_OUT = "{actor} stopped signing in as {target} by signing out.";
    AUDIT_IMPERSONATION_END_EXPIRED = "{actor} stopped signing in as {target}: the session expired.";
    AUDIT_IMPERSONATION_END_ROLE = "{actor} stopped signing in as {target}: the super administrator role moved to someone else.";
    AUDIT_IMPERSONATION_END_DISABLED = "{actor} stopped signing in as {target}: the user was disabled.";
    AUDIT_IMPERSONATION_END_DELETED = "{actor} stopped signing in as {target}: the user was deleted.";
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
    AUDIT_INTEGRATION_CREATE = "{actor} added a webhook.";
    AUDIT_INTEGRATION_UPDATE = "{actor} changed a webhook.";
    AUDIT_INTEGRATION_ENABLE = "{actor} turned on a webhook.";
    AUDIT_INTEGRATION_DISABLE = "{actor} turned off a webhook.";
    AUDIT_INTEGRATION_DELETE = "{actor} removed a webhook.";
    AUDIT_ACCESS_GRANT = "{actor} gave {target} access to an iCloud account.";
    AUDIT_ACCESS_SELF_GRANT = "{actor} gave themself access to an iCloud account.";
    AUDIT_ACCESS_REVOKE = "{actor} removed the access of {target} to an iCloud account.";
    AUDIT_ACCESS_FILES_GRANT = "{actor} let {target} see the files of an iCloud account.";
    AUDIT_ACCESS_FILES_REVOKE = "{actor} stopped {target} seeing the files of an iCloud account.";
    AUDIT_ACCESS_SELF_GRANT_REMOVED = "The update removed the access {target} had given themself to an iCloud account.";
    AUDIT_ACCESS_SELF_FILES_REMOVED = "The update stopped {target} seeing the files of an iCloud account, which they had let themself see.";
    AUDIT_FILES_ENABLE = "{actor} turned on the backup of files for an iCloud account.";
    AUDIT_FILES_DISABLE = "{actor} turned off the backup of files for an iCloud account.";
    AUDIT_FILES_UPDATE = "{actor} changed the files settings of an iCloud account.";
    AUDIT_FILES_TRASH = "{actor} removed {count} files of {account} from the vault.";
    AUDIT_FILES_TRASH_ONE = "{actor} removed {count} file of {account} from the vault.";
    AUDIT_FILES_RESTORE = "{actor} restored {count} files of {account} from the trash.";
    AUDIT_FILES_RESTORE_ONE = "{actor} restored {count} file of {account} from the trash.";
    AUDIT_FILES_CLEAR = "{actor} cleared {count} files of {account} from the trash.";
    AUDIT_FILES_CLEAR_ONE = "{actor} cleared {count} file of {account} from the trash.";
    AUDIT_FILES_EXPIRED = "{count} files of {account} were deleted from the NAS after {days} days in the trash.";
    AUDIT_FILES_EXPIRED_ONE = "{count} file of {account} was deleted from the NAS after {days} days in the trash.";
    AUDIT_ACCOUNT_CREATE = "{actor} added an iCloud account.";
    AUDIT_ACCOUNT_UPDATE = "{actor} changed an iCloud account.";
    AUDIT_ACCOUNT_DELETE = "{actor} removed an iCloud account.";
    AUDIT_ACCOUNT_ENABLE = "{actor} turned on an iCloud account.";
    AUDIT_ACCOUNT_DISABLE = "{actor} turned off an iCloud account.";
    AUDIT_ACCOUNT_SIGN_IN = "{actor} signed in to Apple for an iCloud account.";
    AUDIT_DELETIONS_CONFIRM = "{actor} let the photos held for an iCloud account go to the trash.";
    AUDIT_DELETIONS_DISMISS = "{actor} kept the photos held for an iCloud account.";
    AUDIT_FILES_HELD_CONFIRM = "{actor} let the files held for an iCloud account go to the trash.";
    AUDIT_FILES_HELD_DISMISS = "{actor} kept the files held for an iCloud account.";
    AUDIT_SHARED_HELD_CONFIRM = "{actor} let the items held in a shared album of an iCloud account go to the trash.";
    AUDIT_SHARED_HELD_DISMISS = "{actor} kept the items held in a shared album of an iCloud account.";
    AUDIT_CHANNEL_CREATE = "{actor} added the notification channel {name}.";
    AUDIT_CHANNEL_UPDATE = "{actor} changed the notification channel {name}.";
    AUDIT_CHANNEL_DELETE = "{actor} removed the notification channel {name}.";
    ROOT_SYSTEM = "{path} is a system folder; backups cannot go there.";
    ROOT_OVERLAPS = "{path} overlaps {other}, which is already allowed.";
    ROOT_MISSING = "There is no folder {path} in the container. Mount it first.";
    ROOT_NOT_WRITABLE = "The service may not write to {path}. Check the folder's owner and permissions.";
    ROOT_IN_USE = "{count} iCloud accounts back up under {path}. Move their backup folders first.";
    ROOT_IN_USE_ONE = "{count} iCloud account backs up under {path}. Move its backup folder first.";
    ROOT_LAST = "At least one backup root must remain.";
    AUDIT_ROOTS_ADD = "{actor} allowed backups under {path}.";
    AUDIT_ROOTS_REMOVE = "{actor} removed {path} from the backup roots.";
    AUDIT_OWNER_CHANGE = "{actor} made {target} the owner of an iCloud account.";
    AUDIT_OWNER_CHANGE_FROM = "{actor} made {target} the owner of an iCloud account; {previous}, the owner before, can still see it as a viewer.";
    AUDIT_ASSETS_TRASH = "{actor} removed {count} items of {account} from the vault.";
    AUDIT_ASSETS_TRASH_ONE = "{actor} removed {count} item of {account} from the vault.";
    AUDIT_ASSETS_RESTORE = "{actor} restored {count} items of {account} from the trash.";
    AUDIT_ASSETS_RESTORE_ONE = "{actor} restored {count} item of {account} from the trash.";
    AUDIT_ASSETS_CLEAR = "{actor} cleared {count} items of {account} from the trash.";
    AUDIT_ASSETS_CLEAR_ONE = "{actor} cleared {count} item of {account} from the trash.";
    AUDIT_ASSETS_EXPIRED = "{count} items of {account} were deleted from the NAS after {days} days in the trash.";
    AUDIT_ASSETS_EXPIRED_ONE = "{count} item of {account} was deleted from the NAS after {days} days in the trash.";
    AUDIT_FREE_SPACE_RUN = "{actor} freed iCloud storage: {count} photos from {account}.";
    AUDIT_FREE_SPACE_RUN_ONE = "{actor} freed iCloud storage: {count} photo from {account}.";
    AUDIT_FREE_SPACE_CANCEL = "{actor} cancelled freeing iCloud storage for {account} before anything moved.";
    AUDIT_OTHER = "{actor}: {action}.";

    // Update checks and upgrades.
    UPDATE_CHECK_FAILED = "The last check could not reach GitHub. It is tried again later.";
    UPDATE_VERSION_UNAVAILABLE = "Version {version} is not available. Check for new versions and try again.";
    UPGRADE_MANUAL_ONLY = "This installation is upgraded on the host. Run the commands shown in About and updates.";
    UPGRADE_IN_PROGRESS = "An upgrade is already running.";
    UPGRADE_RUNNER_UNREACHABLE = "The package that runs upgrades did not answer. Check that it is running in QTS, then try again.";
    UPGRADE_NO_IMAGE = "Version {version} names no image that can be installed from here. Upgrade on the host instead.";
    UPGRADE_PACKAGE_TOO_OLD = "Version {version} needs version {required} or later of the QNAP package. Upgrade the package in QTS first.";
    UPGRADE_HEALTH_TIMEOUT = "The new version didn't answer within {seconds} seconds of starting, so the previous version was put back. The website is back, and photos and settings haven't changed.";
    UPGRADE_NEW_VERSION_STOPPED = "The new version stopped soon after it started, so the previous version was put back. The website is back, and photos and settings haven't changed.";
    UPGRADE_NOT_STARTED = "The upgrade stopped before the service was restarted, so nothing changed.";
    UPGRADE_INTERRUPTED = "The upgrade was interrupted, so the previous version was put back. The website is back, and photos and settings haven't changed.";
    UPGRADE_OUT_OF_MEMORY = "The new version ran out of memory while updating the database structure (only about {freeBytes} was free on the NAS). Close apps you don't need on the NAS for now and try again; if it still fails, attach the log when you report the problem.";
    UPGRADE_DOWNLOAD_FAILED = "The new version couldn't be downloaded. Check the host's internet connection and try again.";
    UPGRADE_UNKNOWN = "The new version stopped for a reason it did not report. The log has the details.";
    UPGRADE_EXITED = "The new version stopped with exit code {exitCode}. The log has the details.";
    UPGRADE_BACKUP_FAILED = "The database couldn't be copied before the upgrade (about {freeBytes} is free in the data folder). Free up space there and try again.";
    UPGRADE_RUNNER_FAILED = "The helper that replaces the container stopped before it finished. The log has the details.";
    INSTALL_SOCKET_UNUSABLE = "The Docker socket is mounted, but the service can't use it. Check that the container may read and write it.";
    INSTALL_CONTAINER_UNKNOWN = "The service can't find its own container through the Docker socket, so it can't upgrade itself.";
    INSTALL_DATA_NOT_MOUNTED = "The data folder {path} is not a mounted folder or volume, so a new container would start without it. Mount it, then upgrade.";
    NOTE_UPDATE_TITLE = "Version {version} is available";
    NOTE_UPDATE_BODY = "See what's new in About and updates.";
    NOTE_UPGRADED_TITLE = "Upgraded to {version}";
    NOTE_UPGRADED_BODY = "Syncing has continued. See what's new in About and updates.";
    NOTE_UPGRADE_FAILED_TITLE = "The upgrade to {version} didn't finish";
    NOTE_UPGRADE_FAILED_BODY = "{from} was put back and nothing changed. See why in About and updates.";
    AUDIT_UPDATES_SKIP = "{actor} skipped version {version}.";
    AUDIT_UPDATES_UNSKIP = "{actor} asked to be reminded about version {version} again.";
    AUDIT_UPGRADE_START = "{actor} started an upgrade to {version}.";
    AUDIT_UPGRADE_DONE = "The upgrade to {version} finished.";
    AUDIT_UPGRADE_ROLLED_BACK = "The upgrade to {version} failed, so {from} was put back.";
    NOTE_PORTS_CHANGED_TITLE = "The ports changed";
    NOTE_PORTS_CHANGED_BODY = "HTTP is on port {http} and HTTPS on port {https} now; the QNAP package created the container again.";
    NOTE_PORTS_ROLLED_BACK_TITLE = "The ports didn't change";
    NOTE_PORTS_ROLLED_BACK_BODY = "The QNAP package switched back to port {http} for HTTP and {https} for HTTPS. See why in System › Network and HTTPS.";
    AUDIT_PORTS_CHANGE = "{actor} asked the QNAP package to change the ports.";
    AUDIT_PORTS_CHANGED = "The QNAP package changed the ports.";
    AUDIT_PORTS_ROLLED_BACK = "The QNAP package switched back to the previous ports.";
    AUDIT_FOLDER_MOVE = "{actor} moved the folders of {target} to {folder}.";
    AUDIT_FOLDER_MOVE_FAILED = "The folders of {target} did not move to {folder}.";
    UPGRADE_FOLDERS_MOVING = "An iCloud account's folders are moving. Try again in a minute.";
}

/// The keys used as notification titles and activity lines (short,
/// without a full stop).
pub const ALL_TITLES: &[Key] = &[
    NOTE_REAUTH_TITLE,
    NOTE_FOLDER_MOVED_TITLE,
    NOTE_FOLDER_NOT_MOVED_TITLE,
    NOTE_HELD_TITLE,
    NOTE_TLS_EXPIRING_TITLE,
    NOTE_TLS_EXPIRING_ONE_TITLE,
    NOTE_TLS_EXPIRING_TODAY_TITLE,
    NOTE_TLS_EXPIRED_TITLE,
    NOTE_TLS_RELOAD_TITLE,
    NOTE_NETWORK_TITLE,
    NOTE_OTHER_TITLE,
    NOTE_SYNC_FAILED_TITLE,
    NOTE_SYNC_STOPPED_TITLE,
    NOTE_SYNC_DONE_TITLE,
    NOTE_SYNC_STARTED_TITLE,
    NOTE_STORAGE_DAYS_TITLE,
    NOTE_STORAGE_ONE_DAY_TITLE,
    NOTE_STORAGE_TODAY_TITLE,
    NOTE_STORAGE_PERCENT_TITLE,
    NOTE_STORAGE_ALMOST_FULL_TITLE,
    NOTE_TEST_TITLE,
    NOTE_PASSKEY_ADDED_TITLE,
    NOTE_PASSWORD_CHANGED_TITLE,
    NOTE_PASSWORD_RESET_TITLE,
    NOTE_UPDATE_TITLE,
    NOTE_UPGRADED_TITLE,
    NOTE_UPGRADE_FAILED_TITLE,
    NOTE_PORTS_CHANGED_TITLE,
    NOTE_PORTS_ROLLED_BACK_TITLE,
    NOTE_FREE_SPACE_DONE_TITLE,
    NOTE_FREE_SPACE_PARTIAL_TITLE,
    ACTIVITY_SYNC_DONE,
    ACTIVITY_DISK_FULL,
    ACTIVITY_SYNC_FAILED,
    ACTIVITY_VIEWER,
];

/// The message that says to wait `seconds` in the words of `key`'s family:
/// a singular sentence for one (minute, second), and the waits for Apple,
/// which can last a day, in hours or days (`hours`, `days` are then set
/// beside `minutes`). `None` when `key` reads well as it is.
pub fn waiting(key: &str, seconds: u64) -> Option<(Key, Option<(&'static str, u64)>)> {
    let minutes = seconds.div_ceil(60);
    let one = |single: Key| (minutes == 1).then_some((single, None));
    match key {
        k if k == LOCKED.text() => one(LOCKED_ONE),
        k if k == RATE_LIMITED.text() => one(RATE_LIMITED_ONE),
        k if k == LINK_TOO_MANY.text() => one(LINK_TOO_MANY_ONE),
        k if k == LINK_PAUSED_APPLE_ID.text() => one(LINK_PAUSED_APPLE_ID_MINUTE),
        k if k == LINK_PAUSED_HOST.text() => one(LINK_PAUSED_HOST_MINUTE),
        k if k == APPLE_CODE_TOO_SOON.text() => {
            (seconds == 1).then_some((APPLE_CODE_TOO_SOON_ONE, None))
        }
        k if k == APPLE_THROTTLED.text() => long_wait(
            seconds,
            [
                APPLE_THROTTLED_MINUTE,
                APPLE_THROTTLED_HOUR,
                APPLE_THROTTLED_HOURS,
            ],
            Some(APPLE_THROTTLED_DAYS),
        ),
        k if k == SYNC_TOO_SOON.text() => long_wait(
            seconds,
            [
                SYNC_TOO_SOON_MINUTE,
                SYNC_TOO_SOON_HOUR,
                SYNC_TOO_SOON_HOURS,
            ],
            Some(SYNC_TOO_SOON_DAYS),
        ),
        // A day at most, so always in hours.
        k if k == LINK_PAUSED_REFUSED.text() => long_wait(
            seconds,
            [
                LINK_PAUSED_REFUSED_MINUTE,
                LINK_PAUSED_REFUSED_HOUR,
                LINK_PAUSED_REFUSED_HOURS,
            ],
            None,
        ),
        _ => None,
    }
}

/// A wait which can last a day: one minute, minutes (the family's own
/// key, `None`), hours, or days from two days when the family has them.
/// `keys` are the family's minute, hour and hours sentences.
fn long_wait(
    seconds: u64,
    keys: [Key; 3],
    days: Option<Key>,
) -> Option<(Key, Option<(&'static str, u64)>)> {
    let [minute, hour, hours_key] = keys;
    let minutes = seconds.div_ceil(60);
    let hours = seconds.div_ceil(3600);
    if minutes < 60 {
        (minutes == 1).then_some((minute, None))
    } else if minutes == 60 {
        None
    } else if let Some(days) = days.filter(|_| hours >= 48) {
        Some((days, Some(("days", seconds.div_ceil(86_400)))))
    } else {
        let key = if hours == 1 { hour } else { hours_key };
        Some((key, Some(("hours", hours))))
    }
}

/// The title of a certificate's expiry notice for `days` left.
pub fn tls_expiry_title(days: i64) -> Key {
    match days {
        d if d < 0 => NOTE_TLS_EXPIRED_TITLE,
        0 => NOTE_TLS_EXPIRING_TODAY_TITLE,
        1 => NOTE_TLS_EXPIRING_ONE_TITLE,
        _ => NOTE_TLS_EXPIRING_TITLE,
    }
}

/// The message of a code the engine or the catalog stores (why an
/// account or a run is in its state).
pub fn of_code(code: &str) -> Key {
    match code {
        "account.session_expired" => SESSION_EXPIRED,
        "sync.disk_full" => SYNC_DISK_FULL,
        "sync.throttled" => SYNC_THROTTLED,
        "sync.session_rejected" => SYNC_SESSION_REJECTED,
        "sync.paused_failures" => SYNC_PAUSED_FAILURES,
        "sync.write_failed" => SYNC_WRITE_FAILED,
        "sync.config_invalid" => SYNC_CONFIG_INVALID,
        "sync.icloud_error" => SYNC_ICLOUD_ERROR,
        "sync.cancelled" => SYNC_CANCELLED,
        "sync.interrupted" => SYNC_INTERRUPTED,
        "sync.already_running" => SYNC_ALREADY_RUNNING,
        "shared_albums.needs_account_folder" => SHARED_ALBUMS_NEED_ACCOUNT_FOLDER,
        "shared_album.sync_failed" => SHARED_ALBUM_SYNC_FAILED,
        _ => SYNC_FAILED,
    }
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

/// A notification's text: a title and an optional body, both message keys,
/// sharing one set of arguments.
#[derive(Debug, Clone, PartialEq)]
pub struct Notice {
    pub title: String,
    pub body: Option<String>,
    pub args: Map<String, Value>,
}

impl Notice {
    pub fn new(title: Key, body: Option<Key>) -> Self {
        Self {
            title: title.text().to_owned(),
            body: body.map(|b| b.text().to_owned()),
            args: Map::new(),
        }
    }

    pub fn arg(mut self, name: &str, value: impl Into<Value>) -> Self {
        self.args.insert(name.to_owned(), value.into());
        self
    }

    /// The placeholders of the title and body without a value.
    pub fn missing(&self) -> Vec<String> {
        let mut out = placeholders(&self.title);
        if let Some(b) = &self.body {
            out.extend(placeholders(b));
        }
        out.retain(|p| !self.args.contains_key(p));
        out
    }

    /// As stored with the notification.
    pub fn to_value(&self) -> Value {
        serde_json::json!({ "title": self.title, "body": self.body, "args": self.args })
    }

    /// From a stored notification, if it was stored this way.
    pub fn from_value(v: &Value) -> Option<Self> {
        Some(Self {
            title: v.get("title")?.as_str()?.to_owned(),
            body: v.get("body").and_then(Value::as_str).map(str::to_owned),
            args: v
                .get("args")
                .and_then(Value::as_object)
                .cloned()
                .unwrap_or_default(),
        })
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
            INVALID_CREDENTIALS_SOME_LEFT.placeholders(),
            vec!["remainingAttempts", "lockMinutes"]
        );
        let n = Notice::new(NOTE_TLS_EXPIRING_TITLE, Some(NOTE_TLS_EXPIRING_BODY)).arg("days", 3);
        assert_eq!(n.missing(), vec!["domain", "expiresAt"]);
        assert_eq!(Notice::from_value(&n.to_value()).unwrap(), n);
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
    fn waiting_is_worded_for_the_time() {
        use crate::error::ApiError;
        use http::StatusCode;
        let e = |code, s| ApiError::new(StatusCode::TOO_MANY_REQUESTS, code).retry_after(s);
        let one = e("rate_limited", 40);
        assert_eq!(one.message.message, RATE_LIMITED_ONE.text());
        assert_eq!(one.message.args["minutes"], 1);
        assert_eq!(e("rate_limited", 61).message.message, RATE_LIMITED.text());
        assert_eq!(e("auth.locked", 59).message.message, LOCKED_ONE.text());
        assert_eq!(
            e("link.too_many", 60).message.message,
            LINK_TOO_MANY_ONE.text()
        );
        // Apple's limits: minutes, then hours, then days.
        assert_eq!(
            e("apple.throttled", 60).message.message,
            APPLE_THROTTLED_MINUTE.text()
        );
        assert_eq!(
            e("apple.throttled", 900).message.message,
            APPLE_THROTTLED.text()
        );
        let hour = e("apple.throttled", 3_601);
        assert_eq!(hour.message.message, APPLE_THROTTLED_HOURS.text());
        assert_eq!(hour.message.args["hours"], 2);
        assert_eq!(hour.message.args["minutes"], 61);
        let day = e("apple.throttled", 86_400);
        assert_eq!(day.message.message, APPLE_THROTTLED_HOURS.text());
        assert_eq!(day.message.args["hours"], 24);
        let days = e("apple.throttled", 3 * 86_400);
        assert_eq!(days.message.message, APPLE_THROTTLED_DAYS.text());
        assert_eq!(days.message.args["days"], 3);
        assert_eq!(
            e("apple.code_too_soon", 1).message.message,
            APPLE_CODE_TOO_SOON_ONE.text()
        );
        // A manual sync too soon after Apple asked to slow down: the same.
        assert_eq!(
            e("sync.too_soon", 30).message.message,
            SYNC_TOO_SOON_MINUTE.text()
        );
        assert_eq!(
            e("sync.too_soon", 900).message.message,
            SYNC_TOO_SOON.text()
        );
        let hours = e("sync.too_soon", 7_200 + 1);
        assert_eq!(hours.message.message, SYNC_TOO_SOON_HOURS.text());
        assert_eq!(hours.message.args["hours"], 3);
        let days = e("sync.too_soon", 2 * 86_400);
        assert_eq!(days.message.message, SYNC_TOO_SOON_DAYS.text());
        assert_eq!(days.message.args["days"], 2);
        // This service's own pauses: the refused sign-ins' lasts up to a
        // day (minutes, then hours); the others an hour at most.
        let paused = |key: Key, s| {
            ApiError::new(StatusCode::TOO_MANY_REQUESTS, "link.paused")
                .with_message(Message::new(key))
                .retry_after(s)
        };
        assert_eq!(
            e("link.paused", 30).message.message,
            LINK_PAUSED_REFUSED_MINUTE.text()
        );
        assert_eq!(
            e("link.paused", 1_800).message.message,
            LINK_PAUSED_REFUSED.text()
        );
        let day = e("link.paused", 86_400);
        assert_eq!(day.message.message, LINK_PAUSED_REFUSED_HOURS.text());
        assert_eq!(day.message.args["hours"], 24);
        // Never in days.
        let longer = e("link.paused", 3 * 86_400);
        assert_eq!(longer.message.message, LINK_PAUSED_REFUSED_HOURS.text());
        assert_eq!(longer.message.args["hours"], 72);
        for (key, minute) in [
            (LINK_PAUSED_APPLE_ID, LINK_PAUSED_APPLE_ID_MINUTE),
            (LINK_PAUSED_HOST, LINK_PAUSED_HOST_MINUTE),
        ] {
            assert_eq!(paused(key, 45).message.message, minute.text());
            let hour = paused(key, 3_600);
            assert_eq!(hour.message.message, key.text());
            assert_eq!(hour.message.args["minutes"], 60);
        }
        assert_eq!(tls_expiry_title(30), NOTE_TLS_EXPIRING_TITLE);
        assert_eq!(tls_expiry_title(1), NOTE_TLS_EXPIRING_ONE_TITLE);
        assert_eq!(tls_expiry_title(0), NOTE_TLS_EXPIRING_TODAY_TITLE);
        assert_eq!(tls_expiry_title(-2), NOTE_TLS_EXPIRED_TITLE);
    }

    #[test]
    fn keys_are_well_formed() {
        for k in ALL {
            let t = k.text();
            // Sentences end with a full stop; only titles may not.
            assert!(
                t.ends_with('.') || ALL_TITLES.contains(k),
                "{t:?} is not a sentence"
            );
            // A capital, a placeholder, or a name written in lower case.
            assert!(
                t.chars()
                    .next()
                    .is_some_and(|c| c.is_uppercase() || c == '{')
                    || t.starts_with("iCloud "),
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
