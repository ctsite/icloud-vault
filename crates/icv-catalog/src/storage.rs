//! What the vault's files take on their disks, by account and kind, and
//! how that grew day by day.
//!
//! The sizes are the catalog's: each file it records with a path counts
//! with the size it recorded when the file was written. Nothing here reads
//! the disk. The cache holds Apple's renditions (recorded with the photos'
//! files) and the derivatives made here; the faces cut out of photos and
//! the renditions of files of iCloud Drive are not recorded, so they are
//! not in its figure.
//!
//! The daily figures (`storage_days`) are kept by triggers on the tables
//! of files (see the migration that adds them): every file written adds
//! its size on the day it is recorded, every file the catalog stops
//! recording (removed, replaced by a new download, made again) removes
//! it. Since they started, the sum of a kind's daily figures equals its
//! figure here. A file that only moves changes nothing; the files of a
//! deleted account go with its daily figures.

use std::collections::HashMap;

use rusqlite::params;
use serde::{Deserialize, Serialize};

use crate::db::{Reader, Writer};
use crate::error::{Error, Result};
use crate::ids::AccountId;
use crate::model::word_enum;

/// The `server_state` key of the first day the daily figures cover (days
/// since 1970-01-01, UTC): the day the migration that added them was
/// applied, less the 29 days before it it filled in from the files'
/// download times.
pub const STORAGE_SINCE_DAY: &str = "storage.since_day";

/// Daily figures older than this many days are pruned.
pub const STORAGE_DAYS_KEPT: i64 = 400;

word_enum! {
    /// What a file in the vault is, for its disk.
    StorageKind {
        /// The photos' files (the photos folder).
        Originals = "originals",
        /// The files of shared albums (the shared-albums folder).
        SharedAlbums = "shared_albums",
        /// The files of iCloud Drive, earlier versions kept included.
        Drive = "drive",
        /// Apple's renditions and the derivatives made here (the cache).
        Cache = "cache",
    }
}

/// Bytes by kind.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct KindBytes {
    pub originals: i64,
    pub shared_albums: i64,
    pub drive: i64,
    pub cache: i64,
}

impl KindBytes {
    /// The bytes of one kind.
    pub fn get(&self, kind: StorageKind) -> i64 {
        match kind {
            StorageKind::Originals => self.originals,
            StorageKind::SharedAlbums => self.shared_albums,
            StorageKind::Drive => self.drive,
            StorageKind::Cache => self.cache,
        }
    }

    pub fn add(&mut self, kind: StorageKind, bytes: i64) {
        let slot = match kind {
            StorageKind::Originals => &mut self.originals,
            StorageKind::SharedAlbums => &mut self.shared_albums,
            StorageKind::Drive => &mut self.drive,
            StorageKind::Cache => &mut self.cache,
        };
        *slot += bytes;
    }

    /// Every kind together.
    pub fn total(&self) -> i64 {
        self.originals + self.shared_albums + self.drive + self.cache
    }
}

/// What an account's files take now.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct StorageUsage {
    /// Every file, by kind.
    pub bytes: KindBytes,
    /// Of those, the files of items in the vault's trash (photos with
    /// their renditions and derivatives, files of iCloud Drive), by kind:
    /// what emptying the trash would free. A file an item outside the
    /// trash shares is not counted. Only when asked for.
    pub trash: KindBytes,
}

impl StorageUsage {
    /// The bytes of one kind.
    pub fn get(&self, kind: StorageKind) -> i64 {
        self.bytes.get(kind)
    }

    /// Every kind together (the trash is part of them).
    pub fn total(&self) -> i64 {
        self.bytes.total()
    }
}

/// The bytes one kind of an account's files added and removed on a day.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct StorageDay {
    /// Days since 1970-01-01, UTC.
    pub day: i64,
    pub account: AccountId,
    pub kind: StorageKind,
    pub added: i64,
    pub removed: i64,
}

