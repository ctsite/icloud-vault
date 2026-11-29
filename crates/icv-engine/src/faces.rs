//! The images of face crops: the avatars of named people, from iCloud.
//!
//! At the end of a sync, the crops of named people whose image is not in
//! the cache yet are looked up for fresh download URLs (`records/lookup`)
//! and fetched. They are small JPEGs (about 256 × 256): each is read into
//! memory, checked against the size and checksum iCloud gives and its
//! signature, and written to `icloud/<account>/faces/<crop>.jpg` in the
//! cache through a temporary file. A crop that fails is tried again in a
//! later sync, and given up after a few tries until its image changes.

use std::collections::HashMap;
use std::io::Write;
use std::path::Path;
use std::sync::Arc;

use icv_catalog::{Account, CkDatabase, CropTask, Library};
use icv_icloud::photos::records::FaceCrop;
use icv_icloud::photos::{Database, FileChecksum, PhotosError, ZoneId};
use icv_media::{FileType, sniff};
use sha2::{Digest, Sha256};

use crate::Inner;
use crate::api::Api;
use crate::error::{EngineError, Result};
use crate::fsx;

/// Crops fetched in one sync at most.
const PER_RUN: usize = 200;
/// A crop larger than this is not an avatar.
const MAX_BYTES: usize = 4 << 20;
/// Between two tries of a crop: an hour, then longer.
const RETRY_MS: i64 = 3_600_000;

/// Where a crop's image goes, relative to the cache root.
pub fn crop_path(account: i64, crop: i64) -> String {
    format!("icloud/{account}/faces/{crop}.jpg")
}

/// Why one crop was not fetched.
enum Fail {
    /// Not this crop's fault: stops the step (and the run decides).
    Stop(EngineError),
    /// This crop: try it again later.
    Again(String),
}

fn database_of(db: CkDatabase) -> Database {
    match db {
        CkDatabase::Private => Database::Private,
        CkDatabase::Shared => Database::Shared,
    }
}

/// Fetches the due crop images of an account's libraries. Returns how many
/// were fetched.
pub(crate) async fn fetch_crops(
    inner: &Arc<Inner>,
    api: &Arc<Api>,
    acct: &Account,
    libraries: &[(Library, ZoneId)],
) -> Result<u64> {
    let account = acct.id;
    let now = icv_catalog::time::now_ms();
    let due = inner
        .db(move |c| c.writer()?.face_crops_due(account, now, PER_RUN))
        .await?;
    if due.is_empty() {
        return Ok(0);
    }
    let root = inner.config.cache_dir.clone();
    let mut fetched = 0;
    for (lib, zone) in libraries {
        let tasks: Vec<&CropTask> = due.iter().filter(|t| t.library == lib.id).collect();
        for chunk in tasks.chunks(inner.config.lookup_batch.max(1)) {
            let names: Vec<String> = chunk.iter().map(|t| t.record_name.clone()).collect();
            let database = database_of(lib.database);
            let records = api
                .call(|c| {
                    let names = names.clone();
                    let zone = zone.clone();
                    Box::pin(async move {
                        let refs: Vec<&str> = names.iter().map(String::as_str).collect();
                        c.lookup(database, &zone, &refs, None).await
                    })
                })
                .await?;
            let urls: HashMap<String, String> = records
                .iter()
                .filter(|r| r.server_error_code.is_none())
                .filter_map(|r| {
                    let url = FaceCrop::from_record(r).image?.file.download_url?;
                    Some((r.record_name.clone(), url))
                })
                .collect();
            for task in chunk {
                let result = match urls.get(&task.record_name) {
                    Some(url) => fetch_one(api, &root, account.get(), task, url).await,
                    None => Err(Fail::Again("iCloud has no image for it".into())),
                };
                let id = task.id;
                match result {
                    Ok((path, hash)) => {
                        let now = icv_catalog::time::now_ms();
                        inner
                            .db(move |c| c.writer()?.face_crop_fetched(id, &path, &hash, now))
                            .await?;
                        fetched += 1;
                    }
                    Err(Fail::Stop(e)) => return Err(e),
                    Err(Fail::Again(why)) => {
                        tracing::debug!(crop = id, error = %why, "a face crop was not fetched");
                        let wait = RETRY_MS << task.attempts.clamp(0, 6);
                        let at = icv_catalog::time::now_ms() + wait;
                        inner
                            .db(move |c| c.writer()?.face_crop_failed(id, at))
                            .await?;
                    }
                }
            }
        }
    }
    Ok(fetched)
}

