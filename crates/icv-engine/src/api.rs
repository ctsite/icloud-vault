//! One account's connection to iCloud for one run: every request goes
//! through here, so the account's concurrency limit, throttling and the
//! handling of a rejected session are in one place.
//!
//! * At most `concurrency` requests (CloudKit calls and downloads
//!   together) are in flight.
//! * Throttling (HTTP 429/503 or a throttling code, also inside an HTTP
//!   200 body) pauses every request of the account for `retryAfter` (or a
//!   growing backoff); too many pauses, or any with `stop_on_throttle`,
//!   stop the run.
//! * A rejected session (HTTP 421 and the like) is checked once with
//!   `/validate`, which needs no password; if that fails, or the session is
//!   rejected again, the run stops. Nothing here ever signs in.

use std::collections::BTreeMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use icv_icloud::AuthClient;
use icv_icloud::auth::{Exchange, Observer};
use icv_icloud::drive::{DriveClient, DriveError, DriveRecordsClient};
use icv_icloud::photos::{PhotosClient, PhotosError};
use icv_icloud::shared_albums::{SharedAlbumsClient, SharedAlbumsError};
use serde::Serialize;
use tokio::sync::{OwnedSemaphorePermit, Semaphore};

use crate::error::{EngineError, Result};
use crate::progress::Cancel;

/// How many requests of each kind went out, and their outcomes.
#[derive(Debug, Default)]
pub struct RequestCounter {
    by_step: Mutex<BTreeMap<String, u64>>,
    by_status: Mutex<BTreeMap<u16, u64>>,
    pub bytes: AtomicU64,
}

/// A snapshot of a [`RequestCounter`].
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct RequestCounts {
    pub total: u64,
    pub by_step: BTreeMap<String, u64>,
    pub by_status: BTreeMap<u16, u64>,
    pub bytes_downloaded: u64,
}

impl RequestCounter {
    pub fn observer(self: &Arc<Self>) -> Observer {
        let me = self.clone();
        Arc::new(move |x: &Exchange<'_>| me.record(x.step, x.status.as_u16()))
    }

    fn record(&self, step: &str, status: u16) {
        if let Ok(mut m) = self.by_step.lock() {
            *m.entry(step.to_owned()).or_default() += 1;
        }
        if let Ok(mut m) = self.by_status.lock() {
            *m.entry(status).or_default() += 1;
        }
    }

    pub fn snapshot(&self) -> RequestCounts {
        let by_step = self.by_step.lock().map(|m| m.clone()).unwrap_or_default();
        let by_status = self.by_status.lock().map(|m| m.clone()).unwrap_or_default();
        RequestCounts {
            total: by_step.values().sum(),
            by_step,
            by_status,
            bytes_downloaded: self.bytes.load(Ordering::Relaxed),
        }
    }
}

/// Limits of the connection.
#[derive(Debug, Clone)]
pub(crate) struct ApiLimits {
    pub concurrency: usize,
    pub stop_on_throttle: bool,
    pub max_throttle_waits: u32,
    pub max_throttle_wait: Duration,
}

pub(crate) type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

pub(crate) struct Api {
    pub client: PhotosClient,
    /// iCloud Drive's folder service and its CloudKit container, when the
    /// account backs up its files (and the login offers them).
    pub drive: Option<DriveClient>,
    pub drive_records: Option<DriveRecordsClient>,
    /// The older kind of shared albums (`sharedstreams`), when the account
    /// syncs its shared albums (and the login offers the service).
    pub shared: Option<SharedAlbumsClient>,
    auth: tokio::sync::Mutex<AuthClient>,
    permits: Arc<Semaphore>,
    limits: ApiLimits,
    throttled_until: Mutex<Option<Instant>>,
    /// The same end of the wait on the wall clock (ms since the epoch),
    /// told to `on_wait` each time a wait starts or grows.
    waiting_until: Mutex<Option<i64>>,
    on_wait: Option<Box<dyn Fn(i64) + Send + Sync>>,
    throttle_waits: AtomicU32,
    revalidated: AtomicBool,
    pub counter: Arc<RequestCounter>,
    pub cancel: Cancel,
    /// Set while a person paused the run: no request starts.
    paused: tokio::sync::watch::Receiver<bool>,
    /// Requests under way (holding a permit).
    under_way: Arc<std::sync::atomic::AtomicUsize>,
}

/// A request slot; the request counts as under way while it is held.
#[derive(Debug)]
pub struct RequestPermit {
    _slot: OwnedSemaphorePermit,
    under_way: Arc<std::sync::atomic::AtomicUsize>,
}

impl Drop for RequestPermit {
    fn drop(&mut self) {
        self.under_way.fetch_sub(1, Ordering::SeqCst);
    }
}

impl Api {
    pub fn new(
        client: PhotosClient,
        auth: AuthClient,
        limits: ApiLimits,
        counter: Arc<RequestCounter>,
        cancel: Cancel,
        paused: tokio::sync::watch::Receiver<bool>,
    ) -> Self {
        Self {
            client,
            drive: None,
            drive_records: None,
            shared: None,
            auth: tokio::sync::Mutex::new(auth),
            permits: Arc::new(Semaphore::new(limits.concurrency.max(1))),
            limits,
            throttled_until: Mutex::new(None),
            waiting_until: Mutex::new(None),
            on_wait: None,
            throttle_waits: AtomicU32::new(0),
            revalidated: AtomicBool::new(false),
            counter,
            cancel,
            paused,
            under_way: Arc::new(std::sync::atomic::AtomicUsize::new(0)),
        }
    }

