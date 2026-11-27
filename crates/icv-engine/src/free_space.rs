//! Moving photos the vault holds safely to iCloud's Recently Deleted, one
//! batch at a time, for the server's "free iCloud space" runs. This is
//! the only place the engine writes to iCloud.
//!
//! A [`FreeSpaceSession`] holds the account as a sync would (no sync runs
//! meanwhile, and the session's cookies are saved once at the end), checks
//! the saved session once with `/validate` and never signs in. Each
//! [`FreeSpaceSession::send`] makes one attempt at a batch:
//!
//! 1. the catalog's checks again: still in iCloud's library and the
//!    vault's, still safely backed up and of a kind that is offered;
//! 2. the kept files are still there with their recorded size;
//! 3. `records/lookup` of the assets: still in iCloud's library, with the
//!    change tag and the master the vault last saw (otherwise it changed
//!    since the last sync and the vault may not hold its latest state);
//! 4. one `records/modify` with the tags just looked up (an atomic
//!    failure caused by some records is sent again once without them);
//! 5. `records/lookup` of what moved, taken into the catalog as a sync
//!    would take it (the item's iCloud state, the event for integrations).
//!
//! Throttling, a busy zone and a rejected session are answered as "busy"
//! for the caller to retry later; nothing here waits or retries a write on
//! its own, except the one resend after an atomic failure. When the
//! answer to a modify is lost, the lookup after it says what happened.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;

use icv_catalog::{
    AccountId, AssetId, ChangeBatch, CkDatabase, FreeSpaceItem, FreeSpaceRules, LibraryId,
    LibraryKind, Readiness,
};
use icv_icloud::photos::{Database, PhotosError, Record, TrashOutcome, TrashTarget, ZoneId};
use icv_icloud::{AuthClient, AuthError};

use crate::api::{Api, ApiLimits, RequestCounter};
use crate::config::AccountSettings;
use crate::error::{EngineError, Result};
use crate::mapping::{EXTRACT_VERSION, Mapped, map_record};
use crate::progress::Cancel;
use crate::{Active, Engine, EngineEvent, fsx};

/// An item of a batch.
#[derive(Debug, Clone)]
pub struct BatchItem {
    /// Its place in the run (the caller's key).
    pub position: i64,
    pub asset: AssetId,
}

/// What became of an item.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ItemOutcome {
    /// In iCloud's Recently Deleted now.
    Moved,
    /// iCloud's library no longer has it (deleted meanwhile, or gone).
    Gone,
    /// Not safe to move any more: changed in iCloud or in the vault since
    /// it was chosen, or a file is missing.
    Changed,
    /// Not sent, or not taken: iCloud was busy. Try again later.
    Busy,
    /// Not sent: the session is not valid any more.
    SignedOut,
}

/// The answer to one attempt at a batch: an outcome for each item.
#[derive(Debug, Clone, Default)]
pub struct BatchAnswer {
    pub items: Vec<(i64, ItemOutcome)>,
    /// When iCloud asked to wait, how long (seconds).
    pub retry_after: Option<u64>,
    /// Requests sent in this attempt.
    pub requests: u64,
}

impl BatchAnswer {
    pub fn count(&self, o: ItemOutcome) -> usize {
        self.items.iter().filter(|(_, x)| *x == o).count()
    }
}

/// The account held for freeing space, with its iCloud connection.
pub struct FreeSpaceSession {
    engine: Engine,
    account: AccountId,
    _active: Active,
    api: Arc<Api>,
    settings: AccountSettings,
    zones: HashMap<LibraryId, (Database, ZoneId)>,
    backup_dir: PathBuf,
    cancel: Cancel,
    closed: bool,
}

fn database_of(db: CkDatabase) -> Database {
    match db {
        CkDatabase::Private => Database::Private,
        CkDatabase::Shared => Database::Shared,
    }
}

/// Codes of a record refused because iCloud is busy.
fn busy_code(code: &str) -> bool {
    matches!(
        code,
        "TRY_AGAIN_LATER" | "THROTTLED" | "REQUEST_RATE_LIMITED"
    )
}

