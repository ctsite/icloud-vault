//! What turning on the backup of files would take: the drive's top level
//! as iCloud has it now, with the files and bytes below each folder, for
//! choosing the folders and showing the figures before anything is
//! downloaded. It reads iCloud (the folder service, and CloudKit for the
//! app folders' sizes) on the account's session, so it waits for no sync:
//! a running one answers busy.

use icv_catalog::AccountId;
use icv_icloud::AuthClient;
use icv_icloud::drive::{DriveError, FolderRequest, ItemKind, ROOT_ID, RecordKind, TRASH_ID};
use icv_icloud::photos::{Database, ZoneId};
use serde::Serialize;

use super::layout::top_key;
use crate::Engine;
use crate::error::EngineError;

/// One folder of the drive's top level.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct EstimateFolder {
    /// What the files options take ([`super::FilesOptions::folders`]).
    pub key: String,
    pub name: String,
    pub app_folder: bool,
    /// Files below it, when iCloud says.
    pub items: Option<i64>,
    /// Their bytes (iCloud's count includes its previews).
    pub bytes: Option<i64>,
}

/// The drive's top level.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct FilesEstimate {
    pub folders: Vec<EstimateFolder>,
    /// Files directly in the top level.
    pub loose_files: i64,
    pub loose_bytes: i64,
}

impl FilesEstimate {
    /// Every file and byte, when iCloud gave them all.
    pub fn totals(&self) -> (Option<i64>, Option<i64>) {
        let mut items = Some(self.loose_files);
        let mut bytes = Some(self.loose_bytes);
        for f in &self.folders {
            items = items.zip(f.items).map(|(a, b)| a + b);
            bytes = bytes.zip(f.bytes).map(|(a, b)| a + b);
        }
        (items, bytes)
    }
}

/// Why there is no estimate.
#[derive(Debug, thiserror::Error)]
pub enum EstimateError {
    /// A sync of the account uses its session now.
    #[error("a sync of this account is running")]
    Busy,
    #[error("the account needs to be signed in again")]
    NeedsReauth,
    /// iCloud Drive cannot be read on the web (Advanced Data Protection).
    #[error("iCloud Drive cannot be read on the web for this account")]
    Unavailable,
    #[error("iCloud is throttling requests")]
    Throttled { retry_after: Option<u64> },
    #[error(transparent)]
    Other(EngineError),
}

impl From<EngineError> for EstimateError {
    fn from(e: EngineError) -> Self {
        match e {
            EngineError::Busy => Self::Busy,
            EngineError::NeedsReauth | EngineError::NoSession => Self::NeedsReauth,
            EngineError::Throttled { retry_after } => Self::Throttled { retry_after },
            other => Self::Other(other),
        }
    }
}

fn drive_error(e: DriveError) -> EstimateError {
    match e {
        DriveError::ConsentRequired { .. } | DriveError::NoService => EstimateError::Unavailable,
        DriveError::Throttled { retry_after, .. } => EstimateError::Throttled { retry_after },
        e if e.is_session_problem() => EstimateError::NeedsReauth,
        other => EstimateError::Other(EngineError::Drive(other)),
    }
}

impl Engine {
    /// The drive's top level as iCloud has it now (see the module).
    pub async fn files_estimate(
        &self,
        account: AccountId,
    ) -> std::result::Result<FilesEstimate, EstimateError> {
        let _active = self.activate(account, Default::default())?;
        let inner = self.inner.clone();
        let acct = inner
            .db(move |c| c.reader()?.account(account))
            .await?
            .ok_or_else(|| EngineError::Invalid("no such account".into()))?;
        let sessions = inner.sessions.clone();
        let state = tokio::task::spawn_blocking(move || sessions.load(account))
            .await
            .map_err(EngineError::from)??
            .ok_or(EstimateError::NeedsReauth)?;
        let mut auth =
            AuthClient::new(inner.config.realm(&acct), state).map_err(EngineError::from)?;
        let result = estimate_with(&mut auth).await;
        let state = auth.state();
        let sessions = inner.sessions.clone();
        match tokio::task::spawn_blocking(move || sessions.save(account, &state)).await {
            Ok(Ok(())) => {}
            Ok(Err(e)) => tracing::warn!(error = %e, "cannot save the session"),
            Err(e) => tracing::warn!(error = %e, "cannot save the session"),
        }
        result
    }
}

