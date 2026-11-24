//! Checks against fixed vectors and against a software authenticator.
//!
//! `test-vectors.json` holds test vectors of the Web Authentication Level 3
//! specification (section 16, "Test Vectors",
//! <https://www.w3.org/TR/webauthn-3/>): registrations and assertions made
//! for `https://example.org` with known keys. Most of them leave user
//! verification out, which this site requires; their signatures are
//! checked on their own.

use serde_json::{Value, json};

use super::*;
use icv_testkit::webauthn::{Alg, Authenticator, Tweak};

const VECTORS: &str = include_str!("test-vectors.json");

fn hex(s: &str) -> Vec<u8> {
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap())
        .collect()
}

fn example() -> RelyingParty {
    RelyingParty {
        id: "example.org".into(),
        origin: "https://example.org".into(),
    }
}

struct Vector {
    reg: RegistrationResponse,
    reg_challenge: Vec<u8>,
    auth: AssertionResponse,
    auth_challenge: Vec<u8>,
    /// The attested COSE key, read without the checks.
    cose: Vec<u8>,
}

fn vector(name: &str) -> Vector {
    let all: Value = serde_json::from_str(VECTORS).unwrap();
    let v = &all[name];
    let r = &v["registration"];
    let a = &v["authentication"];
    let h = |x: &Value| hex(x.as_str().unwrap());
    let id = b64url(&h(&r["credential_id"]));
    let reg: RegistrationResponse = serde_json::from_value(json!({
        "id": id, "rawId": id, "type": "public-key",
        "response": {
            "clientDataJSON": b64url(&h(&r["clientDataJSON"])),
            "attestationObject": b64url(&h(&r["attestationObject"])),
        },
        "clientExtensionResults": {},
    }))
    .unwrap();
    let auth: AssertionResponse = serde_json::from_value(json!({
        "id": id, "rawId": id, "type": "public-key",
        "response": {
            "clientDataJSON": b64url(&h(&a["clientDataJSON"])),
            "authenticatorData": b64url(&h(&a["authenticatorData"])),
            "signature": b64url(&h(&a["signature"])),
        },
    }))
    .unwrap();
    let object = cbor::decode(&h(&r["attestationObject"])).unwrap();
    let data =
        parse_authenticator_data(object.get_text("authData").unwrap().as_bytes().unwrap()).unwrap();
    let (_, cred, cose) = data.attested.unwrap();
    assert_eq!(cred, h(&r["credential_id"]));
    Vector {
        reg,
        reg_challenge: h(&r["challenge"]),
        auth,
        auth_challenge: h(&a["challenge"]),
        cose,
    }
}

/// The assertion's signature, checked with the attested key alone.
fn signature_holds(v: &Vector) -> bool {
    let key = PublicKey::from_cose(&v.cose).unwrap();
    let mut signed = b64url_decode(&v.auth.response.authenticator_data).unwrap();
    signed.extend_from_slice(&Sha256::digest(
        b64url_decode(&v.auth.response.client_data_json).unwrap(),
    ));
    key.verify(&signed, &b64url_decode(&v.auth.response.signature).unwrap())
}

#[test]
fn the_specifications_es256_vector_registers_and_signs_in() {
    let v = vector("packed-es256");
    // A packed attestation statement is ignored like any other.
    let c = verify_registration(&v.reg, &example(), &v.reg_challenge).unwrap();
    assert_eq!(c.alg, ES256);
    assert_eq!(c.credential_id, b64url_decode(&v.reg.id).unwrap());
    assert_eq!(c.public_key, v.cose);
    let stored = StoredCredential {
        public_key: &c.public_key,
        sign_count: c.sign_count,
        backup_eligible: c.backup_eligible,
    };
    let a = verify_assertion(&v.auth, &example(), &v.auth_challenge, stored).unwrap();
    assert_eq!(a.sign_count, 0);
    // Another challenge, origin or RP ID: refused.
    assert_eq!(
        verify_assertion(&v.auth, &example(), &v.reg_challenge, stored),
        Err(Failure::Challenge)
    );
    let elsewhere = RelyingParty {
        id: "example.org".into(),
        origin: "https://photos.example.org".into(),
    };
    assert_eq!(
        verify_assertion(&v.auth, &elsewhere, &v.auth_challenge, stored),
        Err(Failure::Origin)
    );
    let other_rp = RelyingParty {
        id: "example.com".into(),
        origin: "https://example.org".into(),
    };
    assert_eq!(
        verify_assertion(&v.auth, &other_rp, &v.auth_challenge, stored),
        Err(Failure::RpId)
    );
    // The creation's client data is not an assertion's.
    assert_eq!(
        verify_registration(&v.reg, &example(), &v.auth_challenge),
        Err(Failure::Challenge)
    );
}

