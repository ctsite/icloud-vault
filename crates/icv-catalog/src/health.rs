//! The backup health of an account: how much of what the vault holds was
//! confirmed recently, and which written files a check found missing or
//! damaged. It sums up what verification and the checks at the end of each
//! sync recorded; nothing here reads the disk.
//!
//! Each account has two groups, kept apart: its photos (the backup folder)
//! and its shared albums (the shared-albums folder). The cache is in
//! neither, nor is the backup of iCloud Drive (its files are verified when
//! they are downloaded and not checked again).
//!
//! A written file is in a group's figures when it has a path and is
//! written (downloaded or verified), or when a check found a problem with
//! it ([`CheckProblem`]) that was not settled since. Those with a problem
//! wait to be downloaded again while their item is in iCloud, and can no
//! longer be retrieved from iCloud otherwise. A file with a problem whose
//! item is in the vault's trash is left out (it was removed from the
//! vault), and so is one the account's filters no longer want while its
//! item is in iCloud (once the item is gone, nothing of it is wanted, and
//! the file counts as lost).

use std::collections::HashMap;

use rusqlite::{Connection, params};
use serde::{Deserialize, Serialize};

use crate::db::Reader;
use crate::error::Result;
use crate::files::CheckFile;
use crate::ids::{AccountId, AssetId, FileId};
use crate::model::{CheckProblem, Destination, MediaKind, parse_word};
use crate::query::ThumbRef;
use crate::scope::Viewer;

/// The written files of one group of an account in figures.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct HealthFigures {
    /// Written files without a problem.
    pub intact: i64,
    /// Of those, never confirmed (neither when written nor since).
    pub never_confirmed: i64,
    /// Of those, last confirmed at or after the time asked about.
    pub recently_confirmed: i64,
    /// The oldest last confirmation among the intact files confirmed at
    /// all.
    pub oldest_confirmed: Option<i64>,
    /// Intact files whose download could not be compared with iCloud's
    /// checksum (iCloud gave none of a known kind), only with its size.
    /// Checking them again compares them with the SHA-256 recorded when
    /// they were written: that shows they are unchanged since, not that
    /// they matched iCloud, so they stay counted.
    pub size_only: i64,
    /// Files with a problem whose item iCloud still has: they wait to be
    /// downloaded again.
    pub awaiting: i64,
    /// Files with a problem whose item is no longer in iCloud (or whose
    /// shared album is no longer shared with the account).
    pub unrecoverable: i64,
    /// When the newest of the problems still there was found.
    pub last_found: Option<i64>,
}

impl HealthFigures {
    /// Every file in the figures: intact, waiting to be downloaded again
    /// and no longer retrievable.
    pub fn files(&self) -> i64 {
        self.intact + self.awaiting + self.unrecoverable
    }

    /// The time since which every intact file was confirmed at least once:
    /// the oldest last confirmation. `None` while some intact file was
    /// never confirmed, or there is none.
    pub fn confirmed_since(&self) -> Option<i64> {
        if self.never_confirmed > 0 {
            None
        } else {
            self.oldest_confirmed
        }
    }

    /// Intact files not confirmed at or after the time asked about (never
    /// confirmed included): what the next syncs check again.
    pub fn not_recently_confirmed(&self) -> i64 {
        self.intact - self.recently_confirmed
    }
}

/// An account's health: its photos and its shared albums, apart.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AccountHealth {
    /// The backup folder.
    pub photos: HealthFigures,
    /// The shared-albums folder.
    pub shared_albums: HealthFigures,
}

impl AccountHealth {
    fn group(&mut self, d: Destination) -> Option<&mut HealthFigures> {
        match d {
            Destination::Backup => Some(&mut self.photos),
            Destination::SharedAlbums => Some(&mut self.shared_albums),
            Destination::Cache => None,
        }
    }
}

/// How many files of a group have one kind of problem and cannot be
/// retrieved from iCloud.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProblemCount {
    pub problem: CheckProblem,
    pub count: i64,
    /// Of those, files of photos and of videos (the rest: of an item of
    /// unknown kind).
    pub photos: i64,
    pub videos: i64,
    /// When the newest of them was found.
    pub last_found: Option<i64>,
}

