//! The disks the vault's files are on: how full each is, what the vault's
//! files take on it, how much that grew over the last 30 days and how long
//! the free space lasts at that pace (the capacity forecast); and the
//! notice to the administrators and the owners when a disk runs low.
//!
//! The folders are grouped by the disk (device) that holds them: the
//! allowed backup roots, each account's folders (photos, shared albums,
//! files), the cache and the data folder. What the vault's files take
//! comes from the catalog (the sizes recorded when they were written), not
//! from walking the folders; the rest of what is used on a disk is "other
//! data". The cache's figure is Apple's renditions and the derivatives
//! made here; the faces cut out of photos and the renditions of files of
//! iCloud Drive, which the catalog does not record, count as other data.
//!
//! The forecast is the bytes the vault's files added less those removed,
//! averaged per day over the last 30 days: over fewer while fewer are
//! recorded (the daily figures began with the upgrade that added them,
//! filled in for the 30 days before it; and an account counts from the day
//! it was linked). It needs 7 days and growth. A large first sync raises
//! the average for the 30 days after it; that is intended, as it is what
//! the disk took.
//!
//! A disk is looked at after syncs and every [`StorageOptions::interval`],
//! never because of a request. Each of two thresholds (under 30 days or 5%
//! free; under 7 days) is told once per disk, and again only after the
//! disk was back above it with some margin. What was told is kept by the
//! disk's paths (not its device number, which a restart can change).

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use icv_catalog::time::DAY_MS;
use icv_catalog::{
    Account, AccountId, AccountStatus, STORAGE_DAYS_KEPT, StorageDay, StorageKind, StorageUsage,
    UserId,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::error::ApiResult;
use crate::messages::{self as m, Notice};
use crate::state::AppState;

/// The notification of a disk running low.
pub const RUNNING_LOW: &str = "storage.running_low";
/// The `server_state` key of what was told, by path.
const ALERTS: &str = "storage.alerts";
/// Days the forecast looks back on.
pub const WINDOW_DAYS: i64 = 30;
/// Days it needs before it estimates.
pub const MIN_DAYS: i64 = 7;
/// The thresholds: days left, and the share of the disk free (percent).
const MONTH_DAYS: i64 = 30;
const WEEK_DAYS: i64 = 7;
const LOW_PERCENT: f64 = 5.0;
/// Back above a threshold means past these (so that a disk near one is
/// not told again every time the average moves a little).
const MONTH_REARM_DAYS: i64 = 36;
const WEEK_REARM_DAYS: i64 = 9;
const REARM_PERCENT: f64 = 6.0;

/// How the disks are looked at.
#[derive(Clone)]
pub struct StorageOptions {
    /// How often (besides after syncs).
    pub interval: Duration,
    /// Disks that stand in for the real ones (tests; only debug builds use
    /// it). Set it with [`StorageOptions::use_disk_stand_in`].
    pub stand_in: Option<Arc<DiskStandIn>>,
}

impl Default for StorageOptions {
    fn default() -> Self {
        Self {
            interval: Duration::from_secs(15 * 60),
            stand_in: None,
        }
    }
}

impl StorageOptions {
    /// Reads the disks from `disks` instead of the system. Only debug
    /// builds accept it.
    pub fn use_disk_stand_in(&mut self, disks: Arc<DiskStandIn>) -> Result<(), String> {
        if !cfg!(debug_assertions) {
            return Err("stand-ins for disks are accepted only by debug builds".into());
        }
        self.stand_in = Some(disks);
        Ok(())
    }
}

/// Disks for tests: each path under a mount point is on its disk; any
/// other path is on the default disk, if there is one, else on the real
/// one.
#[derive(Debug, Default)]
pub struct DiskStandIn {
    mounts: Mutex<Vec<(PathBuf, Probe)>>,
    default: Mutex<Option<Probe>>,
}

impl DiskStandIn {
    /// Every path on one disk of `total` bytes with `free` free.
    pub fn one(total: u64, free: u64) -> Self {
        let s = Self::default();
        *s.default.lock().unwrap_or_else(PoisonError::into_inner) = Some(Probe {
            device: 1,
            total,
            free,
        });
        s
    }

    /// Mounts (or changes) a disk at `path`.
    pub fn mount(&self, path: impl Into<PathBuf>, device: u64, total: u64, free: u64) {
        let path = path.into();
        let mut m = self.mounts.lock().unwrap_or_else(PoisonError::into_inner);
        m.retain(|(p, _)| *p != path);
        m.push((
            path,
            Probe {
                device,
                total,
                free,
            },
        ));
    }

    /// Changes the free bytes of every mount of `device`.
    pub fn set_free(&self, device: u64, free: u64) {
        let mut m = self.mounts.lock().unwrap_or_else(PoisonError::into_inner);
        for (_, p) in m.iter_mut().filter(|(_, p)| p.device == device) {
            p.free = free;
        }
        let mut d = self.default.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(p) = d.as_mut().filter(|p| p.device == device) {
            p.free = free;
        }
    }

    fn probe(&self, path: &Path) -> Option<Probe> {
        let m = self.mounts.lock().unwrap_or_else(PoisonError::into_inner);
        m.iter()
            .filter(|(p, _)| path.starts_with(p))
            .max_by_key(|(p, _)| p.components().count())
            .map(|(_, d)| *d)
            .or_else(|| *self.default.lock().unwrap_or_else(PoisonError::into_inner))
    }
}

/// The disk a path is on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Probe {
    device: u64,
    total: u64,
    free: u64,
}

