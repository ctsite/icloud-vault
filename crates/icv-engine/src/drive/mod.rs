//! The backup of iCloud Drive ("files"): a phase of each sync run of an
//! account that has it turned on, after the photos, on the same session
//! and within the same limits (one budget of requests per account, the
//! same handling of throttling and of a rejected session).
//!
//! 1. The drive's top level from the folder service (`drivews`): which
//!    app folders it shows (each app library is a CloudKit zone, of which
//!    only the `documents` folder is shown).
//! 2. Each zone's changes from the drive's CloudKit container
//!    (`com.apple.clouddocs`), followed from its token like a photo
//!    library: in full the first time, when the token is refused, at the
//!    reconciliation interval and for a full sync; each page and the token
//!    after it in one transaction. What a full listing does not return left
//!    iCloud (it stays in the vault).
//! 3. Recently Deleted, and items that moved to another app's folder
//!    ([`inference`]: what is assumed about Apple's side lives there).
//! 4. Where everything goes under the files folder, renaming on disk what
//!    was renamed or moved in iCloud ([`layout`]).
//! 5. Downloads ([`fetch`]).
//! 6. The vault: mirror mode, the trash period, earlier contents
//!    ([`vault`]).
//!
//! An account with Advanced Data Protection (the drive's services refuse
//! the session for want of device consent) is marked `unavailable` for
//! files and the rest of the run goes on.

pub mod estimate;
mod fetch;
pub mod inference;
pub mod layout;
pub mod vault;

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;

use icv_catalog::{
    Account, CLOUD_DOCS_ZONE, CkDatabase, DriveApplyStats, DriveBatch, DriveZone, DriveZoneId,
    SyncRunId,
};
use icv_icloud::drive::{DriveError, FolderRequest, ItemKind, ROOT_ID, TRASH_ID};
use icv_icloud::photos::{Database, SyncToken, ZoneCursor, ZoneId};
use serde::Serialize;

pub use estimate::{EstimateError, EstimateFolder, FilesEstimate};
pub use fetch::{FetchReport, KEEP_DAYS};
pub use layout::{FilesOptions, top_key};
pub use vault::{FilesPurge, FilesVaultReport};

use crate::Engine;
use crate::api::Api;
use crate::error::{EngineError, Result};
use crate::progress::{Counters, EngineEvent, FilesChange, Phase};
use fetch::{DriveUrls, Fetcher};

/// The code an account's files carry while the drive cannot be read on the
/// web (Advanced Data Protection).
pub const FILES_UNAVAILABLE: &str = "unavailable";

/// Where Apple's preview image of an item is kept, relative to the cache.
pub fn apple_thumb_path(
    account: icv_catalog::AccountId,
    item: icv_catalog::DriveItemId,
    checksum: &str,
) -> String {
    use sha2::Digest;
    let digest = sha2::Sha256::digest(checksum.as_bytes());
    let hex: String = digest.iter().take(8).map(|b| format!("{b:02x}")).collect();
    format!(
        "drive/{}/{:03}/{}-{hex}.jpg",
        account.get(),
        item.get().rem_euclid(1000),
        item.get()
    )
}

/// What a picture of a file made here is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RenditionPurpose {
    /// A grid thumbnail.
    Thumb,
    /// A preview to look at (an image a browser cannot show itself).
    Preview,
}

impl RenditionPurpose {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Thumb => "thumb",
            Self::Preview => "preview",
        }
    }
}

/// Pictures of files made at a time (the photos' media jobs run besides).
static RENDITIONS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(2);

/// What the backup of files did in a run.
#[derive(Debug, Default, Clone, Serialize)]
pub struct FilesReport {
    /// The drive could not be read on the web for the account.
    pub unavailable: bool,
    pub zones: usize,
    /// Zones listed in full.
    pub full_listings: usize,
    pub apply: DriveApplyStats,
    /// Items renamed or moved on disk.
    pub moved: u64,
    /// Items that moved to another app's folder and kept their file.
    pub adopted: u64,
    pub downloads: FetchReport,
    pub vault: FilesVaultReport,
}

impl FilesReport {
    /// Whether the files changed in a way the website should reload for.
    pub fn changed(&self) -> bool {
        self.apply.added + self.apply.changed + self.apply.left_icloud + self.apply.returned > 0
            || self.moved > 0
            || self.downloads.downloaded > 0
            || self.vault.mirrored > 0
            || self.vault.purged > 0
    }
}