    /// Counts the requests under way in `under_way` (the engine's view of
    /// the run).
    pub fn counting(mut self, under_way: Arc<std::sync::atomic::AtomicUsize>) -> Self {
        self.under_way = under_way;
        self
    }

    /// Tells `f` when Apple's request to slow down makes the run wait: the
    /// end of the wait, in milliseconds since the Unix epoch.
    pub fn on_wait(mut self, f: impl Fn(i64) + Send + Sync + 'static) -> Self {
        self.on_wait = Some(Box::new(f));
        self
    }

    /// Adds iCloud Drive's clients: requests to them share the account's
    /// limits with the photos' (one budget of requests per account).
    pub fn with_drive(mut self, drive: Option<(DriveClient, DriveRecordsClient)>) -> Self {
        if let Some((d, r)) = drive {
            self.drive = Some(d);
            self.drive_records = Some(r);
        }
        self
    }

    /// Adds the client of the older kind of shared albums: its requests
    /// share the account's limits too.
    pub fn with_shared_albums(mut self, shared: Option<SharedAlbumsClient>) -> Self {
        self.shared = shared;
        self
    }

    /// Waits while the run is paused (or until it is cancelled).
    async fn unpaused(&self) -> Result<()> {
        let mut rx = self.paused.clone();
        loop {
            if self.cancel.is_cancelled() {
                return Err(EngineError::Cancelled);
            }
            if !*rx.borrow_and_update() {
                return Ok(());
            }
            tokio::select! {
                r = rx.changed() => if r.is_err() { return Ok(()); },
                () = self.cancel.cancelled() => return Err(EngineError::Cancelled),
            }
        }
    }

    /// The session as it is now, to save.
    pub async fn session_state(&self) -> icv_icloud::SessionState {
        self.auth.lock().await.state()
    }

    /// Waits out a pause (by a person, or for throttling) or a
    /// cancellation, and takes a request slot. A pause that comes while
    /// waiting for the slot is honoured too: once paused, no request starts
    /// after those under way.
    pub async fn permit(&self) -> Result<RequestPermit> {
        loop {
            let slot = self.slot().await?;
            self.under_way.fetch_add(1, Ordering::SeqCst);
            let permit = RequestPermit {
                _slot: slot,
                under_way: self.under_way.clone(),
            };
            if !*self.paused.borrow() {
                return Ok(permit);
            }
        }
    }

    async fn slot(&self) -> Result<OwnedSemaphorePermit> {
        self.unpaused().await?;
        loop {
            if self.cancel.is_cancelled() {
                return Err(EngineError::Cancelled);
            }
            let wait = self
                .throttled_until
                .lock()
                .ok()
                .and_then(|g| *g)
                .and_then(|until| until.checked_duration_since(Instant::now()));
            match wait {
                Some(d) if !d.is_zero() => {
                    tokio::select! {
                        () = tokio::time::sleep(d) => {}
                        () = self.cancel.cancelled() => return Err(EngineError::Cancelled),
                    }
                }
                _ => break,
            }
        }
        tokio::select! {
            p = self.permits.clone().acquire_owned() => {
                p.map_err(|_| EngineError::Cancelled)
            }
            () = self.cancel.cancelled() => Err(EngineError::Cancelled),
        }
    }

    /// Records a throttling answer: pauses the account, or fails when the
    /// run should stop.
    pub fn on_throttle(&self, retry_after: Option<u64>) -> Result<()> {
        let waits = self.throttle_waits.fetch_add(1, Ordering::SeqCst) + 1;
        tracing::warn!(retry_after, waits, "iCloud is throttling requests");
        if self.limits.stop_on_throttle || waits > self.limits.max_throttle_waits {
            return Err(EngineError::Throttled { retry_after });
        }
        let backoff = Duration::from_secs(30u64.saturating_mul(1 << waits.min(6)));
        let wait = retry_after
            .map(Duration::from_secs)
            .unwrap_or(backoff)
            .min(self.limits.max_throttle_wait);
        if let Ok(mut g) = self.throttled_until.lock() {
            let until = Instant::now() + wait;
            *g = Some(g.map_or(until, |old| old.max(until)));
        }
        if !wait.is_zero() {
            let wait_ms = i64::try_from(wait.as_millis()).unwrap_or(i64::MAX);
            let until = icv_catalog::time::now_ms().saturating_add(wait_ms);
            let told = match self.waiting_until.lock() {
                Ok(mut g) => {
                    // A later answer can only make the wait longer.
                    let now = icv_catalog::time::now_ms();
                    let end = match *g {
                        Some(old) if old > now => old.max(until),
                        _ => until,
                    };
                    *g = Some(end);
                    Some(end)
                }
                Err(_) => None,
            };
            if let (Some(end), Some(f)) = (told, &self.on_wait) {
                f(end);
            }
        }
        Ok(())
    }

