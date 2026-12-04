//! Encryption of the secrets the service keeps: second-factor secrets,
//! iCloud sessions and trust tokens, Apple ID passwords, webhook keys.
//!
//! # The master key
//!
//! One or more 32-byte keys, from (in this order) the file named by
//! `ICV_SECRET_KEY_FILE` (for example a Docker secret under
//! `/run/secrets/`), the value of `ICV_SECRET_KEY`, or `<data>/secret.key`,
//! which is created with mode 0600 when missing (and only while the catalog
//! holds nothing sealed, so a lost key is never silently replaced).
//!
//! The key file holds one key per line, base64 or hex; empty lines and
//! lines starting with `#` are ignored. The first key seals; all of them
//! open. Rotating means putting a new key on the first line and keeping the
//! old one below it until everything is sealed again. A key's id is derived
//! from the key itself and stored next to each ciphertext.
//!
//! A key kept on the same disk as the database protects against a copied
//! database or backup, not against someone who can read the whole data
//! folder.
//!
//! # Sealed values
//!
//! XChaCha20-Poly1305 with a random 24-byte nonce: `0x01 ‖ nonce ‖
//! ciphertext ‖ tag`. The associated data names what the value is for (for
//! example `totp/user/7`), so a ciphertext moved to another row does not
//! open.

use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use base64::Engine as _;
use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{Key, XChaCha20Poly1305, XNonce};
use icv_catalog::{AccountId, Catalog};
use icv_engine::{EngineError, FileSessionStore, SessionStore};
use icv_icloud::SessionState;
use zeroize::{Zeroize, Zeroizing};

use crate::util::{hex, random_bytes, sha256_labelled};

const VERSION: u8 = 1;
const NONCE_LEN: usize = 24;

/// Errors about keys and sealed values. They never contain key material or
/// plaintext.
#[derive(Debug, thiserror::Error)]
pub enum SecretError {
    #[error("cannot read the master key file {path}: {reason}")]
    Unreadable { path: PathBuf, reason: String },
    #[error("the master key in {origin} is not valid: {reason}")]
    Invalid { origin: String, reason: String },
    #[error(
        "the master key file {0} is missing, but the catalog holds sealed secrets; restore the key \
         file or point ICV_SECRET_KEY_FILE at it"
    )]
    Missing(PathBuf),
    #[error("cannot write the master key file {path}: {reason}")]
    Unwritable { path: PathBuf, reason: String },
    #[error("no master key with id {0}")]
    UnknownKey(String),
    #[error("a sealed value could not be opened (wrong key or damaged)")]
    Damaged,
}

/// Where the master key comes from.
#[derive(Clone)]
pub enum KeySource {
    /// A file that must exist (`ICV_SECRET_KEY_FILE`).
    File(PathBuf),
    /// The key text itself (`ICV_SECRET_KEY`).
    Inline(Zeroizing<String>),
    /// `<data>/secret.key`, created when missing.
    DataDir(PathBuf),
}

impl fmt::Debug for KeySource {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::File(p) => f.debug_tuple("File").field(p).finish(),
            Self::Inline(_) => f.write_str("Inline(<redacted>)"),
            Self::DataDir(p) => f.debug_tuple("DataDir").field(p).finish(),
        }
    }
}

impl KeySource {
    /// From `ICV_SECRET_KEY_FILE`, `ICV_SECRET_KEY`, else the data folder.
    pub fn from_env(data_dir: &Path) -> Self {
        if let Ok(p) = std::env::var("ICV_SECRET_KEY_FILE")
            && !p.trim().is_empty()
        {
            return Self::File(PathBuf::from(p.trim()));
        }
        if let Ok(k) = std::env::var("ICV_SECRET_KEY")
            && !k.trim().is_empty()
        {
            return Self::Inline(Zeroizing::new(k));
        }
        Self::DataDir(data_dir.join("secret.key"))
    }
}

struct MasterKey {
    id: String,
    key: Zeroizing<[u8; 32]>,
}

/// The master keys. The first seals; all open.
pub struct KeyRing {
    keys: Vec<MasterKey>,
}