impl StorageDay {
    /// What the day added less what it removed.
    pub fn net(&self) -> i64 {
        self.added - self.removed
    }
}

/// What the photos' files take, by account and kind (from the index
/// `asset_files_usage` alone).
const USAGE_OF_FILES: &str = "SELECT account_id,
         coalesce(sum(CASE destination WHEN 'backup' THEN local_size END), 0),
         coalesce(sum(CASE destination WHEN 'shared_albums' THEN local_size END), 0),
         coalesce(sum(CASE WHEN destination NOT IN ('backup', 'shared_albums')
                           THEN local_size END), 0)
     FROM asset_files WHERE local_path IS NOT NULL
     GROUP BY account_id";

/// What the derivatives made here take, by account (`derivatives_usage`).
const USAGE_OF_DERIVATIVES: &str = "SELECT account_id, sum(coalesce(size, 0)) FROM derivatives
     WHERE source = 'local' AND path IS NOT NULL GROUP BY account_id";

/// What the files of iCloud Drive take, by account (`drive_files_usage`).
const USAGE_OF_DRIVE: &str = "SELECT account_id, sum(coalesce(local_size, 0)) FROM drive_files
     WHERE local_path IS NOT NULL GROUP BY account_id";

impl Reader<'_> {
    /// What each account's files take now, by kind, and with `trash` what
    /// of it is in the vault's trash (which takes longer to sum up). An
    /// account without any file is not in it.
    pub fn storage_usage(&self, trash: bool) -> Result<HashMap<AccountId, StorageUsage>> {
        self.snapshot(|c| {
            let mut out: HashMap<AccountId, StorageUsage> = HashMap::new();
            {
                let mut stmt = c.prepare_cached(USAGE_OF_FILES)?;
                let mut rows = stmt.query([])?;
                while let Some(r) = rows.next()? {
                    let u = &mut out.entry(r.get(0)?).or_default().bytes;
                    u.add(StorageKind::Originals, r.get(1)?);
                    u.add(StorageKind::SharedAlbums, r.get(2)?);
                    u.add(StorageKind::Cache, r.get(3)?);
                }
            }
            {
                let mut stmt = c.prepare_cached(USAGE_OF_DERIVATIVES)?;
                let mut rows = stmt.query([])?;
                while let Some(r) = rows.next()? {
                    out.entry(r.get(0)?)
                        .or_default()
                        .bytes
                        .add(StorageKind::Cache, r.get(1)?);
                }
            }
            {
                let mut stmt = c.prepare_cached(USAGE_OF_DRIVE)?;
                let mut rows = stmt.query([])?;
                while let Some(r) = rows.next()? {
                    out.entry(r.get(0)?)
                        .or_default()
                        .bytes
                        .add(StorageKind::Drive, r.get(1)?);
                }
            }
            if trash {
                add_trash(c, &mut out)?;
            }
            Ok(out)
        })
    }

    /// The daily figures from `from_day` on (days since 1970-01-01, UTC),
    /// by day.
    pub fn storage_days(&self, from_day: i64) -> Result<Vec<StorageDay>> {
        self.snapshot(|c| {
            let mut stmt = c.prepare_cached(
                "SELECT day, account_id, kind, added, removed FROM storage_days
                 WHERE day >= ?1 ORDER BY day, account_id, kind",
            )?;
            let rows = stmt.query_map([from_day], |r| {
                Ok(StorageDay {
                    day: r.get(0)?,
                    account: r.get(1)?,
                    kind: r.get(2)?,
                    added: r.get(3)?,
                    removed: r.get(4)?,
                })
            })?;
            Ok(rows.collect::<rusqlite::Result<_>>()?)
        })
    }

    /// The first day the daily figures cover (see [`STORAGE_SINCE_DAY`]).
    pub fn storage_since_day(&self) -> Result<Option<i64>> {
        self.server_state(STORAGE_SINCE_DAY)
    }
}

