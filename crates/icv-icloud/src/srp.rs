//! SRP-6a as Apple's sign-in service runs it.
//!
//! Group: RFC 5054's 2048-bit prime N with g = 2; H is SHA-256; `pad(v)` is
//! v big-endian, left-padded with zeros to the 256 bytes of N.
//!
//! ```text
//! key = PBKDF2-HMAC-SHA256(SHA-256(password), salt, iterations, 32)  -- "s2k"
//!       (the lowercase hex of SHA-256(password) instead           -- "s2k_fo")
//! x   = H(salt | H(":" | key))        the account name is not part of x
//! k   = H(N | pad(g))
//! A   = g^a                           sent as base64(pad(A))
//! u   = H(pad(A) | pad(B))
//! S   = (B - k·g^x)^(a + u·x)  mod N
//! K   = H(pad(S))
//! M1  = H(H(N) ^ H(pad(g)) | H(lowercase(I)) | salt | pad(A) | B | K)
//! M2  = H(pad(A) | M1 | K)
//! ```
//!
//! In M1, `B` is the server's value exactly as received, and the account name
//! `I` is lower-cased (it is sent as typed). Leaving `A` or `S` unpadded only
//! matters when a value happens to start with a zero byte, so it fails a small
//! share of sign-ins as a wrong password.

use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64;
use num_bigint::BigUint;
use sha2::{Digest, Sha256};

/// The RFC 5054 2048-bit prime.
const N_HEX: &str = concat!(
    "AC6BDB41324A9A9BF166DE5E1389582FAF72B6651987EE07FC3192943DB56050",
    "A37329CBB4A099ED8193E0757767A13DD52312AB4B03310DCD7F48A9DA04FD50",
    "E8083969EDB767B0CF6095179A163AB3661A05FBD5FAAAE82918A9962F0B93B8",
    "55F97993EC975EEAA80D740ADBF4FF747359D041D5C33EA71D281E446B14773B",
    "CA97B43A23FB801676BD207A436C6481F1D2B9078717461A5B9D32E688F87748",
    "544523B524B0D57D5EA77A2775D2ECFA032CFBDBF52FB3786160279004E57AE6",
    "AF874E7303CE53299CCC041C7BC308D82A5698F3A8D0C38271AE35F8E9DBFBB6",
    "94B5C803D89F7AE435DE236D525F54759B65E372FCD68EF20FA7111F9E4AFF73",
);

/// Byte length of N; values are padded to this length before hashing.
const N_LEN: usize = 256;

/// Upper bound on the PBKDF2 iteration count we accept from the server, so a
/// bogus response cannot stall us. Real values are in the tens of thousands.
pub const MAX_ITERATIONS: u32 = 1_000_000;

#[derive(Debug, thiserror::Error)]
pub enum SrpError {
    #[error("the server's public value is invalid")]
    InvalidServerValue,
    #[error("unsupported password protocol {0:?}")]
    UnsupportedProtocol(String),
    #[error("unreasonable PBKDF2 iteration count {0}")]
    BadIterations(u32),
    #[error("could not read random bytes: {0}")]
    Random(#[from] getrandom::Error),
}

/// How the password is turned into the SRP key, as named by the server.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Protocol {
    /// PBKDF2 over the raw SHA-256 of the password.
    S2k,
    /// PBKDF2 over the lowercase hex SHA-256 of the password.
    S2kFo,
}

impl Protocol {
    pub fn from_name(name: &str) -> Result<Self, SrpError> {
        match name {
            "s2k" => Ok(Self::S2k),
            "s2k_fo" => Ok(Self::S2kFo),
            other => Err(SrpError::UnsupportedProtocol(other.to_owned())),
        }
    }
}

/// Derives the SRP password key from the account password.
pub fn derive_password(
    password: &str,
    protocol: Protocol,
    salt: &[u8],
    iterations: u32,
) -> Result<[u8; 32], SrpError> {
    if iterations == 0 || iterations > MAX_ITERATIONS {
        return Err(SrpError::BadIterations(iterations));
    }
    let digest = Sha256::digest(password.as_bytes());
    let input = match protocol {
        Protocol::S2k => digest.to_vec(),
        Protocol::S2kFo => hex_lower(&digest).into_bytes(),
    };
    let mut key = [0u8; 32];
    pbkdf2::pbkdf2_hmac::<Sha256>(&input, salt, iterations, &mut key);
    Ok(key)
}