#[test]
fn the_specifications_vectors_without_user_verification_are_refused_but_their_signatures_hold() {
    for (name, alg) in [
        ("none-es256", ES256),
        ("self-es256", ES256),
        ("long-credential-id", ES256),
        ("packed-rs256", RS256),
        ("packed-ed25519", EDDSA),
    ] {
        let v = vector(name);
        assert_eq!(PublicKey::from_cose(&v.cose).unwrap().alg(), alg, "{name}");
        assert!(signature_holds(&v), "{name}");
        // Registration or assertion lacks the UV flag.
        let reg = verify_registration(&v.reg, &example(), &v.reg_challenge);
        let stored = StoredCredential {
            public_key: &v.cose,
            sign_count: 0,
            backup_eligible: parse_authenticator_data(
                &b64url_decode(&v.auth.response.authenticator_data).unwrap(),
            )
            .unwrap()
            .flags
            .has(Flags::BE),
        };
        let auth = verify_assertion(&v.auth, &example(), &v.auth_challenge, stored);
        assert!(
            reg == Err(Failure::UserVerified) || auth == Err(Failure::UserVerified),
            "{name}: {reg:?} {auth:?}"
        );
    }
    // A tampered signature does not hold.
    let mut v = vector("packed-rs256");
    let mut sig = b64url_decode(&v.auth.response.signature).unwrap();
    sig[10] ^= 1;
    v.auth.response.signature = b64url(&sig);
    assert!(!signature_holds(&v));
}

#[test]
fn cross_origin_client_data_and_other_algorithms_are_refused() {
    for name in ["cross-origin", "top-origin"] {
        let v = vector(name);
        assert_eq!(
            verify_registration(&v.reg, &example(), &v.reg_challenge),
            Err(Failure::CrossOrigin),
            "{name}"
        );
    }
    for name in ["packed-es384", "packed-es512"] {
        let v = vector(name);
        assert_eq!(
            PublicKey::from_cose(&v.cose),
            Err(Failure::Algorithm),
            "{name}"
        );
    }
}

fn localhost() -> RelyingParty {
    RelyingParty {
        id: "localhost".into(),
        origin: "http://localhost:8484".into(),
    }
}

fn creation(challenge: &[u8]) -> Value {
    json!({
        "rp": { "id": "localhost", "name": "Vault for iCloud" },
        "user": { "id": b64url(&[5; 32]), "name": "ann", "displayName": "Ann" },
        "challenge": b64url(challenge),
    })
}

fn request(challenge: &[u8]) -> Value {
    json!({ "challenge": b64url(challenge), "rpId": "localhost" })
}

fn register(a: &mut Authenticator, alg: Alg, t: &Tweak) -> Result<NewCredential, Failure> {
    let ch = [7u8; 32];
    let r = a.create_with(&creation(&ch), alg, t);
    verify_registration(&serde_json::from_value(r).unwrap(), &localhost(), &ch)
}

fn assert_with(
    a: &mut Authenticator,
    c: &NewCredential,
    stored_count: u32,
    t: &Tweak,
) -> Result<Asserted, Failure> {
    let ch = [9u8; 32];
    let r = a.get_with(&request(&ch), a.credentials.len() - 1, t);
    verify_assertion(
        &serde_json::from_value(r).unwrap(),
        &localhost(),
        &ch,
        StoredCredential {
            public_key: &c.public_key,
            sign_count: stored_count,
            backup_eligible: c.backup_eligible,
        },
    )
}

