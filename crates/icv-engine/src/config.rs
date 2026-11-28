//! Settings: the engine's own (one per process) and each account's, which
//! the catalog stores as JSON whose shape this module defines.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use icv_catalog::{Account, RetryPolicy};
use icv_icloud::Realm;
use serde::{Deserialize, Serialize};

use crate::error::{EngineError, Result};
use crate::hooks::Hooks;
use crate::layout::Template;
use crate::schedule::Schedule;

/// The engine's settings.
#[derive(Clone)]
pub struct EngineConfig {
    /// Apple's renditions and the derivatives made here (`/cache`).
    pub cache_dir: PathBuf,
    /// Backup folders must lie inside one of these (the backup roots the
    /// container mounts, `/icloud` in the image) or of
    /// [`Self::added_roots`]. Empty: any absolute folder.
    pub allowed_roots: Vec<PathBuf>,
    /// Roots an administrator allowed while the program runs (the
    /// server's backup roots), shared with whoever changes them.
    pub added_roots: std::sync::Arc<std::sync::RwLock<Vec<PathBuf>>>,
    /// Requests to iCloud per account at a time, CloudKit calls and
    /// downloads together. An account's own setting may lower it.
    pub account_concurrency: usize,
    /// Downloads at a time over all accounts.
    pub global_downloads: usize,
    /// Retries of a file across runs (after the tries within a run).
    pub retry: RetryPolicy,
    /// Quick tries of a file within one run before it is left to `retry`.
    pub attempts_per_run: u32,
    /// Stop a run at the first sign of throttling instead of waiting.
    pub stop_on_throttle: bool,
    /// Throttling waits per run before the run stops.
    pub max_throttle_waits: u32,
    /// The longest single wait for throttling.
    pub max_throttle_wait: Duration,
    /// Files failing in a row before the account's run stops.
    pub max_consecutive_failures: u32,
    /// How long a claimed download is reserved; renewed while it runs.
    pub lease: Duration,
    /// How long a claimed media job is reserved; renewed while it runs (a
    /// job left by a stopped program is taken again after this).
    pub media_lease: Duration,
    /// A partial download is made durable and recorded after this many
    /// bytes or this much time, whichever comes first.
    pub checkpoint_bytes: u64,
    pub checkpoint_interval: Duration,
    /// Flush files and folders to disk before recording them. Only tests
    /// turn this off.
    pub fsync: bool,
    /// A full listing of every library at least this often, to catch what
    /// the change feed missed.
    pub reconcile_interval: Duration,
    /// A full listing also when the last successful sync is older.
    pub stale_after: Duration,
    /// A cached download URL is used only while it stays valid this long.
    pub url_min_validity: Duration,
    /// Records per `records/lookup` when download URLs are refreshed.
    pub lookup_batch: usize,
    /// Files claimed from the queue at a time.
    pub claim_batch: usize,
    /// Media jobs at a time.
    pub media_concurrency: usize,
    /// While a sync downloads, the media work of the items whose files
    /// landed is planned this often, so that the website shows Apple's
    /// renditions as they come rather than once the sync is over.
    pub media_plan_interval: Duration,
    /// Each sync checks again (in full) the backup files last confirmed
    /// longer ago than this, up to `recheck_files` files and about
    /// `recheck_bytes` bytes per run, least recently confirmed first.
    pub recheck_after: Duration,
    pub recheck_files: usize,
    pub recheck_bytes: u64,
    /// Another iCloud realm (hosts). For tests against a local server.
    pub realm_override: Option<Realm>,
    /// Pause points for tests that stop the engine at chosen places.
    pub hooks: Option<Arc<dyn Hooks>>,
}

impl std::fmt::Debug for EngineConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("EngineConfig")
            .field("cache_dir", &self.cache_dir)
            .field("allowed_roots", &self.allowed_roots)
            .field("account_concurrency", &self.account_concurrency)
            .field("global_downloads", &self.global_downloads)
            .field("stop_on_throttle", &self.stop_on_throttle)
            .field("fsync", &self.fsync)
            .finish_non_exhaustive()
    }
}

impl EngineConfig {
    pub fn new(cache_dir: impl Into<PathBuf>) -> Self {
        Self {
            cache_dir: cache_dir.into(),
            allowed_roots: Vec::new(),
            added_roots: std::sync::Arc::default(),
            account_concurrency: 4,
            global_downloads: 8,
            retry: RetryPolicy::default(),
            attempts_per_run: 3,
            stop_on_throttle: false,
            max_throttle_waits: 5,
            max_throttle_wait: Duration::from_secs(600),
            max_consecutive_failures: 20,
            lease: Duration::from_secs(300),
            media_lease: Duration::from_secs(600),
            checkpoint_bytes: 8 << 20,
            checkpoint_interval: Duration::from_secs(15),
            fsync: true,
            reconcile_interval: Duration::from_secs(7 * 86_400),
            stale_after: Duration::from_secs(7 * 86_400),
            url_min_validity: Duration::from_secs(60),
            lookup_batch: 50,
            claim_batch: 64,
            media_concurrency: 1,
            media_plan_interval: Duration::from_secs(10),
            recheck_after: Duration::from_secs(30 * 86_400),
            recheck_files: 500,
            recheck_bytes: 8 << 30,
            realm_override: None,
            hooks: None,
        }
    }