impl fmt::Debug for KeyRing {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let ids: Vec<&str> = self.keys.iter().map(|k| k.id.as_str()).collect();
        f.debug_struct("KeyRing").field("ids", &ids).finish()
    }
}

/// A sealed value and the id of the key that sealed it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sealed {
    pub blob: Vec<u8>,
    pub key_id: String,
}

fn key_id(key: &[u8; 32]) -> String {
    format!(
        "k{}",
        &hex(&sha256_labelled("icloud-vault master key id", key))[..12]
    )
}

fn parse_key(line: &str, origin: &str) -> Result<Zeroizing<[u8; 32]>, SecretError> {
    let line = line.trim();
    let bytes = if line.len() == 64 && line.chars().all(|c| c.is_ascii_hexdigit()) {
        let mut out = Zeroizing::new(Vec::with_capacity(32));
        for i in (0..64).step_by(2) {
            out.push(u8::from_str_radix(&line[i..i + 2], 16).map_err(|_| {
                SecretError::Invalid {
                    origin: origin.to_owned(),
                    reason: "not hexadecimal".into(),
                }
            })?);
        }
        out
    } else {
        Zeroizing::new(
            base64::engine::general_purpose::STANDARD
                .decode(line)
                .or_else(|_| base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(line))
                .map_err(|_| SecretError::Invalid {
                    origin: origin.to_owned(),
                    reason: "a key is 32 bytes in base64 or 64 hexadecimal digits".into(),
                })?,
        )
    };
    let mut key = Zeroizing::new([0u8; 32]);
    if bytes.len() != 32 {
        return Err(SecretError::Invalid {
            origin: origin.to_owned(),
            reason: format!("a key is 32 bytes, not {}", bytes.len()),
        });
    }
    key.copy_from_slice(&bytes);
    Ok(key)
}