/// The disk holding `path` (or its nearest existing parent).
fn probe(opts: &StorageOptions, path: &Path) -> Option<Probe> {
    if let Some(s) = &opts.stand_in
        && let Some(p) = s.probe(path)
    {
        return Some(p);
    }
    let mut p = path.to_path_buf();
    while !p.exists() {
        if !p.pop() {
            return None;
        }
    }
    #[cfg(unix)]
    {
        let device = rustix::fs::stat(&p).ok()?.st_dev;
        let (total, free) = crate::backup::disk_bytes(&p)?;
        #[allow(clippy::useless_conversion)]
        Some(Probe {
            device: u64::try_from(device).unwrap_or(0),
            total,
            free,
        })
    }
    #[cfg(not(unix))]
    {
        None
    }
}

/// What a path on a disk is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum PathRole {
    /// An allowed backup root.
    Root,
    /// An account's folder outside the roots.
    AccountFolder,
    Cache,
    /// The data folder (the catalog, settings, backups before upgrades).
    Data,
}

impl PathRole {
    pub fn word(self) -> &'static str {
        match self {
            Self::Root => "root",
            Self::AccountFolder => "account_folder",
            Self::Cache => "cache",
            Self::Data => "data",
        }
    }
}

/// How long a disk's free space lasts at the recent pace.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Forecast {
    /// Whole days until it is full.
    Estimate { days: i64, daily_bytes: i64 },
    /// Fewer than [`MIN_DAYS`] days recorded: this many more are needed.
    Insufficient { days_until_estimate: i64 },
    /// It did not grow (the average is zero or less).
    NoGrowth { daily_bytes: i64 },
}

impl Forecast {
    /// The forecast of a disk with `free` bytes that grew by `net` bytes
    /// over `basis_days` days.
    pub fn of(net: i64, basis_days: i64, free: u64) -> Self {
        let basis = basis_days.clamp(1, WINDOW_DAYS);
        if basis < MIN_DAYS {
            return Self::Insufficient {
                days_until_estimate: MIN_DAYS - basis,
            };
        }
        // Rounded to the nearest byte.
        let daily = (net + net.signum() * basis / 2) / basis;
        if daily <= 0 {
            return Self::NoGrowth { daily_bytes: daily };
        }
        let days = i64::try_from(free / daily.unsigned_abs()).unwrap_or(i64::MAX);
        Self::Estimate {
            days,
            daily_bytes: daily,
        }
    }

    pub fn days(&self) -> Option<i64> {
        match self {
            Self::Estimate { days, .. } => Some(*days),
            _ => None,
        }
    }
}

/// Bytes of the vault's files by kind.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Kinds {
    pub photos: i64,
    pub shared_albums: i64,
    pub files: i64,
    pub cache: i64,
}

impl Kinds {
    fn slot(&mut self, kind: StorageKind) -> &mut i64 {
        match kind {
            StorageKind::Originals => &mut self.photos,
            StorageKind::SharedAlbums => &mut self.shared_albums,
            StorageKind::Drive => &mut self.files,
            StorageKind::Cache => &mut self.cache,
        }
    }

    pub fn total(&self) -> i64 {
        self.photos + self.shared_albums + self.files + self.cache
    }

    /// What a person's backup takes: the cache left out.
    pub fn backup(&self) -> i64 {
        self.photos + self.shared_albums + self.files
    }
}

/// An account's share of a disk.
#[derive(Debug, Clone)]
pub struct DiskAccount {
    pub account: AccountId,
    pub name: String,
    pub owner: Option<UserId>,
    pub disabled: bool,
    /// The folders of these kinds are on the disk (the cache: the cache
    /// is).
    pub here: [bool; 4],
    /// Bytes of the kinds on the disk (0 for the others).
    pub bytes: Kinds,
    /// Each day's growth of those kinds, oldest first ([`WINDOW_DAYS`]).
    pub growth: Vec<i64>,
}

impl DiskAccount {
    fn is_here(&self, kind: StorageKind) -> bool {
        self.here[kind_index(kind)]
    }

    /// One of its folders (photos, shared albums, files) is on the disk.
    pub fn has_folder(&self) -> bool {
        self.is_here(StorageKind::Originals)
            || self.is_here(StorageKind::SharedAlbums)
            || self.is_here(StorageKind::Drive)
    }

    pub fn photos_here(&self) -> bool {
        self.is_here(StorageKind::Originals)
    }

    pub fn shared_albums_here(&self) -> bool {
        self.is_here(StorageKind::SharedAlbums)
    }

    pub fn files_here(&self) -> bool {
        self.is_here(StorageKind::Drive)
    }
}

fn kind_index(kind: StorageKind) -> usize {
    match kind {
        StorageKind::Originals => 0,
        StorageKind::SharedAlbums => 1,
        StorageKind::Drive => 2,
        StorageKind::Cache => 3,
    }
}

/// A disk and what is on it.
#[derive(Debug, Clone)]
pub struct Disk {
    /// The roots, the cache, the data folder and the accounts' folders
    /// outside the roots on it, in that order.
    pub paths: Vec<(String, PathRole)>,
    pub total: u64,
    pub free: u64,
    pub bytes: Kinds,
    /// What emptying the trash of its accounts would free on it (each kind
    /// of file where that kind is kept); 0 when not asked for.
    pub trash: i64,
    /// Each day's growth of the vault's files on it, oldest first.
    pub growth: Vec<i64>,
    /// The days the forecast averages over (1 to [`WINDOW_DAYS`]).
    pub basis_days: i64,
    pub forecast: Forecast,
    /// Accounts with a folder on it or bytes of the cache on it, by name.
    pub accounts: Vec<DiskAccount>,
    /// Accounts (and their names) whose last sync stopped because a disk
    /// was full, this one the fullest of those they write to.
    pub full: Vec<(AccountId, String)>,
}

impl Disk {
    pub fn used(&self) -> u64 {
        self.total.saturating_sub(self.free)
    }

    /// What is used besides the vault's files (never below 0).
    pub fn other(&self) -> u64 {
        self.used()
            .saturating_sub(u64::try_from(self.bytes.total()).unwrap_or(0))
    }

