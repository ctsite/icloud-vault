//! A software authenticator for tests of passkeys: it answers the options a
//! relying party sends the way a browser and a passkey provider would
//! (`navigator.credentials.create()` / `get()` and the credential's
//! `toJSON()`), with ES256, EdDSA (Ed25519) or RS256 keys made here, and
//! can be told to answer wrongly in many ways ([`Tweak`]).

use aws_lc_rs::rand::SystemRandom;
use aws_lc_rs::signature::{
    ECDSA_P256_SHA256_ASN1_SIGNING, EcdsaKeyPair, Ed25519KeyPair, KeyPair as _, RSA_PKCS1_SHA256,
};
use base64::Engine as _;
use serde_json::{Value, json};

/// A COSE algorithm the authenticator can make keys for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Alg {
    Es256,
    EdDsa,
    Rs256,
}

impl Alg {
    pub fn cose(self) -> i64 {
        match self {
            Self::Es256 => -7,
            Self::EdDsa => -8,
            Self::Rs256 => -257,
        }
    }
}

enum Key {
    Es256(EcdsaKeyPair),
    EdDsa(Ed25519KeyPair),
    Rs256(aws_lc_rs::rsa::KeyPair),
}

/// One credential the authenticator holds.
pub struct Credential {
    pub id: Vec<u8>,
    pub rp_id: String,
    pub user_handle: Vec<u8>,
    pub alg: Alg,
    /// The next signature counter is this plus one (0 keeps none).
    pub counter: u32,
    pub backup_eligible: bool,
    pub backed_up: bool,
    key: Key,
}

/// How to answer wrongly (or differently). The default answers correctly.
#[derive(Debug, Clone, Default)]
pub struct Tweak {
    /// Another origin in the client data.
    pub origin: Option<String>,
    /// Another type in the client data (`webauthn.get` for a creation).
    pub ceremony: Option<String>,
    /// Another challenge in the client data.
    pub challenge: Option<Vec<u8>>,
    /// The authenticator data's RP ID hash of this RP ID instead.
    pub rp_id: Option<String>,
    /// Flags taken away and added (0x01 UP, 0x04 UV, 0x08 BE, 0x10 BS).
    pub flags_clear: u8,
    pub flags_set: u8,
    /// This signature counter instead of the next one.
    pub counter: Option<u32>,
    /// `"crossOrigin": true` in the client data.
    pub cross_origin: bool,
    /// A signature over something else.
    pub bad_signature: bool,
    /// Another user handle in the assertion; `Some(None)` leaves it out.
    pub user_handle: Option<Option<Vec<u8>>>,
    /// The `type` of the credential (`public-key`).
    pub kind: Option<String>,
    /// The attestation object's COSE key replaced by these bytes.
    pub cose_key: Option<Vec<u8>>,
}

/// A software authenticator with its credentials, as seen from one origin.
pub struct Authenticator {
    /// `https://photos.example.test`, `http://localhost:8484`.
    pub origin: String,
    pub credentials: Vec<Credential>,
    /// The signature counter new credentials start keeping (0: none, like
    /// a synced passkey).
    pub counting: bool,
    /// New credentials are synced (BE and BS set).
    pub synced: bool,
    pub transports: Vec<String>,
}

pub fn b64url(bytes: &[u8]) -> String {
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes)
}

pub fn b64url_decode(s: &str) -> Vec<u8> {
    base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(s.trim_end_matches('='))
        .expect("base64url")
}

fn sha256(bytes: &[u8]) -> Vec<u8> {
    aws_lc_rs::digest::digest(&aws_lc_rs::digest::SHA256, bytes)
        .as_ref()
        .to_vec()
}

fn random<const N: usize>() -> [u8; N] {
    let mut b = [0u8; N];
    getrandom::fill(&mut b).expect("random bytes");
    b
}

// A few CBOR writers (definite lengths, as authenticators write).
fn head(major: u8, n: u64, out: &mut Vec<u8>) {
    let m = major << 5;
    if n < 24 {
        out.push(m | n as u8);
    } else if n < 0x100 {
        out.extend([m | 24, n as u8]);
    } else if n < 0x1_0000 {
        out.push(m | 25);
        out.extend((n as u16).to_be_bytes());
    } else if n < 0x1_0000_0000 {
        out.push(m | 26);
        out.extend((n as u32).to_be_bytes());
    } else {
        out.push(m | 27);
        out.extend(n.to_be_bytes());
    }
}

fn int(v: i64, out: &mut Vec<u8>) {
    if v >= 0 {
        head(0, v as u64, out);
    } else {
        head(1, (-1 - v) as u64, out);
    }
}

fn bytes(b: &[u8], out: &mut Vec<u8>) {
    head(2, b.len() as u64, out);
    out.extend_from_slice(b);
}

fn text(t: &str, out: &mut Vec<u8>) {
    head(3, t.len() as u64, out);
    out.extend_from_slice(t.as_bytes());
}