impl Engine {
    /// Holds the account for freeing space: refused with
    /// [`EngineError::Busy`] while a sync (or other work) runs on it.
    /// Checks the saved session with `/validate` (never signs in); a session
    /// that is not valid marks the account as needing a sign-in.
    pub async fn open_free_space(
        &self,
        account: AccountId,
        cancel: Cancel,
    ) -> Result<FreeSpaceSession> {
        let active = self.activate(account, cancel.clone())?;
        let inner = self.inner.clone();
        let acct = inner
            .db(move |c| c.reader()?.account(account))
            .await?
            .ok_or_else(|| EngineError::Invalid("no such account".into()))?;
        if !acct.enabled {
            return Err(EngineError::Invalid("the account is turned off".into()));
        }
        let settings = AccountSettings::of(&acct)?;
        let libraries = inner.db(move |c| c.reader()?.libraries(account)).await?;
        let zones: HashMap<LibraryId, (Database, ZoneId)> = libraries
            .iter()
            .filter(|l| l.removed_at.is_none() && l.kind == LibraryKind::Primary)
            .map(|l| {
                (
                    l.id,
                    (
                        database_of(l.database),
                        ZoneId {
                            zone_name: l.zone_name.clone(),
                            owner_record_name: l.zone_owner.clone(),
                            zone_type: l.zone_type.clone(),
                        },
                    ),
                )
            })
            .collect();
        let sessions = inner.sessions.clone();
        let state = tokio::task::spawn_blocking(move || sessions.load(account))
            .await
            .map_err(|e| EngineError::Task(e.to_string()))??
            .ok_or(EngineError::NoSession)?;
        let counter = Arc::new(RequestCounter::default());
        let mut auth =
            AuthClient::new(inner.config.realm(&acct), state)?.with_observer(counter.observer());
        let login = match auth.validate().await {
            Ok(Some(l)) if l.is_trusted() => l,
            Ok(_) => {
                self.save_session(account, auth.state()).await;
                self.mark_needs_reauth(account).await;
                return Err(EngineError::NeedsReauth);
            }
            Err(AuthError::Throttled { retry_after }) => {
                self.save_session(account, auth.state()).await;
                return Err(EngineError::Throttled { retry_after });
            }
            Err(e) => {
                self.save_session(account, auth.state()).await;
                return Err(e.into());
            }
        };
        let client = match auth.photos_client(&login) {
            Ok(c) => c.with_observer(counter.observer()),
            Err(e) => {
                self.save_session(account, auth.state()).await;
                return Err(e.into());
            }
        };
        let api = Arc::new(Api::new(
            client,
            auth,
            ApiLimits {
                concurrency: 1,
                stop_on_throttle: true,
                max_throttle_waits: 0,
                max_throttle_wait: std::time::Duration::ZERO,
            },
            counter,
            cancel.clone(),
            active.paused.clone(),
        ));
        Ok(FreeSpaceSession {
            engine: self.clone(),
            account,
            _active: active,
            api,
            settings,
            zones,
            backup_dir: PathBuf::from(&acct.backup_dir),
            cancel,
            closed: false,
        })
    }

    async fn save_session(&self, account: AccountId, state: icv_icloud::SessionState) {
        let sessions = self.inner.sessions.clone();
        let saved = tokio::task::spawn_blocking(move || sessions.save(account, &state))
            .await
            .map_err(|e| EngineError::Task(e.to_string()))
            .and_then(|r| r);
        if let Err(e) = saved {
            tracing::error!(error = %e, "cannot save the session");
        }
    }

    async fn mark_needs_reauth(&self, account: AccountId) {
        let now = icv_catalog::time::now_ms();
        let r = self
            .inner
            .db(move |c| {
                c.writer()?.set_account_state(
                    account,
                    icv_catalog::AccountStatus::NeedsReauth,
                    Some(crate::sync::SESSION_EXPIRED),
                    &serde_json::json!({ "expiredAt": now }),
                    Some("the session was not valid when freeing iCloud space"),
                    now,
                )
            })
            .await;
        if let Err(e) = r {
            tracing::warn!(error = %e, "cannot mark the account as signed out");
        }
        self.emit(EngineEvent::NeedsReauth { account });
    }
}

/// Where an attempt stands after a request failed as a whole.
enum Failed {
    Busy(Option<u64>),
    SignedOut,
}

impl FreeSpaceSession {
    /// Whether the account's work was asked to stop (a shutdown, the
    /// account turned off).
    pub fn cancelled(&self) -> bool {
        self.cancel.is_cancelled()
    }

    /// Records per `records/lookup` (the engine's setting).
    fn lookup_batch(&self) -> usize {
        self.engine.inner.config.lookup_batch.max(1)
    }

