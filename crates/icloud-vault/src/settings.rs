//! The program's settings: command-line flags over environment variables
//! over the configuration file over defaults.
//!
//! The file is TOML, `icloud-vault.toml` in the data folder unless
//! `--config` names another:
//!
//! ```toml
//! cache_dir = "/cache"
//! photo_roots = ["/photos"]
//! account_concurrency = 4
//! global_downloads = 8
//! media_concurrency = 1
//! stop_on_throttle = false
//! media = true
//! ```
//!
//! Environment variables (for Docker): `ICV_DATA_DIR`, `ICV_CACHE_DIR`,
//! `ICV_CONFIG`, `ICV_PHOTO_ROOTS` (`:`-separated), `ICV_ACCOUNT_CONCURRENCY`,
//! `ICV_GLOBAL_DOWNLOADS`, `ICV_MEDIA_CONCURRENCY`, `ICV_STOP_ON_THROTTLE`,
//! `ICV_MEDIA`, `ICV_LOG` (a `tracing` filter), `ICV_LOG_FORMAT`
//! (`text` or `json`).

use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use serde::Deserialize;

/// The configuration file.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct FileSettings {
    pub cache_dir: Option<PathBuf>,
    pub photo_roots: Option<Vec<PathBuf>>,
    pub account_concurrency: Option<usize>,
    pub global_downloads: Option<usize>,
    pub media_concurrency: Option<usize>,
    pub stop_on_throttle: Option<bool>,
    pub media: Option<bool>,
}

/// The settings in effect.
#[derive(Debug, Clone)]
pub struct Settings {
    pub data_dir: PathBuf,
    pub cache_dir: PathBuf,
    pub photo_roots: Vec<PathBuf>,
    pub account_concurrency: usize,
    pub global_downloads: usize,
    pub media_concurrency: usize,
    pub stop_on_throttle: bool,
    pub media: bool,
}

fn env(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|v| !v.trim().is_empty())
}

fn env_bool(name: &str) -> Result<Option<bool>> {
    Ok(match env(name).as_deref() {
        None => None,
        Some("1" | "true" | "yes" | "on") => Some(true),
        Some("0" | "false" | "no" | "off") => Some(false),
        Some(other) => bail!("{name}={other:?} is not a yes or no"),
    })
}

fn env_usize(name: &str) -> Result<Option<usize>> {
    env(name)
        .map(|v| {
            v.parse()
                .with_context(|| format!("{name}={v:?} is not a number"))
        })
        .transpose()
}

impl Settings {
    /// `data_dir`, `cache_dir` and `config` come from the command line
    /// (clap already read their environment variables).
    pub fn load(data_dir: &Path, cache_dir: Option<&Path>, config: Option<&Path>) -> Result<Self> {
        let default_file = data_dir.join("icloud-vault.toml");
        let file: FileSettings = match config {
            Some(p) => read(p)?,
            None if default_file.exists() => read(&default_file)?,
            None => FileSettings::default(),
        };
        let photo_roots = match env("ICV_PHOTO_ROOTS") {
            Some(v) => v
                .split(':')
                .filter(|s| !s.is_empty())
                .map(PathBuf::from)
                .collect(),
            None => file.photo_roots.clone().unwrap_or_default(),
        };
        for r in &photo_roots {
            if !r.is_absolute() {
                bail!("photo root {} is not an absolute path", r.display());
            }
        }
        let s = Self {
            data_dir: data_dir.to_path_buf(),
            cache_dir: cache_dir
                .map(Path::to_path_buf)
                .or(file.cache_dir.clone())
                .unwrap_or_else(|| data_dir.join("cache")),
            photo_roots,
            account_concurrency: env_usize("ICV_ACCOUNT_CONCURRENCY")?
                .or(file.account_concurrency)
                .unwrap_or(4),
            global_downloads: env_usize("ICV_GLOBAL_DOWNLOADS")?
                .or(file.global_downloads)
                .unwrap_or(8),
            media_concurrency: env_usize("ICV_MEDIA_CONCURRENCY")?
                .or(file.media_concurrency)
                .unwrap_or(1),
            stop_on_throttle: env_bool("ICV_STOP_ON_THROTTLE")?
                .or(file.stop_on_throttle)
                .unwrap_or(false),
            media: env_bool("ICV_MEDIA")?.or(file.media).unwrap_or(true),
        };
        if s.account_concurrency == 0 || s.global_downloads == 0 {
            bail!("concurrency settings must be at least 1");
        }
        Ok(s)
    }

    pub fn catalog_path(&self) -> PathBuf {
        self.data_dir.join("icloud-vault.db")
    }

    pub fn sessions_dir(&self) -> PathBuf {
        self.data_dir.join("sessions")
    }

    pub fn lock_path(&self) -> PathBuf {
        self.data_dir.join("icloud-vault.lock")
    }
}

fn read(path: &Path) -> Result<FileSettings> {
    let text =
        std::fs::read_to_string(path).with_context(|| format!("cannot read {}", path.display()))?;
    toml::from_str(&text)
        .with_context(|| format!("{} is not a valid configuration", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_file_fills_in_and_unknown_keys_fail() {
        let dir = tempfile::tempdir().unwrap();
        let f = dir.path().join("c.toml");
        std::fs::write(&f, "photo_roots = [\"/photos\"]\naccount_concurrency = 2\n").unwrap();
        let s = Settings::load(dir.path(), None, Some(&f)).unwrap();
        assert_eq!(s.photo_roots, vec![PathBuf::from("/photos")]);
        assert_eq!(s.account_concurrency, 2);
        assert_eq!(s.cache_dir, dir.path().join("cache"));
        std::fs::write(&f, "photo_rots = []\n").unwrap();
        assert!(Settings::load(dir.path(), None, Some(&f)).is_err());
        std::fs::write(&f, "photo_roots = [\"relative\"]\n").unwrap();
        assert!(Settings::load(dir.path(), None, Some(&f)).is_err());
    }
}