fn database_of(db: CkDatabase) -> Database {
    match db {
        CkDatabase::Private => Database::Private,
        CkDatabase::Shared => Database::Shared,
    }
}

impl Engine {
    /// A thumbnail or preview of a file of the drive, made with the media
    /// tools into the cache at `stem` (relative to `cache`, without the
    /// extension). Returns its path relative to `cache` and its media type;
    /// `None` without media tools or when it cannot be made.
    pub async fn drive_rendition(
        &self,
        root: PathBuf,
        rel: String,
        cache: PathBuf,
        stem: String,
        purpose: RenditionPurpose,
        video: bool,
    ) -> Result<Option<(String, String)>> {
        let Some(media) = self.inner.media.clone() else {
            return Ok(None);
        };
        let _permit = RENDITIONS
            .acquire()
            .await
            .map_err(|_| EngineError::Cancelled)?;
        tokio::task::spawn_blocking(move || {
            let input = match crate::fsx::check_no_links(&root, &rel) {
                Ok(p) => p,
                Err(e) => return Err(EngineError::io(root.join(&rel), e)),
            };
            let stem_path = std::path::Path::new(&stem);
            let parent = stem_path.parent().unwrap_or(std::path::Path::new(""));
            let out_dir =
                crate::fsx::ensure_dir(&cache, parent).map_err(|e| EngineError::io(&cache, e))?;
            let name = rel.rsplit('/').next().map(str::to_owned);
            let made = match (video, purpose) {
                (true, RenditionPurpose::Thumb) => media.video_thumb(&input, &out_dir),
                (true, RenditionPurpose::Preview) => media.poster(&input, &out_dir),
                (false, RenditionPurpose::Thumb) => {
                    media.still(&input, &out_dir, icv_media::Purpose::Thumb, name.as_deref())
                }
                (false, RenditionPurpose::Preview) => media.still(
                    &input,
                    &out_dir,
                    icv_media::Purpose::Preview,
                    name.as_deref(),
                ),
            };
            let d = match made {
                Ok(d) => d,
                Err(e) => {
                    tracing::info!(error = %e, "no picture could be made of a file");
                    return Ok(None);
                }
            };
            let ext = if d.format == "jpeg" {
                "jpg"
            } else {
                d.format.as_str()
            };
            let rel_out = format!("{stem}.{ext}");
            let target = cache.join(&rel_out);
            std::fs::rename(&d.path, &target).map_err(|e| EngineError::io(&target, e))?;
            Ok(Some((rel_out, d.mime)))
        })
        .await?
    }