/// A file that cannot be retrieved from iCloud, as its account's owner and
/// viewers see it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UnrecoverableFile {
    pub file: FileId,
    pub problem: CheckProblem,
    /// When the problem was first found.
    pub found_at: i64,
    /// The recorded size.
    pub size: Option<i64>,
    /// The item the file belongs to (for a file of several items, one not
    /// in the trash, the first).
    pub asset: Option<AssetId>,
    pub media_kind: MediaKind,
    /// The item is in the hidden area and the viewer has not opened it
    /// (or is otherwise not shown to them): its id, name, path, date and
    /// thumbnail are left out.
    pub hidden: bool,
    /// Relative to the group's folder.
    pub local_path: Option<String>,
    pub filename: Option<String>,
    pub taken_at: Option<i64>,
    pub thumb: Option<ThumbRef>,
}

/// A page of the files of a group that cannot be retrieved from iCloud,
/// the most recently found first.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UnrecoverablePage {
    pub items: Vec<UnrecoverableFile>,
    /// Where the next page starts, if there is one.
    pub next: Option<usize>,
}

/// The groups of the figures.
const GROUPS: &str = "('backup', 'shared_albums')";

/// The files with a problem, through their index, with the item (`fa`)
/// or the master (`fm`) each belongs to.
const PROBLEM_FILES: &str = "asset_files f INDEXED BY asset_files_problems
         LEFT JOIN assets fa ON fa.id = f.asset_id
         LEFT JOIN masters fm ON fm.id = f.master_id";

/// Whether the file `f` of [`PROBLEM_FILES`] belongs only to items in the
/// vault's trash: its item is there, or (a master's file) every item of
/// its master is.
const IN_TRASH_OF_F: &str = "(CASE WHEN f.asset_id IS NOT NULL
        THEN coalesce(fa.area = 2, 0)
        ELSE coalesce((SELECT min(x.area = 2) FROM assets x
                       WHERE x.library_id = fm.library_id
                         AND x.master_record = fm.record_name), 0)
    END)";

/// Whether the item of the file `f` of [`PROBLEM_FILES`] is still in
/// iCloud: [`crate::files::in_icloud`], read from the joined rows.
const IN_ICLOUD_OF_F: &str =
    "(f.remote_removed_at IS NULL AND coalesce(fa.icloud_state, fm.icloud_state, 0) < 2)";

/// The item the file `f` of [`PROBLEM_FILES`] belongs to: its asset, or
/// the first item of its master that is not in the trash (else the first).
const ITEM_OF_F: &str = "coalesce(f.asset_id,
        (SELECT x.id FROM assets x
         WHERE x.library_id = fm.library_id AND x.master_record = fm.record_name
         ORDER BY x.area = 2, x.id LIMIT 1))";

/// The conditions of a file of [`PROBLEM_FILES`] that is not in the trash
/// and cannot be retrieved from iCloud; `?1` is its account, `group` says
/// which of its folders.
fn unrecoverable_where(group: &str) -> String {
    format!(
        "f.check_problem IS NOT NULL AND f.account_id = ?1 AND {group}
         AND f.local_path IS NOT NULL AND NOT {IN_TRASH_OF_F} AND NOT {IN_ICLOUD_OF_F}"
    )
}

/// One group: `?2`.
const ONE_GROUP: &str = "f.destination = ?2";

/// The figures of the written files without a problem, of one account
/// (`?2`) or of all: read from the index `asset_files_health` alone. `?1`:
/// confirmed at or after it counts as recently.
fn intact_sql(one: bool) -> String {
    let filter = if one {
        "account_id = ?2 AND"
    } else {
        "?2 IS NULL AND"
    };
    format!(
        "SELECT account_id, destination, count(*), sum(verified_at IS NULL),
                sum(verified_at >= ?1), min(verified_at), sum(checksum_ok IS NULL)
         FROM asset_files
         WHERE {filter} destination IN {GROUPS}
           AND local_path IS NOT NULL AND state IN ('downloaded', 'verified')
           AND check_problem IS NULL
         GROUP BY account_id, destination"
    )
}

