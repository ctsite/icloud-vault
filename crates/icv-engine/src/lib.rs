//! The sync engine of icloud-vault: it brings each iCloud account's photo
//! libraries into the catalog and its backup folder, and keeps them there.
//!
//! # A run
//!
//! [`Engine::sync_account`] checks the saved session with `/validate` (it
//! never signs in), finds the account's libraries (`PrimarySync` and any
//! `SharedSync-*` zone, in both CloudKit databases), and takes in their
//! changes with `changes/zone` from the stored token. The first run of a
//! library, a refused token, and the periodic reconciliation list the
//! whole zone instead (`changes/zone` without a token, which returns every
//! live record and the deletions it still remembers); whatever such a
//! listing does not return is deleted in iCloud. Each page and the token
//! after it are written in one transaction, so a run that stops resumes
//! where it was, also in the middle of a full listing.
//!
//! Downloads run while the listing goes on ([`download`]); deletions are
//! staged and decided at the end ([`deletions`]); media work is planned and
//! run afterwards ([`media`]).
//!
//! # Concurrency and safety
//!
//! One run per account at a time; the catalog refuses a second across
//! processes and the engine within one. Requests per account and downloads
//! overall are bounded ([`EngineConfig`]). Catalog calls block and run on
//! the blocking pool. Every file reaches its final name only complete and
//! verified; a run killed at any point leaves nothing that a later run
//! does not finish or clean up.

pub mod api;
pub mod config;
pub mod deletions;
pub mod download;
pub mod drive;
mod error;
mod faces;
pub mod folders;
pub mod free_space;
pub mod fsx;
pub mod hooks;
pub mod layout;
pub mod mapping;
pub mod media;
pub mod places;
pub mod progress;
pub mod rearrange;
pub mod schedule;
pub mod scheduler;
pub mod session;
pub mod shared;
pub mod sync;
pub mod verify;

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use icv_catalog::{AccountId, Catalog};
use icv_media::MediaProcessor;
use tokio::sync::{Semaphore, broadcast};

pub use api::RequestCounts;
pub use config::{
    AccountOptions, AccountSettings, EngineConfig, Filters, MassDeletionGuard, Versions,
    stand_in_realm,
};
pub use deletions::{DeletionReport, PURGE_EMPTY, PURGE_EXPIRED, PURGE_NOW, PurgeSelection};
pub use download::DownloadReport;
pub use drive::{
    EstimateError, EstimateFolder, FILES_UNAVAILABLE, FilesEstimate, FilesOptions, FilesPurge,
    FilesReport, FilesVaultReport, RenditionPurpose, apple_thumb_path, top_key,
};
pub use error::{EngineError, Result};
pub use folders::{MoveOutcome, Refusal};
pub use free_space::{BatchAnswer, BatchItem, FreeSpaceSession, ItemOutcome};
pub use layout::{DEFAULT_TEMPLATE, Template};
pub use media::MediaReport;
pub use progress::{Cancel, Counters, EngineEvent, FilesChange, LibraryChange, Phase};
pub use rearrange::RearrangeReport;
pub use schedule::{Cron, Schedule, Window};
pub use scheduler::Scheduler;
pub use session::{FileSessionStore, SessionStore};
pub use sync::{DryRunPlan, LibraryReport, SyncMode, SyncReport, SyncRequest, WalkKind};
pub use verify::{RecheckReport, VerifyReport};

/// The engine. Cheap to clone; clones share everything.
#[derive(Clone)]
pub struct Engine {
    pub(crate) inner: Arc<Inner>,
}

pub(crate) struct Inner {
    pub catalog: Catalog,
    pub config: EngineConfig,
    pub sessions: Arc<dyn SessionStore>,
    pub media: Option<Arc<MediaProcessor>>,
    pub events: broadcast::Sender<EngineEvent>,
    pub global_downloads: Arc<Semaphore>,
    pub active: Mutex<HashMap<AccountId, Running>>,
    /// Per account: held while a purge removes files of the trash, and by
    /// a restore.
    pub trash_locks: Mutex<HashMap<AccountId, Arc<tokio::sync::Mutex<()>>>>,
    /// Per account: held while its media work is planned, and while a sync
    /// moves its files (media jobs name their input by its path).
    pub planning_locks: Mutex<HashMap<AccountId, Arc<tokio::sync::Mutex<()>>>>,
}

/// Work running on an account: how to stop it, and its pause switch.
pub(crate) struct Running {
    pub cancel: Cancel,
    pub pause: tokio::sync::watch::Sender<bool>,
    /// Requests to iCloud under way.
    pub requests: Arc<std::sync::atomic::AtomicUsize>,
}

impl Inner {
    /// Runs a catalog call on the blocking pool.
    pub(crate) async fn db<T: Send + 'static>(
        &self,
        f: impl FnOnce(&Catalog) -> icv_catalog::Result<T> + Send + 'static,
    ) -> Result<T> {
        let cat = self.catalog.clone();
        Ok(tokio::task::spawn_blocking(move || f(&cat)).await??)
    }
}

/// Removes an account from the running set when dropped.
pub(crate) struct Active {
    inner: Arc<Inner>,
    account: AccountId,
    /// The pause switch of this work.
    pub paused: tokio::sync::watch::Receiver<bool>,
    /// Requests to iCloud under way.
    pub requests: Arc<std::sync::atomic::AtomicUsize>,
}

impl Drop for Active {
    fn drop(&mut self) {
        if let Ok(mut a) = self.inner.active.lock() {
            a.remove(&self.account);
        }
    }
}

/// An account held as the engine's own work on it holds it (emptying the
/// trash, moving files): no sync starts until it is dropped. See
/// [`Engine::hold`].
pub struct Hold {
    _active: Active,
}

