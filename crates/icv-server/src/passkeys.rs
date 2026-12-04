//! Passkeys on this site: who the relying party is for a request, the
//! challenges (issued here, used once, five minutes, bound to the browser's
//! pre-session or signed-in session), and checking a passkey given as
//! proof of who the signed-in user is.
//!
//! The RP ID is the host name the website is opened on: the request's
//! `Host`, or `X-Forwarded-Host` from a trusted proxy (the network
//! settings), without the port; the origin is the scheme (HTTPS also from a
//! trusted proxy's `X-Forwarded-Proto`), host and port. Like browsers, the
//! server offers passkeys only for a host name (never an IP address) over
//! HTTPS, or at `localhost` over plain HTTP. Every passkey is stored with
//! the RP ID it was made for and works only there; its assertions must
//! carry that RP ID's hash and the origin of the request that asked for
//! the challenge, so a request with another `Host` cannot use it.
//!
//! Failed passkeys never count towards the password's sign-in lock (a
//! passkey cannot be guessed), and a passkey works while the password is
//! locked. The ceremonies have limits of their own instead: signing in
//! counts towards the per-address sign-in limit, and the options asked for
//! while signed in are limited per session.

use std::collections::HashMap;
use std::net::IpAddr;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use http::StatusCode;
use icv_catalog::{SessionId, UserId};
use serde::{Deserialize, Serialize};
use serde_json::json;
use utoipa::ToSchema;

use crate::auth::SessionAuth;
use crate::error::{ApiError, ApiResult};
use crate::net::client::ClientMeta;
use crate::state::AppState;
use crate::webauthn::{self, AssertionResponse, Failure, RelyingParty};

/// How long a challenge may be answered.
pub const CHALLENGE_LIFETIME: Duration = Duration::from_secs(5 * 60);
/// The most passkeys one user may have.
pub const MAX_PER_USER: usize = 20;
/// The longest name of a passkey, in characters.
pub const MAX_NAME: usize = 64;
/// Challenges kept at a time (each browser has at most one per purpose).
const MAX_CHALLENGES: usize = 10_000;

/// The relying party of a request, or why passkeys cannot be used there
/// (`409 passkey.unavailable`): an IP address, or plain HTTP elsewhere
/// than `localhost`.
pub fn relying_party(meta: &ClientMeta) -> ApiResult<RelyingParty> {
    let unavailable = || ApiError::new(StatusCode::CONFLICT, "passkey.unavailable");
    let host = meta.host.as_deref().ok_or_else(unavailable)?.trim();
    let host = host.to_ascii_lowercase();
    if host.starts_with('[') {
        return Err(unavailable());
    }
    let (name, port) = match host.rsplit_once(':') {
        Some((n, p)) if !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()) => {
            (n, Some(p.parse::<u16>().map_err(|_| unavailable())?))
        }
        Some(_) => return Err(unavailable()),
        None => (host.as_str(), None),
    };
    let name = name.strip_suffix('.').unwrap_or(name);
    let valid = !name.is_empty()
        && name.len() <= 253
        && name.split('.').all(|label| {
            !label.is_empty()
                && label.len() <= 63
                && label
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-')
                && !label.starts_with('-')
                && !label.ends_with('-')
        });
    if !valid || name.parse::<IpAddr>().is_ok() {
        return Err(unavailable());
    }
    let local = name == "localhost" || name.ends_with(".localhost");
    if !meta.https && !local {
        return Err(unavailable());
    }
    let scheme = if meta.https { "https" } else { "http" };
    let default = if meta.https { 443 } else { 80 };
    let origin = match port {
        Some(p) if p != default => format!("{scheme}://{name}:{p}"),
        _ => format!("{scheme}://{name}"),
    };
    Ok(RelyingParty {
        id: name.to_owned(),
        origin,
    })
}

/// What a challenge is for, and whom it is bound to.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Purpose {
    /// Signing in: the browser's pre-session (or session), by its token's
    /// hash.
    SignIn(Vec<u8>),
    /// Adding a passkey: a signed-in session (its id and when it was made,
    /// so a later session with a reused id is another one).
    Register(SessionId, i64),
    /// Confirming it's the user: the same.
    Confirm(SessionId, i64),
}

/// A challenge issued.
#[derive(Debug, Clone)]
pub struct Challenge {
    pub bytes: [u8; 32],
    pub rp: RelyingParty,
    /// The user it was issued to (none for signing in).
    pub user: Option<UserId>,
    pub expires: Instant,
}