    /// The share of the disk free, in percent (100 when its size is not
    /// known).
    pub fn free_percent(&self) -> f64 {
        if self.total == 0 {
            100.0
        } else {
            self.free as f64 * 100.0 / self.total as f64
        }
    }

    /// `full`, `urgent` (under 7 days), `low` (under 30 days or 5% free)
    /// or `ok`.
    pub fn state(&self) -> &'static str {
        let days = self.forecast.days();
        if !self.full.is_empty() {
            "full"
        } else if days.is_some_and(|d| d < WEEK_DAYS) {
            "urgent"
        } else if days.is_some_and(|d| d < MONTH_DAYS) || self.free_percent() < LOW_PERCENT {
            "low"
        } else {
            "ok"
        }
    }

    /// The disk's first path, to name it by.
    pub fn path(&self) -> &str {
        self.paths.first().map_or("", |(p, _)| p.as_str())
    }
}

/// The disks, as of a day.
#[derive(Debug, Clone)]
pub struct Disks {
    /// Days since 1970-01-01 (UTC).
    pub today: i64,
    pub disks: Vec<Disk>,
    /// The allowed backup roots.
    pub roots: Vec<PathBuf>,
    /// Every account, and what its files take.
    pub accounts: Vec<Account>,
    pub usage: HashMap<AccountId, StorageUsage>,
}

/// Everything the grouping needs from the catalog and the settings.
struct Inputs {
    today: i64,
    roots: Vec<PathBuf>,
    cache: PathBuf,
    data: PathBuf,
    accounts: Vec<Account>,
    usage: HashMap<AccountId, StorageUsage>,
    days: Vec<StorageDay>,
    since: Option<i64>,
}

/// The disks now; with `trash`, what the trash takes on each (which takes
/// longer to sum up), otherwise 0.
pub(crate) async fn disks(state: &AppState, trash: bool) -> ApiResult<Disks> {
    let roots = crate::routes::vault::roots(state).await?;
    let today = state.now_ms().div_euclid(DAY_MS);
    let from = today - (WINDOW_DAYS - 1);
    let (accounts, usage, days, since) = state
        .db(move |c| {
            c.reader()?.consistent(|r| {
                Ok((
                    r.accounts()?,
                    r.storage_usage(trash)?,
                    r.storage_days(from)?,
                    r.storage_since_day()?,
                ))
            })
        })
        .await?;
    let inputs = Inputs {
        today,
        roots,
        cache: state.engine().config().cache_dir.clone(),
        data: state.options().data_dir.clone(),
        accounts,
        usage,
        days,
        since,
    };
    let opts = state.options().storage.clone();
    Ok(tokio::task::spawn_blocking(move || group(&opts, inputs)).await?)
}

/// A disk being put together.
struct Building {
    probe: Probe,
    paths: BTreeSet<(PathRole, String)>,
    bytes: Kinds,
    trash: i64,
    growth: Vec<i64>,
    accounts: BTreeMap<AccountId, DiskAccount>,
    /// The first day any of its accounts counts from.
    since: Option<i64>,
    full: Vec<(AccountId, String)>,
}

