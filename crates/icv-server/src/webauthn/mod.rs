//! The relying party's half of WebAuthn (Level 3) for passkeys: checking a
//! new credential and an assertion.
//!
//! Only what this site asks for is accepted: attestation `none` (the
//! attestation statement is never checked, whatever its format, and the
//! public key is read from the attested credential data), user presence
//! and user verification required, and the algorithms ES256, EdDSA
//! (Ed25519) and RS256. The checks follow the specification's steps for
//! registering a credential (§7.1) and verifying an assertion (§7.2):
//! the client data's type, challenge and origin (not cross-origin), the
//! SHA-256 of the RP ID in the authenticator data, the flags, the attested
//! credential id, the signature over `authenticatorData ‖
//! SHA-256(clientDataJSON)`, the backup-eligible flag staying as it was,
//! and the signature counter (which must grow unless both the stored and
//! the new value are 0, as synced passkeys report; a counter that does not
//! grow is taken as a sign of a cloned authenticator and refused).
//!
//! The signatures are checked with aws-lc-rs, the cryptography the TLS
//! listeners already use. The little CBOR this needs is in [`cbor`].

pub mod cbor;

use aws_lc_rs::signature::{
    ECDSA_P256_SHA256_ASN1, ED25519, RSA_PKCS1_2048_8192_SHA256, RsaPublicKeyComponents,
    UnparsedPublicKey,
};
use base64::Engine as _;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use utoipa::ToSchema;

use self::cbor::Value;

/// COSE algorithm ids.
pub const ES256: i64 = -7;
pub const EDDSA: i64 = -8;
pub const RS256: i64 = -257;
/// The algorithms accepted, in the order they are offered.
pub const ALGORITHMS: [i64; 3] = [ES256, EDDSA, RS256];

/// The longest credential id the specification allows.
const MAX_CREDENTIAL_ID: usize = 1023;
/// The longest encoded field accepted (client data, attestation object…).
const MAX_FIELD: usize = 64 * 1024;

/// Who is asking: the RP ID (a host name) and the page's origin.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RelyingParty {
    pub id: String,
    /// `https://photos.example.com`, `http://localhost:8484`.
    pub origin: String,
}

/// Why a response was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Failure {
    /// Not well formed (encoding, JSON, CBOR, lengths, missing parts).
    Format,
    /// `type` is not `public-key`, or the client data's type is not the
    /// ceremony's.
    Type,
    Challenge,
    Origin,
    /// The client data says it came from a cross-origin frame.
    CrossOrigin,
    /// The authenticator data is for another RP ID.
    RpId,
    UserPresent,
    UserVerified,
    /// A key of an algorithm not accepted here.
    Algorithm,
    Signature,
    /// The signature counter did not grow.
    Counter,
    /// The backup flags are inconsistent, or eligibility changed.
    Backup,
}

/// `PublicKeyCredential.toJSON()` after `create()` (WebAuthn Level 3
/// `RegistrationResponseJSON`).
#[derive(Debug, Clone, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct RegistrationResponse {
    /// The credential id, base64url.
    pub id: String,
    pub raw_id: Option<String>,
    #[serde(rename = "type")]
    pub kind: String,
    pub response: AttestationResponse,
    pub authenticator_attachment: Option<String>,
    #[schema(value_type = Option<Object>)]
    pub client_extension_results: Option<serde_json::Value>,
}

#[derive(Debug, Clone, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AttestationResponse {
    /// base64url.
    #[serde(rename = "clientDataJSON")]
    pub client_data_json: String,
    /// base64url.
    pub attestation_object: String,
    /// `internal`, `hybrid`, `usb`, `nfc`, `ble`…
    pub transports: Option<Vec<String>>,
    pub authenticator_data: Option<String>,
    pub public_key: Option<String>,
    pub public_key_algorithm: Option<i64>,
}

/// `PublicKeyCredential.toJSON()` after `get()` (WebAuthn Level 3
/// `AuthenticationResponseJSON`).
#[derive(Debug, Clone, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AssertionResponse {
    /// The credential id, base64url.
    pub id: String,
    pub raw_id: Option<String>,
    #[serde(rename = "type")]
    pub kind: String,
    pub response: AssertionResponseData,
    pub authenticator_attachment: Option<String>,
    #[schema(value_type = Option<Object>)]
    pub client_extension_results: Option<serde_json::Value>,
}