    /// The files phase of a run (see the module). `None` when the account
    /// does not back up its files.
    pub(crate) async fn sync_files(
        &self,
        api: &Arc<Api>,
        acct: &Account,
        run: SyncRunId,
        full: bool,
    ) -> Result<Option<FilesReport>> {
        let inner = self.inner.clone();
        let account = acct.id;
        let Some(config) = inner.db(move |c| c.reader()?.files_config(account)).await? else {
            return Ok(None);
        };
        if !config.enabled {
            // Turned off: what the vault holds still leaves the trash on time.
            if config.dir.is_some() {
                vault::after_sync(self, acct).await?;
            }
            return Ok(None);
        }
        let dir = config
            .dir
            .clone()
            .ok_or_else(|| EngineError::Config("the files folder is not set".into()))?;
        let root = PathBuf::from(&dir);
        inner.config.check_backup_dir(&root)?;
        let options = FilesOptions::parse(&config.options)?;
        let started = icv_catalog::time::now_ms();
        let mut report = FilesReport::default();
        let progress = |c: Counters| self.progress(account, run, Phase::Files, c);
        progress(Counters::default());

        if api.drive.is_none() || api.drive_records.is_none() {
            return self.files_unavailable(acct, report).await;
        }
        // 1. The top level: which app folders are shown.
        let top = match api
            .call_drive(|c| {
                Box::pin(async move { c.folders(&[FolderRequest::new(ROOT_ID)]).await })
            })
            .await
        {
            Ok(l) => l,
            Err(EngineError::Drive(DriveError::ConsentRequired { .. } | DriveError::NoService)) => {
                return self.files_unavailable(acct, report).await;
            }
            Err(e) => return Err(e),
        };
        let apps: Vec<(String, String)> = top
            .first()
            .map(|l| {
                l.children
                    .iter()
                    .filter(|c| c.kind == ItemKind::AppLibrary)
                    .filter_map(|c| Some((c.zone_name()?, c.name.clone())))
                    .collect()
            })
            .unwrap_or_default();
        let ck_zones = match api
            .call_records(|c| Box::pin(async move { c.list_zones(Database::Private).await }))
            .await
        {
            Ok(z) => z,
            Err(EngineError::Drive(DriveError::ConsentRequired { .. })) => {
                return self.files_unavailable(acct, report).await;
            }
            Err(e) => return Err(e),
        };
        let ck_ids: HashMap<String, ZoneId> = ck_zones
            .into_iter()
            .filter(|z| !z.deleted)
            .map(|z| (z.zone_id.zone_name.clone(), z.zone_id))
            .collect();
        let shown: HashSet<&str> = apps.iter().map(|(z, _)| z.as_str()).collect();
        let now = icv_catalog::time::now_ms();
        {
            let apps = apps.clone();
            inner
                .db(move |c| {
                    let mut w = c.writer()?;
                    w.upsert_drive_zone(
                        account,
                        CkDatabase::Private,
                        CLOUD_DOCS_ZONE,
                        None,
                        true,
                        now,
                    )?;
                    for (zone, name) in &apps {
                        w.upsert_drive_zone(
                            account,
                            CkDatabase::Private,
                            zone,
                            Some(name),
                            true,
                            now,
                        )?;
                    }
                    Ok(())
                })
                .await?;
        }
        let known = inner.db(move |c| c.reader()?.drive_zones(account)).await?;
        for z in &known {
            if z.zone_name != CLOUD_DOCS_ZONE && !shown.contains(z.zone_name.as_str()) && z.visible
            {
                let name = z.zone_name.clone();
                inner
                    .db(move |c| {
                        c.writer()?.upsert_drive_zone(
                            account,
                            CkDatabase::Private,
                            &name,
                            None,
                            false,
                            now,
                        )
                    })
                    .await?;
            }
        }
        let zones: Vec<DriveZone> = inner
            .db(move |c| c.reader()?.drive_zones(account))
            .await?
            .into_iter()
            .filter(|z| inference::reads_zone(&z.zone_name, z.visible))
            .filter(|z| ck_ids.contains_key(&z.zone_name))
            .collect();
        report.zones = zones.len();

        // 2. Which zones changed since the database token.
        let stored = inner
            .db(move |c| {
                c.reader()?
                    .drive_database_token(account, CkDatabase::Private)
            })
            .await?
            .filter(|t| !t.is_empty());
        let token = stored.clone().map(SyncToken::new);
        let (changed, db_token): (Option<HashSet<String>>, Option<String>) = match api
            .call_records(|c| {
                let t = token.clone();
                Box::pin(async move { c.database_changes(Database::Private, t.as_ref()).await })
            })
            .await
        {
            Ok(ch) => (
                (stored.is_some() && !ch.more_coming).then(|| {
                    ch.zones
                        .iter()
                        .map(|z| z.zone_id.zone_name.clone())
                        .collect()
                }),
                ch.sync_token.map(|t| t.as_str().to_owned()),
            ),
            Err(EngineError::Drive(DriveError::InvalidSyncToken { .. })) => {
                let fresh = api
                    .call_records(|c| {
                        Box::pin(async move { c.database_changes(Database::Private, None).await })
                    })
                    .await?;
                (None, fresh.sync_token.map(|t| t.as_str().to_owned()))
            }
            Err(e) => return Err(e),
        };

        // 3. Each zone's changes.
        let urls = DriveUrls::default();
        // Full listings as often as the account's photos (its
        // `reconcile_days`, else the engine's interval).
        let reconcile = crate::config::AccountSettings::of(acct)
            .ok()
            .and_then(|s| s.options.reconcile_days)
            .map(|d| i64::from(d) * 86_400_000)
            .unwrap_or_else(|| {
                i64::try_from(inner.config.reconcile_interval.as_millis()).unwrap_or(i64::MAX)
            });
        let mut zone_ids: HashMap<DriveZoneId, ZoneId> = HashMap::new();
        let mut first_complete = true;
        for z in &zones {
            let zid = ck_ids[&z.zone_name].clone();
            zone_ids.insert(z.id, zid.clone());
            let due_full = full
                || z.sync_token.is_none()
                || z.enumerating
                || z.full_sync_at.is_none_or(|t| started - t >= reconcile);
            if !due_full && changed.as_ref().is_some_and(|c| !c.contains(&z.zone_name)) {
                continue;
            }
            let (stats, listed) = self
                .walk_drive_zone(api, z, zid, due_full, run, &urls, &mut report)
                .await?;
            report.apply.add(&stats);
            if listed {
                report.full_listings += 1;
            }
            progress(Counters {
                pages: 0,
                records: report.apply.added + report.apply.changed,
                ..Counters::default()
            });
        }
        for z in inner.db(move |c| c.reader()?.drive_zones(account)).await? {
            if zone_ids.contains_key(&z.id) && z.full_sync_at.is_none() {
                first_complete = false;
            }
        }
        let now = icv_catalog::time::now_ms();
        inner
            .db(move |c| {
                c.writer()?.set_drive_database_token(
                    account,
                    CkDatabase::Private,
                    db_token.as_deref(),
                    now,
                )
            })
            .await?;

        // 4. When iCloud empties its Recently Deleted, and moves to another
        // app's folder.
        if inference::TRASH_EXPIRY_FROM_DRIVEWS {
            let listing = api
                .call_drive(|c| {
                    Box::pin(async move { c.folders(&[FolderRequest::new(TRASH_ID)]).await })
                })
                .await;
            match listing {
                Ok(l) => {
                    let by_name: HashMap<String, DriveZoneId> =
                        zones.iter().map(|z| (z.zone_name.clone(), z.id)).collect();
                    let docs: Vec<(DriveZoneId, String, Option<i64>)> = l
                        .into_iter()
                        .flat_map(|l| l.children)
                        .filter_map(|i| {
                            let at = i.expires;
                            inference::recently_deleted_doc(&i).map(|(z, d)| (z, d, at))
                        })
                        .filter_map(|(zone, doc, at)| by_name.get(&zone).map(|z| (*z, doc, at)))
                        .collect();
                    let now = icv_catalog::time::now_ms();
                    inner
                        .db(move |c| c.writer()?.set_drive_icloud_expiry(account, &docs, now))
                        .await?;
                }
                Err(
                    e @ (EngineError::Cancelled
                    | EngineError::NeedsReauth
                    | EngineError::SessionRejected
                    | EngineError::Throttled { .. }),
                ) => return Err(e),
                Err(e) => tracing::warn!(error = %e, "cannot read iCloud Drive's Recently Deleted"),
            }
        }
        if inference::ADOPT_MOVED_CONTENT {
            let now = icv_catalog::time::now_ms();
            let pairs = inner
                .db(move |c| c.writer()?.adopt_moved_drive_items(account, started, now))
                .await?;
            report.adopted = pairs.len() as u64;
        }

        // 5. Where everything goes; renames on disk.
        let rows = inner.db(move |c| c.reader()?.drive_tree(account)).await?;
        let root2 = root.clone();
        let opts = options.clone();
        let plan = tokio::task::spawn_blocking(move || layout::plan(&rows, &opts, &root2))
            .await
            .map_err(EngineError::from)??;
        report.moved = plan.moved;
        let now = icv_catalog::time::now_ms();
        inner
            .db(move |c| {
                c.writer()?
                    .apply_drive_layout(account, &plan.changes, Some(run), now)
            })
            .await?;

        // 6. Downloads.
        let concurrency = inner.config.account_concurrency.max(1);
        let fetcher = Fetcher {
            inner: &inner,
            api,
            account,
            run,
            root: root.clone(),
            urls: &urls,
            zones: &zone_ids,
        };
        let show = |done: u64, bytes: u64, total: Option<u64>, total_bytes: Option<u64>| {
            progress(Counters {
                drive_done: done,
                drive_bytes: bytes,
                drive_total: total,
                drive_bytes_total: total_bytes,
                ..Counters::default()
            });
        };
        report.downloads = fetcher.run(concurrency, &show).await?;

        // 7. The vault.
        report.vault = vault::after_sync(self, acct).await?;
        let now = icv_catalog::time::now_ms();
        inner
            .db(move |c| {
                c.writer()?
                    .record_files_synced(account, None, first_complete, now)
            })
            .await?;
        if report.changed() {
            self.emit(EngineEvent::FilesChanged {
                account,
                reason: FilesChange::Synced,
            });
        }
        Ok(Some(report))
    }

