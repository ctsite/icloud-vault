//! Hard limits on signing in to Apple.
//!
//! Apple limits how often an Apple ID may sign in (about ten SRP exchanges
//! in a rolling window, by other clients' experience) and locks it after
//! too many wrong passwords; a locked Apple ID can only be unlocked by its
//! owner at Apple. So every sign-in the service starts is written to the
//! catalog before it is sent (and survives a restart), and a new one is
//! refused, never retried, when:
//!
//! * the Apple ID had [`AppleLimits::per_apple_id`] sign-ins within the
//!   window, or the service as a whole [`AppleLimits::per_instance`];
//! * Apple refused signing in to it [`AppleLimits::wrong_passwords`]
//!   times within [`AppleLimits::wrong_password_window`]: a wrong password,
//!   or a refusal with a code whose meaning is not known (Apple's code for
//!   a wrong password may be one of those);
//! * Apple said it is locked, or asked to slow down, recently.
//!
//! The first two are this service's own pauses and say so (`429
//! link.paused`, with the reason); only the last answers in Apple's name
//! (`apple.account_locked`, `apple.throttled`), as Apple did.
//!
//! Apple IDs are recorded as a hash of their lower-case form, so any user
//! typing the same Apple ID counts against the same limit.

use std::time::Duration;

use http::StatusCode;
use icv_catalog::{AccountId, AppleSignIn, UserId};

use crate::error::ApiError;
use crate::messages::{self as m, Key, Message};
use crate::state::AppState;
use crate::util::{hex, rfc3339, sha256_labelled};

/// How a sign-in ended, as recorded.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    /// Signed in (with the trust token, or after the code).
    Ok,
    /// The password was right; a code is due.
    SecondFactor,
    WrongPassword,
    /// The password check was refused with a code whose meaning is not
    /// known; counted with wrong passwords, as it may be one.
    Refused,
    Locked,
    Throttled,
    /// Anything else (an unexpected answer, no connection).
    Error,
}

impl Outcome {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Ok => "ok",
            Self::SecondFactor => "second_factor",
            Self::WrongPassword => "wrong_password",
            Self::Refused => "refused",
            Self::Locked => "locked",
            Self::Throttled => "throttled",
            Self::Error => "error",
        }
    }
}

/// Whether a recorded sign-in counts towards
/// [`AppleLimits::wrong_passwords`]: Apple refused the password, or refused
/// the sign-in with a code whose meaning is not known.
fn refused(s: &AppleSignIn) -> bool {
    matches!(
        s.outcome.as_deref(),
        Some(o) if o == Outcome::WrongPassword.as_str() || o == Outcome::Refused.as_str()
    )
}

/// The key an Apple ID is counted under.
pub fn apple_key(apple_id: &str) -> String {
    hex(&sha256_labelled(
        "icloud-vault apple id",
        apple_id.trim().to_lowercase().as_bytes(),
    ))
}

fn ms(d: Duration) -> i64 {
    i64::try_from(d.as_millis()).unwrap_or(i64::MAX)
}

fn seconds_until(at: i64, now: i64) -> u64 {
    u64::try_from((at - now).max(1000) / 1000).unwrap_or(1)
}

/// The technical details of the refusals: this service's own pauses
/// (`link.paused`), then Apple's recorded answers.
pub const REFUSED_LIMIT: &str = "Apple refused signing in to this Apple ID too often recently";
pub const APPLE_ID_LIMIT: &str = "this Apple ID was signed in to too often recently";
pub const INSTANCE_LIMIT: &str = "this service signed in to Apple too often recently";
pub const RECENTLY_LOCKED: &str = "Apple said this Apple ID is locked";
pub const RECENTLY_THROTTLED: &str = "Apple asked to slow down";