#[derive(Debug, Clone, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AssertionResponseData {
    /// base64url.
    #[serde(rename = "clientDataJSON")]
    pub client_data_json: String,
    /// base64url.
    pub authenticator_data: String,
    /// base64url.
    pub signature: String,
    /// base64url; present for discoverable credentials.
    pub user_handle: Option<String>,
}

/// A credential that passed registration.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewCredential {
    pub credential_id: Vec<u8>,
    /// The COSE key as the authenticator wrote it.
    pub public_key: Vec<u8>,
    pub alg: i64,
    pub sign_count: u32,
    pub backup_eligible: bool,
    pub backed_up: bool,
    pub aaguid: [u8; 16],
}

/// What is stored of a credential, for checking an assertion.
#[derive(Debug, Clone, Copy)]
pub struct StoredCredential<'a> {
    pub public_key: &'a [u8],
    pub sign_count: u32,
    pub backup_eligible: bool,
}

/// What an assertion that passed says.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Asserted {
    pub sign_count: u32,
    pub backed_up: bool,
}

/// base64url, with or without padding.
pub fn b64url_decode(s: &str) -> Result<Vec<u8>, Failure> {
    if s.len() > MAX_FIELD * 4 / 3 + 4 {
        return Err(Failure::Format);
    }
    base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(s.trim_end_matches('='))
        .map_err(|_| Failure::Format)
}

/// base64url without padding.
pub fn b64url(bytes: &[u8]) -> String {
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes)
}

/// The decoded client data (§5.8.1): only the members checked here.
struct ClientData {
    bytes: Vec<u8>,
}

fn check_client_data(
    encoded: &str,
    ceremony: &str,
    rp: &RelyingParty,
    challenge: &[u8],
) -> Result<ClientData, Failure> {
    let bytes = b64url_decode(encoded)?;
    let v: serde_json::Value = serde_json::from_slice(&bytes).map_err(|_| Failure::Format)?;
    let text = |k: &str| v.get(k).and_then(serde_json::Value::as_str);
    let (Some(kind), Some(sent), Some(origin)) = (text("type"), text("challenge"), text("origin"))
    else {
        return Err(Failure::Format);
    };
    if kind != ceremony {
        return Err(Failure::Type);
    }
    let sent = b64url_decode(sent).map_err(|_| Failure::Challenge)?;
    if !crate::util::constant_eq(&sent, challenge) {
        return Err(Failure::Challenge);
    }
    if origin != rp.origin {
        return Err(Failure::Origin);
    }
    // A passkey used from inside another site's frame is not this site's.
    if v.get("crossOrigin").and_then(serde_json::Value::as_bool) == Some(true)
        || v.get("topOrigin").is_some()
    {
        return Err(Failure::CrossOrigin);
    }
    Ok(ClientData { bytes })
}

/// Authenticator data flags (§6.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Flags(pub u8);

impl Flags {
    pub const UP: u8 = 0x01;
    pub const UV: u8 = 0x04;
    pub const BE: u8 = 0x08;
    pub const BS: u8 = 0x10;
    pub const AT: u8 = 0x40;
    pub const ED: u8 = 0x80;

    fn has(self, bit: u8) -> bool {
        self.0 & bit != 0
    }
}

/// Parsed authenticator data (§6.1).
#[derive(Debug, Clone)]
pub struct AuthenticatorData {
    pub rp_id_hash: [u8; 32],
    pub flags: Flags,
    pub sign_count: u32,
    /// The attested credential data: AAGUID, credential id and the COSE
    /// key's bytes.
    pub attested: Option<([u8; 16], Vec<u8>, Vec<u8>)>,
}

