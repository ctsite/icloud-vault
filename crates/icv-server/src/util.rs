//! Small helpers: random tokens, hashes, time stamps.

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use sha2::{Digest, Sha256};

/// `n` random bytes from the operating system.
pub fn random_bytes<const N: usize>() -> [u8; N] {
    let mut b = [0u8; N];
    // The OS generator failing is not something a server can work around.
    getrandom::fill(&mut b).expect("the operating system's random number generator failed");
    b
}

/// A random token of 32 bytes, URL-safe base64 without padding (43
/// characters).
pub fn random_token() -> String {
    URL_SAFE_NO_PAD.encode(random_bytes::<32>())
}

/// SHA-256.
pub fn sha256(data: &[u8]) -> [u8; 32] {
    Sha256::digest(data).into()
}

/// SHA-256 of a domain-separated input: `label`, a zero byte, `data`.
pub fn sha256_labelled(label: &str, data: &[u8]) -> [u8; 32] {
    let mut h = Sha256::new();
    h.update(label.as_bytes());
    h.update([0u8]);
    h.update(data);
    h.finalize().into()
}

pub fn b64url(data: &[u8]) -> String {
    URL_SAFE_NO_PAD.encode(data)
}

pub fn hex(data: &[u8]) -> String {
    use std::fmt::Write;
    let mut s = String::with_capacity(data.len() * 2);
    for b in data {
        let _ = write!(s, "{b:02x}");
    }
    s
}

/// Compares two byte strings in time that does not depend on where they
/// differ.
pub fn constant_eq(a: &[u8], b: &[u8]) -> bool {
    use subtle::ConstantTimeEq;
    a.len() == b.len() && bool::from(a.ct_eq(b))
}

/// Characters for codes people type: no 0/O, 1/I/L, 5/S, 2/Z.
const CODE_ALPHABET: &[u8] = b"ABCDEFGHJKMNPQRTUVWXY346789";

/// A random code of `groups` groups of `len` characters joined by dashes,
/// from an alphabet without look-alike characters.
pub fn random_code(groups: usize, len: usize) -> String {
    let mut out = String::with_capacity(groups * (len + 1));
    for g in 0..groups {
        if g > 0 {
            out.push('-');
        }
        for _ in 0..len {
            out.push(char::from(CODE_ALPHABET[uniform(CODE_ALPHABET.len())]));
        }
    }
    out
}

/// A uniformly distributed index below `n` (rejection sampling).
fn uniform(n: usize) -> usize {
    let n = u32::try_from(n).unwrap_or(u32::MAX).max(1);
    let zone = u32::MAX - (u32::MAX % n);
    loop {
        let v = u32::from_le_bytes(random_bytes::<4>());
        if v < zone {
            return usize::try_from(v % n).unwrap_or(0);
        }
    }
}

/// Upper-cases a typed code and drops spaces and dashes.
pub fn normalize_code(input: &str) -> String {
    input
        .chars()
        .filter(|c| !c.is_whitespace() && *c != '-')
        .flat_map(char::to_uppercase)
        .collect()
}

/// RFC 3339 in UTC with milliseconds, for a time in milliseconds since the
/// Unix epoch: `2026-11-23T08:15:00.000Z`.
pub fn rfc3339(ms: i64) -> String {
    let days = ms.div_euclid(86_400_000);
    let rest = ms.rem_euclid(86_400_000);
    let (y, m, d) = icv_catalog::time::civil_from_days(days);
    let h = rest / 3_600_000;
    let mi = rest / 60_000 % 60;
    let s = rest / 1000 % 60;
    let milli = rest % 1000;
    format!("{y:04}-{m:02}-{d:02}T{h:02}:{mi:02}:{s:02}.{milli:03}Z")
}

pub fn rfc3339_opt(ms: Option<i64>) -> Option<String> {
    ms.map(rfc3339)
}

/// The current time in milliseconds since the Unix epoch.
pub fn now_ms() -> i64 {
    icv_catalog::time::now_ms()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_print_as_rfc3339() {
        assert_eq!(rfc3339(0), "1970-01-01T00:00:00.000Z");
        assert_eq!(rfc3339(1_700_000_000_123), "2023-11-14T22:13:20.123Z");
        assert_eq!(rfc3339(-1), "1969-12-31T23:59:59.999Z");
    }

    #[test]
    fn codes_use_their_alphabet() {
        for _ in 0..200 {
            let c = random_code(3, 4);
            assert_eq!(c.len(), 14);
            assert!(
                c.chars()
                    .all(|ch| ch == '-' || CODE_ALPHABET.contains(&(ch as u8)))
            );
        }
        assert_eq!(normalize_code(" abcd-efgh "), "ABCDEFGH");
        assert!(constant_eq(b"abc", b"abc"));
        assert!(!constant_eq(b"abc", b"abd"));
        assert!(!constant_eq(b"abc", b"ab"));
        assert_eq!(random_token().len(), 43);
        assert_eq!(hex(&[0, 255, 16]), "00ff10");
    }
}
