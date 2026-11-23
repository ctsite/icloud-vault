//! Time-based one-time passwords (RFC 6238: HMAC-SHA1, 6 digits, 30-second
//! steps), the provisioning URI for authenticator apps, and recovery codes.

use data_encoding::BASE32_NOPAD;
use hmac::{Hmac, Mac};
use sha1::Sha1;

use crate::util::{constant_eq, normalize_code, random_bytes, random_code, sha256_labelled};

pub const DIGITS: u32 = 6;
pub const PERIOD_SECONDS: i64 = 30;
/// Steps accepted on each side of the current one (clock drift).
pub const WINDOW: i64 = 1;
/// Recovery codes made at a time.
pub const RECOVERY_CODES: usize = 10;

/// A new random secret (20 bytes, as RFC 4226 recommends).
pub fn new_secret() -> [u8; 20] {
    random_bytes::<20>()
}

/// The secret as authenticator apps take it (base32 without padding).
pub fn encode_secret(secret: &[u8]) -> String {
    BASE32_NOPAD.encode(secret)
}

/// The secret from its base32 text (as shown during set-up).
pub fn decode_secret(text: &str) -> Option<Vec<u8>> {
    BASE32_NOPAD
        .decode(text.trim().to_ascii_uppercase().as_bytes())
        .ok()
}

/// The time step of a time in milliseconds.
pub fn step_at(now_ms: i64) -> i64 {
    now_ms.div_euclid(PERIOD_SECONDS * 1000)
}

/// The code of a step (HOTP with the step as counter).
pub fn code_at(secret: &[u8], step: i64) -> u32 {
    let mut mac = Hmac::<Sha1>::new_from_slice(secret).expect("HMAC takes keys of any length");
    mac.update(&step.to_be_bytes());
    let digest = mac.finalize().into_bytes();
    let offset = usize::from(digest[19] & 0x0f);
    let bin = (u32::from(digest[offset]) & 0x7f) << 24
        | u32::from(digest[offset + 1]) << 16
        | u32::from(digest[offset + 2]) << 8
        | u32::from(digest[offset + 3]);
    bin % 10u32.pow(DIGITS)
}

/// The step whose code `input` is, within the window around `now_ms`.
/// Spaces are ignored; anything but six digits never matches. Checking a
/// step against replays is the caller's job.
pub fn verify(secret: &[u8], input: &str, now_ms: i64) -> Option<i64> {
    let code: String = input.chars().filter(|c| !c.is_whitespace()).collect();
    if code.len() != DIGITS as usize || !code.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let now = step_at(now_ms);
    let mut found = None;
    // Every candidate is computed and compared, matched or not.
    for step in (now - WINDOW)..=(now + WINDOW) {
        let expected = format!("{:06}", code_at(secret, step));
        if constant_eq(expected.as_bytes(), code.as_bytes()) && found.is_none() {
            found = Some(step);
        }
    }
    found
}

/// The `otpauth://` URI an authenticator app reads from a QR code.
pub fn provisioning_uri(secret: &[u8], issuer: &str, account: &str) -> String {
    use percent_encoding::{NON_ALPHANUMERIC, utf8_percent_encode};
    let enc = |s: &str| utf8_percent_encode(s, NON_ALPHANUMERIC).to_string();
    format!(
        "otpauth://totp/{}:{}?secret={}&issuer={}&algorithm=SHA1&digits={DIGITS}&period={PERIOD_SECONDS}",
        enc(issuer),
        enc(account),
        encode_secret(secret),
        enc(issuer)
    )
}

/// New recovery codes: `xxxx-xxxx-xxxx-xxxx`, about 76 bits each.
pub fn new_recovery_codes() -> Vec<String> {
    (0..RECOVERY_CODES).map(|_| random_code(4, 4)).collect()
}

/// What is stored for a recovery code (the code itself never is).
pub fn recovery_code_hash(code: &str) -> Vec<u8> {
    sha256_labelled(
        "icloud-vault recovery code",
        normalize_code(code).as_bytes(),
    )
    .to_vec()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// RFC 6238 appendix B, SHA-1, truncated to six digits.
    #[test]
    fn rfc_6238_vectors() {
        let secret = b"12345678901234567890";
        for (t, code) in [
            (59i64, 287_082u32),
            (1_111_111_109, 81_804),
            (1_111_111_111, 50_471),
            (1_234_567_890, 5_924),
            (2_000_000_000, 279_037),
            (20_000_000_000, 353_130),
        ] {
            assert_eq!(code_at(secret, step_at(t * 1000)), code, "t={t}");
        }
    }

    #[test]
    fn verification_accepts_neighbours_only() {
        let secret = new_secret();
        let now = 1_700_000_000_000;
        let step = step_at(now);
        let code = |s| format!("{:06}", code_at(&secret, s));
        assert_eq!(verify(&secret, &code(step), now), Some(step));
        assert_eq!(verify(&secret, &code(step - 1), now), Some(step - 1));
        assert_eq!(verify(&secret, &code(step + 1), now), Some(step + 1));
        assert_eq!(verify(&secret, &code(step + 3), now), None);
        let spaced = format!("{} {}", &code(step)[..3], &code(step)[3..]);
        assert_eq!(verify(&secret, &spaced, now), Some(step));
        assert_eq!(verify(&secret, "12345", now), None);
        assert_eq!(verify(&secret, "abcdef", now), None);
        assert_eq!(verify(&secret, "", now), None);
    }

    #[test]
    fn uri_and_recovery_codes() {
        let uri = provisioning_uri(b"12345678901234567890", "Vault for iCloud", "ann lee");
        assert!(uri.starts_with("otpauth://totp/Vault%20for%20iCloud:ann%20lee?secret="));
        assert!(uri.contains("GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ"));
        let codes = new_recovery_codes();
        assert_eq!(codes.len(), RECOVERY_CODES);
        assert_eq!(
            recovery_code_hash(&codes[0]),
            recovery_code_hash(&codes[0].to_lowercase().replace('-', " "))
        );
        assert_ne!(recovery_code_hash(&codes[0]), recovery_code_hash(&codes[1]));
    }
}