    pub(crate) fn realm(&self, account: &Account) -> Realm {
        if let Some(r) = &self.realm_override {
            return r.clone();
        }
        match account.realm {
            icv_catalog::Realm::China => Realm::china(),
            icv_catalog::Realm::Global => Realm::global(),
        }
    }

    /// Checks a backup folder against the allowed roots.
    pub fn check_backup_dir(&self, dir: &std::path::Path) -> Result<()> {
        if !dir.is_absolute()
            || dir.components().any(|c| {
                matches!(
                    c,
                    std::path::Component::ParentDir | std::path::Component::CurDir
                )
            })
        {
            return Err(EngineError::Config(
                "the backup folder must be an absolute path without . or ..".into(),
            ));
        }
        let inside = |r: &PathBuf| dir.starts_with(r) && dir != r.as_path();
        if self.allowed_roots.is_empty()
            || self.allowed_roots.iter().any(inside)
            || self
                .added_roots
                .read()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .iter()
                .any(inside)
        {
            Ok(())
        } else {
            Err(EngineError::Config(format!(
                "the backup folder {} is not inside an allowed backup root",
                dir.display()
            )))
        }
    }
}

/// The hosts of a stand-in for Apple's services at `base` (for example
/// `http://127.0.0.1:41234`), for tests and development: sign-in, setup
/// and CloudKit all at that address.
///
/// Only debug builds accept one (a release never sends a session or a
/// password anywhere but Apple), and only on a loopback address given as
/// an IP literal.
pub fn stand_in_realm(base: &str) -> Result<Realm> {
    if !cfg!(debug_assertions) {
        return Err(EngineError::Config(
            "a stand-in for Apple's services is accepted only by debug builds".into(),
        ));
    }
    let base = base.trim().trim_end_matches('/');
    let rest = base.strip_prefix("http://").ok_or_else(|| {
        EngineError::Config("the stand-in's address must start with http://".into())
    })?;
    let host = rest.split('/').next().unwrap_or("");
    if host.len() != rest.len() {
        return Err(EngineError::Config(
            "the stand-in's address is a scheme, host and port only".into(),
        ));
    }
    let ip: std::net::IpAddr = if let Some(v6) = host.strip_prefix('[') {
        v6.split(']').next().unwrap_or("").parse()
    } else {
        host.rsplit_once(':').map_or(host, |(h, _)| h).parse()
    }
    .map_err(|_| EngineError::Config("the stand-in's host must be an IP address".into()))?;
    if !ip.is_loopback() {
        return Err(EngineError::Config(
            "the stand-in must be on a loopback address".into(),
        ));
    }
    Ok(Realm {
        auth: format!("{base}/appleauth/auth"),
        home: base.to_owned(),
        setup: format!("{base}/setup/ws/1"),
    })
}

/// Which files of each item an account keeps.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Versions {
    /// The original as imported.
    pub originals: bool,
    /// The edited version (and the edited video of a Live Photo).
    pub edited: bool,
    /// The video of a Live Photo.
    pub live_videos: bool,
    /// The other half of a RAW + JPEG pair.
    pub raw_pairs: bool,
    /// Apple's smaller renditions, into the cache, for the website.
    pub renditions: bool,
    /// Items that are in Recently Deleted when first seen.
    pub recently_deleted: bool,
}

impl Default for Versions {
    fn default() -> Self {
        Self {
            originals: true,
            edited: true,
            live_videos: true,
            raw_pairs: true,
            renditions: true,
            recently_deleted: true,
        }
    }
}

/// When a sync holds its deletions back for confirmation: when the items
/// it would move out of the library are at least `min_items` and at least
/// `fraction` of the library, or at least `always_at` whatever the size.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MassDeletionGuard {
    pub enabled: bool,
    pub min_items: u64,
    pub fraction: f64,
    pub always_at: u64,
}

impl Default for MassDeletionGuard {
    fn default() -> Self {
        Self {
            enabled: true,
            min_items: 50,
            fraction: 0.10,
            always_at: 1000,
        }
    }
}

impl MassDeletionGuard {
    /// Whether `deletions` out of a library of `library_items` is too many.
    pub fn trips(&self, deletions: u64, library_items: u64) -> bool {
        if !self.enabled || deletions == 0 {
            return false;
        }
        if deletions >= self.always_at {
            return true;
        }
        deletions >= self.min_items
            && (deletions as f64) >= self.fraction * (library_items.max(1) as f64)
    }
}