impl KeyRing {
    /// Parses key text: one key per line, the first one seals.
    pub fn parse(text: &str, origin: &str) -> Result<Self, SecretError> {
        let mut keys = Vec::new();
        for line in text.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let key = parse_key(line, origin)?;
            let id = key_id(&key);
            if !keys.iter().any(|k: &MasterKey| k.id == id) {
                keys.push(MasterKey { id, key });
            }
        }
        if keys.is_empty() {
            return Err(SecretError::Invalid {
                origin: origin.to_owned(),
                reason: "no key in it".into(),
            });
        }
        Ok(Self { keys })
    }

    /// A ring with one new random key (not saved anywhere).
    pub fn generate() -> Self {
        let mut raw = random_bytes::<32>();
        let key = Zeroizing::new(raw);
        raw.zeroize();
        Self {
            keys: vec![MasterKey {
                id: key_id(&key),
                key,
            }],
        }
    }

    /// Loads the keys. `catalog_has_secrets` says whether anything sealed
    /// exists already: then a missing `<data>/secret.key` is an error
    /// instead of a reason to make a new key.
    pub fn load(source: &KeySource, catalog_has_secrets: bool) -> Result<Self, SecretError> {
        match source {
            KeySource::File(path) => Self::read_file(path),
            KeySource::Inline(text) => Self::parse(text, "ICV_SECRET_KEY"),
            KeySource::DataDir(path) => match std::fs::metadata(path) {
                Ok(_) => Self::read_file(path),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                    if catalog_has_secrets {
                        return Err(SecretError::Missing(path.clone()));
                    }
                    let ring = Self::generate();
                    ring.write_file(path)?;
                    tracing::info!(path = %path.display(), "created a new master key");
                    Ok(ring)
                }
                Err(e) => Err(SecretError::Unreadable {
                    path: path.clone(),
                    reason: e.to_string(),
                }),
            },
        }
    }

    fn read_file(path: &Path) -> Result<Self, SecretError> {
        let text =
            Zeroizing::new(
                std::fs::read_to_string(path).map_err(|e| SecretError::Unreadable {
                    path: path.to_path_buf(),
                    reason: e.to_string(),
                })?,
            );
        #[cfg(unix)]
        if let Ok(meta) = std::fs::metadata(path) {
            use std::os::unix::fs::PermissionsExt;
            if meta.permissions().mode() & 0o077 != 0 {
                tracing::warn!(
                    path = %path.display(),
                    "the master key file can be read by others; make it 0600"
                );
            }
        }
        Self::parse(&text, &path.display().to_string())
    }

    /// Writes the keys to `path` with mode 0600 (atomically).
    pub fn write_file(&self, path: &Path) -> Result<(), SecretError> {
        let mut text = Zeroizing::new(String::from(
            "# The master key of icloud-vault. Keep a copy somewhere safe: without it,\n\
             # the saved second factors and iCloud sessions cannot be read.\n",
        ));
        for k in &self.keys {
            text.push_str(&base64::engine::general_purpose::STANDARD.encode(*k.key));
            text.push('\n');
        }
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| SecretError::Unwritable {
                path: path.to_path_buf(),
                reason: e.to_string(),
            })?;
        }
        icv_engine::session::write_private(path, text.as_bytes()).map_err(|e| {
            SecretError::Unwritable {
                path: path.to_path_buf(),
                reason: e.to_string(),
            }
        })
    }

    /// The id of the key that seals.
    pub fn current_id(&self) -> &str {
        &self.keys[0].id
    }

    /// Seals `plaintext` for `context`.
    pub fn seal(&self, context: &str, plaintext: &[u8]) -> Sealed {
        let k = &self.keys[0];
        let cipher = XChaCha20Poly1305::new(Key::from_slice(&k.key[..]));
        let nonce = random_bytes::<NONCE_LEN>();
        let ct = cipher
            .encrypt(
                XNonce::from_slice(&nonce),
                Payload {
                    msg: plaintext,
                    aad: context.as_bytes(),
                },
            )
            .expect("XChaCha20-Poly1305 encryption cannot fail for in-memory data");
        let mut blob = Vec::with_capacity(1 + NONCE_LEN + ct.len());
        blob.push(VERSION);
        blob.extend_from_slice(&nonce);
        blob.extend_from_slice(&ct);
        Sealed {
            blob,
            key_id: k.id.clone(),
        }
    }

    /// Opens a value sealed for `context` by the key `key_id`.
    pub fn open(
        &self,
        context: &str,
        blob: &[u8],
        key_id: &str,
    ) -> Result<Zeroizing<Vec<u8>>, SecretError> {
        let k = self
            .keys
            .iter()
            .find(|k| k.id == key_id)
            .ok_or_else(|| SecretError::UnknownKey(key_id.to_owned()))?;
        if blob.len() < 1 + NONCE_LEN + 16 || blob[0] != VERSION {
            return Err(SecretError::Damaged);
        }
        let cipher = XChaCha20Poly1305::new(Key::from_slice(&k.key[..]));
        cipher
            .decrypt(
                XNonce::from_slice(&blob[1..=NONCE_LEN]),
                Payload {
                    msg: &blob[1 + NONCE_LEN..],
                    aad: context.as_bytes(),
                },
            )
            .map(Zeroizing::new)
            .map_err(|_| SecretError::Damaged)
    }
}

/// The context of a user's TOTP secret.
pub fn totp_context(user: icv_catalog::UserId) -> String {
    format!("totp/user/{user}")
}

/// The context of an account's secret of `kind`.
pub fn account_context(account: AccountId, kind: &str) -> String {
    format!("account/{account}/{kind}")
}

/// The `account_secrets` kind of the iCloud session and trust token.
pub const ICLOUD_SESSION: &str = "icloud_session";

/// The engine's [`SessionStore`] over the catalog: each account's iCloud
/// session sealed in `account_secrets`.
///
/// Sessions linked to a file kept elsewhere (`<id>.link` in the old
/// session folder, made by `icloud-vault account session --link`) stay
/// there and are read and written in place. A plain copy left in that
/// folder by an earlier version is moved into the catalog the first time
/// it is needed (or by [`CatalogSessionStore::migrate_files`]) and the
/// file is then deleted.
pub struct CatalogSessionStore {
    catalog: Catalog,
    keys: Arc<KeyRing>,
    files: Option<FileSessionStore>,
}