#[test]
fn every_algorithm_registers_and_signs_in_and_counters_must_grow() {
    for alg in [Alg::Es256, Alg::EdDsa, Alg::Rs256] {
        let mut a = Authenticator::new("http://localhost:8484");
        let c = register(&mut a, alg, &Tweak::default()).unwrap();
        assert_eq!(c.alg, alg.cose());
        assert_eq!(c.credential_id, a.credentials[0].id);
        let first = assert_with(&mut a, &c, 0, &Tweak::default()).unwrap();
        assert_eq!(first.sign_count, 1);
        let second = assert_with(&mut a, &c, first.sign_count, &Tweak::default()).unwrap();
        assert_eq!(second.sign_count, 2);
        // A counter that went back (or stood still): a cloned
        // authenticator, or a replay.
        for count in [2, 1] {
            let t = Tweak {
                counter: Some(count),
                ..Tweak::default()
            };
            assert_eq!(
                assert_with(&mut a, &c, second.sign_count, &t),
                Err(Failure::Counter),
                "{alg:?} {count}"
            );
        }
        // A signature over something else.
        let t = Tweak {
            bad_signature: true,
            ..Tweak::default()
        };
        assert_eq!(assert_with(&mut a, &c, 2, &t), Err(Failure::Signature));
    }
    // Synced passkeys keep no counter: 0 and 0 is fine; BE and BS read.
    let mut a = Authenticator::new("http://localhost:8484");
    a.counting = false;
    a.synced = true;
    let c = register(&mut a, Alg::Es256, &Tweak::default()).unwrap();
    assert!(c.backup_eligible && c.backed_up);
    let r = assert_with(&mut a, &c, 0, &Tweak::default()).unwrap();
    assert_eq!(
        r,
        Asserted {
            sign_count: 0,
            backed_up: true
        }
    );
    // Not backed up any more: still fine, and said so.
    let t = Tweak {
        flags_clear: Flags::BS,
        ..Tweak::default()
    };
    assert!(!assert_with(&mut a, &c, 0, &t).unwrap().backed_up);
    // Eligibility does not change.
    let t = Tweak {
        flags_clear: Flags::BE | Flags::BS,
        ..Tweak::default()
    };
    assert_eq!(assert_with(&mut a, &c, 0, &t), Err(Failure::Backup));
}

#[test]
fn tampered_registrations_are_refused() {
    let cases: Vec<(Tweak, Failure)> = vec![
        (
            Tweak {
                origin: Some("http://localhost:9999".into()),
                ..Tweak::default()
            },
            Failure::Origin,
        ),
        (
            Tweak {
                origin: Some("https://evil.example".into()),
                ..Tweak::default()
            },
            Failure::Origin,
        ),
        (
            Tweak {
                rp_id: Some("evil.example".into()),
                ..Tweak::default()
            },
            Failure::RpId,
        ),
        (
            Tweak {
                challenge: Some(vec![8; 32]),
                ..Tweak::default()
            },
            Failure::Challenge,
        ),
        (
            Tweak {
                ceremony: Some("webauthn.get".into()),
                ..Tweak::default()
            },
            Failure::Type,
        ),
        (
            Tweak {
                kind: Some("password".into()),
                ..Tweak::default()
            },
            Failure::Type,
        ),
        (
            Tweak {
                flags_clear: Flags::UV,
                ..Tweak::default()
            },
            Failure::UserVerified,
        ),
        (
            Tweak {
                flags_clear: Flags::UP,
                ..Tweak::default()
            },
            Failure::UserPresent,
        ),
        (
            Tweak {
                cross_origin: true,
                ..Tweak::default()
            },
            Failure::CrossOrigin,
        ),
        (
            Tweak {
                flags_set: Flags::BS,
                ..Tweak::default()
            },
            Failure::Backup,
        ),
        // Malformed COSE: not CBOR, a map without its algorithm, a short
        // coordinate; and keys of algorithms not accepted.
        (
            Tweak {
                cose_key: Some(vec![0xa1, 0x01]),
                ..Tweak::default()
            },
            Failure::Format,
        ),
        (
            Tweak {
                cose_key: Some(hex("a10102")),
                ..Tweak::default()
            },
            Failure::Format,
        ),
        (
            Tweak {
                cose_key: Some([hex("a501020326200121420102225820"), vec![0; 32]].concat()),
                ..Tweak::default()
            },
            Failure::Format,
        ),
    ];
    for (t, want) in cases {
        let mut a = Authenticator::new("http://localhost:8484");
        assert_eq!(register(&mut a, Alg::Es256, &t), Err(want), "{t:?}");
    }
    // A key of another algorithm, well formed: ES384 on P-384.
    let mut es384 = hex("a5010203382220022158");
    es384.push(48);
    es384.extend([1u8; 48]);
    es384.extend(hex("225830"));
    es384.extend([2u8; 48]);
    let mut a = Authenticator::new("http://localhost:8484");
    let t = Tweak {
        cose_key: Some(es384),
        ..Tweak::default()
    };
    assert_eq!(register(&mut a, Alg::Es256, &t), Err(Failure::Algorithm));
}