/// Why this service pauses signing in to Apple by itself (`args.reason`
/// of `429 link.paused`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pause {
    /// Apple refused signing in to the Apple ID too often recently (wrong
    /// passwords, or refusals it did not explain).
    RefusedSignIns,
    /// The Apple ID was signed in to too often within the window.
    AppleIdSignIns,
    /// The whole service signed in to Apple too often within the window.
    HostSignIns,
}

impl Pause {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::RefusedSignIns => "refused_sign_ins",
            Self::AppleIdSignIns => "apple_id_sign_ins",
            Self::HostSignIns => "host_sign_ins",
        }
    }

    fn key(self) -> Key {
        match self {
            Self::RefusedSignIns => m::LINK_PAUSED_REFUSED,
            Self::AppleIdSignIns => m::LINK_PAUSED_APPLE_ID,
            Self::HostSignIns => m::LINK_PAUSED_HOST,
        }
    }

    fn detail(self) -> &'static str {
        match self {
            Self::RefusedSignIns => REFUSED_LIMIT,
            Self::AppleIdSignIns => APPLE_ID_LIMIT,
            Self::HostSignIns => INSTANCE_LIMIT,
        }
    }
}

/// `429 link.paused`: why (`reason`, and `count`, the refusals or
/// sign-ins counted), and until when (`retryAt`, with `minutes` and
/// `retryAfterSeconds`).
fn paused(reason: Pause, count: usize, until: i64, now: i64) -> ApiError {
    ApiError::new(StatusCode::TOO_MANY_REQUESTS, "link.paused")
        .with_message(Message::new(reason.key()))
        .detail(reason.detail())
        .arg("reason", reason.as_str())
        .arg("count", count)
        .arg("retryAt", rfc3339(until))
        .retry_after(seconds_until(until, now))
}

/// A sign-in under way.
#[derive(Debug, Clone, Copy)]
pub struct Attempt {
    id: i64,
}

/// Decides from the recorded sign-ins whether another may start now.
pub fn decide(
    limits: &crate::state::AppleLimits,
    key: &str,
    all: &[AppleSignIn],
    now: i64,
) -> Result<(), ApiError> {
    let window_start = now - ms(limits.window);
    let mine: Vec<&AppleSignIn> = all.iter().filter(|s| s.apple_key == key).collect();
    if let Some(l) = mine
        .iter()
        .find(|s| s.outcome.as_deref() == Some(Outcome::Locked.as_str()))
        .filter(|s| s.at + ms(limits.after_locked) > now)
    {
        return Err(ApiError::new(StatusCode::CONFLICT, "apple.account_locked")
            .detail(RECENTLY_LOCKED)
            .retry_after(seconds_until(l.at + ms(limits.after_locked), now)));
    }
    if let Some(t) = mine
        .iter()
        .find(|s| s.outcome.as_deref() == Some(Outcome::Throttled.as_str()))
        .filter(|s| s.at + ms(limits.after_throttled) > now)
    {
        return Err(
            ApiError::new(StatusCode::TOO_MANY_REQUESTS, "apple.throttled")
                .detail(RECENTLY_THROTTLED)
                .retry_after(seconds_until(t.at + ms(limits.after_throttled), now)),
        );
    }
    let wrong: Vec<&&AppleSignIn> = mine
        .iter()
        .filter(|s| refused(s))
        .filter(|s| s.at > now - ms(limits.wrong_password_window))
        .collect();
    if wrong.len() >= limits.wrong_passwords as usize {
        // The oldest of the last ones decides when another may go.
        let oldest = wrong[limits.wrong_passwords as usize - 1].at;
        return Err(paused(
            Pause::RefusedSignIns,
            wrong.len(),
            oldest + ms(limits.wrong_password_window),
            now,
        ));
    }
    let recent: Vec<&&AppleSignIn> = mine.iter().filter(|s| s.at > window_start).collect();
    if recent.len() >= limits.per_apple_id as usize {
        let oldest = recent[limits.per_apple_id as usize - 1].at;
        return Err(paused(
            Pause::AppleIdSignIns,
            recent.len(),
            oldest + ms(limits.window),
            now,
        ));
    }
    let everyone: Vec<&AppleSignIn> = all.iter().filter(|s| s.at > window_start).collect();
    if everyone.len() >= limits.per_instance as usize {
        let oldest = everyone[limits.per_instance as usize - 1].at;
        return Err(paused(
            Pause::HostSignIns,
            everyone.len(),
            oldest + ms(limits.window),
            now,
        ));
    }
    Ok(())
}