/// The challenges issued and not used yet.
#[derive(Debug, Default)]
pub struct Challenges {
    map: Mutex<HashMap<Purpose, Challenge>>,
}

impl Challenges {
    fn map(&self) -> std::sync::MutexGuard<'_, HashMap<Purpose, Challenge>> {
        self.map
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Issues a challenge for `purpose`, replacing the one before.
    pub fn issue(
        &self,
        purpose: Purpose,
        rp: RelyingParty,
        user: Option<UserId>,
        now: Instant,
    ) -> Challenge {
        let c = Challenge {
            bytes: crate::util::random_bytes::<32>(),
            rp,
            user,
            expires: now + CHALLENGE_LIFETIME,
        };
        let mut m = self.map();
        if m.len() >= MAX_CHALLENGES {
            m.retain(|_, c| c.expires > now);
            while m.len() >= MAX_CHALLENGES {
                let Some(first) = m
                    .iter()
                    .min_by_key(|(_, c)| c.expires)
                    .map(|(k, _)| k.clone())
                else {
                    break;
                };
                m.remove(&first);
            }
        }
        m.insert(purpose, c.clone());
        c
    }

    /// Takes the challenge for `purpose`: it is used up whether the answer
    /// passes or not. `None` when there is none or it ran out.
    pub fn take(&self, purpose: &Purpose, now: Instant) -> Option<Challenge> {
        self.map().remove(purpose).filter(|c| c.expires > now)
    }

    /// Forgets the challenges of a session (signed out).
    pub fn forget_session(&self, session: SessionId) {
        self.map().retain(|p, _| match p {
            Purpose::Register(s, _) | Purpose::Confirm(s, _) => *s != session,
            Purpose::SignIn(_) => true,
        });
    }

    pub fn len(&self) -> usize {
        self.map().len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

/// A passkey as the website shows it.
#[derive(Debug, Clone, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PasskeyView {
    /// The credential id, base64url.
    pub id: String,
    /// The user's name for it, 1 to 64 characters.
    pub name: String,
    pub created_at: String,
    /// The last sign-in or confirmation with it.
    pub last_used_at: Option<String>,
    /// BE: it can be synced or backed up.
    pub backup_eligible: bool,
    /// BS: it is synced or backed up now (as last seen).
    pub backed_up: bool,
    /// `internal`, `hybrid`, `usb`, `nfc`, `ble`…
    pub transports: Vec<String>,
    /// The host name it was made for; it works only there.
    pub rp_id: String,
}

impl From<&icv_catalog::Passkey> for PasskeyView {
    fn from(p: &icv_catalog::Passkey) -> Self {
        Self {
            id: webauthn::b64url(&p.credential_id),
            name: p.name.clone(),
            created_at: crate::util::rfc3339(p.created_at),
            last_used_at: crate::util::rfc3339_opt(p.last_used_at),
            backup_eligible: p.backup_eligible,
            backed_up: p.backed_up,
            transports: p.transports.clone(),
            rp_id: p.rp_id.clone(),
        }
    }
}

/// Proof that the person at the keyboard is the signed-in user: the
/// password, or a passkey's answer to a challenge from `POST
/// /session/elevate/options`. Exactly one of the two.
#[derive(Debug, Clone, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct Confirmation {
    pub password: Option<String>,
    pub passkey: Option<AssertionResponse>,
}

/// How someone confirmed it was them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Confirmed {
    Password,
    Passkey,
}

/// Checks a confirmation: the password (a wrong one counts towards the
/// lock, `field` names it), or a passkey of the user's for this host.
pub async fn confirm(
    state: &AppState,
    s: &SessionAuth,
    field: &str,
    c: Confirmation,
) -> ApiResult<Confirmed> {
    match (c.password, c.passkey) {
        (Some(p), None) => {
            crate::routes::session::confirm_password(state, s, field, p).await?;
            Ok(Confirmed::Password)
        }
        (None, Some(a)) => {
            confirm_passkey(state, s, &a).await?;
            Ok(Confirmed::Passkey)
        }
        (None, None) => Err(ApiError::validation(field, "password.required")),
        (Some(_), Some(_)) => Err(ApiError::validation("passkey", "value.invalid")),
    }
}