/// The client side of one SRP exchange.
pub struct Client {
    account_name: String,
    private: BigUint,
    public: BigUint,
}

/// The values a successful exchange produces.
pub struct Proofs {
    pub m1: [u8; 32],
    pub m2: [u8; 32],
    /// The shared session key `K = H(pad(S))`. The escrow step sends it to
    /// the server.
    pub session_key: [u8; 32],
}

impl Proofs {
    pub fn m1_base64(&self) -> String {
        BASE64.encode(self.m1)
    }

    pub fn m2_base64(&self) -> String {
        BASE64.encode(self.m2)
    }

    pub fn session_key_base64(&self) -> String {
        BASE64.encode(self.session_key)
    }
}

impl Client {
    /// Starts an exchange with a fresh random private value. The escrow step
    /// uses an empty account name.
    pub fn new(account_name: &str) -> Result<Self, SrpError> {
        let mut bytes = [0u8; N_LEN];
        getrandom::fill(&mut bytes)?;
        Ok(Self::with_private(
            account_name,
            BigUint::from_bytes_be(&bytes),
        ))
    }

    fn with_private(account_name: &str, private: BigUint) -> Self {
        let public = group().g.modpow(&private, &group().n);
        Self {
            account_name: account_name.to_owned(),
            private,
            public,
        }
    }

    /// `A`, padded to the length of N and base64-encoded, as sent in `a`.
    pub fn public_ephemeral(&self) -> String {
        BASE64.encode(pad(&self.public))
    }

    /// Computes the proofs from the password key and the server's salt and
    /// public value (both already base64-decoded).
    pub fn proofs(
        &self,
        password_key: &[u8],
        salt: &[u8],
        server_public: &[u8],
    ) -> Result<Proofs, SrpError> {
        let Group { n, g } = group();
        let b = BigUint::from_bytes_be(server_public);
        if (&b % n) == BigUint::ZERO {
            return Err(SrpError::InvalidServerValue);
        }

        let a = pad(&self.public);
        let u = BigUint::from_bytes_be(&hash(&[&a, &pad(&b)]));
        if u == BigUint::ZERO {
            return Err(SrpError::InvalidServerValue);
        }
        let k = BigUint::from_bytes_be(&hash(&[&n.to_bytes_be(), &pad(g)]));
        let x = BigUint::from_bytes_be(&hash(&[salt, &hash(&[b":", password_key])]));

        let kv = (k * g.modpow(&x, n)) % n;
        let base = ((&b % n) + n - kv) % n;
        let s = base.modpow(&(&self.private + &u * &x), n);
        let session_key = hash(&[&pad(&s)]);

        let h_n = hash(&[&n.to_bytes_be()]);
        let h_g = hash(&[&pad(g)]);
        let mut h_n_xor_h_g = [0u8; 32];
        for (out, (l, r)) in h_n_xor_h_g.iter_mut().zip(h_n.iter().zip(h_g.iter())) {
            *out = l ^ r;
        }
        let h_i = hash(&[self.account_name.to_lowercase().as_bytes()]);

        let m1 = hash(&[&h_n_xor_h_g, &h_i, salt, &a, server_public, &session_key]);
        let m2 = hash(&[&a, &m1, &session_key]);
        Ok(Proofs {
            m1,
            m2,
            session_key,
        })
    }
}

/// The server's side of the exchange, for stand-ins of Apple's sign-in
/// service in tests. It is the same arithmetic as the client's, from the
/// verifier `v = g^x` that a server keeps instead of the password.
#[cfg(feature = "srp-server")]
pub mod server {
    use super::{
        BASE64, BigUint, Engine, Group, Protocol, SrpError, derive_password, group, hash, pad,
    };

    /// What a server keeps about an account's password.
    #[derive(Clone)]
    pub struct Verifier {
        pub salt: Vec<u8>,
        pub iterations: u32,
        pub protocol: Protocol,
        v: BigUint,
    }

