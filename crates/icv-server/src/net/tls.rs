//! Certificates: loading and checking a certificate and its private key,
//! and the resolver that lets a new certificate take over without
//! reopening the listener.

use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock};

use rustls::crypto::CryptoProvider;
use rustls::server::{ClientHello, ResolvesServerCert};
use rustls::sign::CertifiedKey;
use rustls_pki_types::pem::PemObject;
use rustls_pki_types::{CertificateDer, PrivateKeyDer};
use serde::Serialize;
use utoipa::ToSchema;

use crate::messages::{self as m, Message};
use crate::util::{hex, rfc3339, sha256};

/// The crypto provider used for TLS.
pub fn provider() -> Arc<CryptoProvider> {
    Arc::new(rustls::crypto::aws_lc_rs::default_provider())
}

/// What a certificate says, for the settings page.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct CertificateInfo {
    /// DNS names and IP addresses it is valid for (subject alternative
    /// names, else the common name).
    pub names: Vec<String>,
    /// The subject, as text.
    pub subject: String,
    /// The issuer, as text.
    pub issuer: String,
    /// Whether it signed itself.
    pub self_signed: bool,
    /// Valid from (RFC 3339).
    pub not_before: String,
    /// Valid until (RFC 3339).
    pub not_after: String,
    /// Whole days left until `not_after` (negative when expired).
    pub days_left: i64,
    /// SHA-256 of the certificate (DER), hexadecimal.
    pub fingerprint_sha256: String,
    /// Certificates in the file (the server's and any intermediates).
    pub chain_length: usize,
    /// The private key matches the certificate (always true for a
    /// certificate in use).
    pub key_matches: bool,
    #[serde(skip)]
    pub not_after_ms: i64,
}

/// Why a file could not be read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReadProblem {
    Missing,
    NotPermitted,
    NotAFile,
    TooLarge,
    /// Another error, as the operating system said it (English).
    Other(String),
}

impl std::fmt::Display for ReadProblem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Missing => f.write_str("no such file"),
            Self::NotPermitted => f.write_str("permission denied"),
            Self::NotAFile => f.write_str("not a file"),
            Self::TooLarge => f.write_str("larger than 1 MiB"),
            Self::Other(e) => f.write_str(e),
        }
    }
}

/// Why a certificate or key cannot be used. Each has a stable code and a
/// message key.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum CertError {
    #[error("{0} is not an absolute path")]
    NotAbsolute(String),
    #[error("cannot read the certificate file {path}: {problem}")]
    CertUnreadable { path: String, problem: ReadProblem },
    #[error("the certificate file {0} holds no PEM certificate")]
    NoCertificate(String),
    #[error("the certificate in {path} cannot be parsed: {reason}")]
    CertInvalid { path: String, reason: String },
    #[error("cannot read the private key file {path}: {problem}")]
    KeyUnreadable { path: String, problem: ReadProblem },
    #[error("the private key file {0} holds no PEM private key")]
    NoKey(String),
    #[error("the private key in {path} cannot be used: {reason}")]
    KeyInvalid { path: String, reason: String },
    #[error("the private key does not belong to the certificate")]
    KeyMismatch,
    #[error("the certificate is an X.509 version {0} certificate; only version 3 can be used")]
    CertVersion(u32),
    #[error(
        "the certificate's key uses explicit elliptic-curve parameters instead of a named curve"
    )]
    ExplicitCurve,
    #[error("the certificate expired on {0}")]
    Expired(String),
    #[error("the certificate is valid only from {0}")]
    NotYetValid(String),
}