    /// Requests sent so far.
    pub fn requests(&self) -> u64 {
        self.api.counter.snapshot().total
    }

    /// What a request that failed as a whole means for the batch.
    async fn failed(&self, e: PhotosError) -> Failed {
        match e {
            PhotosError::Throttled { retry_after, .. } => Failed::Busy(retry_after),
            e if e.is_session_problem() => match self.api.on_session_rejected().await {
                Ok(()) => Failed::Busy(None),
                Err(EngineError::NeedsReauth) => {
                    self.engine.mark_needs_reauth(self.account).await;
                    Failed::SignedOut
                }
                Err(_) => Failed::SignedOut,
            },
            e => {
                tracing::warn!(error = %e, "freeing iCloud space: a request failed");
                Failed::Busy(None)
            }
        }
    }

    /// One attempt at a batch (see the module's description).
    pub async fn send(&self, items: &[BatchItem], rules: FreeSpaceRules) -> Result<BatchAnswer> {
        let before = self.requests();
        let mut answer = BatchAnswer::default();
        let account = self.account;
        let ids: Vec<AssetId> = items.iter().map(|i| i.asset).collect();
        let ids2 = ids.clone();
        let inner = &self.engine.inner;
        let known: HashMap<AssetId, FreeSpaceItem> = inner
            .db(move |c| c.reader()?.free_space_items_by_id(account, &ids2, rules))
            .await?
            .into_iter()
            .map(|i| (i.asset, i))
            .collect();
        // 1. The catalog's checks.
        let mut candidates: Vec<(&BatchItem, &FreeSpaceItem)> = Vec::new();
        for item in items {
            let outcome = match known.get(&item.asset) {
                None => Some(ItemOutcome::Gone),
                Some(k) if k.icloud_state != icv_catalog::IcloudState::Present => {
                    Some(ItemOutcome::Gone)
                }
                Some(k)
                    if !k.in_library()
                        || k.shared
                        || k.readiness != Readiness::Ready
                        || !self.zones.contains_key(&k.library) =>
                {
                    Some(ItemOutcome::Changed)
                }
                Some(k) => {
                    candidates.push((item, k));
                    None
                }
            };
            if let Some(o) = outcome {
                answer.items.push((item.position, o));
            }
        }
        // 2. The files are still there.
        let wanted: Vec<AssetId> = candidates.iter().map(|(_, k)| k.asset).collect();
        let files = inner.db(move |c| c.reader()?.kept_files(&wanted)).await?;
        let mut bad: HashSet<AssetId> = HashSet::new();
        let mut has_file: HashSet<AssetId> = HashSet::new();
        for f in files {
            has_file.insert(f.asset);
            let root = self.backup_dir.clone();
            let ok = tokio::task::spawn_blocking(move || {
                fsx::check_no_links(&root, &f.local_path)
                    .and_then(|p| fsx::metadata(&p))
                    .map(|m| {
                        f.local_size
                            .is_none_or(|s| u64::try_from(s).is_ok_and(|s| s == m.len()))
                    })
                    .unwrap_or(false)
            })
            .await
            .map_err(|e| EngineError::Task(e.to_string()))?;
            if !ok {
                bad.insert(f.asset);
                let file = f.file;
                let now = icv_catalog::time::now_ms();
                // Downloaded again by the next sync.
                let _ = inner
                    .db(move |c| {
                        c.writer()?.record_verification(
                            file,
                            false,
                            Some("verification: missing"),
                            now,
                        )
                    })
                    .await;
            }
        }
        candidates.retain(|(item, k)| {
            if bad.contains(&k.asset) || !has_file.contains(&k.asset) {
                answer.items.push((item.position, ItemOutcome::Changed));
                false
            } else {
                true
            }
        });
        // 3. Each library's items, looked up and sent.
        let mut by_library: HashMap<LibraryId, Vec<(&BatchItem, &FreeSpaceItem)>> = HashMap::new();
        for c in candidates {
            by_library.entry(c.1.library).or_default().push(c);
        }
        for (library, group) in by_library {
            let (db, zone) = self.zones[&library].clone();
            match self
                .send_group(db, &zone, library, &group, &mut answer.retry_after)
                .await?
            {
                Ok(done) => answer.items.extend(done),
                Err(failed) => {
                    let o = match failed {
                        Failed::Busy(ra) => {
                            answer.retry_after = answer.retry_after.max(ra);
                            ItemOutcome::Busy
                        }
                        Failed::SignedOut => ItemOutcome::SignedOut,
                    };
                    answer
                        .items
                        .extend(group.iter().map(|(item, _)| (item.position, o)));
                }
            }
        }
        answer.items.sort_by_key(|(p, _)| *p);
        answer.requests = self.requests() - before;
        Ok(answer)
    }