/// Checks the limits and records a sign-in that is about to be sent.
pub async fn begin(
    state: &AppState,
    apple_id: &str,
    account: Option<AccountId>,
    user: Option<UserId>,
) -> Result<Attempt, ApiError> {
    let key = apple_key(apple_id);
    let limits = state.options().apple_limits;
    let now = state.now_ms();
    let since = now
        - [
            limits.window,
            limits.wrong_password_window,
            limits.after_locked,
            limits.after_throttled,
        ]
        .into_iter()
        .map(ms)
        .max()
        .unwrap_or(0);
    // One at a time, so two requests cannot both pass the check.
    let _guard = state.inner.flows.sign_in_lock.lock().await;
    let all = state
        .db(move |c| c.reader()?.apple_sign_ins(None, since))
        .await?;
    decide(&limits, &key, &all, now)?;
    let id = state
        .db(move |c| c.writer()?.begin_apple_sign_in(&key, account, user, now))
        .await?;
    Ok(Attempt { id })
}

/// Records how a sign-in ended.
pub async fn finish(state: &AppState, attempt: Attempt, outcome: Outcome) {
    let id = attempt.id;
    if let Err(e) = state
        .db(move |c| c.writer()?.finish_apple_sign_in(id, outcome.as_str()))
        .await
    {
        tracing::warn!(code = e.code, "cannot record how an Apple sign-in ended");
    }
}

/// Whether the service may sign in to Apple by itself for an account
/// (once per [`AppleLimits::unattended_every`], never after a refused
/// sign-in within the window, whatever Apple's code), besides the limits
/// above.
pub async fn unattended_allowed(state: &AppState, apple_id: &str, account: AccountId) -> bool {
    let limits = state.options().apple_limits;
    let now = state.now_ms();
    let key = apple_key(apple_id);
    let since = now - ms(limits.unattended_every.max(limits.wrong_password_window));
    let Ok(all) = state
        .db(move |c| c.reader()?.apple_sign_ins(Some(&key), since))
        .await
    else {
        return false;
    };
    unattended_decide(&limits, account, &all, now)
}

/// [`unattended_allowed`] from the Apple ID's recorded sign-ins.
fn unattended_decide(
    limits: &crate::state::AppleLimits,
    account: AccountId,
    mine: &[AppleSignIn],
    now: i64,
) -> bool {
    let recent_auto = mine.iter().any(|s| {
        s.account == Some(account) && s.user.is_none() && s.at > now - ms(limits.unattended_every)
    });
    let refusals = mine
        .iter()
        .any(|s| refused(s) && s.at > now - ms(limits.wrong_password_window));
    !recent_auto && !refusals
}