/// An account's own engine options (the catalog's `accounts.options`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AccountOptions {
    pub versions: Versions,
    /// Requests to iCloud at a time for this account (at most the
    /// engine's).
    pub concurrency: Option<usize>,
    pub mass_deletion: MassDeletionGuard,
    /// Days between full listings (default: the engine's).
    pub reconcile_days: Option<u32>,
}

/// Which items an account downloads (the catalog's `accounts.filters`).
/// Every item is still recorded; the filter decides what is downloaded.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Filters {
    /// Only items in one of these albums (by name).
    pub albums: Vec<String>,
    /// Only items taken on or after this day (`YYYY-MM-DD`, local time).
    pub from: Option<String>,
    /// Only items taken on or before this day.
    pub to: Option<String>,
    /// Only these kinds: `photo`, `video`, `live`.
    pub media: Vec<String>,
    /// Only the most recent N items.
    pub recent: Option<u64>,
}

impl Filters {
    pub fn is_empty(&self) -> bool {
        self.albums.is_empty()
            && self.from.is_none()
            && self.to.is_none()
            && self.media.is_empty()
            && self.recent.is_none()
    }
}

/// Everything the engine reads from an account row.
#[derive(Debug, Clone)]
pub struct AccountSettings {
    pub options: AccountOptions,
    pub filters: Filters,
    pub schedule: Schedule,
    pub template: Template,
}

impl AccountSettings {
    pub fn of(account: &Account) -> Result<Self> {
        let parse = |what: &str, v: &serde_json::Value| -> Result<serde_json::Value> {
            Ok(if v.is_null() {
                serde_json::json!({})
            } else if v.is_object() {
                v.clone()
            } else {
                return Err(EngineError::Config(format!("{what} is not a JSON object")));
            })
        };
        let options: AccountOptions = serde_json::from_value(parse("options", &account.options)?)
            .map_err(|e| EngineError::Config(format!("options: {e}")))?;
        let filters: Filters = serde_json::from_value(parse("filters", &account.filters)?)
            .map_err(|e| EngineError::Config(format!("filters: {e}")))?;
        let schedule: Schedule = serde_json::from_value(parse("schedule", &account.schedule)?)
            .map_err(|e| EngineError::Config(format!("schedule: {e}")))?;
        schedule.validate()?;
        let template = Template::parse(&account.layout_template)?;
        Ok(Self {
            options,
            filters,
            schedule,
            template,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_guard_needs_both_size_and_share() {
        let g = MassDeletionGuard::default();
        assert!(!g.trips(0, 10));
        assert!(!g.trips(49, 50), "below the minimum count");
        assert!(g.trips(50, 100));
        assert!(!g.trips(200, 30_000), "a small share of a large library");
        assert!(g.trips(1000, 1_000_000), "always at a thousand");
        let off = MassDeletionGuard {
            enabled: false,
            ..g
        };
        assert!(!off.trips(5000, 5000));
    }

    #[test]
    fn backup_folders_stay_inside_the_roots() {
        let mut c = EngineConfig::new("/cache");
        c.allowed_roots = vec!["/icloud".into()];
        assert!(c.check_backup_dir("/icloud/alice".as_ref()).is_ok());
        assert!(c.check_backup_dir("/icloud".as_ref()).is_err());
        assert!(c.check_backup_dir("/etc/alice".as_ref()).is_err());
        assert!(c.check_backup_dir("/icloud/../etc".as_ref()).is_err());
        assert!(c.check_backup_dir("photos/alice".as_ref()).is_err());
        // Roots allowed later count too.
        assert!(c.check_backup_dir("/volume2/bob".as_ref()).is_err());
        c.added_roots.write().unwrap().push("/volume2".into());
        assert!(c.check_backup_dir("/volume2/bob".as_ref()).is_ok());
    }

    #[test]
    fn stand_ins_must_be_on_loopback() {
        let r = stand_in_realm("http://127.0.0.1:4100/").unwrap();
        assert_eq!(r.setup, "http://127.0.0.1:4100/setup/ws/1");
        assert!(stand_in_realm("http://[::1]:4100").is_ok());
        for bad in [
            "http://10.1.2.3:4100",
            "http://localhost:4100",
            "https://127.0.0.1:4100",
            "http://idmsa.apple.com",
            "http://127.0.0.1:4100/path",
            "http://127.0.0.1.example.com:80",
        ] {
            assert!(stand_in_realm(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn options_default_and_parse() {
        let o: AccountOptions = serde_json::from_value(serde_json::json!({
            "versions": {"edited": false},
            "mass_deletion": {"min_items": 5}
        }))
        .unwrap();
        assert!(!o.versions.edited && o.versions.originals);
        assert_eq!(o.mass_deletion.min_items, 5);
        assert_eq!(o.mass_deletion.always_at, 1000);
    }
}
