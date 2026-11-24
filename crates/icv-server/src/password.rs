//! Password hashing (argon2id) and the strength rule.

use std::sync::Arc;

use argon2::password_hash::{PasswordHash, PasswordHasher as _, PasswordVerifier as _, SaltString};
use argon2::{Algorithm, Argon2, Params, Version};
use tokio::sync::{OnceCell, Semaphore};
use zeroize::Zeroizing;

use crate::error::ApiError;
use crate::util::random_bytes;

/// The shortest password accepted: any that is not empty (the strength
/// estimate is advice, not a rule).
pub const MIN_LENGTH: usize = 1;
/// The longest password accepted, in bytes: a technical limit (hashing
/// cost does not depend on it, but the strength estimate does).
pub const MAX_BYTES: usize = 1024;

/// argon2id cost.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PasswordParams {
    /// Memory in KiB.
    pub memory_kib: u32,
    /// Passes.
    pub iterations: u32,
    /// Lanes.
    pub parallelism: u32,
}

impl Default for PasswordParams {
    /// 64 MiB, 3 passes, 1 lane (RFC 9106's second recommendation with one
    /// lane).
    fn default() -> Self {
        Self {
            memory_kib: 64 * 1024,
            iterations: 3,
            parallelism: 1,
        }
    }
}

impl PasswordParams {
    /// Cheap parameters for tests. Never for real passwords.
    pub fn insecure_for_tests() -> Self {
        Self {
            memory_kib: 8,
            iterations: 1,
            parallelism: 1,
        }
    }

    fn argon2(&self) -> Argon2<'static> {
        let params = Params::new(self.memory_kib, self.iterations, self.parallelism, None)
            .unwrap_or_default();
        Argon2::new(Algorithm::Argon2id, Version::V0x13, params)
    }
}

/// Hashes and verifies passwords off the async runtime, a bounded number at
/// a time (each takes `memory_kib` of memory).
#[derive(Clone)]
pub struct Passwords {
    params: PasswordParams,
    permits: Arc<Semaphore>,
    dummy: Arc<OnceCell<String>>,
}

impl Passwords {
    pub fn new(params: PasswordParams, concurrency: usize) -> Self {
        Self {
            params,
            permits: Arc::new(Semaphore::new(concurrency.max(1))),
            dummy: Arc::new(OnceCell::new()),
        }
    }

    pub fn params(&self) -> PasswordParams {
        self.params
    }

    /// The PHC string of `password` with a new salt.
    pub async fn hash(&self, password: Zeroizing<String>) -> Result<String, ApiError> {
        let _permit = self.permits.acquire().await.map_err(ApiError::internal)?;
        let params = self.params;
        tokio::task::spawn_blocking(move || hash_now(params, &password))
            .await?
            .map_err(ApiError::internal)
    }

    /// Whether `password` matches the PHC string `hash`. A hash that does
    /// not parse never matches.
    pub async fn verify(
        &self,
        password: Zeroizing<String>,
        hash: String,
    ) -> Result<bool, ApiError> {
        let _permit = self.permits.acquire().await.map_err(ApiError::internal)?;
        let params = self.params;
        Ok(tokio::task::spawn_blocking(move || verify_now(params, &password, &hash)).await?)
    }

    /// Spends the time of a verification without a user, so an unknown
    /// username takes as long as a wrong password.
    pub async fn verify_nobody(&self, password: Zeroizing<String>) -> Result<(), ApiError> {
        let params = self.params;
        let dummy = self
            .dummy
            .get_or_try_init(|| async move {
                tokio::task::spawn_blocking(move || {
                    hash_now(params, &Zeroizing::new(crate::util::random_token()))
                })
                .await?
                .map_err(ApiError::internal)
            })
            .await?
            .clone();
        self.verify(password, dummy).await.map(|_| ())
    }
}

/// Hashes synchronously (for the command line).
pub fn hash_now(params: PasswordParams, password: &str) -> Result<String, String> {
    let salt = SaltString::encode_b64(&random_bytes::<16>()).map_err(|e| e.to_string())?;
    params
        .argon2()
        .hash_password(password.as_bytes(), &salt)
        .map(|h| h.to_string())
        .map_err(|e| e.to_string())
}

