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
//! * its password was refused [`AppleLimits::wrong_passwords`] times
//!   within [`AppleLimits::wrong_password_window`];
//! * Apple said it is locked, or asked to slow down, recently.
//!
//! Apple IDs are recorded as a hash of their lower-case form, so any user
//! typing the same Apple ID counts against the same limit.

use std::time::Duration;

use http::StatusCode;
use icv_catalog::{AccountId, AppleSignIn, UserId};

use crate::error::ApiError;
use crate::state::AppState;
use crate::util::{hex, sha256_labelled};

/// How a sign-in ended, as recorded.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    /// Signed in (with the trust token, or after the code).
    Ok,
    /// The password was right; a code is due.
    SecondFactor,
    WrongPassword,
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
            Self::Locked => "locked",
            Self::Throttled => "throttled",
            Self::Error => "error",
        }
    }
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

/// The technical details of this service's own refusals (all answered as
/// `apple.throttled`, as Apple's own limit is).
pub const PASSWORD_LIMIT: &str = "the password of this Apple ID was refused too often recently";
pub const APPLE_ID_LIMIT: &str = "this Apple ID was signed in to too often recently";
pub const INSTANCE_LIMIT: &str = "this service signed in to Apple too often recently";
pub const RECENTLY_LOCKED: &str = "Apple said this Apple ID is locked";
pub const RECENTLY_THROTTLED: &str = "Apple asked to slow down";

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
        .filter(|s| s.outcome.as_deref() == Some(Outcome::WrongPassword.as_str()))
        .filter(|s| s.at > now - ms(limits.wrong_password_window))
        .collect();
    if wrong.len() >= limits.wrong_passwords as usize {
        // The oldest of the last ones decides when another may go.
        let oldest = wrong[limits.wrong_passwords as usize - 1].at;
        return Err(
            ApiError::new(StatusCode::TOO_MANY_REQUESTS, "apple.throttled")
                .detail(PASSWORD_LIMIT)
                .arg("count", wrong.len())
                .retry_after(seconds_until(
                    oldest + ms(limits.wrong_password_window),
                    now,
                )),
        );
    }
    let recent: Vec<&&AppleSignIn> = mine.iter().filter(|s| s.at > window_start).collect();
    if recent.len() >= limits.per_apple_id as usize {
        let oldest = recent[limits.per_apple_id as usize - 1].at;
        return Err(
            ApiError::new(StatusCode::TOO_MANY_REQUESTS, "apple.throttled")
                .detail(APPLE_ID_LIMIT)
                .retry_after(seconds_until(oldest + ms(limits.window), now)),
        );
    }
    let everyone: Vec<&AppleSignIn> = all.iter().filter(|s| s.at > window_start).collect();
    if everyone.len() >= limits.per_instance as usize {
        let oldest = everyone[limits.per_instance as usize - 1].at;
        return Err(
            ApiError::new(StatusCode::TOO_MANY_REQUESTS, "apple.throttled")
                .detail(INSTANCE_LIMIT)
                .retry_after(seconds_until(oldest + ms(limits.window), now)),
        );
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
/// password within the window), besides the limits above.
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
    let recent_auto = all.iter().any(|s| {
        s.account == Some(account) && s.user.is_none() && s.at > now - ms(limits.unattended_every)
    });
    let refused = all
        .iter()
        .any(|s| s.outcome.as_deref() == Some(Outcome::WrongPassword.as_str()));
    !recent_auto && !refused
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
        // Another Apple ID is not affected, until the whole service is.
        assert!(decide(&l, "b", &five, now).is_ok());
        let many: Vec<_> = (0..20)
            .map(|i| s(&format!("k{i}"), now - min, Some(Outcome::Ok)))
            .collect();
        assert_eq!(
            decide(&l, "b", &many, now).unwrap_err().code,
            "apple.throttled"
        );
        // Outside the window they no longer count.
        let old: Vec<_> = (0..5)
            .map(|i| s("a", now - 2 * 3_600_000 - i, Some(Outcome::Ok)))
            .collect();
        assert!(decide(&l, "a", &old, now).is_ok());
    }

    #[test]
    fn refused_passwords_locks_and_throttling_stop_further_tries() {
        let l = AppleLimits::default();
        let now = 10_000_000_000;
        let two = [
            s("a", now - 10 * 3_600_000, Some(Outcome::WrongPassword)),
            s("a", now - 9 * 3_600_000, Some(Outcome::WrongPassword)),
        ];
        let e = decide(&l, "a", &two, now).unwrap_err();
        assert_eq!(e.detail.as_deref(), Some(PASSWORD_LIMIT));
        assert_eq!(e.status, StatusCode::TOO_MANY_REQUESTS);
        assert!(decide(&l, "a", &two[..1], now).is_ok());
        let locked = [s("a", now - 3_600_000, Some(Outcome::Locked))];
        assert_eq!(
            decide(&l, "a", &locked, now).unwrap_err().code,
            "apple.account_locked"
        );
        let throttled = [s("a", now - 60_000, Some(Outcome::Throttled))];
        assert_eq!(
            decide(&l, "a", &throttled, now).unwrap_err().code,
            "apple.throttled"
        );
        // A sign-in still under way counts too.
        let running: Vec<_> = (0..5).map(|i| s("a", now - i, None)).collect();
        assert!(decide(&l, "a", &running, now).is_err());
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