/// Groups the folders by disk and adds up what is on each.
fn group(opts: &StorageOptions, x: Inputs) -> Disks {
    let window = usize::try_from(WINDOW_DAYS).unwrap_or(30);
    let from = x.today - (WINDOW_DAYS - 1);
    let mut probes: HashMap<PathBuf, Option<Probe>> = HashMap::new();
    let mut probe_of = |p: &Path| -> Option<Probe> {
        *probes
            .entry(p.to_path_buf())
            .or_insert_with(|| probe(opts, p))
    };
    let mut disks: BTreeMap<u64, Building> = BTreeMap::new();
    let mut disk_of = |p: Probe| -> u64 {
        disks.entry(p.device).or_insert_with(|| Building {
            probe: p,
            paths: BTreeSet::new(),
            bytes: Kinds::default(),
            trash: 0,
            growth: vec![0; window],
            accounts: BTreeMap::new(),
            since: None,
            full: Vec::new(),
        });
        p.device
    };
    let mut listed: Vec<(u64, PathRole, String)> = Vec::new();
    let mut root_disks: Vec<(&Path, u64)> = Vec::new();
    for root in &x.roots {
        if let Some(p) = probe_of(root) {
            let disk = disk_of(p);
            listed.push((disk, PathRole::Root, display(root)));
            root_disks.push((root, disk));
        }
    }
    let cache_disk = probe_of(&x.cache).map(&mut disk_of);
    if let Some(d) = cache_disk {
        listed.push((d, PathRole::Cache, display(&x.cache)));
    }
    if let Some(p) = probe_of(&x.data) {
        listed.push((disk_of(p), PathRole::Data, display(&x.data)));
    }
    // Where each account's kinds are.
    let mut placed: HashMap<AccountId, [Option<u64>; 4]> = HashMap::new();
    for a in &x.accounts {
        let photos = PathBuf::from(&a.backup_dir);
        let shared = a.shared_albums_dir().map(PathBuf::from);
        let files = a.files_dir.as_deref().map(PathBuf::from);
        let photos_disk = probe_of(&photos).map(&mut disk_of);
        let shared_disk = match &shared {
            Some(s) => probe_of(s).map(&mut disk_of),
            None => None,
        };
        let files_disk = match &files {
            Some(f) => probe_of(f).map(&mut disk_of),
            None => None,
        };
        // A folder outside the roots (or under one, on a disk of its own)
        // is listed by the account folder (or itself, with the older
        // layout).
        for (folder, disk) in [
            (Some(&photos), photos_disk),
            (shared.as_ref(), shared_disk),
            (files.as_ref(), files_disk),
        ] {
            let (Some(folder), Some(disk)) = (folder, disk) else {
                continue;
            };
            if root_disks
                .iter()
                .any(|(r, d)| *d == disk && folder.starts_with(r))
            {
                continue;
            }
            let shown = a
                .base_dir
                .as_deref()
                .map(PathBuf::from)
                .filter(|b| folder.starts_with(b))
                .unwrap_or_else(|| folder.clone());
            listed.push((disk, PathRole::AccountFolder, display(&shown)));
        }
        placed.insert(
            a.id,
            [
                photos_disk,
                // Without folders of their own (the older layout), shared
                // albums and files are counted with the photos.
                shared_disk.or(photos_disk),
                files_disk.or(photos_disk),
                cache_disk,
            ],
        );
    }
    for (disk, role, path) in listed {
        if let Some(b) = disks.get_mut(&disk) {
            b.paths.insert((role, path));
        }
    }
    let global_since = x.since.unwrap_or(x.today);
    for a in &x.accounts {
        let Some(at) = placed.get(&a.id) else {
            continue;
        };
        let usage = x.usage.get(&a.id).copied().unwrap_or_default();
        let linked = a.created_at.div_euclid(DAY_MS).max(global_since);
        let full = a.enabled
            && a.status == AccountStatus::Error
            && a.status_code.as_deref() == Some("sync.disk_full");
        // The sync does not say which disk was full: the one of those it
        // writes to with the least free.
        if full
            && let Some(device) = at
                .iter()
                .flatten()
                .filter_map(|d| disks.get(d).map(|b| (b.probe.free, *d)))
                .min()
                .map(|(_, d)| d)
            && let Some(b) = disks.get_mut(&device)
        {
            b.full.push((a.id, a.display_name.clone()));
        }
        for kind in StorageKind::ALL {
            let Some(device) = at[kind_index(*kind)] else {
                continue;
            };
            let Some(b) = disks.get_mut(&device) else {
                continue;
            };
            let bytes = usage.get(*kind);
            let folder = *kind != StorageKind::Cache;
            if !folder && bytes == 0 {
                continue;
            }
            *b.bytes.slot(*kind) += bytes;
            b.trash += usage.trash.get(*kind);
            b.since = Some(b.since.map_or(linked, |s| s.min(linked)));
            let entry = b.accounts.entry(a.id).or_insert_with(|| DiskAccount {
                account: a.id,
                name: a.display_name.clone(),
                owner: a.owner,
                disabled: !a.enabled,
                here: [false; 4],
                bytes: Kinds::default(),
                growth: vec![0; window],
            });
            entry.here[kind_index(*kind)] = true;
            *entry.bytes.slot(*kind) += bytes;
        }
    }
    for d in &x.days {
        if d.day < from || d.day > x.today {
            continue;
        }
        let Some(device) = placed.get(&d.account).and_then(|p| p[kind_index(d.kind)]) else {
            continue;
        };
        let Some(b) = disks.get_mut(&device) else {
            continue;
        };
        let i = usize::try_from(d.day - from).unwrap_or(0);
        b.growth[i] += d.net();
        if let Some(a) = b.accounts.get_mut(&d.account) {
            a.growth[i] += d.net();
        }
    }
    let mut out: Vec<Disk> = disks
        .into_values()
        .filter(|b| !b.paths.is_empty() || !b.accounts.is_empty())
        .map(|b| {
            let since = b.since.unwrap_or(global_since).max(from);
            let basis_days = (x.today - since + 1).clamp(1, WINDOW_DAYS);
            let net: i64 = b.growth.iter().sum();
            let mut accounts: Vec<DiskAccount> = b.accounts.into_values().collect();
            accounts.sort_by(|p, q| p.name.cmp(&q.name).then(p.account.cmp(&q.account)));
            Disk {
                paths: b.paths.into_iter().map(|(role, p)| (p, role)).collect(),
                total: b.probe.total,
                free: b.probe.free,
                bytes: b.bytes,
                trash: b.trash,
                forecast: Forecast::of(net, basis_days, b.probe.free),
                growth: b.growth,
                basis_days,
                accounts,
                full: b.full,
            }
        })
        .collect();
    out.sort_by(|p, q| {
        let key = |d: &Disk| d.paths.first().map(|(p, r)| (*r, p.clone()));
        key(p).cmp(&key(q))
    });
    Disks {
        today: x.today,
        disks: out,
        roots: x.roots,
        accounts: x.accounts,
        usage: x.usage,
    }
}

fn display(p: &Path) -> String {
    p.display().to_string()
}

/// What was told about the disks.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
struct Alerts {
    /// By path: the thresholds a disk holding it was told of.
    #[serde(default)]
    paths: BTreeMap<String, Told>,
    /// Disks under 7 days at the last look.
    #[serde(default)]
    urgent: Vec<UrgentDisk>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
struct Told {
    #[serde(default)]
    month: bool,
    #[serde(default)]
    week: bool,
}

/// A disk under 7 days at the last look.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UrgentDisk {
    pub paths: Vec<String>,
    pub days: i64,
}

/// The disks under 7 days at the last look (for the overview).
pub(crate) async fn urgent(state: &AppState) -> Vec<UrgentDisk> {
    state
        .db(|c| c.reader()?.server_state::<Alerts>(ALERTS))
        .await
        .ok()
        .flatten()
        .map(|a| a.urgent)
        .unwrap_or_default()
}

/// Which threshold a notice is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Threshold {
    /// Under 30 days, or under 5% free.
    Month,
    /// Under 7 days.
    Week,
}

impl Threshold {
    fn word(self) -> &'static str {
        match self {
            Self::Month => "month",
            Self::Week => "week",
        }
    }
}

/// Wakes the loop (after a sync).
pub(crate) fn nudge(state: &AppState) {
    state.inner.storage_wake.notify_one();
}