async fn estimate_with(auth: &mut AuthClient) -> std::result::Result<FilesEstimate, EstimateError> {
    let login = match auth.validate().await {
        Ok(Some(l)) if l.is_trusted() => l,
        Ok(_) => return Err(EstimateError::NeedsReauth),
        Err(icv_icloud::AuthError::Throttled { retry_after }) => {
            return Err(EstimateError::Throttled { retry_after });
        }
        Err(e) => return Err(EstimateError::Other(e.into())),
    };
    let drive = auth.drive_client(&login).map_err(drive_error)?;
    let records = auth.drive_records_client(&login).map_err(drive_error)?;
    let listing = drive
        .folders(&[FolderRequest::new(ROOT_ID)])
        .await
        .map_err(drive_error)?;
    let Some(top) = listing.into_iter().next() else {
        return Ok(FilesEstimate::default());
    };
    let mut out = FilesEstimate::default();
    let zones = records
        .list_zones(Database::Private)
        .await
        .map_err(drive_error)?;
    // An app folder's counts include its hidden `.Trash` (seen on a real
    // account): what is in Recently Deleted is taken off, per zone.
    let mut trashed: std::collections::HashMap<String, (i64, i64)> =
        std::collections::HashMap::new();
    if let Ok(t) = drive.folders(&[FolderRequest::new(TRASH_ID)]).await {
        for i in t.into_iter().flat_map(|l| l.children) {
            let Some(zone) = i.zone_name() else { continue };
            let n = |v: Option<u64>| v.and_then(|v| i64::try_from(v).ok()).unwrap_or(0);
            let (files, bytes) = match i.kind {
                ItemKind::File => (1, n(i.size)),
                _ => (n(i.file_count), n(i.asset_quota)),
            };
            let e = trashed.entry(zone).or_default();
            e.0 += files;
            e.1 += bytes;
        }
    }
    for item in top.children {
        match item.kind {
            ItemKind::File => {
                out.loose_files += 1;
                out.loose_bytes += item.size.and_then(|s| i64::try_from(s).ok()).unwrap_or(0);
            }
            ItemKind::Folder => out.folders.push(EstimateFolder {
                key: top_key(
                    &item.zone_name().unwrap_or_default(),
                    &item.document_id().unwrap_or_default(),
                ),
                name: item.name.clone(),
                app_folder: false,
                items: item.file_count.and_then(|n| i64::try_from(n).ok()),
                bytes: item.asset_quota.and_then(|n| i64::try_from(n).ok()),
            }),
            ItemKind::AppLibrary => {
                let zone = item.zone_name().unwrap_or_default();
                // The app folder's size is on its directory record.
                let zid: Option<ZoneId> = zones
                    .iter()
                    .find(|z| z.zone_id.zone_name == zone)
                    .map(|z| z.zone_id.clone());
                let (mut items, mut bytes) = (None, None);
                if let Some(zid) = zid {
                    let name = RecordKind::Directory.record_name(icv_catalog::APP_DOCUMENTS_DOC);
                    if let Ok(rs) = records.lookup(Database::Private, &zid, &[&name]).await
                        && let Some(r) = rs.iter().find_map(icv_icloud::drive::DriveRecord::parse)
                    {
                        let (tf, tb) = trashed.get(&zone).copied().unwrap_or((0, 0));
                        items = r.total_files().map(|n| (n - tf).max(0));
                        bytes = r.total_bytes().map(|n| (n - tb).max(0));
                    }
                }
                out.folders.push(EstimateFolder {
                    key: top_key(&zone, icv_catalog::APP_DOCUMENTS_DOC),
                    name: item.name.clone(),
                    app_folder: true,
                    items,
                    bytes,
                });
            }
            ItemKind::Other(_) => {}
        }
    }
    out.folders
        .sort_by(|a, b| icv_catalog::natural_cmp(&a.name, &b.name));
    Ok(out)
}