fn download_error(e: PhotosError) -> Fail {
    match e {
        PhotosError::Throttled { retry_after, .. } => {
            Fail::Stop(EngineError::Throttled { retry_after })
        }
        e if e.is_session_problem() => Fail::Stop(EngineError::SessionRejected),
        other => Fail::Again(other.to_string()),
    }
}

async fn fetch_one(
    api: &Arc<Api>,
    root: &Path,
    account: i64,
    task: &CropTask,
    url: &str,
) -> std::result::Result<(String, String), Fail> {
    if api.cancel.is_cancelled() {
        return Err(Fail::Stop(EngineError::Cancelled));
    }
    let bytes = {
        let _permit = api.permit().await.map_err(Fail::Stop)?;
        let mut dl = api
            .client
            .download(url, None)
            .await
            .map_err(download_error)?;
        let mut bytes = Vec::new();
        while let Some(chunk) = dl.chunk().await.map_err(download_error)? {
            bytes.extend_from_slice(&chunk);
            if bytes.len() > MAX_BYTES {
                return Err(Fail::Again("larger than a face crop".into()));
            }
        }
        bytes
    };
    check(task, &bytes).map_err(Fail::Again)?;
    let path = crop_path(account, task.id);
    write(root, &path, &bytes).map_err(|e| Fail::Again(format!("cannot write it: {e}")))?;
    let hash: String = Sha256::digest(&bytes)[..8]
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    Ok((path, hash))
}

/// The image is what iCloud describes: its size, its checksum, a JPEG.
fn check(task: &CropTask, bytes: &[u8]) -> std::result::Result<(), String> {
    if let Some(size) = task.size.filter(|s| *s > 0)
        && usize::try_from(size).ok() != Some(bytes.len())
    {
        return Err(format!("{} bytes where iCloud says {size}", bytes.len()));
    }
    if let Some(c) = task.checksum.as_deref().and_then(FileChecksum::parse)
        && c.matches(bytes) == Some(false)
    {
        return Err("it does not match iCloud's checksum".into());
    }
    if sniff(&bytes[..bytes.len().min(64)], Some("jpg")) != FileType::Jpeg {
        return Err("it is not a JPEG".into());
    }
    Ok(())
}

/// Writes a file in the cache through a temporary file in its folder.
fn write(root: &Path, relative: &str, bytes: &[u8]) -> std::io::Result<()> {
    let target = fsx::join_relative(root, relative)?;
    let dir = target
        .parent()
        .ok_or_else(|| std::io::Error::other("no folder"))?;
    std::fs::create_dir_all(dir)?;
    let tmp = dir.join(format!(
        ".{}.part",
        target
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("crop")
    ));
    {
        let mut f = std::fs::File::create(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
    }
    std::fs::rename(&tmp, &target)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn task(size: Option<i64>) -> CropTask {
        CropTask {
            id: 9,
            library: icv_catalog::LibraryId::new(1),
            record_name: "C".into(),
            size,
            checksum: None,
            attempts: 0,
        }
    }

    #[test]
    fn takes_only_a_jpeg_of_the_size_icloud_gives() {
        let jpeg = [
            0xFF, 0xD8, 0xFF, 0xE0, 0, 0x10, b'J', b'F', b'I', b'F', 0, 1, 2, 3,
        ];
        assert!(check(&task(Some(14)), &jpeg).is_ok());
        assert!(check(&task(None), &jpeg).is_ok());
        assert!(check(&task(Some(20)), &jpeg).is_err());
        assert!(check(&task(None), b"\x89PNG\r\n\x1a\n....").is_err());
        assert_eq!(crop_path(3, 41), "icloud/3/faces/41.jpg");
    }

    #[test]
    fn writes_through_a_temporary_file() {
        let dir = tempfile::tempdir().unwrap();
        write(dir.path(), "icloud/1/faces/2.jpg", b"abc").unwrap();
        assert_eq!(
            std::fs::read(dir.path().join("icloud/1/faces/2.jpg")).unwrap(),
            b"abc"
        );
        assert!(write(dir.path(), "../x.jpg", b"abc").is_err());
    }
}
