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

use crate::util::{hex, rfc3339, sha256};

/// The crypto provider used for TLS.
pub fn provider() -> Arc<CryptoProvider> {
    Arc::new(rustls::crypto::aws_lc_rs::default_provider())
}

/// What a certificate says, for the settings page.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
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

/// Why a certificate or key cannot be used. Each has a stable code.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum CertError {
    #[error("{0} is not an absolute path")]
    NotAbsolute(String),
    #[error("cannot read the certificate file {path}: {reason}")]
    CertUnreadable { path: String, reason: String },
    #[error("the certificate file {0} holds no PEM certificate")]
    NoCertificate(String),
    #[error("the certificate in {path} cannot be parsed: {reason}")]
    CertInvalid { path: String, reason: String },
    #[error("cannot read the private key file {path}: {reason}")]
    KeyUnreadable { path: String, reason: String },
    #[error("the private key file {0} holds no PEM private key")]
    NoKey(String),
    #[error("the private key in {path} cannot be used: {reason}")]
    KeyInvalid { path: String, reason: String },
    #[error("the private key does not belong to the certificate")]
    KeyMismatch,
    #[error("the certificate expired on {0}")]
    Expired(String),
    #[error("the certificate is valid only from {0}")]
    NotYetValid(String),
}

impl CertError {
    /// A stable code for the API.
    pub fn code(&self) -> &'static str {
        match self {
            Self::NotAbsolute(_) => "path_not_absolute",
            Self::CertUnreadable { .. } => "certificate_unreadable",
            Self::NoCertificate(_) => "certificate_missing",
            Self::CertInvalid { .. } => "certificate_invalid",
            Self::KeyUnreadable { .. } => "key_unreadable",
            Self::NoKey(_) => "key_missing",
            Self::KeyInvalid { .. } => "key_invalid",
            Self::KeyMismatch => "key_mismatch",
            Self::Expired(_) => "certificate_expired",
            Self::NotYetValid(_) => "certificate_not_yet_valid",
        }
    }
}

/// A certificate and key ready for use.
#[derive(Debug, Clone)]
pub struct LoadedCert {
    pub key: Arc<CertifiedKey>,
    pub info: CertificateInfo,
}

fn read(path: &str, unreadable: impl Fn(String) -> CertError) -> Result<Vec<u8>, CertError> {
    if !Path::new(path).is_absolute() {
        return Err(CertError::NotAbsolute(path.to_owned()));
    }
    let meta = std::fs::metadata(path).map_err(|e| unreadable(io_reason(&e)))?;
    if !meta.is_file() {
        return Err(unreadable("not a file".into()));
    }
    // Certificates and keys are small; refuse to read anything large.
    if meta.len() > 1024 * 1024 {
        return Err(unreadable("larger than 1 MiB".into()));
    }
    std::fs::read(path).map_err(|e| unreadable(io_reason(&e)))
}

fn io_reason(e: &std::io::Error) -> String {
    match e.kind() {
        std::io::ErrorKind::NotFound => "no such file".into(),
        std::io::ErrorKind::PermissionDenied => {
            "permission denied (check that the service's user may read it)".into()
        }
        _ => e.to_string(),
    }
}

/// Loads a PEM certificate chain and private key, checks that they belong
/// together and are valid at `now_ms`, and describes the certificate.
pub fn load(cert_path: &str, key_path: &str, now_ms: i64) -> Result<LoadedCert, CertError> {
    let cert_pem = read(cert_path, |reason| CertError::CertUnreadable {
        path: cert_path.to_owned(),
        reason,
    })?;
    let key_pem = zeroize::Zeroizing::new(read(key_path, |reason| CertError::KeyUnreadable {
        path: key_path.to_owned(),
        reason,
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
