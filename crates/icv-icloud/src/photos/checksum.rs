//! The `fileChecksum` of a file stored in CloudKit.
//!
//! It is 21 bytes in base64: a type byte, then a digest. For type `0x01`
//! the digest is SHA-1 over the fixed salt
//! `com.apple.XattrObjectSalt\0com.apple.DataObjectSalt\0` followed by the
//! file's content, so a downloaded file can be checked against it. Other
//! type bytes are not known; [`FileChecksum::verifier`] returns `None` for
//! them and the caller has to fall back to the size.

use std::fmt;

use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64;
use sha1::{Digest, Sha1};

const SALT: &[u8] = b"com.apple.XattrObjectSalt\0com.apple.DataObjectSalt\0";
const SALTED_SHA1: u8 = 0x01;

/// A decoded `fileChecksum`.
#[derive(Clone, PartialEq, Eq)]
pub struct FileChecksum {
    kind: u8,
    digest: Vec<u8>,
}

impl FileChecksum {
    /// Decodes the base64 value. `None` if it is not base64 or too short.
    pub fn parse(value: &str) -> Option<Self> {
        let bytes = BASE64.decode(value.trim()).ok()?;
        let (&kind, digest) = bytes.split_first()?;
        if digest.is_empty() {
            return None;
        }
        Some(Self {
            kind,
            digest: digest.to_vec(),
        })
    }

    /// The type byte (`0x01` for salted SHA-1).
    pub fn kind(&self) -> u8 {
        self.kind
    }

    /// A verifier to feed the file into, if the checksum's type is known.
    pub fn verifier(&self) -> Option<ChecksumVerifier> {
        let expected: [u8; 20] = self.digest.as_slice().try_into().ok()?;
        (self.kind == SALTED_SHA1).then(|| {
            let mut hasher = Sha1::new();
            hasher.update(SALT);
            ChecksumVerifier { hasher, expected }
        })
    }

    /// Checks a whole file held in memory.
    pub fn matches(&self, content: &[u8]) -> Option<bool> {
        let mut v = self.verifier()?;
        v.update(content);
        Some(v.finish())
    }
}

impl fmt::Debug for FileChecksum {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("FileChecksum")
            .field("kind", &self.kind)
            .field("digest", &format_args!("<{} bytes>", self.digest.len()))
            .finish()
    }
}

/// Checks a file against its `fileChecksum` while it is being downloaded.
#[derive(Clone)]
pub struct ChecksumVerifier {
    hasher: Sha1,
    expected: [u8; 20],
}

impl ChecksumVerifier {
    /// Feeds the next bytes of the file, in order.
    pub fn update(&mut self, chunk: &[u8]) {
        self.hasher.update(chunk);
    }

    /// Whether the bytes fed so far are the file the checksum describes.
    pub fn finish(self) -> bool {
        self.hasher.finalize().as_slice() == self.expected
    }
}

impl fmt::Debug for ChecksumVerifier {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ChecksumVerifier").finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CONTENT: &[u8] = b"Not a real photo, just test bytes.\n";
    // 0x01 + SHA-1(salt + CONTENT), computed independently.
    const CHECKSUM: &str = "Ab6hPhp1gE5oTJRFM9H59W9cu5Kq";
    // 0x01 + SHA-1(salt): the checksum of an empty file.
    const EMPTY: &str = "AW2cWT2PxzWixMKuuNMTHJ8CJ3sH";

    #[test]
    fn verifies_content() {
        let c = FileChecksum::parse(CHECKSUM).unwrap();
        assert_eq!(c.kind(), 1);
        assert_eq!(c.matches(CONTENT), Some(true));
        assert_eq!(c.matches(b"something else"), Some(false));
        assert_eq!(FileChecksum::parse(EMPTY).unwrap().matches(b""), Some(true));
    }

    #[test]
    fn verifies_in_chunks() {
        let mut v = FileChecksum::parse(CHECKSUM).unwrap().verifier().unwrap();
        for chunk in CONTENT.chunks(7) {
            v.update(chunk);
        }
        assert!(v.finish());
    }

    #[test]
    fn unknown_kinds_cannot_be_verified() {
        // Same digest, another type byte.
        let mut raw = BASE64.decode(CHECKSUM).unwrap();
        raw[0] = 0x81;
        let c = FileChecksum::parse(&BASE64.encode(&raw)).unwrap();
        assert!(c.verifier().is_none());
        assert_eq!(c.matches(CONTENT), None);
        assert!(FileChecksum::parse("not base64!").is_none());
        assert!(
            FileChecksum::parse("AQ==").is_none(),
            "a type byte alone is not a checksum"
        );
        assert!(format!("{c:?}").contains("<20 bytes>"));
    }
}