/// Forgets sign-ins older than every window.
pub async fn prune(state: &AppState) {
    let limits = state.options().apple_limits;
    let keep = [
        limits.window,
        limits.wrong_password_window,
        limits.after_locked,
        limits.after_throttled,
        limits.unattended_every,
    ]
    .into_iter()
    .map(ms)
    .max()
    .unwrap_or(0);
    let before = state.now_ms() - keep - 3_600_000;
    let _ = state
        .db(move |c| c.writer()?.prune_apple_sign_ins(before))
        .await;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::AppleLimits;

    fn s(key: &str, at: i64, outcome: Option<Outcome>) -> AppleSignIn {
        AppleSignIn {
            id: at,
            apple_key: key.into(),
            account: None,
            user: None,
            at,
            outcome: outcome.map(|o| o.as_str().to_owned()),
        }
    }

    #[test]
    fn limits_count_per_apple_id_and_per_instance() {
        let l = AppleLimits::default();
        let now = 10_000_000_000;
        let min = 60_000;
        assert!(decide(&l, "a", &[], now).is_ok());
        let five: Vec<_> = (0..5)
            .map(|i| s("a", now - (i + 1) * min, Some(Outcome::SecondFactor)))
            .collect();
        let e = decide(&l, "a", &five, now).unwrap_err();
        assert_eq!(e.detail.as_deref(), Some(APPLE_ID_LIMIT));
        // This service's own pause, not Apple's: said as such, with why
        // and until when.
        assert_eq!(
            (e.status, e.code),
            (StatusCode::TOO_MANY_REQUESTS, "link.paused")
        );
        assert_eq!(e.message.message, m::LINK_PAUSED_APPLE_ID.text());
        assert_eq!(e.message.args["reason"], "apple_id_sign_ins");
        assert_eq!(e.message.args["count"], 5);
        // The oldest of the five went 5 minutes ago: 55 minutes left.
        assert_eq!(e.message.args["minutes"], 55);
        assert_eq!(e.message.args["retryAfterSeconds"], 55 * 60);
        assert_eq!(e.message.args["retryAt"], rfc3339(now + 55 * min));
        assert!(e.message.missing().is_empty());
        // Another Apple ID is not affected, until the whole service is.
        assert!(decide(&l, "b", &five, now).is_ok());
        let many: Vec<_> = (0..20)
            .map(|i| s(&format!("k{i}"), now - min, Some(Outcome::Ok)))
            .collect();
        let e = decide(&l, "b", &many, now).unwrap_err();
        assert_eq!(e.code, "link.paused");
        assert_eq!(e.detail.as_deref(), Some(INSTANCE_LIMIT));
        assert_eq!(e.message.message, m::LINK_PAUSED_HOST.text());
        assert_eq!(e.message.args["reason"], "host_sign_ins");
        assert_eq!(e.message.args["count"], 20);
        assert!(e.message.missing().is_empty());
        // A minute left is said as one.
        let last: Vec<_> = (0..5)
            .map(|i| s("a", now - 59 * min - i, Some(Outcome::Ok)))
            .collect();
        let e = decide(&l, "a", &last, now).unwrap_err();
        assert_eq!(e.message.message, m::LINK_PAUSED_APPLE_ID_MINUTE.text());
        assert_eq!(e.message.args["minutes"], 1);
        // Outside the window they no longer count.
        let old: Vec<_> = (0..5)
            .map(|i| s("a", now - 2 * 3_600_000 - i, Some(Outcome::Ok)))
            .collect();
        assert!(decide(&l, "a", &old, now).is_ok());
    }

    #[test]
    fn refused_sign_ins_locks_and_throttling_stop_further_tries() {
        let l = AppleLimits::default();
        let now = 10_000_000_000;
        // Newest first, as the catalog lists them.
        let two = [
            s("a", now - 9 * 3_600_000, Some(Outcome::WrongPassword)),
            s("a", now - 10 * 3_600_000, Some(Outcome::WrongPassword)),
        ];
        let e = decide(&l, "a", &two, now).unwrap_err();
        assert_eq!(e.detail.as_deref(), Some(REFUSED_LIMIT));
        assert_eq!(
            (e.status, e.code),
            (StatusCode::TOO_MANY_REQUESTS, "link.paused")
        );
        assert_eq!(e.message.args["reason"], "refused_sign_ins");
        assert_eq!(e.message.args["count"], 2);
        // The first went 10 hours ago: 14 hours left, said in hours.
        assert_eq!(e.message.message, m::LINK_PAUSED_REFUSED_HOURS.text());
        assert_eq!(e.message.args["hours"], 14);
        assert_eq!(e.message.args["retryAt"], rfc3339(now + 14 * 3_600_000));
        assert!(e.message.missing().is_empty());
        assert!(decide(&l, "a", &two[..1], now).is_ok());
        // Nearly a day later: minutes.
        let old = [
            s("a", now - 23 * 3_600_000, Some(Outcome::WrongPassword)),
            s(
                "a",
                now - 24 * 3_600_000 + 30 * 60_000,
                Some(Outcome::WrongPassword),
            ),
        ];
        let e = decide(&l, "a", &old, now).unwrap_err();
        assert_eq!(e.message.message, m::LINK_PAUSED_REFUSED.text());
        assert_eq!(e.message.args["minutes"], 30);
        // Apple's own answers, as Apple gave them.
        let locked = [s("a", now - 3_600_000, Some(Outcome::Locked))];
        assert_eq!(
            decide(&l, "a", &locked, now).unwrap_err().code,
            "apple.account_locked"
        );
        let throttled = [s("a", now - 60_000, Some(Outcome::Throttled))];
        let e = decide(&l, "a", &throttled, now).unwrap_err();
        assert_eq!(e.code, "apple.throttled");
        assert_eq!(e.detail.as_deref(), Some(RECENTLY_THROTTLED));
        // Refusals with a code whose meaning is not known count as wrong
        // passwords do, alone or together with one.
        for pair in [
            [Outcome::Refused, Outcome::Refused],
            [Outcome::Refused, Outcome::WrongPassword],
        ] {
            let two = [
                s("a", now - 2 * 3_600_000, Some(pair[0])),
                s("a", now - 3 * 3_600_000, Some(pair[1])),
            ];
            let e = decide(&l, "a", &two, now).unwrap_err();
            assert_eq!(e.message.args["reason"], "refused_sign_ins", "{pair:?}");
            assert_eq!(e.message.args["count"], 2);
        }
        // Errors that were no refusal (an unexpected answer, no
        // connection) use up no tries.
        let errors = [
            s("a", now - 2 * 3_600_000, Some(Outcome::Error)),
            s("a", now - 3 * 3_600_000, Some(Outcome::Error)),
        ];
        assert!(decide(&l, "a", &errors, now).is_ok());
        // A sign-in still under way counts too.
        let running: Vec<_> = (0..5).map(|i| s("a", now - i, None)).collect();
        assert!(decide(&l, "a", &running, now).is_err());
    }

    #[test]
    fn signing_in_by_itself_stops_after_any_refusal() {
        let l = AppleLimits::default();
        let now = 10_000_000_000;
        let account = AccountId::new(7);
        let by_person = |at, o| AppleSignIn {
            user: Some(UserId::new(1)),
            ..s("a", at, o)
        };
        assert!(unattended_decide(&l, account, &[], now));
        for o in [Outcome::WrongPassword, Outcome::Refused] {
            let one = [by_person(now - 20 * 3_600_000, Some(o))];
            assert!(!unattended_decide(&l, account, &one, now), "{o:?}");
            // Not after the window.
            let old = [by_person(now - 25 * 3_600_000, Some(o))];
            assert!(unattended_decide(&l, account, &old, now), "{o:?}");
        }
        let other = [by_person(now - 3_600_000, Some(Outcome::Error))];
        assert!(unattended_decide(&l, account, &other, now));
        // Once per 12 hours by itself.
        let auto = [AppleSignIn {
            account: Some(account),
            ..s("a", now - 3_600_000, Some(Outcome::Ok))
        }];
        assert!(!unattended_decide(&l, account, &auto, now));
    }

    #[test]
    fn apple_ids_count_alike_whatever_their_case() {
        assert_eq!(
            apple_key(" Someone@Example.COM "),
            apple_key("someone@example.com")
        );
        assert_ne!(apple_key("a@example.com"), apple_key("b@example.com"));
    }
}