/// The two INTEGERs of a DER `RSAPublicKey` (modulus, exponent), without
/// leading zero bytes.
fn rsa_components(der: &[u8]) -> (Vec<u8>, Vec<u8>) {
    fn read(der: &[u8], at: &mut usize) -> (u8, Vec<u8>) {
        let tag = der[*at];
        *at += 1;
        let mut len = usize::from(der[*at]);
        *at += 1;
        if len & 0x80 != 0 {
            let n = len & 0x7f;
            len = 0;
            for _ in 0..n {
                len = (len << 8) | usize::from(der[*at]);
                *at += 1;
            }
        }
        let v = der[*at..*at + len].to_vec();
        *at += len;
        (tag, v)
    }
    let mut at = 0;
    let (tag, seq) = read(der, &mut at);
    assert_eq!(tag, 0x30);
    let mut i = 0;
    let (_, mut n) = read(&seq, &mut i);
    let (_, mut e) = read(&seq, &mut i);
    while n.first() == Some(&0) {
        n.remove(0);
    }
    while e.first() == Some(&0) {
        e.remove(0);
    }
    (n, e)
}

impl Credential {
    /// The credential's public key as COSE.
    pub fn cose_key(&self) -> Vec<u8> {
        let mut out = Vec::new();
        match &self.key {
            Key::Es256(k) => {
                let p = k.public_key().as_ref();
                head(5, 5, &mut out);
                int(1, &mut out);
                int(2, &mut out);
                int(3, &mut out);
                int(-7, &mut out);
                int(-1, &mut out);
                int(1, &mut out);
                int(-2, &mut out);
                bytes(&p[1..33], &mut out);
                int(-3, &mut out);
                bytes(&p[33..65], &mut out);
            }
            Key::EdDsa(k) => {
                head(5, 4, &mut out);
                int(1, &mut out);
                int(1, &mut out);
                int(3, &mut out);
                int(-8, &mut out);
                int(-1, &mut out);
                int(6, &mut out);
                int(-2, &mut out);
                bytes(k.public_key().as_ref(), &mut out);
            }
            Key::Rs256(k) => {
                let (n, e) = rsa_components(k.public_key().as_ref());
                head(5, 4, &mut out);
                int(1, &mut out);
                int(3, &mut out);
                int(3, &mut out);
                int(-257, &mut out);
                int(-1, &mut out);
                bytes(&n, &mut out);
                int(-2, &mut out);
                bytes(&e, &mut out);
            }
        }
        out
    }

    fn sign(&self, message: &[u8]) -> Vec<u8> {
        let rng = SystemRandom::new();
        match &self.key {
            Key::Es256(k) => k.sign(&rng, message).expect("signing").as_ref().to_vec(),
            Key::EdDsa(k) => k.sign(message).as_ref().to_vec(),
            Key::Rs256(k) => {
                let mut sig = vec![0u8; k.public_modulus_len()];
                k.sign(&RSA_PKCS1_SHA256, &rng, message, &mut sig)
                    .expect("signing");
                sig
            }
        }
    }
}

impl Authenticator {
    /// An authenticator used from `origin`, keeping a counter, not synced.
    pub fn new(origin: &str) -> Self {
        Self {
            origin: origin.to_owned(),
            credentials: Vec::new(),
            counting: true,
            synced: false,
            transports: vec!["internal".into(), "hybrid".into()],
        }
    }

    fn client_data(&self, ceremony: &str, challenge: &str, t: &Tweak) -> Vec<u8> {
        let challenge = t
            .challenge
            .as_ref()
            .map_or_else(|| challenge.to_owned(), |c| b64url(c));
        let v = json!({
            "type": t.ceremony.clone().unwrap_or_else(|| ceremony.to_owned()),
            "challenge": challenge,
            "origin": t.origin.clone().unwrap_or_else(|| self.origin.clone()),
            "crossOrigin": t.cross_origin,
        });
        serde_json::to_vec(&v).unwrap()
    }

    fn auth_data(
        &self,
        c: &Credential,
        attested: Option<&[u8]>,
        counter: u32,
        t: &Tweak,
    ) -> Vec<u8> {
        let rp = t.rp_id.as_deref().unwrap_or(&c.rp_id);
        let mut flags = 0x01 | 0x04;
        if c.backup_eligible {
            flags |= 0x08;
        }
        if c.backed_up {
            flags |= 0x10;
        }
        if attested.is_some() {
            flags |= 0x40;
        }
        flags = (flags & !t.flags_clear) | t.flags_set;
        let mut out = sha256(rp.as_bytes());
        out.push(flags);
        out.extend(counter.to_be_bytes());
        if let Some(key) = attested {
            out.extend([0u8; 16]);
            out.extend((c.id.len() as u16).to_be_bytes());
            out.extend(&c.id);
            out.extend(key);
        }
        out
    }

    /// Makes a credential for creation options (`PublicKeyCredentialCreationOptionsJSON`)
    /// and answers with `RegistrationResponseJSON`.
    pub fn create(&mut self, options: &Value, alg: Alg) -> Value {
        self.create_with(options, alg, &Tweak::default())
    }