/// Looks at the disks after syncs and every so often; prunes the daily
/// figures once a day.
pub(crate) async fn run(state: AppState) {
    let stop = state.inner.stop.clone();
    let mut pruned: Option<i64> = None;
    loop {
        if stop.is_cancelled() {
            return;
        }
        if let Err(e) = check(&state).await {
            tracing::warn!(error = ?e, "looking at the disks failed");
        }
        let today = state.now_ms().div_euclid(DAY_MS);
        if pruned != Some(today) {
            let before = today - STORAGE_DAYS_KEPT;
            match state
                .db(move |c| c.writer()?.prune_storage_days(before))
                .await
            {
                Ok(_) => pruned = Some(today),
                Err(e) => tracing::warn!(error = ?e, "pruning the daily storage figures failed"),
            }
        }
        tokio::select! {
            () = stop.cancelled() => return,
            () = state.inner.storage_wake.notified() => {}
            () = tokio::time::sleep(state.options().storage.interval) => {}
        }
    }
}

/// Where a disk stands against the thresholds.
struct Level {
    under_week: bool,
    under_month: bool,
    rearm_week: bool,
    rearm_month: bool,
}

impl Level {
    fn of(d: &Disk) -> Self {
        let days = d.forecast.days();
        let pct = d.free_percent();
        let under = |n: i64| days.is_some_and(|d| d < n);
        Self {
            under_week: under(WEEK_DAYS),
            under_month: under(MONTH_DAYS) || pct < LOW_PERCENT,
            rearm_week: !under(WEEK_REARM_DAYS),
            rearm_month: !under(MONTH_REARM_DAYS) && pct >= REARM_PERCENT,
        }
    }
}

/// Looks at the disks: tells of those that crossed a threshold, and puts
/// away the notices of those back above it.
async fn check(state: &AppState) -> ApiResult<()> {
    let now_disks = disks(state, false).await?;
    let before: Alerts = state
        .db(|c| c.reader()?.server_state::<Alerts>(ALERTS))
        .await?
        .unwrap_or_default();
    let mut after = Alerts::default();
    let mut tell: Vec<(&Disk, Threshold)> = Vec::new();
    let mut settle: Vec<String> = Vec::new();
    for d in &now_disks.disks {
        let keys: Vec<String> = d.paths.iter().map(|(p, _)| p.clone()).collect();
        // Every disk has a path (a folder of its own at least); without
        // one there would be nothing to remember it by.
        if keys.is_empty() {
            continue;
        }
        let was = keys
            .iter()
            .filter_map(|k| before.paths.get(k))
            .fold(Told::default(), |a, t| Told {
                month: a.month || t.month,
                week: a.week || t.week,
            });
        let level = Level::of(d);
        let mut now = was;
        if level.under_week && !was.week {
            tell.push((d, Threshold::Week));
            now = Told {
                month: true,
                week: true,
            };
        } else if level.under_month && !was.month {
            tell.push((d, Threshold::Month));
            now.month = true;
        }
        if was.week && level.rearm_week {
            now.week = false;
            settle.extend(keys.iter().cloned());
        }
        if was.month && level.rearm_month {
            now.month = false;
        }
        if now != Told::default() {
            for k in &keys {
                after.paths.insert(k.clone(), now);
            }
        }
        if let Some(days) = d.forecast.days().filter(|n| *n < WEEK_DAYS) {
            after.urgent.push(UrgentDisk { paths: keys, days });
        }
    }
    if !tell.is_empty() {
        send(state, &now_disks, &tell).await?;
    }
    if !settle.is_empty() {
        let now = state.now_ms();
        let settled = state
            .db(move |c| {
                let mut w = c.writer()?;
                let mut out = Vec::new();
                for p in settle {
                    out.extend(w.settle_notifications(
                        RUNNING_LOW,
                        &json!({ "path": p, "threshold": "week" }),
                        now,
                    )?);
                }
                Ok(out)
            })
            .await?;
        crate::notify::republish(state, settled).await;
    }
    if after != before {
        let now = state.now_ms();
        state
            .db(move |c| c.writer()?.set_server_state(ALERTS, &after, now))
            .await?;
    }
    Ok(())
}

/// How a notice reads: the days left in its title (under
/// [`MONTH_DAYS`]), or the share free (for owners, only that the disk is
/// almost full) and, when there is one, the estimate in its body.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Reading {
    /// Days left in the title.
    Days,
    /// The share free in the title, the estimate in the body.
    PercentGrowing,
    /// The share free in the title, no estimate.
    PercentStill,
}

/// The title of a notice, and how its body reads. With `share`, a title
/// that is not about days gives the share free; without, only that the
/// disk is almost full. Owners who are not administrators get the free
/// bytes: with the share free, those would give the disk's size and how
/// much of it is used, and so what other people's accounts take.
fn titled(d: &Disk, share: bool) -> (Notice, Reading) {
    let days = d.forecast.days();
    let (mut n, reading) = match days {
        Some(days) if days < MONTH_DAYS => {
            let title = match days {
                0 => m::NOTE_STORAGE_TODAY_TITLE,
                1 => m::NOTE_STORAGE_ONE_DAY_TITLE,
                _ => m::NOTE_STORAGE_DAYS_TITLE,
            };
            (Notice::new(title, None), Reading::Days)
        }
        _ => (
            if share {
                Notice::new(m::NOTE_STORAGE_PERCENT_TITLE, None)
                    .arg("percent", d.free_percent().floor() as i64)
            } else {
                Notice::new(m::NOTE_STORAGE_ALMOST_FULL_TITLE, None)
            },
            if days.is_some() {
                Reading::PercentGrowing
            } else {
                Reading::PercentStill
            },
        ),
    };
    if let Forecast::Estimate { days, daily_bytes } = d.forecast {
        n = n.arg("days", days).arg("dailyBytes", daily_bytes);
    }
    (n, reading)
}