    /// Steps 3–5 for the items of one library.
    async fn send_group(
        &self,
        db: Database,
        zone: &ZoneId,
        library: LibraryId,
        group: &[(&BatchItem, &FreeSpaceItem)],
        retry_after: &mut Option<u64>,
    ) -> Result<std::result::Result<Vec<(i64, ItemOutcome)>, Failed>> {
        let mut out: Vec<(i64, ItemOutcome)> = Vec::new();
        let names: Vec<&str> = group.iter().map(|(_, k)| k.record_name.as_str()).collect();
        let mut found: Vec<Record> = Vec::with_capacity(names.len());
        for chunk in names.chunks(self.lookup_batch()) {
            match self.api.client.lookup(db, zone, chunk, None).await {
                Ok(r) => found.extend(r),
                Err(e) => return Ok(Err(self.failed(e).await)),
            }
        }
        let mut seen: Vec<Record> = Vec::new();
        let mut targets: Vec<(TrashTarget, i64)> = Vec::new();
        for (item, k) in group {
            let r = found.iter().find(|r| r.record_name == k.record_name);
            let outcome = match r {
                None => ItemOutcome::Gone,
                Some(r)
                    if r.server_error_code.is_some() || r.deleted || r.record_type.is_none() =>
                {
                    ItemOutcome::Gone
                }
                Some(r)
                    if r.int("isDeleted").unwrap_or(0) != 0
                        || r.int("isExpunged").unwrap_or(0) != 0 =>
                {
                    seen.push(r.clone());
                    ItemOutcome::Gone
                }
                Some(r)
                    if r.record_type.as_deref() != Some("CPLAsset")
                        || r.record_change_tag.is_none()
                        || r.record_change_tag != k.change_tag
                        || r.reference("masterRef") != k.master_record.as_deref()
                        || r.int("isHidden").unwrap_or(0) != 0 =>
                {
                    ItemOutcome::Changed
                }
                Some(r) => {
                    targets.push((
                        TrashTarget {
                            record_name: k.record_name.clone(),
                            change_tag: r.record_change_tag.clone().unwrap_or_default(),
                        },
                        item.position,
                    ));
                    continue;
                }
            };
            out.push((item.position, outcome));
        }
        // 4. The write: once, and once more without the records that made
        // an atomic request fail.
        let mut moved: Vec<String> = Vec::new();
        let mut unknown: Vec<(String, i64)> = Vec::new();
        let mut pending = targets;
        for attempt in 0..2 {
            if pending.is_empty() {
                break;
            }
            let send: Vec<TrashTarget> = pending.iter().map(|(t, _)| t.clone()).collect();
            let answer = self
                .api
                .client
                .move_to_recently_deleted(db, zone, &send)
                .await;
            let list = match answer {
                Ok(list) => list,
                Err(e @ (PhotosError::Http(_) | PhotosError::Protocol { .. })) => {
                    // Taken or not: the lookup below tells.
                    tracing::warn!(error = %e, "freeing iCloud space: the answer was lost");
                    unknown.extend(pending.iter().map(|(t, p)| (t.record_name.clone(), *p)));
                    break;
                }
                Err(e) => {
                    let failed = self.failed(e).await;
                    let o = match &failed {
                        Failed::Busy(_) => ItemOutcome::Busy,
                        Failed::SignedOut => ItemOutcome::SignedOut,
                    };
                    out.extend(pending.iter().map(|(_, p)| (*p, o)));
                    if let Failed::Busy(ra) = failed {
                        *retry_after = (*retry_after).max(ra);
                    }
                    pending.clear();
                    break;
                }
            };
            let mut again = Vec::new();
            for ((target, position), (_, outcome)) in pending.iter().zip(list) {
                match outcome {
                    TrashOutcome::Changed {
                        is_deleted: Some(1),
                        ..
                    } => moved.push(target.record_name.clone()),
                    TrashOutcome::Changed { .. } => {
                        unknown.push((target.record_name.clone(), *position));
                    }
                    TrashOutcome::Refused { code, .. }
                        if code == "ATOMIC_ERROR" && attempt == 0 =>
                    {
                        again.push((target.clone(), *position));
                    }
                    TrashOutcome::Refused { code, .. } if busy_code(&code) => {
                        out.push((*position, ItemOutcome::Busy));
                    }
                    TrashOutcome::Refused { code, .. } if code == "ATOMIC_ERROR" => {
                        out.push((*position, ItemOutcome::Busy));
                    }
                    TrashOutcome::Refused { code, .. } if code == "NOT_FOUND" => {
                        out.push((*position, ItemOutcome::Gone));
                    }
                    TrashOutcome::Refused { code, reason } => {
                        tracing::info!(code, reason, "iCloud refused to move an item");
                        out.push((*position, ItemOutcome::Changed));
                    }
                }
            }
            pending = again;
        }
        for (item, k) in group {
            if moved.contains(&k.record_name) {
                out.push((item.position, ItemOutcome::Moved));
            }
        }
        // 5. What moved (and what may have), as iCloud has it now.
        let mut check: Vec<String> = moved.clone();
        check.extend(unknown.iter().map(|(n, _)| n.clone()));
        if !check.is_empty() {
            match self.look_up_with_masters(db, zone, &check).await {
                Ok(records) => {
                    for (name, position) in &unknown {
                        let now_deleted = records.iter().any(|r| {
                            r.record_name == *name && r.int("isDeleted").unwrap_or(0) != 0
                        });
                        out.push((
                            *position,
                            if now_deleted {
                                ItemOutcome::Moved
                            } else {
                                ItemOutcome::Busy
                            },
                        ));
                    }
                    seen.extend(records);
                }
                Err(e) => {
                    // The next sync takes the changes in; what is unknown
                    // is tried again, and its lookup will tell.
                    tracing::warn!(error = %e, "freeing iCloud space: cannot look up what moved");
                    out.extend(unknown.iter().map(|(_, p)| (*p, ItemOutcome::Busy)));
                }
            }
        }
        if !seen.is_empty() {
            self.take_in(library, &seen).await?;
        }
        Ok(Ok(out))
    }