    impl Verifier {
        pub fn new(
            password: &str,
            protocol: Protocol,
            salt: &[u8],
            iterations: u32,
        ) -> Result<Self, SrpError> {
            let key = derive_password(password, protocol, salt, iterations)?;
            let Group { n, g } = group();
            let x = BigUint::from_bytes_be(&hash(&[salt, &hash(&[b":", &key])]));
            Ok(Self {
                salt: salt.to_vec(),
                iterations,
                protocol,
                v: g.modpow(&x, n),
            })
        }
    }

    /// One exchange: the server's private and public values.
    pub struct Exchange {
        verifier: Verifier,
        b: BigUint,
        public: BigUint,
    }

    /// What the server derives when the client's proof is right.
    pub struct Accepted {
        /// `M2`, base64.
        pub m2: String,
        /// The session key `K`, base64 (the escrow step sends it back).
        pub session_key: String,
    }

    impl Exchange {
        /// Starts an exchange with a random private value.
        pub fn new(verifier: &Verifier) -> Result<Self, SrpError> {
            let mut bytes = [0u8; 64];
            getrandom::fill(&mut bytes)?;
            let b = BigUint::from_bytes_be(&bytes);
            let Group { n, g } = group();
            let k = BigUint::from_bytes_be(&hash(&[&n.to_bytes_be(), &pad(g)]));
            let public = (k * &verifier.v + g.modpow(&b, n)) % n;
            Ok(Self {
                verifier: verifier.clone(),
                b,
                public,
            })
        }

        /// `B` as sent in `b` (minimal big-endian bytes, base64).
        pub fn public_ephemeral(&self) -> String {
            BASE64.encode(self.public.to_bytes_be())
        }

        /// Checks the client's `M1` for `A` (both base64, as sent);
        /// `account_name` as the client typed it.
        pub fn verify(&self, account_name: &str, a_wire: &str, m1_wire: &str) -> Option<Accepted> {
            let Group { n, g } = group();
            let a_bytes = BASE64.decode(a_wire).ok()?;
            let m1_sent = BASE64.decode(m1_wire).ok()?;
            let a = BigUint::from_bytes_be(&a_bytes);
            if (&a % n) == BigUint::ZERO {
                return None;
            }
            let u = BigUint::from_bytes_be(&hash(&[&pad(&a), &pad(&self.public)]));
            let s = (&a * self.verifier.v.modpow(&u, n)).modpow(&self.b, n);
            let key = hash(&[&pad(&s)]);
            let h_n = hash(&[&n.to_bytes_be()]);
            let h_g = hash(&[&pad(g)]);
            let xor: Vec<u8> = h_n.iter().zip(h_g.iter()).map(|(l, r)| l ^ r).collect();
            let h_i = hash(&[account_name.to_lowercase().as_bytes()]);
            let m1 = hash(&[
                &xor,
                &h_i,
                &self.verifier.salt,
                &pad(&a),
                &self.public.to_bytes_be(),
                &key,
            ]);
            if m1.as_slice() != m1_sent.as_slice() {
                return None;
            }
            let m2 = hash(&[&pad(&a), &m1, &key]);
            Some(Accepted {
                m2: BASE64.encode(m2),
                session_key: BASE64.encode(key),
            })
        }
    }
}

struct Group {
    n: BigUint,
    g: BigUint,
}

fn group() -> &'static Group {
    static GROUP: std::sync::OnceLock<Group> = std::sync::OnceLock::new();
    GROUP.get_or_init(|| Group {
        n: BigUint::parse_bytes(N_HEX.as_bytes(), 16).expect("N is valid hex"),
        g: BigUint::from(2u8),
    })
}

fn pad(value: &BigUint) -> Vec<u8> {
    let bytes = value.to_bytes_be();
    let mut padded = vec![0u8; N_LEN.saturating_sub(bytes.len())];
    padded.extend_from_slice(&bytes);
    padded
}

fn hash(parts: &[&[u8]]) -> [u8; 32] {
    let mut sha = Sha256::new();
    for part in parts {
        sha.update(part);
    }
    sha.finalize().into()
}

