//! Cancellation and the in-process events a server forwards to browsers.
//!
//! The catalog's events (the outbox) are the durable record for third
//! parties; [`EngineEvent`]s are only for live progress and are dropped
//! when nobody listens.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use icv_catalog::{AccountId, SyncRunId};
use serde::{Deserialize, Serialize};
use tokio::sync::Notify;

/// Asks work to stop at its next safe point. Clones share the request.
#[derive(Debug, Clone, Default)]
pub struct Cancel {
    inner: Arc<CancelInner>,
}

#[derive(Debug, Default)]
struct CancelInner {
    flag: AtomicBool,
    notify: Notify,
}

impl Cancel {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn cancel(&self) {
        self.inner.flag.store(true, Ordering::SeqCst);
        self.inner.notify.notify_waiters();
    }

    pub fn is_cancelled(&self) -> bool {
        self.inner.flag.load(Ordering::SeqCst)
    }

    /// Resolves once [`Self::cancel`] was called.
    pub async fn cancelled(&self) {
        loop {
            let notified = self.inner.notify.notified();
            if self.is_cancelled() {
                return;
            }
            notified.await;
        }
    }
}

/// What a sync is doing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Phase {
    Connecting,
    Listing,
    Downloading,
    Deletions,
    Media,
    /// The backup of iCloud Drive: reading the drive, downloading files.
    Files,
    Done,
}

impl Phase {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Connecting => "connecting",
            Self::Listing => "listing",
            Self::Downloading => "downloading",
            Self::Deletions => "deletions",
            Self::Media => "media",
            Self::Files => "files",
            Self::Done => "done",
        }
    }
}

/// Live counters of a run.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Counters {
    pub pages: u64,
    pub records: u64,
    pub assets_new: u64,
    pub assets_changed: u64,
    /// Photos the run found gone from iCloud (they stay here).
    pub left_icloud: u64,
    pub files_downloaded: u64,
    pub bytes_downloaded: u64,
    pub files_failed: u64,
    pub files_adopted: u64,
    /// The backup of iCloud Drive in this run: files downloaded and to
    /// download (once the drive was read), and their bytes.
    pub drive_done: u64,
    pub drive_total: Option<u64>,
    pub drive_bytes: u64,
    pub drive_bytes_total: Option<u64>,
}

/// An event for live displays.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum EngineEvent {
    SyncStarted {
        account: AccountId,
        run: SyncRunId,
    },
    Progress {
        account: AccountId,
        run: SyncRunId,
        phase: Phase,
        counters: Counters,
    },
    SyncFinished {
        account: AccountId,
        run: SyncRunId,
        ok: bool,
        error: Option<String>,
    },
    /// Apple asked to slow down: the run sends no request before `until`
    /// (milliseconds since the Unix epoch), then goes on by itself.
    Waiting {
        account: AccountId,
        run: SyncRunId,
        until: i64,
    },
    NeedsReauth {
        account: AccountId,
    },
    DeletionsHeld {
        account: AccountId,
        held: i64,
    },
    MediaJobDone {
        account: Option<AccountId>,
        kind: String,
        ok: bool,
    },
    /// Planning recorded renditions to show (Apple's, or files shown as
    /// they are) or queued media jobs for items of the account.
    MediaPlanned {
        account: AccountId,
        derivatives: u64,
        jobs_queued: u64,
    },
    /// Items of the account went to the vault's trash, came back from it,
    /// or were purged.
    LibraryChanged {
        account: AccountId,
        reason: LibraryChange,
    },
    /// The account's files (the backup of iCloud Drive) changed: a sync
    /// took something in, or items were removed, restored or cleared.
    FilesChanged {
        account: AccountId,
        reason: FilesChange,
    },
}

/// How an account's files changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FilesChange {
    Synced,
    Removed,
    Restored,
    Purged,
}

impl FilesChange {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Synced => "synced",
            Self::Removed => "removed",
            Self::Restored => "restored",
            Self::Purged => "purged",
        }
    }
}

/// How the items of an account changed outside a sync.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LibraryChange {
    /// Moved to the vault's trash.
    Removed,
    /// Back from the vault's trash.
    Restored,
    /// Deleted from the NAS.
    Purged,
}

impl LibraryChange {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Removed => "removed",
            Self::Restored => "restored",
            Self::Purged => "purged",
        }
    }
}