pub(crate) fn challenge_expired() -> ApiError {
    ApiError::new(StatusCode::CONFLICT, "passkey.challenge_expired")
}

pub(crate) fn not_registered() -> ApiError {
    ApiError::new(StatusCode::UNAUTHORIZED, "passkey.not_registered")
}

pub(crate) fn invalid(status: StatusCode) -> ApiError {
    ApiError::new(status, "passkey.invalid")
}

/// Why an assertion of a known passkey failed, for the log and the audit.
pub(crate) fn failure_name(f: Failure) -> &'static str {
    match f {
        Failure::Format => "format",
        Failure::Type => "type",
        Failure::Challenge => "challenge",
        Failure::Origin => "origin",
        Failure::CrossOrigin => "cross_origin",
        Failure::RpId => "rp_id",
        Failure::UserPresent => "user_present",
        Failure::UserVerified => "user_verified",
        Failure::Algorithm => "algorithm",
        Failure::Signature => "signature",
        Failure::Counter => "counter",
        Failure::Backup => "backup",
    }
}

/// Checks an assertion of a stored passkey and records its use. `Err` with
/// the failure when a check failed or another use came first.
pub(crate) async fn check_and_record(
    state: &AppState,
    stored: &icv_catalog::Passkey,
    assertion: &AssertionResponse,
    challenge: &Challenge,
) -> Result<(), Failure> {
    let checked = webauthn::verify_assertion(
        assertion,
        &challenge.rp,
        &challenge.bytes,
        webauthn::StoredCredential {
            public_key: &stored.public_key,
            sign_count: stored.sign_count,
            backup_eligible: stored.backup_eligible,
        },
    )?;
    let (id, seen, now) = (
        stored.credential_id.clone(),
        stored.sign_count,
        state.now_ms(),
    );
    let recorded = state
        .db(move |c| {
            c.writer()?
                .record_passkey_use(&id, seen, checked.sign_count, checked.backed_up, now)
        })
        .await
        .map_err(|_| Failure::Counter)?;
    if recorded {
        Ok(())
    } else {
        // Another use moved the counter meanwhile: this one is a replay.
        Err(Failure::Counter)
    }
}

/// The user handle in an assertion, if any, must be the passkey's.
pub(crate) fn handle_matches(assertion: &AssertionResponse, stored: &icv_catalog::Passkey) -> bool {
    match &assertion.response.user_handle {
        None => true,
        Some(h) if h.is_empty() => true,
        Some(h) => webauthn::b64url_decode(h)
            .is_ok_and(|h| crate::util::constant_eq(&h, &stored.user_handle)),
    }
}

/// Checks a passkey given as proof of who the signed-in user is (the super
/// administrator's own, while signed in as someone else): the
/// confirmation challenge of this session (used up now), one of the user's
/// passkeys for the challenge's host, and its assertion. Failures never
/// count towards the password's lock and never sign the user out.
pub async fn confirm_passkey(
    state: &AppState,
    s: &SessionAuth,
    assertion: &AssertionResponse,
) -> ApiResult<()> {
    // The person at the keyboard: the super administrator, also while
    // signed in as someone else.
    let purpose = Purpose::Confirm(s.session.id, s.session.created_at);
    let challenge = state
        .inner
        .challenges
        .take(&purpose, state.clock().instant())
        .filter(|c| c.user == Some(s.real().id))
        .ok_or_else(challenge_expired)?;
    let id = webauthn::b64url_decode(&assertion.id).map_err(|_| not_registered())?;
    let stored = state
        .db(move |c| c.reader()?.passkey(&id))
        .await?
        .filter(|p| p.user_id == s.real().id && p.rp_id == challenge.rp.id)
        .filter(|p| handle_matches(assertion, p))
        .ok_or_else(not_registered)?;
    if let Err(f) = check_and_record(state, &stored, assertion, &challenge).await {
        tracing::info!(
            user = s.real().id.get(),
            reason = failure_name(f),
            "a passkey confirmation failed"
        );
        crate::routes::session::audit(
            state,
            icv_catalog::Actor::system().with_ip(s.meta.ip.to_string()),
            icv_catalog::AuditEntry::new("auth.passkey_failed")
                .target("user", s.real().id.get())
                .detail(json!({ "passkey": stored.name, "reason": failure_name(f), "confirmation": true })),
        )
        .await;
        return Err(invalid(StatusCode::UNAUTHORIZED));
    }
    crate::routes::session::audit(
        state,
        s.actor(),
        icv_catalog::AuditEntry::new("auth.elevate")
            .target("user", s.real().id.get())
            .detail(json!({ "method": "passkey", "passkey": stored.name })),
    )
    .await;
    Ok(())
}

