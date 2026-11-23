//! Password hashing (argon2id) and the strength rule.

use std::sync::Arc;

use argon2::password_hash::{PasswordHash, PasswordHasher as _, PasswordVerifier as _, SaltString};
use argon2::{Algorithm, Argon2, Params, Version};
use tokio::sync::{OnceCell, Semaphore};
use zeroize::Zeroizing;

use crate::error::ApiError;
use crate::util::random_bytes;

/// The shortest password accepted.
pub const MIN_LENGTH: usize = 12;
/// The longest password accepted, in bytes (hashing cost does not depend on
/// it, but the strength estimate does).
pub const MAX_BYTES: usize = 1024;
/// The lowest zxcvbn score (0 to 4) accepted.
pub const MIN_SCORE: u8 = 2;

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

/// What the strength check says about a password.
#[derive(Debug, Clone, serde::Serialize, utoipa::ToSchema)]
pub struct Strength {
    /// zxcvbn's score, 0 (guessable) to 4 (very hard to guess).
    pub score: u8,
    /// Whether the password would be accepted.
    pub acceptable: bool,
    /// The shortest length accepted.
    pub min_length: usize,
    /// A warning from the estimator (English), if any.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub warning: Option<String>,
    /// Suggestions from the estimator (English).
    pub suggestions: Vec<String>,
}

/// Estimates a password's strength; `context` holds words the password
/// should not be built on (username, display name).
pub fn strength(password: &str, context: &[&str]) -> Strength {
    let chars = password.chars().count();
    // The estimator's time grows with length; long passwords are strong
    // enough on length alone.
    let sample: String = password.chars().take(100).collect();
    let (score, warning, suggestions) = if sample.is_empty() {
        (0, None, Vec::new())
    } else {
        let e = zxcvbn::zxcvbn(&sample, context);
        let fb = e.feedback();
        (
            u8::from(e.score()),
            fb.and_then(|f| f.warning()).map(|w| w.to_string()),
            fb.map(|f| f.suggestions().iter().map(ToString::to_string).collect())
                .unwrap_or_default(),
        )
    };
    Strength {
        score,
        acceptable: chars >= MIN_LENGTH && password.len() <= MAX_BYTES && score >= MIN_SCORE,
        min_length: MIN_LENGTH,
        warning,
        suggestions,
    }
}

/// Errors unless the password may be used.
pub fn check_new(field: &str, password: &str, context: &[&str]) -> Result<(), ApiError> {
    if password.len() > MAX_BYTES {
        return Err(ApiError::invalid(
            field,
            "too_long",
            "the password is too long",
        ));
    }
    if password.chars().count() < MIN_LENGTH {
        return Err(
            ApiError::new(http::StatusCode::UNPROCESSABLE_ENTITY, "weak_password")
                .detail(format!("a password has at least {MIN_LENGTH} characters"))
                .field(field, "too_short", None),
        );
    }
    let s = strength(password, context);
    if !s.acceptable {
        return Err(
            ApiError::new(http::StatusCode::UNPROCESSABLE_ENTITY, "weak_password")
                .detail(
                    s.warning
                        .unwrap_or_else(|| "the password is too easy to guess".into()),
                )
                .field(field, "too_weak", None),
        );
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
    fn the_strength_rule() {
        assert!(check_new("p", "short", &[]).is_err());
        assert!(check_new("p", "aaaaaaaaaaaaaaaa", &[]).is_err());
        assert!(check_new("p", "password1234", &[]).is_err());
        assert!(check_new("p", "qwertyuiop12", &[]).is_err());
        assert!(check_new("p", "annabelle1990", &["annabelle"]).is_err());
        assert!(check_new("p", "correct horse battery staple", &[]).is_ok());
        assert!(check_new("p", &generate(), &[]).is_ok());
        assert!(check_new("p", &"x".repeat(2000), &[]).is_err());
        let s = strength("password1234", &[]);
        assert!(!s.acceptable);
        assert!(s.score < MIN_SCORE);
    }
}