/// The files with a problem of one account (`?1`) or of all, through the
/// index `asset_files_problems`: whether their item is in iCloud, and when
/// the problem was found.
fn problems_sql(one: bool) -> String {
    let filter = if one {
        "f.account_id = ?1 AND"
    } else {
        "?1 IS NULL AND"
    };
    format!(
        "SELECT f.account_id, f.destination, {IN_ICLOUD_OF_F}, f.check_failed_at
         FROM {PROBLEM_FILES}
         WHERE {filter} f.check_problem IS NOT NULL AND f.destination IN {GROUPS}
           AND f.local_path IS NOT NULL AND NOT {IN_TRASH_OF_F}
           AND (f.state <> 'skipped' OR NOT {IN_ICLOUD_OF_F})"
    )
}

/// Adds the written files without a problem of one account (or of all)
/// to `out`.
fn add_intact(
    c: &Connection,
    account: Option<AccountId>,
    since: i64,
    out: &mut HashMap<AccountId, AccountHealth>,
) -> Result<()> {
    let mut stmt = c.prepare_cached(&intact_sql(account.is_some()))?;
    let mut rows = stmt.query(params![since, account])?;
    while let Some(r) = rows.next()? {
        let id: AccountId = r.get(0)?;
        let dest: String = r.get(1)?;
        let Some(g) = out
            .entry(id)
            .or_default()
            .group(parse_word(&dest, Destination::parse)?)
        else {
            continue;
        };
        g.intact = r.get(2)?;
        g.never_confirmed = r.get(3)?;
        // NULL when none of them was ever confirmed.
        g.recently_confirmed = r.get::<_, Option<i64>>(4)?.unwrap_or(0);
        g.oldest_confirmed = r.get(5)?;
        g.size_only = r.get(6)?;
    }
    Ok(())
}

/// Adds the files with a problem of one account (or of all) to `out`.
fn add_problems(
    c: &Connection,
    account: Option<AccountId>,
    out: &mut HashMap<AccountId, AccountHealth>,
) -> Result<()> {
    let mut stmt = c.prepare_cached(&problems_sql(account.is_some()))?;
    let mut rows = stmt.query(params![account])?;
    while let Some(r) = rows.next()? {
        let id: AccountId = r.get(0)?;
        let dest: String = r.get(1)?;
        let Some(g) = out
            .entry(id)
            .or_default()
            .group(parse_word(&dest, Destination::parse)?)
        else {
            continue;
        };
        if r.get::<_, bool>(2)? {
            g.awaiting += 1;
        } else {
            g.unrecoverable += 1;
        }
        let found: Option<i64> = r.get(3)?;
        g.last_found = g.last_found.max(found);
    }
    Ok(())
}