/// Adds the files of items in the vault's trash to `out`: an item's own
/// files, and those of its original when no item outside the trash shares
/// it (as emptying the trash removes them); its derivatives; the files of
/// iCloud Drive's items in the trash.
fn add_trash(c: &rusqlite::Connection, out: &mut HashMap<AccountId, StorageUsage>) -> Result<()> {
    {
        let mut stmt = c.prepare_cached(&format!(
            "SELECT f.account_id, {KIND_OF_FILE}, sum(coalesce(f.local_size, 0))
             FROM asset_files f
             WHERE f.local_path IS NOT NULL AND f.id IN (
                 SELECT x.id FROM assets a JOIN asset_files x ON x.asset_id = a.id
                 WHERE a.area = 2
                 UNION
                 SELECT x.id FROM assets a
                 JOIN masters m ON m.library_id = a.library_id
                               AND m.record_name = a.master_record
                 JOIN asset_files x ON x.master_id = m.id
                 WHERE a.area = 2 AND NOT EXISTS (
                     SELECT 1 FROM assets o WHERE o.library_id = a.library_id
                     AND o.master_record = a.master_record AND o.area <> 2))
             GROUP BY f.account_id, f.destination"
        ))?;
        let mut rows = stmt.query([])?;
        while let Some(r) = rows.next()? {
            let kind: StorageKind = r.get(1)?;
            out.entry(r.get(0)?).or_default().trash.add(kind, r.get(2)?);
        }
    }
    {
        let mut stmt = c.prepare_cached(
            "SELECT d.account_id, sum(coalesce(d.size, 0)) FROM assets a
             JOIN derivatives d ON d.asset_id = a.id
             WHERE a.area = 2 AND d.source = 'local' AND d.path IS NOT NULL
             GROUP BY d.account_id",
        )?;
        let mut rows = stmt.query([])?;
        while let Some(r) = rows.next()? {
            out.entry(r.get(0)?)
                .or_default()
                .trash
                .add(StorageKind::Cache, r.get(1)?);
        }
    }
    {
        let mut stmt = c.prepare_cached(
            "SELECT i.account_id, sum(coalesce(f.local_size, 0)) FROM drive_items i
             JOIN drive_files f ON f.item_id = i.id
             WHERE i.area = 2 AND f.local_path IS NOT NULL
             GROUP BY i.account_id",
        )?;
        let mut rows = stmt.query([])?;
        while let Some(r) = rows.next()? {
            out.entry(r.get(0)?)
                .or_default()
                .trash
                .add(StorageKind::Drive, r.get(1)?);
        }
    }
    Ok(())
}

/// The kind of a photo's file `f`.
const KIND_OF_FILE: &str = "CASE f.destination WHEN 'backup' THEN 'originals'
     WHEN 'shared_albums' THEN 'shared_albums' ELSE 'cache' END";

impl Writer<'_> {
    /// Removes the daily figures of days before `before_day`; returns how
    /// many rows went.
    pub fn prune_storage_days(&mut self, before_day: i64) -> Result<usize> {
        Ok(self
            .conn()
            .prepare_cached("DELETE FROM storage_days WHERE day < ?1")?
            .execute(params![before_day])?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Catalog;

    #[test]
    fn the_figures_are_read_from_the_indexes_alone() {
        let cat = Catalog::open_in_memory().unwrap();
        let r = cat.reader().unwrap();
        for (sql, index) in [
            (USAGE_OF_FILES, "asset_files_usage"),
            (USAGE_OF_DERIVATIVES, "derivatives_usage"),
            (USAGE_OF_DRIVE, "drive_files_usage"),
        ] {
            let plan: Vec<String> = r
                .conn()
                .prepare(&format!("EXPLAIN QUERY PLAN {sql}"))
                .unwrap()
                .query_map([], |row| row.get(3))
                .unwrap()
                .collect::<rusqlite::Result<_>>()
                .unwrap();
            let plan = plan.join("; ");
            assert!(
                plan.contains(&format!("USING COVERING INDEX {index}")),
                "{sql}: {plan}"
            );
        }
    }
}