impl CatalogSessionStore {
    /// `legacy_dir` is the folder of the file-based store, if it exists.
    pub fn new(catalog: Catalog, keys: Arc<KeyRing>, legacy_dir: Option<&Path>) -> Self {
        let files = legacy_dir
            .filter(|d| d.is_dir())
            .and_then(|d| FileSessionStore::new(d).ok());
        Self {
            catalog,
            keys,
            files,
        }
    }

    fn linked(&self, account: AccountId) -> Option<&FileSessionStore> {
        self.files.as_ref().filter(|f| f.is_linked(account))
    }

    fn legacy_copy(&self, account: AccountId) -> Option<PathBuf> {
        let f = self.files.as_ref()?;
        if f.is_linked(account) {
            return None;
        }
        f.path(account).ok().filter(|p| p.exists())
    }

    /// Moves every plain session copy of the file store into the catalog.
    /// Returns the accounts moved.
    pub fn migrate_files(&self) -> icv_engine::Result<Vec<AccountId>> {
        let accounts = self.catalog.reader()?.accounts()?;
        let mut moved = Vec::new();
        for a in accounts {
            if self.legacy_copy(a.id).is_some() && self.migrate(a.id)?.is_some() {
                moved.push(a.id);
            }
        }
        Ok(moved)
    }

    fn migrate(&self, account: AccountId) -> icv_engine::Result<Option<SessionState>> {
        let (Some(files), Some(_)) = (self.files.as_ref(), self.legacy_copy(account)) else {
            return Ok(None);
        };
        let Some(state) = files.load(account)? else {
            return Ok(None);
        };
        self.save_sealed(account, &state)?;
        // The sealed copy must read back before the plain one goes.
        if self.load_sealed(account)?.is_none() {
            return Err(EngineError::Config(
                "the moved session does not read back".into(),
            ));
        }
        files.remove(account)?;
        tracing::info!(
            account = account.get(),
            "moved the iCloud session into the encrypted catalog"
        );
        Ok(Some(state))
    }

    /// Puts a session into the catalog, replacing a linked file or copy.
    pub fn import(&self, account: AccountId, state: &SessionState) -> icv_engine::Result<()> {
        self.save_sealed(account, state)?;
        if let Some(f) = &self.files {
            f.remove(account)?;
        }
        Ok(())
    }

    /// Forgets an account's session everywhere (a linked file itself is
    /// left alone).
    pub fn forget(&self, account: AccountId) -> icv_engine::Result<()> {
        self.catalog
            .writer()?
            .delete_account_secret(account, ICLOUD_SESSION)?;
        if let Some(f) = &self.files {
            f.remove(account)?;
        }
        Ok(())
    }

    fn load_sealed(&self, account: AccountId) -> icv_engine::Result<Option<SessionState>> {
        let Some(sealed) = self
            .catalog
            .reader()?
            .account_secret(account, ICLOUD_SESSION)?
        else {
            return Ok(None);
        };
        let plain = self
            .keys
            .open(
                &account_context(account, ICLOUD_SESSION),
                &sealed.ciphertext,
                &sealed.key_id,
            )
            .map_err(|e| EngineError::Config(format!("the saved iCloud session: {e}")))?;
        serde_json::from_slice(&plain)
            .map(Some)
            .map_err(|_| EngineError::Config("the saved iCloud session is not readable".into()))
    }

    fn save_sealed(&self, account: AccountId, state: &SessionState) -> icv_engine::Result<()> {
        let plain = Zeroizing::new(
            serde_json::to_vec(state)
                .map_err(|_| EngineError::Invalid("cannot encode the session".into()))?,
        );
        let sealed = self
            .keys
            .seal(&account_context(account, ICLOUD_SESSION), &plain);
        self.catalog.writer()?.put_account_secret(
            account,
            ICLOUD_SESSION,
            &sealed.blob,
            &sealed.key_id,
            crate::util::now_ms(),
        )?;
        Ok(())
    }
}

impl SessionStore for CatalogSessionStore {
    fn load(&self, account: AccountId) -> icv_engine::Result<Option<SessionState>> {
        if let Some(f) = self.linked(account) {
            return f.load(account);
        }
        match self.load_sealed(account)? {
            Some(s) => Ok(Some(s)),
            None => self.migrate(account),
        }
    }