impl Reader<'_> {
    /// The health of one account; `recent_since`: files last confirmed at
    /// or after it count as recently confirmed. For those who may see the
    /// account's status (figures only, no names).
    pub fn account_health(&self, account: AccountId, recent_since: i64) -> Result<AccountHealth> {
        self.snapshot(|c| {
            let mut out = HashMap::new();
            add_intact(c, Some(account), recent_since, &mut out)?;
            add_problems(c, Some(account), &mut out)?;
            Ok(out.remove(&account).unwrap_or_default())
        })
    }

    /// The health of every account (see [`Reader::account_health`]); an
    /// account without written files is left out.
    pub fn accounts_health(&self, recent_since: i64) -> Result<HashMap<AccountId, AccountHealth>> {
        self.snapshot(|c| {
            let mut out = HashMap::new();
            add_intact(c, None, recent_since, &mut out)?;
            add_problems(c, None, &mut out)?;
            Ok(out)
        })
    }

    /// The files of a group of an account that cannot be retrieved from
    /// iCloud, by kind of problem (each kind, also when none): figures
    /// only, for those who may see the account's status.
    pub fn unrecoverable_counts(
        &self,
        account: AccountId,
        group: Destination,
    ) -> Result<Vec<ProblemCount>> {
        self.snapshot(|c| {
            let mut out: Vec<ProblemCount> = CheckProblem::ALL
                .iter()
                .map(|p| ProblemCount {
                    problem: *p,
                    count: 0,
                    photos: 0,
                    videos: 0,
                    last_found: None,
                })
                .collect();
            let mut stmt = c.prepare_cached(&format!(
                "SELECT f.check_problem, f.check_failed_at,
                        (SELECT media_kind FROM assets WHERE id = {ITEM_OF_F})
                 FROM {PROBLEM_FILES} WHERE {}",
                unrecoverable_where(ONE_GROUP)
            ))?;
            let mut rows = stmt.query(params![account, group])?;
            while let Some(r) = rows.next()? {
                let problem: CheckProblem = r.get(0)?;
                let found: Option<i64> = r.get(1)?;
                let kind = r.get::<_, Option<i64>>(2)?.map(MediaKind::from_code);
                if let Some(p) = out.iter_mut().find(|p| p.problem == problem) {
                    p.count += 1;
                    match kind {
                        Some(MediaKind::Photo) => p.photos += 1,
                        Some(MediaKind::Video) => p.videos += 1,
                        _ => {}
                    }
                    p.last_found = p.last_found.max(found);
                }
            }
            Ok(out)
        })
    }

    /// The files of a group of an account that cannot be retrieved from
    /// iCloud, the most recently found first, from `offset` on: `None`
    /// when the viewer does not see the account. The details of an item in
    /// the hidden area are left out until the viewer opens it.
    pub fn unrecoverable_files(
        &self,
        viewer: &Viewer,
        account: AccountId,
        group: Destination,
        offset: usize,
        limit: usize,
    ) -> Result<Option<UnrecoverablePage>> {
        self.scoped(viewer, |c, scope| {
            scope.require_catalog()?;
            if !scope.has_account(account) {
                return Ok(None);
            }
            let limit = crate::audit::limit(limit);
            let mut stmt = c.prepare_cached(&format!(
                "SELECT f.id, f.check_problem, f.check_failed_at, f.local_size, f.local_path,
                        {ITEM_OF_F},
                        coalesce(fm.filename,
                                 (SELECT m.filename FROM masters m
                                  WHERE m.library_id = fa.library_id
                                    AND m.record_name = fa.master_record))
                 FROM {PROBLEM_FILES} WHERE {}
                 ORDER BY f.check_failed_at DESC, f.id DESC LIMIT ?3 OFFSET ?4",
                unrecoverable_where(ONE_GROUP)
            ))?;
            let offset_sql = i64::try_from(offset).unwrap_or(i64::MAX);
            let rows: Vec<(
                FileId,
                CheckProblem,
                Option<i64>,
                Option<i64>,
                String,
                Option<AssetId>,
                Option<String>,
            )> = stmt
                .query_map(params![account, group, limit + 1, offset_sql], |r| {
                    Ok((
                        r.get(0)?,
                        r.get(1)?,
                        r.get(2)?,
                        r.get(3)?,
                        r.get(4)?,
                        r.get(5)?,
                        r.get(6)?,
                    ))
                })?
                .collect::<rusqlite::Result<_>>()?;
            let more = i64::try_from(rows.len()).unwrap_or(i64::MAX) > limit;
            let rows: Vec<_> = rows
                .into_iter()
                .take(usize::try_from(limit).unwrap_or(usize::MAX))
                .collect();
            let ids: Vec<i64> = rows.iter().filter_map(|r| r.5.map(AssetId::get)).collect();
            let summaries: HashMap<AssetId, crate::query::AssetSummary> =
                crate::query::summaries(c, &ids)?
                    .into_iter()
                    .map(|s| (s.id, s))
                    .collect();
            let items: Vec<UnrecoverableFile> = rows
                .into_iter()
                .map(|(file, problem, found, size, path, asset, filename)| {
                    let s = asset.and_then(|a| summaries.get(&a));
                    // As an item is shown anywhere else: in a library the
                    // viewer sees, and hidden only once the area is open.
                    let hidden = s.is_some_and(|s| {
                        !scope.has_library(s.library) || (s.hidden && !scope.hidden)
                    });
                    UnrecoverableFile {
                        file,
                        problem,
                        found_at: found.unwrap_or(0),
                        size,
                        asset: asset.filter(|_| !hidden),
                        media_kind: s.map_or(MediaKind::Unknown, |s| s.media_kind),
                        hidden,
                        local_path: (!hidden).then_some(path),
                        filename: filename.filter(|_| !hidden),
                        taken_at: s.and_then(|s| s.taken_at).filter(|_| !hidden),
                        thumb: s.and_then(|s| s.thumb.clone()).filter(|_| !hidden),
                    }
                })
                .collect();
            let next = more.then(|| offset + items.len());
            Ok(Some(UnrecoverablePage { items, next }))
        })
    }

    /// The files of an account (both groups) that cannot be retrieved from
    /// iCloud, to check again now, the longest known first: up to
    /// `max_files` files and about `max_bytes` bytes, counted as
    /// [`Reader::stale_backup_files`] does (the first one always). Also how
    /// many there are in all. A file being downloaded (it came back to
    /// iCloud meanwhile) is left out.
    pub fn unrecoverable_to_check(
        &self,
        account: AccountId,
        max_files: usize,
        max_bytes: u64,
    ) -> Result<(Vec<CheckFile>, usize)> {
        let both = format!("f.destination IN {GROUPS}");
        let cond = format!(
            "{} AND f.state <> 'downloading'",
            unrecoverable_where(&both)
        );
        self.snapshot(|c| {
            let total: i64 = c
                .prepare_cached(&format!(
                    "SELECT count(*) FROM {PROBLEM_FILES} WHERE {cond}"
                ))?
                .query_row(params![account], |r| r.get(0))?;
            let mut stmt = c.prepare_cached(&format!(
                "SELECT {} FROM {PROBLEM_FILES} WHERE {cond}
                 ORDER BY coalesce(f.check_failed_at, 0), f.id LIMIT ?2",
                crate::files::check_file_columns("f")
            ))?;
            let mut rows = stmt.query(params![account, crate::audit::limit(max_files)])?;
            let mut out = Vec::new();
            let mut bytes = 0u64;
            while bytes < max_bytes && out.len() < max_files {
                let Some(row) = rows.next()? else {
                    break;
                };
                let f = crate::files::check_file_from_row(row)?;
                let size = f.size.and_then(|s| u64::try_from(s).ok()).unwrap_or(0);
                bytes = bytes.saturating_add(size);
                out.push(f);
            }
            Ok((out, usize::try_from(total).unwrap_or(0)))
        })
    }
}

#[cfg(test)]
mod tests {
    use rusqlite::Connection;

    use super::*;
    use crate::migrations::{MIGRATIONS, migrate};

    fn plan(conn: &Connection, sql: &str) -> String {
        let mut stmt = conn.prepare(&format!("EXPLAIN QUERY PLAN {sql}")).unwrap();
        let args = vec![1i64; stmt.parameter_count()];
        let rows: Vec<String> = stmt
            .query_map(rusqlite::params_from_iter(args), |r| r.get(3))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap();
        rows.join("; ")
    }

    #[test]
    fn the_figures_are_read_from_their_indexes() {
        let mut conn = Connection::open_in_memory().unwrap();
        migrate(&mut conn, MIGRATIONS, None).unwrap();
        for one in [true, false] {
            let p = plan(&conn, &intact_sql(one));
            assert!(
                p.contains("USING COVERING INDEX asset_files_health"),
                "{one}: {p}"
            );
            let p = plan(&conn, &problems_sql(one));
            assert!(p.contains("asset_files_problems"), "{one}: {p}");
        }
    }
}