/// The notice for administrators.
fn for_administrators(d: &Disk, t: Threshold) -> Notice {
    let (mut n, reading) = titled(d, true);
    let body = match reading {
        Reading::Days => m::NOTE_STORAGE_ADMIN_BODY,
        Reading::PercentGrowing => m::NOTE_STORAGE_ADMIN_PERCENT_BODY,
        Reading::PercentStill => m::NOTE_STORAGE_ADMIN_STILL_BODY,
    };
    n.body = Some(body.text().to_owned());
    let paths: Vec<&str> = d.paths.iter().map(|(p, _)| p.as_str()).collect();
    common_args(n, d, t, "administrators", &paths)
}

/// The notice for an owner whose accounts `mine` have folders on the
/// disk, named by `paths` (those the owner is shown, see [`shown_paths`]):
/// the free bytes, the estimate and the owner's own usage, never the
/// disk's size, what is used on it or the share free.
fn for_owner(d: &Disk, t: Threshold, mine: &[&DiskAccount], paths: &[&str]) -> Notice {
    let one = mine.len() == 1;
    let (mut n, reading) = titled(d, false);
    let body = match (one, reading) {
        (true, Reading::Days) => m::NOTE_STORAGE_OWNER_BODY,
        (true, Reading::PercentGrowing) => m::NOTE_STORAGE_OWNER_PERCENT_BODY,
        (true, Reading::PercentStill) => m::NOTE_STORAGE_OWNER_STILL_BODY,
        (false, Reading::Days) => m::NOTE_STORAGE_OWNER_MANY_BODY,
        (false, Reading::PercentGrowing) => m::NOTE_STORAGE_OWNER_MANY_PERCENT_BODY,
        (false, Reading::PercentStill) => m::NOTE_STORAGE_OWNER_MANY_STILL_BODY,
    };
    n.body = Some(body.text().to_owned());
    let mut n = common_args(n, d, t, "owner", paths);
    let used: i64 = mine.iter().map(|a| a.bytes.backup()).sum();
    if one {
        n = n.arg("account", mine[0].name.as_str());
    }
    n.arg("count", mine.len()).arg("usedBytes", used).arg(
        "accounts",
        Value::Array(
            mine.iter()
                .map(|a| {
                    json!({
                        "id": a.account.to_string(),
                        "name": a.name,
                        "usedBytes": a.bytes.backup(),
                    })
                })
                .collect(),
        ),
    )
}

fn common_args(n: Notice, d: &Disk, t: Threshold, audience: &str, paths: &[&str]) -> Notice {
    n.arg("audience", audience)
        .arg("threshold", t.word())
        .arg("path", paths.first().copied().unwrap_or(""))
        .arg(
            "paths",
            Value::Array(paths.iter().map(|p| Value::from(*p)).collect()),
        )
        .arg("freeBytes", d.free)
}

/// The paths a person is shown for an account's `folders` on disk `d`:
/// the backup root on that disk each is under or, only to its owner, the
/// folder itself (by the account folder when it is in one). A path is
/// always one of the disk's.
pub(crate) fn shown_paths(
    d: &Disk,
    account: &Account,
    folders: &[PathBuf],
    owner: bool,
    out: &mut BTreeSet<String>,
) {
    let roots = d
        .paths
        .iter()
        .filter(|(_, role)| *role == PathRole::Root)
        .map(|(p, _)| Path::new(p));
    for f in folders {
        match roots.clone().find(|r| f.starts_with(r)) {
            Some(r) => {
                out.insert(r.display().to_string());
            }
            None if owner => {
                let shown = account
                    .base_dir
                    .as_deref()
                    .map(PathBuf::from)
                    .filter(|b| f.starts_with(b))
                    .unwrap_or_else(|| f.clone());
                out.insert(shown.display().to_string());
            }
            None => {}
        }
    }
}

/// The folders of `a` on the disk: its photos, shared albums and files,
/// those of `kinds` (photos, shared albums, files) only.
pub(crate) fn folders_here(account: &Account, a: &DiskAccount, kinds: [bool; 3]) -> Vec<PathBuf> {
    let mut out = Vec::new();
    if kinds[0] && a.photos_here() {
        out.push(PathBuf::from(&account.backup_dir));
    }
    if kinds[1]
        && a.shared_albums_here()
        && let Some(dir) = account.shared_albums_dir()
    {
        out.push(PathBuf::from(dir));
    }
    if kinds[2]
        && a.files_here()
        && let Some(dir) = &account.files_dir
    {
        out.push(PathBuf::from(dir));
    }
    out
}

/// Tells the administrators (the full figures) and each other owner of an
/// account with a folder on the disk (their accounts and paths only).
async fn send(state: &AppState, all: &Disks, tell: &[(&Disk, Threshold)]) -> ApiResult<()> {
    let users = state.db(|c| c.reader()?.users()).await?;
    let admins: Vec<UserId> = users
        .iter()
        .filter(|u| !u.disabled && u.role.is_admin())
        .map(|u| u.id)
        .collect();
    let mut out: Vec<(UserId, Value)> = Vec::new();
    for (d, t) in tell {
        let notice = for_administrators(d, *t).to_value();
        out.extend(admins.iter().map(|u| (*u, notice.clone())));
        let mut by_owner: BTreeMap<UserId, Vec<&DiskAccount>> = BTreeMap::new();
        for a in d.accounts.iter().filter(|a| a.has_folder()) {
            if let Some(o) = a.owner {
                by_owner.entry(o).or_default().push(a);
            }
        }
        for (owner, mine) in by_owner {
            let told = users
                .iter()
                .find(|u| u.id == owner)
                .is_some_and(|u| !u.disabled && !u.role.is_admin());
            if !told {
                continue;
            }
            let mut paths = BTreeSet::new();
            for a in &mine {
                if let Some(acct) = all.accounts.iter().find(|x| x.id == a.account) {
                    let folders = folders_here(acct, a, [true; 3]);
                    shown_paths(d, acct, &folders, true, &mut paths);
                }
            }
            let paths: Vec<&str> = paths.iter().map(String::as_str).collect();
            out.push((owner, for_owner(d, *t, &mine, &paths).to_value()));
        }
    }
    let now = state.now_ms();
    state
        .db(move |c| {
            let mut w = c.writer()?;
            for (user, payload) in &out {
                w.notify_user(*user, RUNNING_LOW, "warning", payload, now)?;
            }
            Ok(())
        })
        .await?;
    Ok(())
}