    fn save(&self, account: AccountId, state: &SessionState) -> icv_engine::Result<()> {
        if let Some(f) = self.linked(account) {
            return f.save(account, state);
        }
        self.save_sealed(account, state)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seals_open_only_with_their_context_and_key() {
        let ring = KeyRing::generate();
        let s = ring.seal("totp/user/1", b"secret value");
        assert_eq!(s.key_id, ring.current_id());
        assert!(!s.blob.windows(12).any(|w| w == b"secret value"));
        assert_eq!(
            &ring.open("totp/user/1", &s.blob, &s.key_id).unwrap()[..],
            b"secret value"
        );
        assert!(matches!(
            ring.open("totp/user/2", &s.blob, &s.key_id),
            Err(SecretError::Damaged)
        ));
        let mut bad = s.blob.clone();
        let last = bad.len() - 1;
        bad[last] ^= 1;
        assert!(ring.open("totp/user/1", &bad, &s.key_id).is_err());
        assert!(matches!(
            ring.open("totp/user/1", &s.blob, "k000"),
            Err(SecretError::UnknownKey(_))
        ));
        // Two seals of the same value differ (random nonces).
        assert_ne!(ring.seal("x", b"v").blob, ring.seal("x", b"v").blob);
    }

    #[test]
    fn rotation_keeps_old_keys_for_opening() {
        let old = KeyRing::generate();
        let sealed = old.seal("c", b"v");
        let new = KeyRing::generate();
        let text = format!(
            "# comment\n{}\n\n{}\n",
            base64::engine::general_purpose::STANDARD.encode(*new.keys[0].key),
            hex(&old.keys[0].key[..])
        );
        let ring = KeyRing::parse(&text, "test").unwrap();
        assert_eq!(ring.current_id(), new.current_id());
        assert_eq!(
            &ring.open("c", &sealed.blob, &sealed.key_id).unwrap()[..],
            b"v"
        );
        assert!(KeyRing::parse("# nothing\n", "t").is_err());
        assert!(KeyRing::parse("c2hvcnQ=", "t").is_err());
    }

    #[test]
    fn the_data_folder_key_is_made_once_and_never_replaced() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("secret.key");
        let src = KeySource::DataDir(path.clone());
        assert!(matches!(
            KeyRing::load(&src, true),
            Err(SecretError::Missing(_))
        ));
        let made = KeyRing::load(&src, false).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&path).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600);
        }
        let again = KeyRing::load(&src, true).unwrap();
        assert_eq!(made.current_id(), again.current_id());
        let debug = format!("{again:?} {src:?}");
        let text = std::fs::read_to_string(&path).unwrap();
        let key_line = text.lines().find(|l| !l.starts_with('#')).unwrap();
        assert!(!debug.contains(key_line));
        assert!(!format!("{:?}", KeySource::Inline(Zeroizing::new("abc".into()))).contains("abc"));
    }

    fn catalog_with_accounts(dir: &Path) -> (Catalog, AccountId, AccountId) {
        use icv_catalog::{Actor, NewAccount, NewUser, Realm, Role};
        let cat = Catalog::open(dir.join("c.db")).unwrap();
        let owner = cat
            .writer()
            .unwrap()
            .create_user(
                &Actor::system(),
                &NewUser {
                    username: "owner",
                    display_name: "owner",
                    password_hash: None,
                    role: Role::SuperAdmin,
                    locale: None,
                    must_change_password: false,
                },
                0,
            )
            .unwrap();
        let mut ids = Vec::new();
        for name in ["a", "b"] {
            ids.push(
                cat.writer()
                    .unwrap()
                    .create_account(
                        &Actor::system(),
                        owner,
                        &NewAccount {
                            display_name: name,
                            apple_id: &format!("{name}@example.invalid"),
                            realm: Realm::Global,
                            folder: icv_catalog::AccountFolder::Photos(&format!("/icloud/{name}")),
                            layout_template: "{yyyy}/{filename}",
                            schedule: serde_json::json!({}),
                            filters: serde_json::json!({}),
                            options: serde_json::json!({}),
                            save_password: true,
                        },
                        0,
                    )
                    .unwrap(),
            );
        }
        (cat, ids[0], ids[1])
    }

    fn state(marker: &str) -> SessionState {
        let mut s = SessionState::new();
        s.client_id = Some(marker.to_owned());
        s.trust_token = Some(format!("trust-{marker}"));
        s
    }

    #[test]
    fn the_session_store_seals_migrates_and_keeps_links() {
        let dir = tempfile::tempdir().unwrap();
        let (cat, a, b) = catalog_with_accounts(dir.path());
        let legacy = dir.path().join("sessions");
        let files = FileSessionStore::new(&legacy).unwrap();
        let keys = Arc::new(KeyRing::generate());
        let store = CatalogSessionStore::new(cat.clone(), keys.clone(), Some(&legacy));

        // A plain copy from an earlier version moves into the catalog.
        let plain = legacy.join(format!("{a}.json"));
        std::fs::write(&plain, serde_json::to_vec(&state("from-file")).unwrap()).unwrap();
        let loaded = store.load(a).unwrap().unwrap();
        assert_eq!(loaded.client_id.as_deref(), Some("from-file"));
        assert!(!plain.exists(), "the plain copy is deleted once sealed");
        let sealed = cat
            .reader()
            .unwrap()
            .account_secret(a, ICLOUD_SESSION)
            .unwrap()
            .unwrap();
        assert!(!sealed.ciphertext.windows(10).any(|w| w == b"trust-from"));
        assert_eq!(sealed.key_id, keys.current_id());

        // Saving and loading round-trips through the seal.
        store.save(a, &state("renewed")).unwrap();
        assert_eq!(
            store.load(a).unwrap().unwrap().client_id.as_deref(),
            Some("renewed")
        );

        // A linked file stays where it is and is written in place.
        let elsewhere = dir.path().join("kept-elsewhere.json");
        std::fs::write(&elsewhere, serde_json::to_vec(&state("linked")).unwrap()).unwrap();
        files.link(b, &elsewhere).unwrap();
        assert_eq!(
            store.load(b).unwrap().unwrap().client_id.as_deref(),
            Some("linked")
        );
        store.save(b, &state("linked-2")).unwrap();
        let back: SessionState =
            serde_json::from_str(&std::fs::read_to_string(&elsewhere).unwrap()).unwrap();
        assert_eq!(back.client_id.as_deref(), Some("linked-2"));
        assert!(
            cat.reader()
                .unwrap()
                .account_secret(b, ICLOUD_SESSION)
                .unwrap()
                .is_none()
        );

        // Importing replaces the link with a sealed copy; forgetting drops it.
        store.import(b, &state("imported")).unwrap();
        assert!(!files.is_linked(b));
        assert!(elsewhere.exists(), "a linked file itself is never deleted");
        assert_eq!(
            store.load(b).unwrap().unwrap().client_id.as_deref(),
            Some("imported")
        );
        store.forget(b).unwrap();
        assert!(store.load(b).unwrap().is_none());

        // A ciphertext moved to another account does not open, and the
        // error says nothing of the content.
        let sealed = cat
            .reader()
            .unwrap()
            .account_secret(a, ICLOUD_SESSION)
            .unwrap()
            .unwrap();
        cat.writer()
            .unwrap()
            .put_account_secret(b, ICLOUD_SESSION, &sealed.ciphertext, &sealed.key_id, 0)
            .unwrap();
        let err = store.load(b).unwrap_err().to_string();
        assert!(err.contains("could not be opened"), "{err}");
        assert!(!err.contains("renewed") && !err.contains("trust"));

        // Another master key cannot open anything.
        let other = CatalogSessionStore::new(cat.clone(), Arc::new(KeyRing::generate()), None);
        assert!(other.load(a).is_err());

        // migrate_files moves every plain copy at once.
        let plain_b = legacy.join(format!("{b}.json"));
        cat.writer()
            .unwrap()
            .delete_account_secret(b, ICLOUD_SESSION)
            .unwrap();
        std::fs::write(&plain_b, serde_json::to_vec(&state("batch")).unwrap()).unwrap();
        assert_eq!(store.migrate_files().unwrap(), vec![b]);
        assert!(!plain_b.exists());
    }
}