impl CertError {
    /// A stable code for the API.
    pub fn code(&self) -> &'static str {
        match self {
            Self::NotAbsolute(_) => "tls.path_not_absolute",
            Self::CertUnreadable { .. } => "tls.certificate_unreadable",
            Self::NoCertificate(_) => "tls.certificate_missing",
            Self::CertInvalid { .. } => "tls.certificate_unparsable",
            Self::KeyUnreadable { .. } => "tls.key_unreadable",
            Self::NoKey(_) => "tls.key_missing",
            Self::KeyInvalid { .. } => "tls.key_invalid",
            Self::KeyMismatch => "tls.key_mismatch",
            Self::CertVersion(_) => "tls.certificate_version",
            Self::ExplicitCurve => "tls.certificate_explicit_curve",
            Self::Expired(_) => "tls.certificate_expired",
            Self::NotYetValid(_) => "tls.certificate_not_yet_valid",
        }
    }

    /// The input the problem is about: `certificatePath` or
    /// `privateKeyPath`.
    pub fn field(&self) -> &'static str {
        match self {
            Self::KeyUnreadable { .. }
            | Self::NoKey(_)
            | Self::KeyInvalid { .. }
            | Self::KeyMismatch => "privateKeyPath",
            _ => "certificatePath",
        }
    }

    /// What to tell people.
    pub fn message(&self) -> Message {
        let read = |path: &str, p: &ReadProblem| {
            let key = match p {
                ReadProblem::Missing => m::FILE_MISSING,
                ReadProblem::NotPermitted => m::FILE_NOT_PERMITTED,
                ReadProblem::NotAFile => m::NOT_A_FILE,
                ReadProblem::TooLarge => m::FILE_TOO_LARGE,
                ReadProblem::Other(_) => m::FILE_UNREADABLE,
            };
            Message::new(key).arg("path", path)
        };
        match self {
            Self::NotAbsolute(_) => Message::new(m::PATH_NOT_ABSOLUTE),
            Self::CertUnreadable { path, problem } | Self::KeyUnreadable { path, problem } => {
                read(path, problem)
            }
            Self::NoCertificate(path) => {
                Message::new(m::CERTIFICATE_MISSING).arg("path", path.as_str())
            }
            Self::CertInvalid { path, .. } => {
                Message::new(m::CERTIFICATE_UNPARSABLE).arg("path", path.as_str())
            }
            Self::NoKey(path) => Message::new(m::KEY_MISSING).arg("path", path.as_str()),
            Self::KeyInvalid { path, .. } => {
                Message::new(m::KEY_UNUSABLE).arg("path", path.as_str())
            }
            Self::KeyMismatch => Message::new(m::KEY_MISMATCH),
            Self::CertVersion(v) => Message::new(m::CERTIFICATE_VERSION).arg("version", *v),
            Self::ExplicitCurve => Message::new(m::CERTIFICATE_EXPLICIT_CURVE),
            Self::Expired(date) => Message::new(m::CERTIFICATE_EXPIRED).arg("date", date.as_str()),
            Self::NotYetValid(date) => {
                Message::new(m::CERTIFICATE_NOT_YET_VALID).arg("date", date.as_str())
            }
        }
    }
}

/// A certificate and key ready for use.
#[derive(Debug, Clone)]
pub struct LoadedCert {
    pub key: Arc<CertifiedKey>,
    pub info: CertificateInfo,
}

fn read(path: &str, unreadable: impl Fn(ReadProblem) -> CertError) -> Result<Vec<u8>, CertError> {
    if !Path::new(path).is_absolute() {
        return Err(CertError::NotAbsolute(path.to_owned()));
    }
    let meta = std::fs::metadata(path).map_err(|e| unreadable(io_problem(&e)))?;
    if !meta.is_file() {
        return Err(unreadable(ReadProblem::NotAFile));
    }
    // Certificates and keys are small; refuse to read anything large.
    if meta.len() > 1024 * 1024 {
        return Err(unreadable(ReadProblem::TooLarge));
    }
    std::fs::read(path).map_err(|e| unreadable(io_problem(&e)))
}

fn io_problem(e: &std::io::Error) -> ReadProblem {
    match e.kind() {
        std::io::ErrorKind::NotFound => ReadProblem::Missing,
        std::io::ErrorKind::PermissionDenied => ReadProblem::NotPermitted,
        _ => ReadProblem::Other(e.to_string()),
    }
}

/// Loads a PEM certificate chain and private key, checks that they belong
/// together and are valid at `now_ms`, and describes the certificate.
pub fn load(cert_path: &str, key_path: &str, now_ms: i64) -> Result<LoadedCert, CertError> {
    let cert_pem = read(cert_path, |problem| CertError::CertUnreadable {
        path: cert_path.to_owned(),
        problem,
    })?;
    let key_pem = zeroize::Zeroizing::new(read(key_path, |problem| CertError::KeyUnreadable {
        path: key_path.to_owned(),
        problem,
    })?);
    let chain: Vec<CertificateDer<'static>> = CertificateDer::pem_slice_iter(&cert_pem)
        .collect::<Result<_, _>>()
        .map_err(|e| CertError::CertInvalid {
            path: cert_path.to_owned(),
            reason: format!("{e:?}"),
        })?;
    if chain.is_empty() {
        return Err(CertError::NoCertificate(cert_path.to_owned()));
    }
    let key = PrivateKeyDer::from_pem_slice(&key_pem).map_err(|e| match e {
        rustls_pki_types::pem::Error::NoItemsFound => CertError::NoKey(key_path.to_owned()),
        // Never echo what the file holds.
        _ => CertError::KeyInvalid {
            path: key_path.to_owned(),
            reason: "not a PEM private key".into(),
        },
    })?;
    let mut info = describe(&chain, cert_path, now_ms)?;
    let signing =
        provider()
            .key_provider
            .load_private_key(key)
            .map_err(|e| CertError::KeyInvalid {
                path: key_path.to_owned(),
                reason: e.to_string(),
            })?;
    let certified = CertifiedKey::new(chain, signing);
    match certified.keys_match() {
        Ok(()) => {}
        Err(rustls::Error::InconsistentKeys(rustls::InconsistentKeys::KeyMismatch)) => {
            return Err(CertError::KeyMismatch);
        }
        // The certificate itself was refused (it passed the checks above,
        // so this is rare): about the certificate, not the key.
        Err(e @ rustls::Error::InvalidCertificate(_)) => {
            return Err(CertError::CertInvalid {
                path: cert_path.to_owned(),
                reason: e.to_string(),
            });
        }
        Err(e) => {
            return Err(CertError::KeyInvalid {
                path: key_path.to_owned(),
                reason: e.to_string(),
            });
        }
    }
    info.key_matches = true;
    if info.not_after_ms <= now_ms {
        return Err(CertError::Expired(info.not_after.clone()));
    }
    Ok(LoadedCert {
        key: Arc::new(certified),
        info,
    })
}