fn hex_lower(bytes: &[u8]) -> String {
    use std::fmt::Write;
    bytes
        .iter()
        .fold(String::with_capacity(bytes.len() * 2), |mut s, b| {
            let _ = write!(s, "{b:02x}");
            s
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A server that knows the verifier `v = g^x`, as Apple's does, for
    /// checking that both sides arrive at the same `S` and proofs.
    struct Server {
        b: BigUint,
        public: BigUint,
        v: BigUint,
    }

    impl Server {
        fn new(password_key: &[u8], salt: &[u8], b: BigUint) -> Self {
            let Group { n, g } = group();
            let x = BigUint::from_bytes_be(&hash(&[salt, &hash(&[b":", password_key])]));
            let v = g.modpow(&x, n);
            let k = BigUint::from_bytes_be(&hash(&[&n.to_bytes_be(), &pad(g)]));
            let public = (k * &v + g.modpow(&b, n)) % n;
            Self { b, public, v }
        }

        /// Returns `(expected M1, M2, K)` for the client's `A`.
        fn expect(
            &self,
            account: &str,
            salt: &[u8],
            a_wire: &str,
        ) -> ([u8; 32], [u8; 32], [u8; 32]) {
            let Group { n, g } = group();
            let a_bytes = BASE64.decode(a_wire).unwrap();
            let a = BigUint::from_bytes_be(&a_bytes);
            let u = BigUint::from_bytes_be(&hash(&[&pad(&a), &pad(&self.public)]));
            let s = (&a * self.v.modpow(&u, n)).modpow(&self.b, n);
            let key = hash(&[&pad(&s)]);
            let h_n = hash(&[&n.to_bytes_be()]);
            let h_g = hash(&[&pad(g)]);
            let xor: Vec<u8> = h_n.iter().zip(h_g.iter()).map(|(l, r)| l ^ r).collect();
            let h_i = hash(&[account.to_lowercase().as_bytes()]);
            let m1 = hash(&[&xor, &h_i, salt, &pad(&a), &self.public.to_bytes_be(), &key]);
            let m2 = hash(&[&pad(&a), &m1, &key]);
            (m1, m2, key)
        }
    }

    fn from_hex(s: &str) -> Vec<u8> {
        (0..s.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap())
            .collect()
    }

    #[test]
    fn derives_password_keys() {
        // Expected values computed with Python's hashlib.pbkdf2_hmac.
        let salt: Vec<u8> = (0u8..16).collect();
        let cases = [
            (
                "correct horse battery staple",
                Protocol::S2k,
                "acadb60b74c60e9faee03393f08584f322e7c0a456db31c7f11276f736599b27",
            ),
            (
                "correct horse battery staple",
                Protocol::S2kFo,
                "272cfa7988c03b2100d3dcd40767c3d48df3b58ea2a9af2b2043e1ab88656c2b",
            ),
            (
                "pässwörd",
                Protocol::S2k,
                "07877237ece40bd1a7c7844ddcd7a3d6809bbe495b14cd971ae007c103bf344a",
            ),
            (
                "pässwörd",
                Protocol::S2kFo,
                "bbf0d0178d03b9ba8a62a1d5969991f45621ed3178ee232e63ff1318df00bc34",
            ),
        ];
        for (password, protocol, expected) in cases {
            let key = derive_password(password, protocol, &salt, 20000).unwrap();
            assert_eq!(key.to_vec(), from_hex(expected), "{password} {protocol:?}");
        }
    }

    #[test]
    fn agrees_with_the_server() {
        let salt = b"0123456789abcdef";
        let key = derive_password("secret", Protocol::S2k, salt, 1000).unwrap();
        for (seed, account) in [
            (3u32, "user@example.com"),
            (12345, "Mixed.Case@Example.com"),
        ] {
            let server = Server::new(&key, salt, BigUint::from(seed).pow(40));
            let client = Client::new(account).unwrap();
            let proofs = client
                .proofs(&key, salt, &server.public.to_bytes_be())
                .unwrap();
            let (m1, m2, session_key) = server.expect(account, salt, &client.public_ephemeral());
            assert_eq!(proofs.session_key, session_key);
            assert_eq!(proofs.m1, m1);
            assert_eq!(proofs.m2, m2);
        }
    }

    #[cfg(feature = "srp-server")]
    #[test]
    fn the_server_side_accepts_the_right_password_only() {
        let v = server::Verifier::new("secret pass", Protocol::S2kFo, b"salt-bytes", 1000).unwrap();
        for (password, ok) in [("secret pass", true), ("secret pas", false)] {
            let ex = server::Exchange::new(&v).unwrap();
            let client = Client::new("Someone@Example.com").unwrap();
            let key = derive_password(password, Protocol::S2kFo, b"salt-bytes", 1000).unwrap();
            let b = BASE64.decode(ex.public_ephemeral()).unwrap();
            let proofs = client.proofs(&key, b"salt-bytes", &b).unwrap();
            let got = ex.verify(
                "someone@example.com",
                &client.public_ephemeral(),
                &proofs.m1_base64(),
            );
            assert_eq!(got.is_some(), ok, "{password}");
            if let Some(a) = got {
                assert_eq!(a.m2, proofs.m2_base64());
                assert_eq!(a.session_key, proofs.session_key_base64());
            }
        }
    }

    #[test]
    fn a_wrong_password_gives_a_different_m1() {
        let salt = b"salt";
        let right = derive_password("right", Protocol::S2k, salt, 1000).unwrap();
        let wrong = derive_password("wrong", Protocol::S2k, salt, 1000).unwrap();
        let server = Server::new(&right, salt, BigUint::from(7u32).pow(50));
        let client = Client::new("user@example.com").unwrap();
        let proofs = client
            .proofs(&wrong, salt, &server.public.to_bytes_be())
            .unwrap();
        let (m1, _, _) = server.expect("user@example.com", salt, &client.public_ephemeral());
        assert_ne!(proofs.m1, m1);
    }

    #[test]
    fn pads_the_public_value() {
        let client = Client::with_private("x", BigUint::from(1u8));
        let a = BASE64.decode(client.public_ephemeral()).unwrap();
        assert_eq!(a.len(), N_LEN);
        assert_eq!(a[N_LEN - 1], 2);
        assert!(a[..N_LEN - 1].iter().all(|&b| b == 0));
    }

    #[test]
    fn lowercases_the_account_name_in_m1() {
        let b = (group().g.modpow(&BigUint::from(99u32), &group().n)).to_bytes_be();
        let key = [7u8; 32];
        let mixed = Client::with_private("User@Example.com", BigUint::from(42u8))
            .proofs(&key, b"salt", &b)
            .unwrap();
        let lower = Client::with_private("user@example.com", BigUint::from(42u8))
            .proofs(&key, b"salt", &b)
            .unwrap();
        assert_eq!(mixed.m1, lower.m1);
    }

    #[test]
    fn the_escrow_name_changes_m1_but_not_the_session_key() {
        let b = (group().g.modpow(&BigUint::from(99u32), &group().n)).to_bytes_be();
        let key = [9u8; 32];
        let user = Client::with_private("user@example.com", BigUint::from(42u8))
            .proofs(&key, b"salt", &b)
            .unwrap();
        let escrow = Client::with_private("", BigUint::from(42u8))
            .proofs(&key, b"salt", &b)
            .unwrap();
        assert_ne!(user.m1, escrow.m1);
        assert_eq!(user.session_key, escrow.session_key);
    }

    #[test]
    fn rejects_invalid_server_values() {
        let client = Client::new("x").unwrap();
        let zero = [0u8; N_LEN];
        assert!(client.proofs(&[0; 32], b"salt", &zero).is_err());
        let n = group().n.to_bytes_be();
        assert!(client.proofs(&[0; 32], b"salt", &n).is_err());
    }

    #[test]
    fn rejects_unknown_protocols_and_iterations() {
        assert!(Protocol::from_name("s2k").is_ok());
        assert!(Protocol::from_name("s2k_fo").is_ok());
        assert!(Protocol::from_name("plain").is_err());
        assert!(derive_password("p", Protocol::S2k, b"s", 0).is_err());
        assert!(derive_password("p", Protocol::S2k, b"s", MAX_ITERATIONS + 1).is_err());
    }
}