impl Engine {
    /// An engine over `catalog`. `media` runs the media jobs; without it
    /// none are planned. The catalog names the places of what syncs bring
    /// with the built-in place data, unless it was given other names.
    pub fn new(
        catalog: Catalog,
        config: EngineConfig,
        sessions: Arc<dyn SessionStore>,
        media: Option<MediaProcessor>,
    ) -> Self {
        if catalog.place_resolver().is_none() {
            catalog.set_place_resolver(places::resolver());
        }
        let (events, _) = broadcast::channel(256);
        let global = config.global_downloads.max(1);
        Self {
            inner: Arc::new(Inner {
                catalog,
                config,
                sessions,
                media: media.map(Arc::new),
                events,
                global_downloads: Arc::new(Semaphore::new(global)),
                active: Mutex::new(HashMap::new()),
                trash_locks: Mutex::new(HashMap::new()),
                planning_locks: Mutex::new(HashMap::new()),
            }),
        }
    }

    pub fn catalog(&self) -> &Catalog {
        &self.inner.catalog
    }

    pub fn config(&self) -> &EngineConfig {
        &self.inner.config
    }

    /// Whether the engine makes media (thumbnails, previews, video).
    pub fn has_media(&self) -> bool {
        self.inner.media.is_some()
    }

    /// Live events (progress, finished runs). Slow receivers miss some.
    pub fn subscribe(&self) -> broadcast::Receiver<EngineEvent> {
        self.inner.events.subscribe()
    }

    pub(crate) fn emit(&self, e: EngineEvent) {
        let _ = self.inner.events.send(e);
    }

    /// Asks a running sync (or other work) of an account to stop at its
    /// next safe point. Returns whether something was running.
    pub fn cancel(&self, account: AccountId) -> bool {
        match self.inner.active.lock() {
            Ok(a) => match a.get(&account) {
                Some(r) => {
                    r.cancel.cancel();
                    // A paused run has to move to notice.
                    let _ = r.pause.send(false);
                    true
                }
                None => false,
            },
            Err(_) => false,
        }
    }

    /// Pauses (or resumes) a running sync of an account: requests under
    /// way finish, no new one starts until it is resumed. Returns whether
    /// something was running.
    pub fn set_paused(&self, account: AccountId, paused: bool) -> bool {
        match self.inner.active.lock() {
            Ok(a) => match a.get(&account) {
                Some(r) => {
                    let _ = r.pause.send(paused);
                    true
                }
                None => false,
            },
            Err(_) => false,
        }
    }

    /// How many requests to iCloud a running sync of the account has
    /// under way (`None` when nothing runs). Once a paused run has none, it
    /// sends none until it is resumed (a slot taken meanwhile is given back
    /// at once, without a request).
    pub fn requests_under_way(&self, account: AccountId) -> Option<usize> {
        self.inner.active.lock().ok().and_then(|a| {
            a.get(&account)
                .map(|r| r.requests.load(std::sync::atomic::Ordering::SeqCst))
        })
    }

    /// Holds the account the way the engine's own work on it does (emptying
    /// the trash, moving files) until the guard is dropped, for tests of
    /// what has to wait for that work. `Busy` while anything else holds it.
    pub fn hold(&self, account: AccountId) -> Result<Hold> {
        Ok(Hold {
            _active: self.activate(account, Cancel::default())?,
        })
    }

    /// Whether a running sync of the account is paused.
    pub fn is_paused(&self, account: AccountId) -> bool {
        self.inner
            .active
            .lock()
            .map(|a| a.get(&account).is_some_and(|r| *r.pause.borrow()))
            .unwrap_or(false)
    }

    /// The account's trash lock (see [`Engine::restore`]).
    pub(crate) fn trash_lock(&self, account: AccountId) -> Arc<tokio::sync::Mutex<()>> {
        let mut locks = self
            .inner
            .trash_locks
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        locks.entry(account).or_default().clone()
    }

    /// The account's planning lock (see [`Inner::planning_locks`]).
    pub(crate) fn planning_lock(&self, account: AccountId) -> Arc<tokio::sync::Mutex<()>> {
        let mut locks = self
            .inner
            .planning_locks
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        locks.entry(account).or_default().clone()
    }

    /// Whether work on the account runs in this process.
    pub fn is_running(&self, account: AccountId) -> bool {
        self.inner
            .active
            .lock()
            .map(|a| a.contains_key(&account))
            .unwrap_or(false)
    }

    pub(crate) fn activate(&self, account: AccountId, cancel: Cancel) -> Result<Active> {
        let mut a = self
            .inner
            .active
            .lock()
            .map_err(|_| EngineError::Task("poisoned".into()))?;
        if a.contains_key(&account) {
            return Err(EngineError::Busy);
        }
        let (pause, paused) = tokio::sync::watch::channel(false);
        let requests = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        a.insert(
            account,
            Running {
                cancel,
                pause,
                requests: requests.clone(),
            },
        );
        Ok(Active {
            inner: self.inner.clone(),
            account,
            paused,
            requests,
        })
    }

    /// Call once at startup, before any work, while no other process works
    /// on the same catalog: puts back what a killed process left claimed
    /// and marks its runs as interrupted.
    pub async fn recover(&self) -> Result<icv_catalog::Recovery> {
        let now = icv_catalog::time::now_ms();
        let r = self
            .inner
            .db(move |c| c.writer()?.recover_after_restart(now))
            .await?;
        if self.inner.media.is_some()
            && let Err(e) = media::requeue_for_tools(self).await
        {
            tracing::warn!(error = %e, "cannot queue the media jobs that waited for tools");
        }
        Ok(r)
    }
}