fn describe(
    chain: &[CertificateDer<'_>],
    path: &str,
    now_ms: i64,
) -> Result<CertificateInfo, CertError> {
    use x509_parser::extensions::GeneralName;
    let leaf = &chain[0];
    let (_, cert) =
        x509_parser::parse_x509_certificate(leaf).map_err(|e| CertError::CertInvalid {
            path: path.to_owned(),
            reason: e.to_string(),
        })?;
    // rustls (and browsers) take only version 3 certificates; LibreSSL's
    // `req -x509` without extensions makes version 1.
    if cert.version() != x509_parser::x509::X509Version::V3 {
        return Err(CertError::CertVersion(cert.version().0 + 1));
    }
    // An elliptic-curve key must name its curve (RFC 5480); explicit
    // parameters, as older OpenSSL and LibreSSL write by default, are
    // refused by browsers.
    let spki = cert.public_key();
    if spki.algorithm.algorithm == x509_parser::oid_registry::OID_KEY_TYPE_EC_PUBLIC_KEY
        && spki
            .algorithm
            .parameters
            .as_ref()
            .is_some_and(|p| p.tag() != x509_parser::asn1_rs::Tag::Oid)
    {
        return Err(CertError::ExplicitCurve);
    }
    let mut names = Vec::new();
    if let Ok(Some(san)) = cert.subject_alternative_name() {
        for n in &san.value.general_names {
            match n {
                GeneralName::DNSName(d) => names.push((*d).to_owned()),
                GeneralName::IPAddress(b) => match b.len() {
                    4 => names.push(std::net::Ipv4Addr::new(b[0], b[1], b[2], b[3]).to_string()),
                    16 => {
                        let mut a = [0u8; 16];
                        a.copy_from_slice(b);
                        names.push(std::net::Ipv6Addr::from(a).to_string());
                    }
                    _ => {}
                },
                _ => {}
            }
        }
    }
    if names.is_empty() {
        names.extend(
            cert.subject()
                .iter_common_name()
                .filter_map(|cn| cn.as_str().ok())
                .map(str::to_owned),
        );
    }
    let not_before_ms = cert.validity().not_before.timestamp().saturating_mul(1000);
    let not_after_ms = cert.validity().not_after.timestamp().saturating_mul(1000);
    if not_before_ms > now_ms {
        return Err(CertError::NotYetValid(rfc3339(not_before_ms)));
    }
    Ok(CertificateInfo {
        names,
        subject: cert.subject().to_string(),
        issuer: cert.issuer().to_string(),
        self_signed: cert.subject() == cert.issuer(),
        not_before: rfc3339(not_before_ms),
        not_after: rfc3339(not_after_ms),
        days_left: (not_after_ms - now_ms).div_euclid(86_400_000),
        fingerprint_sha256: hex(&sha256(leaf)),
        chain_length: chain.len(),
        key_matches: false,
        not_after_ms,
    })
}

/// A file's size and change time, to notice that it was replaced.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileStamp {
    len: u64,
    modified: Option<std::time::SystemTime>,
}

pub fn stamp(path: &Path) -> Option<FileStamp> {
    let m = std::fs::metadata(path).ok()?;
    Some(FileStamp {
        len: m.len(),
        modified: m.modified().ok(),
    })
}

/// The certificate in use; swapped when the files change or the settings
/// do, without touching the listener.
#[derive(Debug, Default)]
pub struct CertResolver {
    current: RwLock<Option<Arc<CertifiedKey>>>,
}

impl CertResolver {
    pub fn set(&self, key: Option<Arc<CertifiedKey>>) {
        *self
            .current
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = key;
    }
}

impl ResolvesServerCert for CertResolver {
    fn resolve(&self, _hello: ClientHello<'_>) -> Option<Arc<CertifiedKey>> {
        self.current
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }
}

/// The TLS configuration of the HTTPS listener: modern protocol versions,
/// HTTP/2 and HTTP/1.1, the certificate from `resolver`.
pub fn server_config(resolver: Arc<CertResolver>) -> Result<rustls::ServerConfig, rustls::Error> {
    let mut config = rustls::ServerConfig::builder_with_provider(provider())
        .with_safe_default_protocol_versions()?
        .with_no_client_auth()
        .with_cert_resolver(resolver);
    config.alpn_protocols = vec![b"h2".to_vec(), b"http/1.1".to_vec()];
    Ok(config)
}

/// Paths of a certificate pair, for watching.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CertPaths {
    pub cert: PathBuf,
    pub key: PathBuf,
}
