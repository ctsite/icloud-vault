//! Where an account's iCloud session (cookies, trust token) is kept.
//!
//! The engine loads the session before a sync and saves it back after
//! every run, whatever happened: Apple renews cookies on many responses.
//! [`SessionStore`] is the interface; the server will keep sessions
//! encrypted in the catalog. [`FileSessionStore`] keeps them as files with
//! mode 0600, for the command line and development: either a copy in its
//! own folder, or a link to a session file kept elsewhere, which is then
//! read and written in place.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use icv_catalog::AccountId;
use icv_icloud::SessionState;

use crate::error::{EngineError, Result};

/// Loads and saves the sessions of accounts. Implementations must write
/// atomically: a crash leaves the old session or the new one.
pub trait SessionStore: Send + Sync {
    fn load(&self, account: AccountId) -> Result<Option<SessionState>>;
    fn save(&self, account: AccountId, state: &SessionState) -> Result<()>;
}

/// Sessions as files in a private folder: `<dir>/<account>.json`, or the
/// file named in `<dir>/<account>.link`.
#[derive(Debug, Clone)]
pub struct FileSessionStore {
    dir: PathBuf,
}

impl FileSessionStore {
    /// `dir` is created with mode 0700 if missing.
    pub fn new(dir: impl Into<PathBuf>) -> Result<Self> {
        let dir = dir.into();
        create_private_dir(&dir)?;
        Ok(Self { dir })
    }

    fn copy_path(&self, account: AccountId) -> PathBuf {
        self.dir.join(format!("{account}.json"))
    }

    fn link_path(&self, account: AccountId) -> PathBuf {
        self.dir.join(format!("{account}.link"))
    }

    /// The file that holds the account's session.
    pub fn path(&self, account: AccountId) -> Result<PathBuf> {
        let link = self.link_path(account);
        match fs::read_to_string(&link) {
            Ok(target) => {
                let target = PathBuf::from(target.trim());
                if !target.is_absolute() {
                    return Err(EngineError::Config(format!(
                        "{} does not name an absolute path",
                        link.display()
                    )));
                }
                Ok(target)
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(self.copy_path(account)),
            Err(e) => Err(EngineError::io(&link, e)),
        }
    }

    /// Whether the account's session lives in a file elsewhere.
    pub fn is_linked(&self, account: AccountId) -> bool {
        self.link_path(account).exists()
    }

    /// Copies a session file into the store (and drops any link).
    pub fn import(&self, account: AccountId, from: &Path) -> Result<()> {
        let state = read_session(from)?;
        let _ = fs::remove_file(self.link_path(account));
        write_private_json(&self.copy_path(account), &state)
    }

    /// Uses a session file kept elsewhere, in place. It must be readable;
    /// it is written back after every run.
    pub fn link(&self, account: AccountId, to: &Path) -> Result<()> {
        if !to.is_absolute() {
            return Err(EngineError::Config(
                "the session file must be given as an absolute path".into(),
            ));
        }
        read_session(to)?;
        write_private(
            &self.link_path(account),
            to.display().to_string().as_bytes(),
        )?;
        let _ = fs::remove_file(self.copy_path(account));
        Ok(())
    }

    /// Forgets the account's session (a linked file itself is not touched).
    pub fn remove(&self, account: AccountId) -> Result<()> {
        for p in [self.link_path(account), self.copy_path(account)] {
            match fs::remove_file(&p) {
                Ok(()) => {}
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => return Err(EngineError::io(&p, e)),
            }
        }
        Ok(())
    }
}

impl SessionStore for FileSessionStore {
    fn load(&self, account: AccountId) -> Result<Option<SessionState>> {
        let path = self.path(account)?;
        if !path.exists() {
            return Ok(None);
        }
        read_session(&path).map(Some)
    }

    fn save(&self, account: AccountId, state: &SessionState) -> Result<()> {
        write_private_json(&self.path(account)?, state)
    }
}

fn read_session(path: &Path) -> Result<SessionState> {
    let text = fs::read_to_string(path).map_err(|e| EngineError::io(path, e))?;
    serde_json::from_str(&text)
        .map_err(|e| EngineError::Config(format!("{} is not a session file: {e}", path.display())))
}

/// Creates a folder only the owner can enter.
pub fn create_private_dir(dir: &Path) -> Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        match fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(dir)
        {
            Ok(()) => Ok(()),
            Err(e) => Err(EngineError::io(dir, e)),
        }
    }
    #[cfg(not(unix))]
    {
        fs::create_dir_all(dir).map_err(|e| EngineError::io(dir, e))
    }
}

fn write_private_json<T: serde::Serialize>(path: &Path, value: &T) -> Result<()> {
    let text = serde_json::to_vec_pretty(value)
        .map_err(|e| EngineError::Invalid(format!("cannot encode the session: {e}")))?;
    write_private(path, &text)
}

/// Writes a file with mode 0600 through a temporary file and a rename.
pub fn write_private(path: &Path, bytes: &[u8]) -> Result<()> {
    let dir = path.parent().unwrap_or(Path::new("."));
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let tmp = dir.join(format!(".{name}.{}.tmp", std::process::id()));
    let mut options = fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let result = (|| {
        let mut f = options.open(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
        drop(f);
        fs::rename(&tmp, path)
    })();
    if let Err(e) = result {
        let _ = fs::remove_file(&tmp);
        return Err(EngineError::io(path, e));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stores_copies_and_links() {
        let dir = tempfile::tempdir().unwrap();
        let store = FileSessionStore::new(dir.path().join("sessions")).unwrap();
        let a = AccountId::new(7);
        assert!(store.load(a).unwrap().is_none());

        let elsewhere = dir.path().join("elsewhere.json");
        let mut state = SessionState::new();
        state.client_id = Some("abc".into());
        write_private_json(&elsewhere, &state).unwrap();

        store.link(a, &elsewhere).unwrap();
        assert!(store.is_linked(a));
        let mut loaded = store.load(a).unwrap().unwrap();
        assert_eq!(loaded.client_id.as_deref(), Some("abc"));
        loaded.client_id = Some("def".into());
        store.save(a, &loaded).unwrap();
        // Written in place.
        let back: SessionState =
            serde_json::from_str(&fs::read_to_string(&elsewhere).unwrap()).unwrap();
        assert_eq!(back.client_id.as_deref(), Some("def"));

        store.import(a, &elsewhere).unwrap();
        assert!(!store.is_linked(a));
        assert_eq!(store.path(a).unwrap(), dir.path().join("sessions/7.json"));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(store.path(a).unwrap())
                .unwrap()
                .permissions()
                .mode();
            assert_eq!(mode & 0o777, 0o600);
        }
        assert!(store.link(a, Path::new("relative.json")).is_err());
    }
}