/// A passkey's name as typed: trimmed, 1 to 64 characters, no control
/// characters.
pub fn check_name(name: &str) -> ApiResult<String> {
    let n = name.trim();
    let count = n.chars().count();
    if (1..=MAX_NAME).contains(&count) && !n.chars().any(char::is_control) {
        Ok(n.to_owned())
    } else {
        Err(ApiError::validation("name", "passkey.name_invalid"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn meta(host: &str, https: bool) -> ClientMeta {
        ClientMeta {
            ip: "192.0.2.1".parse().unwrap(),
            https,
            host: Some(host.into()),
        }
    }

    #[test]
    fn the_relying_party_is_the_host_name_and_the_origin() {
        let rp = relying_party(&meta("Photos.Example.com", true)).unwrap();
        assert_eq!(rp.id, "photos.example.com");
        assert_eq!(rp.origin, "https://photos.example.com");
        let rp = relying_party(&meta("nas.local:8443", true)).unwrap();
        assert_eq!(
            (rp.id.as_str(), rp.origin.as_str()),
            ("nas.local", "https://nas.local:8443")
        );
        let rp = relying_party(&meta("photos.example.com:443", true)).unwrap();
        assert_eq!(rp.origin, "https://photos.example.com");
        let rp = relying_party(&meta("localhost:8484", false)).unwrap();
        assert_eq!(
            (rp.id.as_str(), rp.origin.as_str()),
            ("localhost", "http://localhost:8484")
        );
        let rp = relying_party(&meta("app.localhost", false)).unwrap();
        assert_eq!(rp.origin, "http://app.localhost");
        // Like browsers: no IP addresses, no plain HTTP elsewhere.
        for (host, https) in [
            ("192.168.1.10:8484", true),
            ("127.0.0.1:8484", false),
            ("[::1]:8484", true),
            ("nas.local:8484", false),
            ("", true),
            ("bad host", true),
            ("-x.example", true),
            ("x.example:port", true),
            ("x.example:99999", true),
        ] {
            let e = relying_party(&meta(host, https)).unwrap_err();
            assert_eq!(e.code, "passkey.unavailable", "{host}");
        }
    }

    #[test]
    fn challenges_are_bound_used_once_and_expire() {
        let c = Challenges::default();
        let rp = RelyingParty {
            id: "localhost".into(),
            origin: "http://localhost".into(),
        };
        let t0 = Instant::now();
        let p = Purpose::SignIn(vec![1]);
        let first = c.issue(p.clone(), rp.clone(), None, t0);
        let second = c.issue(p.clone(), rp.clone(), None, t0);
        assert_ne!(first.bytes, second.bytes);
        // The newest replaced the first; taken once.
        assert_eq!(c.take(&p, t0).unwrap().bytes, second.bytes);
        assert!(c.take(&p, t0).is_none());
        // Another binding is another challenge.
        c.issue(p.clone(), rp.clone(), None, t0);
        assert!(c.take(&Purpose::SignIn(vec![2]), t0).is_none());
        // Five minutes.
        assert!(c.take(&p, t0 + CHALLENGE_LIFETIME).is_none());
        let s = Purpose::Confirm(SessionId::new(1), 5);
        c.issue(s.clone(), rp.clone(), Some(UserId::new(1)), t0);
        assert!(
            c.take(&Purpose::Confirm(SessionId::new(1), 6), t0)
                .is_none()
        );
        c.forget_session(SessionId::new(1));
        assert!(c.take(&s, t0).is_none());
    }

    #[test]
    fn names_are_trimmed_and_bounded() {
        assert_eq!(check_name("  Mac (Chrome) ").unwrap(), "Mac (Chrome)");
        assert!(check_name("   ").is_err());
        assert!(check_name(&"é".repeat(64)).is_ok());
        assert!(check_name(&"é".repeat(65)).is_err());
        assert!(check_name("a\nb").is_err());
        assert_eq!(
            check_name("").unwrap_err().fields["name"].code,
            "passkey.name_invalid"
        );
    }
}