/// What a stored `storage.running_low` says about whom it is for and
/// which threshold: (`administrators` or `owner`, `month` or `week`).
pub(crate) fn audience_of(args: &serde_json::Map<String, Value>) -> (&str, &str) {
    (
        args.get("audience")
            .and_then(Value::as_str)
            .unwrap_or("administrators"),
        args.get("threshold")
            .and_then(Value::as_str)
            .unwrap_or("month"),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_forecast_needs_seven_days_and_growth() {
        assert_eq!(
            Forecast::of(1_000, 1, 10_000),
            Forecast::Insufficient {
                days_until_estimate: 6
            }
        );
        assert_eq!(
            Forecast::of(1_000, 6, 10_000),
            Forecast::Insufficient {
                days_until_estimate: 1
            }
        );
        assert_eq!(
            Forecast::of(0, 30, 10_000),
            Forecast::NoGrowth { daily_bytes: 0 }
        );
        assert_eq!(
            Forecast::of(-3_000, 30, 10_000),
            Forecast::NoGrowth { daily_bytes: -100 }
        );
        // 7,000 bytes over 7 days: 1,000 a day; 10,500 free last 10 days.
        assert_eq!(
            Forecast::of(7_000, 7, 10_500),
            Forecast::Estimate {
                days: 10,
                daily_bytes: 1_000
            }
        );
        // The average is rounded, the days rounded down.
        assert_eq!(
            Forecast::of(3_000_000_015, 30, 4_000_000_000),
            Forecast::Estimate {
                days: 39,
                daily_bytes: 100_000_001
            }
        );
        // More than 30 days counts as 30.
        assert_eq!(
            Forecast::of(60_000, 45, 20_000),
            Forecast::Estimate {
                days: 10,
                daily_bytes: 2_000
            }
        );
    }

    fn disk(total: u64, free: u64, forecast: Forecast) -> Disk {
        Disk {
            paths: vec![("/icloud".into(), PathRole::Root)],
            total,
            free,
            bytes: Kinds::default(),
            trash: 0,
            growth: vec![0; 30],
            basis_days: 30,
            forecast,
            accounts: Vec::new(),
            full: Vec::new(),
        }
    }

    #[test]
    fn the_thresholds_and_their_margins() {
        let days = |n| Forecast::Estimate {
            days: n,
            daily_bytes: 1,
        };
        let l = Level::of(&disk(100, 50, days(6)));
        assert!(l.under_week && l.under_month && !l.rearm_week && !l.rearm_month);
        let l = Level::of(&disk(100, 50, days(8)));
        assert!(!l.under_week && l.under_month && !l.rearm_week);
        let l = Level::of(&disk(100, 50, days(29)));
        assert!(!l.under_week && l.under_month && l.rearm_week && !l.rearm_month);
        let l = Level::of(&disk(100, 50, days(33)));
        assert!(!l.under_month && !l.rearm_month);
        let l = Level::of(&disk(100, 50, days(36)));
        assert!(!l.under_month && l.rearm_month);
        // Under 5% free, whatever the forecast.
        let l = Level::of(&disk(100, 4, Forecast::NoGrowth { daily_bytes: 0 }));
        assert!(!l.under_week && l.under_month && l.rearm_week && !l.rearm_month);
        let l = Level::of(&disk(
            100,
            5,
            Forecast::Insufficient {
                days_until_estimate: 3,
            },
        ));
        assert!(!l.under_month && !l.rearm_month);
        assert_eq!(disk(100, 4, days(300)).state(), "low");
        assert_eq!(disk(100, 50, days(3)).state(), "urgent");
        assert_eq!(disk(100, 50, days(300)).state(), "ok");
    }

    #[test]
    fn other_data_is_what_the_vault_does_not_account_for() {
        let mut d = disk(1_000, 400, Forecast::NoGrowth { daily_bytes: 0 });
        d.bytes = Kinds {
            photos: 300,
            shared_albums: 50,
            files: 100,
            cache: 50,
        };
        assert_eq!(d.used(), 600);
        assert_eq!(d.other(), 100);
        // Never below zero (sizes recorded larger than on the disk).
        d.bytes.photos = 900;
        assert_eq!(d.other(), 0);
    }

    #[test]
    fn a_notice_says_the_days_or_the_share_free_and_then_the_estimate() {
        let estimate = |days| Forecast::Estimate {
            days,
            daily_bytes: 7,
        };
        let args = |n: &Notice| n.to_value()["args"].clone();
        // Under 30 days: the days in the title.
        let n = for_administrators(&disk(1_000, 140, estimate(20)), Threshold::Month);
        assert_eq!(n.title, m::NOTE_STORAGE_DAYS_TITLE.text());
        assert_eq!(n.body.as_deref(), Some(m::NOTE_STORAGE_ADMIN_BODY.text()));
        assert_eq!(
            (&args(&n)["days"], &args(&n)["dailyBytes"]),
            (&json!(20), &json!(7))
        );
        let n = for_administrators(&disk(1_000, 7, estimate(1)), Threshold::Week);
        assert_eq!(n.title, m::NOTE_STORAGE_ONE_DAY_TITLE.text());
        let n = for_administrators(&disk(1_000, 3, estimate(0)), Threshold::Week);
        assert_eq!(n.title, m::NOTE_STORAGE_TODAY_TITLE.text());
        // Under 5% free with 41 days left: the share in the title, the
        // estimate in the body.
        let n = for_administrators(&disk(1_000, 41, estimate(41)), Threshold::Month);
        assert_eq!(n.title, m::NOTE_STORAGE_PERCENT_TITLE.text());
        assert_eq!(
            n.body.as_deref(),
            Some(m::NOTE_STORAGE_ADMIN_PERCENT_BODY.text())
        );
        assert_eq!(
            (&args(&n)["percent"], &args(&n)["days"]),
            (&json!(4), &json!(41))
        );
        // Without an estimate: neither days nor growth.
        let n = for_administrators(
            &disk(1_000, 41, Forecast::NoGrowth { daily_bytes: -3 }),
            Threshold::Month,
        );
        assert_eq!(
            n.body.as_deref(),
            Some(m::NOTE_STORAGE_ADMIN_STILL_BODY.text())
        );
        assert!(args(&n).get("days").is_none() && args(&n).get("dailyBytes").is_none());
        // The owner's, for one account or several, named by their paths.
        let a = |id: i64, name: &str| DiskAccount {
            account: AccountId::new(id),
            name: name.into(),
            owner: None,
            disabled: false,
            here: [true, false, false, false],
            bytes: Kinds {
                photos: 10,
                shared_albums: 0,
                files: 0,
                cache: 5,
            },
            growth: Vec::new(),
        };
        let (one, two) = (a(1, "Alpha"), a(2, "Gamma"));
        let d = disk(1_000, 41, estimate(41));
        let n = for_owner(&d, Threshold::Month, &[&one], &["/icloud"]);
        // Not the share free: with the free bytes, it gives the disk's
        // size and what is used on it.
        assert_eq!(n.title, m::NOTE_STORAGE_ALMOST_FULL_TITLE.text());
        assert_eq!(
            n.body.as_deref(),
            Some(m::NOTE_STORAGE_OWNER_PERCENT_BODY.text())
        );
        assert_eq!(args(&n)["account"], "Alpha");
        assert_eq!(args(&n)["usedBytes"], 10);
        let n = for_owner(&d, Threshold::Month, &[&one, &two], &["/elsewhere"]);
        assert_eq!(
            n.body.as_deref(),
            Some(m::NOTE_STORAGE_OWNER_MANY_PERCENT_BODY.text())
        );
        assert_eq!(
            (&args(&n)["path"], &args(&n)["paths"]),
            (&json!("/elsewhere"), &json!(["/elsewhere"]))
        );
        assert_eq!(args(&n)["usedBytes"], 20);
        let d = disk(1_000, 140, estimate(20));
        let n = for_owner(&d, Threshold::Month, &[&one, &two], &["/icloud"]);
        assert_eq!(
            n.body.as_deref(),
            Some(m::NOTE_STORAGE_OWNER_MANY_BODY.text())
        );
        let d = disk(1_000, 40, Forecast::NoGrowth { daily_bytes: 0 });
        let n = for_owner(&d, Threshold::Month, &[&one], &["/icloud"]);
        assert_eq!(
            n.body.as_deref(),
            Some(m::NOTE_STORAGE_OWNER_STILL_BODY.text())
        );
        let n = for_owner(&d, Threshold::Month, &[&one, &two], &["/icloud"]);
        assert_eq!(
            n.body.as_deref(),
            Some(m::NOTE_STORAGE_OWNER_MANY_STILL_BODY.text())
        );
    }

    #[test]
    fn an_owner_is_never_told_the_share_free_or_the_disk_s_size() {
        let estimate = |days| Forecast::Estimate {
            days,
            daily_bytes: 7,
        };
        let mine = DiskAccount {
            account: AccountId::new(1),
            name: "Alpha".into(),
            owner: None,
            disabled: false,
            here: [true, false, false, false],
            bytes: Kinds {
                photos: 10,
                shared_albums: 0,
                files: 0,
                cache: 5,
            },
            growth: Vec::new(),
        };
        let other = DiskAccount {
            account: AccountId::new(2),
            name: "Gamma".into(),
            ..mine.clone()
        };
        // Days in the title, the share free with and without an estimate,
        // under either threshold, for one account and several.
        let disks = [
            disk(1_000, 140, estimate(20)),
            disk(1_000, 41, estimate(41)),
            disk(1_000, 3, estimate(3)),
            disk(1_000, 41, Forecast::NoGrowth { daily_bytes: 0 }),
            disk(1_000, 41, Forecast::NoGrowth { daily_bytes: -3 }),
        ];
        let allowed = [
            "audience",
            "threshold",
            "path",
            "paths",
            "freeBytes",
            "days",
            "dailyBytes",
            "account",
            "count",
            "usedBytes",
            "accounts",
        ];
        for d in &disks {
            for t in [Threshold::Month, Threshold::Week] {
                for mine in [vec![&mine], vec![&mine, &other]] {
                    let v = for_owner(d, t, &mine, &["/icloud"]).to_value();
                    let title = v["title"].as_str().unwrap();
                    assert!(!title.contains('%'), "{title}");
                    assert!(!title.contains("{percent}"), "{title}");
                    for (k, _) in v["args"].as_object().unwrap() {
                        assert!(allowed.contains(&k.as_str()), "an owner is given {k}");
                    }
                    // What the owner's own accounts take, not the disk's
                    // used bytes.
                    let own = 10 * i64::try_from(mine.len()).unwrap();
                    assert_eq!(v["args"]["usedBytes"], own);
                    for a in v["args"]["accounts"].as_array().unwrap() {
                        assert_eq!(a["usedBytes"], 10);
                    }
                }
                // Administrators keep the share free.
                let v = for_administrators(d, t).to_value();
                if d.forecast.days().is_none_or(|n| n >= MONTH_DAYS) {
                    assert_eq!(v["title"], m::NOTE_STORAGE_PERCENT_TITLE.text());
                    assert_eq!(v["args"]["percent"], 4);
                }
            }
        }
    }
}