    /// Looks assets up again, and their masters.
    async fn look_up_with_masters(
        &self,
        db: Database,
        zone: &ZoneId,
        names: &[String],
    ) -> std::result::Result<Vec<Record>, PhotosError> {
        let mut out = Vec::new();
        for chunk in names.chunks(self.lookup_batch()) {
            let refs: Vec<&str> = chunk.iter().map(String::as_str).collect();
            let assets = self.api.client.lookup(db, zone, &refs, None).await?;
            let masters: Vec<String> = assets
                .iter()
                .filter_map(|r| r.reference("masterRef").map(str::to_owned))
                .collect();
            out.extend(assets);
            for m in masters.chunks(self.lookup_batch()) {
                let refs: Vec<&str> = m.iter().map(String::as_str).collect();
                out.extend(self.api.client.lookup(db, zone, &refs, None).await?);
            }
        }
        Ok(out)
    }

    /// Takes records into the catalog as a sync would.
    async fn take_in(&self, library: LibraryId, records: &[Record]) -> Result<()> {
        let mut changes = Vec::new();
        for r in records {
            if r.server_error_code.is_some() {
                continue;
            }
            if let Mapped::Change(c) = map_record(r, &self.settings.options.versions) {
                changes.push(c);
            }
        }
        if changes.is_empty() {
            return Ok(());
        }
        let now = icv_catalog::time::now_ms();
        self.engine
            .inner
            .db(move |c| {
                c.writer()?.apply_changes(
                    &ChangeBatch {
                        library,
                        changes: &changes,
                        sync_token: None,
                        run: None,
                        extract_version: EXTRACT_VERSION,
                        enumeration: None,
                    },
                    now,
                )
            })
            .await?;
        Ok(())
    }

    /// Saves the session and lets the account go.
    pub async fn close(mut self) {
        self.closed = true;
        let state = self.api.session_state().await;
        self.engine.save_session(self.account, state).await;
    }
}

impl Drop for FreeSpaceSession {
    fn drop(&mut self) {
        if !self.closed {
            tracing::warn!(
                account = self.account.get(),
                "a free-space session was dropped without saving its cookies"
            );
        }
    }
}