/// Reads authenticator data; everything in it must be accounted for.
pub fn parse_authenticator_data(bytes: &[u8]) -> Result<AuthenticatorData, Failure> {
    if bytes.len() < 37 || bytes.len() > MAX_FIELD {
        return Err(Failure::Format);
    }
    let mut rp_id_hash = [0u8; 32];
    rp_id_hash.copy_from_slice(&bytes[..32]);
    let flags = Flags(bytes[32]);
    let sign_count = u32::from_be_bytes([bytes[33], bytes[34], bytes[35], bytes[36]]);
    let mut at = 37;
    let attested = if flags.has(Flags::AT) {
        let rest = &bytes[at..];
        if rest.len() < 18 {
            return Err(Failure::Format);
        }
        let mut aaguid = [0u8; 16];
        aaguid.copy_from_slice(&rest[..16]);
        let len = usize::from(u16::from_be_bytes([rest[16], rest[17]]));
        if len == 0 || len > MAX_CREDENTIAL_ID || rest.len() < 18 + len {
            return Err(Failure::Format);
        }
        let id = rest[18..18 + len].to_vec();
        at += 18 + len;
        let (key, used) = cbor::decode_prefix(&bytes[at..]).map_err(|_| Failure::Format)?;
        if !matches!(key, Value::Map(_)) {
            return Err(Failure::Format);
        }
        let key_bytes = bytes[at..at + used].to_vec();
        at += used;
        Some((aaguid, id, key_bytes))
    } else {
        None
    };
    if flags.has(Flags::ED) {
        let (ext, used) = cbor::decode_prefix(&bytes[at..]).map_err(|_| Failure::Format)?;
        if !matches!(ext, Value::Map(_)) {
            return Err(Failure::Format);
        }
        at += used;
    }
    if at != bytes.len() {
        return Err(Failure::Format);
    }
    // Backed up but not eligible cannot be (§6.1.3).
    if flags.has(Flags::BS) && !flags.has(Flags::BE) {
        return Err(Failure::Backup);
    }
    Ok(AuthenticatorData {
        rp_id_hash,
        flags,
        sign_count,
        attested,
    })
}

fn check_flags_and_rp(data: &AuthenticatorData, rp: &RelyingParty) -> Result<(), Failure> {
    let want: [u8; 32] = Sha256::digest(rp.id.as_bytes()).into();
    if !crate::util::constant_eq(&data.rp_id_hash, &want) {
        return Err(Failure::RpId);
    }
    if !data.flags.has(Flags::UP) {
        return Err(Failure::UserPresent);
    }
    if !data.flags.has(Flags::UV) {
        return Err(Failure::UserVerified);
    }
    Ok(())
}

/// A COSE public key of an accepted algorithm (RFC 9052/9053, RFC 8230).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PublicKey {
    /// P-256, the uncompressed point `04 ‖ x ‖ y`.
    Es256(Vec<u8>),
    /// The 32-byte Ed25519 key.
    EdDsa(Vec<u8>),
    /// Modulus and exponent, big-endian.
    Rs256 { n: Vec<u8>, e: Vec<u8> },
}

impl PublicKey {
    pub fn alg(&self) -> i64 {
        match self {
            Self::Es256(_) => ES256,
            Self::EdDsa(_) => EDDSA,
            Self::Rs256 { .. } => RS256,
        }
    }

    /// Reads a COSE key. A key of another algorithm (or curve) is
    /// [`Failure::Algorithm`]; a key that is not well formed,
    /// [`Failure::Format`].
    pub fn from_cose(bytes: &[u8]) -> Result<Self, Failure> {
        let key = cbor::decode(bytes).map_err(|_| Failure::Format)?;
        let int = |k: i64| key.get_int(k).and_then(Value::as_int);
        let raw = |k: i64| key.get_int(k).and_then(Value::as_bytes);
        let (Some(kty), Some(alg)) = (int(1), int(3)) else {
            return Err(Failure::Format);
        };
        match (kty, alg) {
            (2, ES256) => {
                if int(-1) != Some(1) {
                    return Err(Failure::Algorithm);
                }
                let (Some(x), Some(y)) = (raw(-2), raw(-3)) else {
                    return Err(Failure::Format);
                };
                if x.len() != 32 || y.len() != 32 {
                    return Err(Failure::Format);
                }
                let mut point = Vec::with_capacity(65);
                point.push(4);
                point.extend_from_slice(x);
                point.extend_from_slice(y);
                Ok(Self::Es256(point))
            }
            (1, EDDSA) => {
                if int(-1) != Some(6) {
                    return Err(Failure::Algorithm);
                }
                let x = raw(-2).ok_or(Failure::Format)?;
                if x.len() != 32 {
                    return Err(Failure::Format);
                }
                Ok(Self::EdDsa(x.to_vec()))
            }
            (3, RS256) => {
                let (Some(n), Some(e)) = (raw(-1), raw(-2)) else {
                    return Err(Failure::Format);
                };
                // 2048 to 8192 bits (checked again when verifying).
                let n = n.strip_prefix(&[0]).unwrap_or(n);
                if !(256..=1024).contains(&n.len()) || e.is_empty() || e.len() > 8 {
                    return Err(Failure::Format);
                }
                Ok(Self::Rs256 {
                    n: n.to_vec(),
                    e: e.to_vec(),
                })
            }
            // Another key type or algorithm (ES384, PS256, ...).
            _ => Err(Failure::Algorithm),
        }
    }