fn verify_now(params: PasswordParams, password: &str, hash: &str) -> bool {
    let Ok(parsed) = PasswordHash::new(hash) else {
        return false;
    };
    // The parameters come from the stored hash; `params` only matters for
    // new hashes.
    params
        .argon2()
        .verify_password(password.as_bytes(), &parsed)
        .is_ok()
}

/// What the strength estimate says about a password (advice only).
#[derive(Debug, Clone, serde::Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Strength {
    /// zxcvbn's score, 0 (guessable) to 4 (very hard to guess).
    pub score: u8,
    /// Whether the password may be used: not empty, at most 1024 bytes.
    pub acceptable: bool,
    /// The shortest length accepted (1: any password that is not empty).
    pub min_length: usize,
}

/// Estimates a password's strength; `context` holds words the password
/// should not be built on (username, display name).
pub fn strength(password: &str, context: &[&str]) -> Strength {
    let chars = password.chars().count();
    // The estimator's time grows with length; long passwords are strong
    // enough on length alone.
    let sample: String = password.chars().take(100).collect();
    let score = if sample.is_empty() {
        0
    } else {
        u8::from(zxcvbn::zxcvbn(&sample, context).score())
    };
    Strength {
        score,
        acceptable: chars >= MIN_LENGTH && password.len() <= MAX_BYTES,
        min_length: MIN_LENGTH,
    }
}

/// Errors unless the password may be used: not empty, at most
/// [`MAX_BYTES`] bytes. There is no minimum length; the strength estimate
/// is advice for the person choosing, not a rule.
pub fn check_new(field: &str, password: &str) -> Result<(), ApiError> {
    if password.is_empty() {
        return Err(ApiError::validation(field, "password.required"));
    }
    if password.len() > MAX_BYTES {
        return Err(ApiError::validation(field, "password.too_long"));
    }
    Ok(())
}

/// A password made for someone (shown once): 4 groups of 4 characters from
/// an alphabet without look-alikes, about 76 bits.
pub fn generate() -> String {
    crate::util::random_code(4, 4)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn hashes_verify_and_wrong_passwords_do_not() {
        let p = Passwords::new(PasswordParams::insecure_for_tests(), 2);
        let h = p
            .hash(Zeroizing::new("correct horse battery staple".into()))
            .await
            .unwrap();
        assert!(h.starts_with("$argon2id$"));
        assert!(!h.contains("correct horse"));
        assert!(
            p.verify(
                Zeroizing::new("correct horse battery staple".into()),
                h.clone()
            )
            .await
            .unwrap()
        );
        assert!(!p.verify(Zeroizing::new("wrong".into()), h).await.unwrap());
        assert!(
            !p.verify(Zeroizing::new("x".into()), "not a hash".into())
                .await
                .unwrap()
        );
        p.verify_nobody(Zeroizing::new("x".into())).await.unwrap();
    }

    #[test]
    fn any_password_but_an_empty_one_and_the_estimate() {
        let e = check_new("p", "").unwrap_err();
        assert_eq!(e.fields["p"].code, "password.required");
        assert_eq!(e.fields["p"].message, "Enter a password.");
        for ok in ["a", "short", " ", "á", "correct horse battery staple"] {
            assert!(check_new("p", ok).is_ok(), "{ok:?}");
        }
        assert!(check_new("p", &generate()).is_ok());
        // The technical limit is in bytes.
        assert!(check_new("p", &"x".repeat(1024)).is_ok());
        assert!(check_new("p", &"á".repeat(512)).is_ok());
        assert_eq!(
            check_new("p", &"á".repeat(513)).unwrap_err().fields["p"].code,
            "password.too_long"
        );
        let weak = strength("password1234", &[]);
        assert!(weak.acceptable && weak.score <= 1);
        assert!(strength("correct horse battery staple", &[]).score >= 3);
        // A short one is weak, but it may be used.
        let short = strength("ab", &[]);
        assert!(short.acceptable && short.score <= 1 && short.min_length == 1);
        assert!(!strength("", &[]).acceptable);
    }
}