    pub fn create_with(&mut self, options: &Value, alg: Alg, t: &Tweak) -> Value {
        let rp_id = options["rp"]["id"].as_str().expect("rp.id").to_owned();
        let user_handle = b64url_decode(options["user"]["id"].as_str().expect("user.id"));
        let challenge = options["challenge"].as_str().expect("challenge");
        let key = match alg {
            Alg::Es256 => Key::Es256(
                EcdsaKeyPair::generate(&ECDSA_P256_SHA256_ASN1_SIGNING).expect("a P-256 key"),
            ),
            Alg::EdDsa => Key::EdDsa(Ed25519KeyPair::generate().expect("an Ed25519 key")),
            Alg::Rs256 => Key::Rs256(
                aws_lc_rs::rsa::KeyPair::generate(aws_lc_rs::rsa::KeySize::Rsa2048)
                    .expect("an RSA key"),
            ),
        };
        let cred = Credential {
            id: random::<16>().to_vec(),
            rp_id,
            user_handle,
            alg,
            counter: 0,
            backup_eligible: self.synced,
            backed_up: self.synced,
            key,
        };
        let answer = self.attest(&cred, challenge, alg, t);
        self.credentials.push(cred);
        answer
    }

    /// Answers creation options with a credential the authenticator holds
    /// already (as a second relying party, or a misbehaving one, might
    /// see): the same id and key.
    pub fn create_again(&mut self, options: &Value, index: usize) -> Value {
        let challenge = options["challenge"].as_str().expect("challenge");
        let c = &self.credentials[index];
        self.attest(c, challenge, c.alg, &Tweak::default())
    }

    fn attest(&self, cred: &Credential, challenge: &str, alg: Alg, t: &Tweak) -> Value {
        let cose = t.cose_key.clone().unwrap_or_else(|| cred.cose_key());
        let counter = t.counter.unwrap_or(0);
        let auth_data = self.auth_data(cred, Some(&cose), counter, t);
        let client = self.client_data("webauthn.create", challenge, t);
        let mut object = Vec::new();
        head(5, 3, &mut object);
        text("fmt", &mut object);
        text("none", &mut object);
        text("attStmt", &mut object);
        head(5, 0, &mut object);
        text("authData", &mut object);
        bytes(&auth_data, &mut object);
        let id = b64url(&cred.id);
        json!({
            "id": id,
            "rawId": id,
            "type": t.kind.clone().unwrap_or_else(|| "public-key".into()),
            "response": {
                "clientDataJSON": b64url(&client),
                "attestationObject": b64url(&object),
                "transports": self.transports,
                "publicKeyAlgorithm": alg.cose(),
            },
            "authenticatorAttachment": "platform",
            "clientExtensionResults": { "credProps": { "rk": true } },
        })
    }

    /// Answers request options (`PublicKeyCredentialRequestOptionsJSON`)
    /// with `AuthenticationResponseJSON`, using the credential at `index`
    /// (one for the options' RP ID, as a person would pick).
    pub fn get(&mut self, options: &Value, index: usize) -> Value {
        self.get_with(options, index, &Tweak::default())
    }

    pub fn get_with(&mut self, options: &Value, index: usize, t: &Tweak) -> Value {
        let challenge = options["challenge"].as_str().expect("challenge").to_owned();
        let client = self.client_data("webauthn.get", &challenge, t);
        let c = &self.credentials[index];
        let counter = t
            .counter
            .unwrap_or(if self.counting { c.counter + 1 } else { 0 });
        let auth_data = self.auth_data(c, None, counter, t);
        let mut signed = auth_data.clone();
        signed.extend(sha256(&client));
        if t.bad_signature {
            signed.push(0);
        }
        let signature = c.sign(&signed);
        let user_handle = match &t.user_handle {
            Some(h) => h.clone(),
            None => Some(c.user_handle.clone()),
        };
        let id = b64url(&c.id);
        let mut response = json!({
            "clientDataJSON": b64url(&client),
            "authenticatorData": b64url(&auth_data),
            "signature": b64url(&signature),
        });
        if let Some(h) = user_handle {
            response["userHandle"] = json!(b64url(&h));
        }
        if t.counter.is_none() && self.counting {
            self.credentials[index].counter = counter;
        }
        json!({
            "id": id,
            "rawId": id,
            "type": t.kind.clone().unwrap_or_else(|| "public-key".into()),
            "response": response,
            "authenticatorAttachment": "platform",
            "clientExtensionResults": {},
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rsa_public_keys_come_apart() {
        let k = aws_lc_rs::rsa::KeyPair::generate(aws_lc_rs::rsa::KeySize::Rsa2048).unwrap();
        let (n, e) = rsa_components(k.public_key().as_ref());
        assert_eq!(n.len(), 256);
        assert_eq!(e, vec![1, 0, 1]);
    }
}