    /// A rejected session: checks it once with `/validate`.
    pub async fn on_session_rejected(&self) -> Result<()> {
        if self.revalidated.swap(true, Ordering::SeqCst) {
            return Err(EngineError::SessionRejected);
        }
        tracing::warn!("iCloud rejected the session; checking it once");
        let mut auth = self.auth.lock().await;
        match auth.validate().await? {
            Some(login) if login.is_trusted() => Ok(()),
            _ => Err(EngineError::NeedsReauth),
        }
    }

    /// Runs one call to iCloud Drive with the account's rules. A refusal
    /// for want of device consent (HTTP 423, Advanced Data Protection) is
    /// returned as it is, without checking the session: it concerns the
    /// drive only.
    pub async fn call_drive<T: Send>(
        &self,
        f: impl for<'c> Fn(&'c DriveClient) -> BoxFuture<'c, Result<T, DriveError>> + Send + Sync,
    ) -> Result<T> {
        let client = self
            .drive
            .as_ref()
            .ok_or(EngineError::Drive(DriveError::NoService))?;
        loop {
            let permit = self.permit().await?;
            let r = f(client).await;
            drop(permit);
            match r {
                Ok(v) => {
                    self.throttle_waits.store(0, Ordering::SeqCst);
                    return Ok(v);
                }
                Err(DriveError::Throttled { retry_after, .. }) => self.on_throttle(retry_after)?,
                Err(e @ DriveError::ConsentRequired { .. }) => return Err(EngineError::Drive(e)),
                Err(e) if e.is_session_problem() => self.on_session_rejected().await?,
                Err(e) => return Err(EngineError::Drive(e)),
            }
        }
    }

    /// Runs one call to iCloud Drive's CloudKit container with the
    /// account's rules.
    pub async fn call_records<T: Send>(
        &self,
        f: impl for<'c> Fn(&'c DriveRecordsClient) -> BoxFuture<'c, Result<T, DriveError>> + Send + Sync,
    ) -> Result<T> {
        let client = self
            .drive_records
            .as_ref()
            .ok_or(EngineError::Drive(DriveError::NoService))?;
        loop {
            let permit = self.permit().await?;
            let r = f(client).await;
            drop(permit);
            match r {
                Ok(v) => {
                    self.throttle_waits.store(0, Ordering::SeqCst);
                    return Ok(v);
                }
                Err(DriveError::Throttled { retry_after, .. }) => self.on_throttle(retry_after)?,
                Err(e @ DriveError::ConsentRequired { .. }) => return Err(EngineError::Drive(e)),
                Err(e) if e.is_session_problem() => self.on_session_rejected().await?,
                Err(e) => return Err(EngineError::Drive(e)),
            }
        }
    }

    /// Runs one call to the older kind of shared albums with the account's
    /// rules.
    pub async fn call_shared<T: Send>(
        &self,
        f: impl for<'c> Fn(&'c SharedAlbumsClient) -> BoxFuture<'c, Result<T, SharedAlbumsError>>
        + Send
        + Sync,
    ) -> Result<T> {
        let client = self
            .shared
            .as_ref()
            .ok_or(EngineError::SharedAlbums(SharedAlbumsError::NoService))?;
        loop {
            let permit = self.permit().await?;
            let r = f(client).await;
            drop(permit);
            match r {
                Ok(v) => {
                    self.throttle_waits.store(0, Ordering::SeqCst);
                    return Ok(v);
                }
                Err(SharedAlbumsError::Throttled { retry_after, .. }) => {
                    self.on_throttle(retry_after)?;
                }
                Err(e) if e.is_session_problem() => self.on_session_rejected().await?,
                Err(e) => return Err(EngineError::SharedAlbums(e)),
            }
        }
    }

    /// Runs one CloudKit call with the account's rules.
    pub async fn call<T: Send>(
        &self,
        f: impl for<'c> Fn(&'c PhotosClient) -> BoxFuture<'c, Result<T, PhotosError>> + Send + Sync,
    ) -> Result<T> {
        loop {
            let permit = self.permit().await?;
            let r = f(&self.client).await;
            drop(permit);
            match r {
                Ok(v) => {
                    self.throttle_waits.store(0, Ordering::SeqCst);
                    return Ok(v);
                }
                Err(PhotosError::Throttled { retry_after, .. }) => self.on_throttle(retry_after)?,
                Err(e) if e.is_session_problem() => self.on_session_rejected().await?,
                Err(e) => return Err(e.into()),
            }
        }
    }
}
