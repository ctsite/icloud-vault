//! The first-run setup code.
//!
//! Until a super administrator exists, creating one needs a one-time code,
//! so whoever reaches a freshly started service first cannot take it over.
//! The code is kept in `<data>/setup-code` (mode 0600; also read by
//! `icloud-vault setup-code` and by installers such as the QNAP package)
//! and printed in the log as `first-run setup code: XXXX-XXXX-XXXX`. It
//! stays the same across restarts until setup is done, then the file is
//! removed.

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use zeroize::Zeroizing;

use crate::util::{constant_eq, normalize_code, random_code};

/// The name of the file in the data folder.
pub const FILE_NAME: &str = "setup-code";

/// Reads the code from the data folder, making one if there is none.
pub fn ensure_file(data_dir: &Path) -> std::io::Result<String> {
    let path = data_dir.join(FILE_NAME);
    if let Ok(text) = std::fs::read_to_string(&path) {
        let code = text.trim().to_owned();
        if normalize_code(&code).len() >= 12 {
            return Ok(code);
        }
    }
    std::fs::create_dir_all(data_dir)?;
    let code = random_code(3, 4);
    icv_engine::session::write_private(&path, format!("{code}\n").as_bytes())
        .map_err(|e| std::io::Error::other(e.to_string()))?;
    Ok(code)
}

/// The setup code while setup is due.
pub struct SetupCode {
    path: PathBuf,
    code: Mutex<Option<Zeroizing<String>>>,
}

impl SetupCode {
    /// With `needed`, loads or makes the code and logs it; otherwise
    /// removes a leftover file.
    pub fn prepare(data_dir: &Path, needed: bool) -> std::io::Result<Self> {
        let path = data_dir.join(FILE_NAME);
        let code = if needed {
            let code = ensure_file(data_dir)?;
            tracing::warn!(
                target: "icv_server::setup",
                "first-run setup code: {code} (enter it on the website to create the first administrator)"
            );
            Some(Zeroizing::new(code))
        } else {
            let _ = std::fs::remove_file(&path);
            None
        };
        Ok(Self {
            path,
            code: Mutex::new(code),
        })
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Option<Zeroizing<String>>> {
        self.code
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// The code, while setup is due.
    pub fn current(&self) -> Option<String> {
        self.lock().as_ref().map(|c| c.to_string())
    }

    /// Whether `input` is the code (case, spaces and dashes do not matter).
    pub fn matches(&self, input: &str) -> bool {
        let guard = self.lock();
        let Some(code) = guard.as_ref() else {
            return false;
        };
        constant_eq(
            normalize_code(code).as_bytes(),
            normalize_code(input).as_bytes(),
        )
    }

    /// Setup is done: forget the code and remove the file.
    pub fn finish(&self) {
        *self.lock() = None;
        let _ = std::fs::remove_file(&self.path);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_code_persists_until_setup_is_done() {
        let dir = tempfile::tempdir().unwrap();
        let s = SetupCode::prepare(dir.path(), true).unwrap();
        let code = s.current().unwrap();
        assert_eq!(ensure_file(dir.path()).unwrap(), code);
        let again = SetupCode::prepare(dir.path(), true).unwrap();
        assert_eq!(again.current().unwrap(), code);
        assert!(s.matches(&code.to_lowercase().replace('-', " ")));
        assert!(!s.matches("AAAA-AAAA-AAAA"));
        assert!(!s.matches(""));
        s.finish();
        assert!(!s.matches(&code));
        assert!(!dir.path().join(FILE_NAME).exists());
        let none = SetupCode::prepare(dir.path(), false).unwrap();
        assert!(none.current().is_none());
    }
}