    async fn files_unavailable(
        &self,
        acct: &Account,
        mut report: FilesReport,
    ) -> Result<Option<FilesReport>> {
        let account = acct.id;
        tracing::warn!(
            account = account.get(),
            "iCloud Drive cannot be read on the web for this account (Advanced Data Protection?)"
        );
        let now = icv_catalog::time::now_ms();
        self.inner
            .db(move |c| {
                c.writer()?
                    .record_files_synced(account, Some(FILES_UNAVAILABLE), false, now)
            })
            .await?;
        report.unavailable = true;
        // The vault's part goes on: the trash and kept versions expire.
        report.vault = vault::after_sync(self, acct).await?;
        Ok(Some(report))
    }

    /// Takes in a zone's changes (in full when `full`); returns what it did
    /// and whether the zone was listed in full.
    #[allow(clippy::too_many_arguments)]
    async fn walk_drive_zone(
        &self,
        api: &Api,
        zone: &DriveZone,
        zid: ZoneId,
        full: bool,
        run: SyncRunId,
        urls: &DriveUrls,
        _report: &mut FilesReport,
    ) -> Result<(DriveApplyStats, bool)> {
        let inner = &self.inner;
        let id = zone.id;
        let mut generation = if full {
            let now = icv_catalog::time::now_ms();
            Some(
                inner
                    .db(move |c| c.writer()?.begin_drive_listing(id, now))
                    .await?,
            )
        } else {
            None
        };
        let mut token = if full { None } else { zone.sync_token.clone() };
        let mut total = DriveApplyStats::default();
        loop {
            match self
                .drive_pages(
                    api,
                    zone,
                    &zid,
                    token.clone(),
                    generation,
                    run,
                    urls,
                    &mut total,
                )
                .await
            {
                Err(EngineError::Drive(DriveError::InvalidSyncToken { .. })) => {
                    tracing::warn!(
                        zone = id.get(),
                        "the drive's change token was refused; listing in full"
                    );
                    let now = icv_catalog::time::now_ms();
                    let g = inner
                        .db(move |c| {
                            let mut w = c.writer()?;
                            w.reset_drive_zone_token(id, now)?;
                            w.begin_drive_listing(id, now)
                        })
                        .await?;
                    generation = Some(g);
                    token = None;
                }
                Err(e) => return Err(e),
                Ok(()) => return Ok((total, generation.is_some())),
            }
        }
    }