#[test]
fn tampered_assertions_are_refused() {
    let mut a = Authenticator::new("http://localhost:8484");
    let c = register(&mut a, Alg::EdDsa, &Tweak::default()).unwrap();
    let cases: Vec<(Tweak, Failure)> = vec![
        (
            Tweak {
                origin: Some("https://localhost:8484".into()),
                ..Tweak::default()
            },
            Failure::Origin,
        ),
        (
            Tweak {
                rp_id: Some("example.org".into()),
                ..Tweak::default()
            },
            Failure::RpId,
        ),
        (
            Tweak {
                challenge: Some(vec![7; 32]),
                ..Tweak::default()
            },
            Failure::Challenge,
        ),
        (
            Tweak {
                ceremony: Some("webauthn.create".into()),
                ..Tweak::default()
            },
            Failure::Type,
        ),
        (
            Tweak {
                flags_clear: Flags::UV,
                ..Tweak::default()
            },
            Failure::UserVerified,
        ),
        (
            Tweak {
                flags_clear: Flags::UP,
                ..Tweak::default()
            },
            Failure::UserPresent,
        ),
        (
            Tweak {
                cross_origin: true,
                ..Tweak::default()
            },
            Failure::CrossOrigin,
        ),
        (
            Tweak {
                kind: Some("public-key ".into()),
                ..Tweak::default()
            },
            Failure::Type,
        ),
    ];
    for (t, want) in cases {
        assert_eq!(assert_with(&mut a, &c, 0, &t), Err(want), "{t:?}");
    }
    // Malformed parts.
    let ch = [9u8; 32];
    let good = a.get(&request(&ch), 0);
    for (path, value) in [
        ("/response/authenticatorData", json!("AAAA")),
        ("/response/authenticatorData", json!("!!")),
        ("/response/clientDataJSON", json!(b64url(b"not json"))),
        (
            "/response/clientDataJSON",
            json!(b64url(b"{\"type\":\"webauthn.get\"}")),
        ),
        ("/response/signature", json!("%%%")),
    ] {
        let mut r = good.clone();
        *r.pointer_mut(path).unwrap() = value;
        let r: AssertionResponse = serde_json::from_value(r).unwrap();
        let got = verify_assertion(
            &r,
            &localhost(),
            &ch,
            StoredCredential {
                public_key: &c.public_key,
                sign_count: 0,
                backup_eligible: false,
            },
        );
        assert!(
            matches!(got, Err(Failure::Format | Failure::Signature)),
            "{path}: {got:?}"
        );
    }
    // A stored key that is not one.
    let r: AssertionResponse = serde_json::from_value(good).unwrap();
    assert_eq!(
        verify_assertion(
            &r,
            &localhost(),
            &ch,
            StoredCredential {
                public_key: b"\xa0",
                sign_count: 0,
                backup_eligible: false,
            },
        ),
        Err(Failure::Format)
    );
}

#[test]
fn authenticator_data_is_read_exactly() {
    let rp = [0u8; 32];
    let mut d = rp.to_vec();
    d.extend([0x05, 0, 0, 0, 7]);
    let p = parse_authenticator_data(&d).unwrap();
    assert_eq!(p.sign_count, 7);
    assert!(p.attested.is_none());
    // Too short, a stray byte, extensions announced but absent.
    assert!(parse_authenticator_data(&d[..36]).is_err());
    let mut extra = d.clone();
    extra.push(0);
    assert!(parse_authenticator_data(&extra).is_err());
    let mut ed = d.clone();
    ed[32] |= Flags::ED;
    assert!(parse_authenticator_data(&ed).is_err());
    ed.extend(hex("a0"));
    assert!(parse_authenticator_data(&ed).is_ok());
    // Attested data whose credential id runs past the end.
    let mut at = d.clone();
    at[32] |= Flags::AT;
    at.extend([0u8; 16]);
    at.extend([0x04, 0x00]);
    at.extend([1, 2, 3]);
    assert!(parse_authenticator_data(&at).is_err());
}