    /// Whether `signature` signs `message` with this key (ES256 signatures
    /// are ASN.1 DER, as authenticators write them).
    pub fn verify(&self, message: &[u8], signature: &[u8]) -> bool {
        match self {
            Self::Es256(point) => UnparsedPublicKey::new(&ECDSA_P256_SHA256_ASN1, point)
                .verify(message, signature)
                .is_ok(),
            Self::EdDsa(x) => UnparsedPublicKey::new(&ED25519, x)
                .verify(message, signature)
                .is_ok(),
            Self::Rs256 { n, e } => RsaPublicKeyComponents { n, e }
                .verify(&RSA_PKCS1_2048_8192_SHA256, message, signature)
                .is_ok(),
        }
    }
}

/// Checks a new credential (§7.1, the attestation statement aside) against
/// the challenge issued for it.
pub fn verify_registration(
    r: &RegistrationResponse,
    rp: &RelyingParty,
    challenge: &[u8],
) -> Result<NewCredential, Failure> {
    if r.kind != "public-key" {
        return Err(Failure::Type);
    }
    let id = b64url_decode(&r.id)?;
    if let Some(raw) = &r.raw_id
        && b64url_decode(raw)? != id
    {
        return Err(Failure::Format);
    }
    check_client_data(
        &r.response.client_data_json,
        "webauthn.create",
        rp,
        challenge,
    )?;
    let object = b64url_decode(&r.response.attestation_object)?;
    if object.len() > MAX_FIELD {
        return Err(Failure::Format);
    }
    let object = cbor::decode(&object).map_err(|_| Failure::Format)?;
    // The format and statement must be there; neither is checked.
    if object.get_text("fmt").and_then(Value::as_text).is_none()
        || !matches!(object.get_text("attStmt"), Some(Value::Map(_)))
    {
        return Err(Failure::Format);
    }
    let auth_data = object
        .get_text("authData")
        .and_then(Value::as_bytes)
        .ok_or(Failure::Format)?;
    let data = parse_authenticator_data(auth_data)?;
    check_flags_and_rp(&data, rp)?;
    let (aaguid, credential_id, key) = data.attested.ok_or(Failure::Format)?;
    if credential_id != id {
        return Err(Failure::Format);
    }
    let parsed = PublicKey::from_cose(&key)?;
    Ok(NewCredential {
        credential_id,
        public_key: key,
        alg: parsed.alg(),
        sign_count: data.sign_count,
        backup_eligible: data.flags.has(Flags::BE),
        backed_up: data.flags.has(Flags::BS),
        aaguid,
    })
}

/// Checks an assertion (§7.2) against the challenge issued for it and the
/// stored credential it names. The caller has found the credential by its
/// id and checked the user handle.
pub fn verify_assertion(
    a: &AssertionResponse,
    rp: &RelyingParty,
    challenge: &[u8],
    stored: StoredCredential<'_>,
) -> Result<Asserted, Failure> {
    if a.kind != "public-key" {
        return Err(Failure::Type);
    }
    let client = check_client_data(&a.response.client_data_json, "webauthn.get", rp, challenge)?;
    let auth_data = b64url_decode(&a.response.authenticator_data)?;
    let signature = b64url_decode(&a.response.signature)?;
    let data = parse_authenticator_data(&auth_data)?;
    if data.attested.is_some() {
        return Err(Failure::Format);
    }
    check_flags_and_rp(&data, rp)?;
    if data.flags.has(Flags::BE) != stored.backup_eligible {
        return Err(Failure::Backup);
    }
    let key = PublicKey::from_cose(stored.public_key)?;
    let mut signed = auth_data;
    signed.extend_from_slice(&Sha256::digest(&client.bytes));
    if !key.verify(&signed, &signature) {
        return Err(Failure::Signature);
    }
    if (data.sign_count != 0 || stored.sign_count != 0) && data.sign_count <= stored.sign_count {
        return Err(Failure::Counter);
    }
    Ok(Asserted {
        sign_count: data.sign_count,
        backed_up: data.flags.has(Flags::BS),
    })
}

#[cfg(test)]
mod tests;