    /// Takes in every page after `token`.
    #[allow(clippy::too_many_arguments)]
    async fn drive_pages(
        &self,
        api: &Api,
        zone: &DriveZone,
        zid: &ZoneId,
        token: Option<String>,
        generation: Option<i64>,
        run: SyncRunId,
        urls: &DriveUrls,
        total: &mut DriveApplyStats,
    ) -> Result<()> {
        let inner = &self.inner;
        let id = zone.id;
        let database = database_of(zone.database);
        let mut cursor = ZoneCursor::new(zid.clone(), token.map(SyncToken::new));
        while let Some(query) = cursor.next_query() {
            if api.cancel.is_cancelled() {
                return Err(EngineError::Cancelled);
            }
            let page = api
                .call_records(|c| {
                    let q = query.clone();
                    Box::pin(async move { c.zone_changes(database, q).await })
                })
                .await?;
            let records = cursor
                .apply(page)
                .map_err(|e| EngineError::Drive(DriveError::from(e)))?;
            let mut changes = Vec::with_capacity(records.len());
            for r in &records {
                urls.add(id, r);
                if let Some(c) = inference::change_of(r) {
                    changes.push(c);
                }
            }
            let next = cursor.token().map(|t| t.as_str().to_owned());
            let complete = generation.is_some() && cursor.is_caught_up();
            let now = icv_catalog::time::now_ms();
            let stats = inner
                .db(move |c| {
                    c.writer()?.apply_drive_changes(
                        id,
                        &DriveBatch {
                            changes: &changes,
                            token: next.as_deref(),
                            enumeration: generation,
                            complete,
                        },
                        Some(run),
                        now,
                    )
                })
                .await?;
            total.add(&stats);
        }
        Ok(())
    }
}
