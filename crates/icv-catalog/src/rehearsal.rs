//! Reading a copy of a catalog for a restore rehearsal, without changing
//! it.
//!
//! The copy's database is never opened where it is: SQLite writes to a
//! database in WAL mode even through a read-only connection (its `-shm`
//! file, the recovery of a WAL file), and with `immutable=1` it would skip
//! what a WAL file holds. [`open_copy`] copies the database and the files
//! SQLite keeps beside it into a folder of the caller's, reads the schema
//! version there, refuses a version newer than this build, upgrades an
//! older one there, and opens that.
//!
//! The rest is what a rehearsal checks against the folders: the files the
//! catalog records as written, and the values sealed with the master key.
//! A program notes its version in the catalog ([`PROGRAM`]), so that a
//! later rehearsal with an older program can say which one a copy needs.

use std::fs::File;
use std::path::{Path, PathBuf};

use rusqlite::{Connection, OpenFlags, OptionalExtension, params};
use serde::{Deserialize, Serialize};

use crate::db::{Catalog, CatalogOptions, Reader, Writer};
use crate::error::{Error, Result};
use crate::ids::{AccountId, ChannelId, IntegrationId, UserId};
use crate::migrations;
use crate::model::{CheckProblem, word_enum};

/// The server state under which a program notes its version
/// ([`ProgramNote`]).
pub const PROGRAM: &str = "program";

/// The program that last opened the catalog to work on it, and the schema
/// version it writes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProgramNote {
    pub version: String,
    pub schema: i64,
}

/// The files SQLite may keep beside a database, copied with it.
const BESIDE: [&str; 3] = ["-wal", "-shm", "-journal"];

/// A copy of a catalog, open in a folder of the caller's.
pub struct CatalogCopy {
    /// The copy's copy, at the schema version of this build.
    pub catalog: Catalog,
    /// The schema version of the copy.
    pub found: i64,
    /// The copy had a WAL file, which was read with it.
    pub with_wal: bool,
    /// What the copy says about the program that wrote it, if anything.
    pub written_by: Option<ProgramNote>,
}

impl CatalogCopy {
    /// Whether the copy was upgraded (in the caller's folder) to be read.
    pub fn upgraded(&self) -> bool {
        self.found < migrations::latest_version()
    }
}

/// Why a copy of a catalog cannot be used.
#[derive(Debug, thiserror::Error)]
pub enum CopyRefusal {
    #[error("there is no catalog at {0}")]
    Missing(PathBuf),
    #[error("cannot read {path}: {reason}")]
    Unreadable { path: PathBuf, reason: String },
    #[error("{path} is not a catalog of Vault for iCloud: {reason}")]
    NotACatalog { path: PathBuf, reason: String },
    /// Written by a newer program than this one.
    #[error("the catalog is version {found}, newer than the {supported} this program reads")]
    TooNew {
        found: i64,
        supported: i64,
        written_by: Option<ProgramNote>,
    },
    #[error("the catalog is damaged: {0}")]
    Damaged(String),
    #[error("the catalog cannot be upgraded from version {from}: {reason}")]
    Upgrade { from: i64, reason: String },
}

/// Opens a copy of the catalog file `file` without writing to it or
/// beside it: the file and those beside it (`-wal`, `-shm`, `-journal`)
/// are copied into `into` (an empty folder of the caller's, which must stay
/// until the copy is dropped) and opened there. A copy newer than this
/// build is refused; an older one is upgraded there; its integrity is
/// checked (`PRAGMA quick_check`) before.
pub fn open_copy(file: &Path, into: &Path) -> std::result::Result<CatalogCopy, CopyRefusal> {
    match std::fs::metadata(file) {
        Ok(m) if m.is_file() => {}
        Ok(_) => {
            return Err(CopyRefusal::NotACatalog {
                path: file.to_path_buf(),
                reason: "it is not a file".into(),
            });
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return Err(CopyRefusal::Missing(file.to_path_buf()));
        }
        Err(e) => {
            return Err(CopyRefusal::Unreadable {
                path: file.to_path_buf(),
                reason: e.to_string(),
            });
        }
    }
    let name = file
        .file_name()
        .map_or_else(|| "catalog".into(), |n| n.to_owned());
    let db = into.join(&name);
    copy_one(file, &db)?;
    let mut with_wal = false;
    for suffix in BESIDE {
        let mut from = file.as_os_str().to_owned();
        from.push(suffix);
        let from = PathBuf::from(from);
        let mut to = db.as_os_str().to_owned();
        to.push(suffix);
        match std::fs::symlink_metadata(&from) {
            Ok(m) if m.is_file() => {
                copy_one(&from, Path::new(&to))?;
                with_wal |= suffix == "-wal" && m.len() > 0;
            }
            Ok(_) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => {
                return Err(CopyRefusal::Unreadable {
                    path: from,
                    reason: e.to_string(),
                });
            }
        }
    }
    let not_ours = |reason: String| CopyRefusal::NotACatalog {
        path: file.to_path_buf(),
        reason,
    };
    let (found, written_by) = {
        let conn = Connection::open_with_flags(
            &db,
            OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )
        .map_err(|e| not_ours(e.to_string()))?;
        let found = migrations::current_version(&conn).map_err(|e| not_ours(e.to_string()))?;
        let has_history: i64 = conn
            .query_row(
                "SELECT count(*) FROM sqlite_schema WHERE type = 'table' AND name = 'schema_migrations'",
                [],
                |r| r.get(0),
            )
            .map_err(|e| not_ours(e.to_string()))?;
        if found <= 0 || has_history == 0 {
            return Err(not_ours("it has no schema of this program".into()));
        }
        // Whatever the schema, the note is read as it is, if it can be.
        let written_by = conn
            .query_row(
                "SELECT value FROM server_state WHERE key = ?1",
                [PROGRAM],
                |r| r.get::<_, String>(0),
            )
            .optional()
            .ok()
            .flatten()
            .and_then(|t| serde_json::from_str::<ProgramNote>(&t).ok());
        let supported = migrations::latest_version();
        if found > supported {
            return Err(CopyRefusal::TooNew {
                found,
                supported,
                written_by,
            });
        }
        let mut problems = Vec::new();
        let checked = conn.prepare("PRAGMA quick_check").and_then(|mut s| {
            let rows = s.query_map([], |r| r.get::<_, String>(0))?;
            for row in rows.take(10) {
                problems.push(row?);
            }
            Ok(())
        });
        if let Err(e) = checked {
            return Err(CopyRefusal::Damaged(e.to_string()));
        }
        if problems != ["ok"] {
            return Err(CopyRefusal::Damaged(problems.join("; ")));
        }
        (found, written_by)
    };
    let options = CatalogOptions {
        max_readers: 2,
        backup_before_migrate: false,
        ..CatalogOptions::default()
    };
    let catalog = Catalog::open_with(&db, options).map_err(|e| match e {
        Error::Migration { .. } => CopyRefusal::Upgrade {
            from: found,
            reason: e.to_string(),
        },
        e => CopyRefusal::Damaged(e.to_string()),
    })?;
    Ok(CatalogCopy {
        catalog,
        found,
        with_wal,
        written_by,
    })
}

/// Copies one file, reading `from` only. The copy is the caller's to
/// write (not of `from`'s mode, which may be read only).
fn copy_one(from: &Path, to: &Path) -> std::result::Result<(), CopyRefusal> {
    let unreadable = |e: std::io::Error| CopyRefusal::Unreadable {
        path: from.to_path_buf(),
        reason: e.to_string(),
    };
    let mut src = File::open(from).map_err(unreadable)?;
    let mut dst = File::create_new(to).map_err(|e| CopyRefusal::Unreadable {
        path: to.to_path_buf(),
        reason: e.to_string(),
    })?;
    std::io::copy(&mut src, &mut dst).map_err(unreadable)?;
    Ok(())
}

word_enum! {
    /// The folder of an account a written file is in.
    WrittenIn {
        /// The photos (the backup folder).
        Photos = "photos",
        /// The shared albums.
        SharedAlbums = "shared_albums",
        /// The files of iCloud Drive.
        Files = "files",
    }
}

/// A file the catalog records as written in one of an account's folders.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WrittenFile {
    pub folder: WrittenIn,
    /// Its row: of `asset_files` (photos and shared albums) or of
    /// `drive_files` (files).
    pub id: i64,
    /// Relative to the folder.
    pub local_path: String,
    pub size: Option<i64>,
    pub sha256: Option<Vec<u8>>,
    /// What a check already found wrong with it (photos and shared albums
    /// only), until it is confirmed again or written anew.
    pub problem: Option<CheckProblem>,
}

/// What a sealed value belongs to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SealedOwner {
    /// A saved Apple sign-in of an account: its iCloud session (`kind`
    /// `icloud_session`) or its Apple ID password (`password`).
    Account { account: AccountId, kind: String },
    /// A user's two-step verification secret.
    User(UserId),
    /// A webhook's signing key.
    Integration(IntegrationId),
    /// A notification channel's settings.
    Channel(ChannelId),
}

/// A value sealed with the master key, as stored.
#[derive(Clone, PartialEq, Eq)]
pub struct SealedValue {
    pub owner: SealedOwner,
    pub blob: Vec<u8>,
    pub key_id: String,
}

impl std::fmt::Debug for SealedValue {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SealedValue")
            .field("owner", &self.owner)
            .field("key_id", &self.key_id)
            .finish_non_exhaustive()
    }
}

impl Reader<'_> {
    /// The files the catalog records as written in an account's folders:
    /// its photos and its shared albums (not the cache), downloaded or
    /// verified, and the current version of each file of iCloud Drive
    /// (not the earlier versions it keeps aside, nor downloads under way).
    /// Photos first, then shared albums, then files, each in row order.
    pub fn written_files(&self, account: AccountId) -> Result<Vec<WrittenFile>> {
        self.snapshot(|c| {
            let mut out: Vec<WrittenFile> = c
                .prepare_cached(
                    "SELECT id, destination, local_path, local_size, sha256, check_problem
                     FROM asset_files
                     WHERE account_id = ?1 AND destination IN ('backup', 'shared_albums')
                       AND local_path IS NOT NULL AND state IN ('downloaded', 'verified')
                     ORDER BY destination = 'shared_albums', id",
                )?
                .query_map([account], |r| {
                    let dest: String = r.get(1)?;
                    Ok(WrittenFile {
                        folder: if dest == "shared_albums" {
                            WrittenIn::SharedAlbums
                        } else {
                            WrittenIn::Photos
                        },
                        id: r.get(0)?,
                        local_path: r.get(2)?,
                        size: r.get(3)?,
                        sha256: r.get(4)?,
                        problem: r.get(5)?,
                    })
                })?
                .collect::<rusqlite::Result<_>>()?;
            let files = c
                .prepare_cached(
                    "SELECT id, local_path, local_size, sha256 FROM drive_files
                     WHERE account_id = ?1 AND superseded_at IS NULL AND local_path IS NOT NULL
                       AND state IN ('downloaded', 'verified')
                     ORDER BY id",
                )?
                .query_map([account], |r| {
                    Ok(WrittenFile {
                        folder: WrittenIn::Files,
                        id: r.get(0)?,
                        local_path: r.get(1)?,
                        size: r.get(2)?,
                        sha256: r.get(3)?,
                        problem: None,
                    })
                })?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            out.extend(files);
            Ok(out)
        })
    }

    /// Every value sealed with the master key: the saved Apple sign-ins,
    /// the two-step verification secrets, the webhooks' keys and the
    /// notification channels' settings.
    pub fn sealed_values(&self) -> Result<Vec<SealedValue>> {
        self.snapshot(|c| {
            let mut stmt = c.prepare_cached(
                "SELECT 'account', account_id, kind, ciphertext, key_id FROM account_secrets
                 UNION ALL SELECT 'user', user_id, NULL, secret, key_id FROM user_totp
                 UNION ALL SELECT 'integration', id, NULL, secret, key_id FROM integrations
                 UNION ALL SELECT 'channel', id, NULL, config, key_id FROM notification_channels
                 ORDER BY 1, 2, 3",
            )?;
            let rows = stmt.query_map([], |r| {
                let what: String = r.get(0)?;
                let id: i64 = r.get(1)?;
                let owner = match what.as_str() {
                    "account" => SealedOwner::Account {
                        account: AccountId::new(id),
                        kind: r.get(2)?,
                    },
                    "user" => SealedOwner::User(UserId::new(id)),
                    "integration" => SealedOwner::Integration(IntegrationId::new(id)),
                    _ => SealedOwner::Channel(ChannelId::new(id)),
                };
                Ok(SealedValue {
                    owner,
                    blob: r.get(3)?,
                    key_id: r.get(4)?,
                })
            })?;
            Ok(rows.collect::<rusqlite::Result<_>>()?)
        })
    }
}

impl Writer<'_> {
    /// Notes that the program `version` works on the catalog ([`PROGRAM`]),
    /// unless it is noted already. Returns whether it wrote.
    pub fn note_program(&mut self, version: &str, now: i64) -> Result<bool> {
        let want = ProgramNote {
            version: version.to_owned(),
            schema: migrations::latest_version(),
        };
        let have: Option<String> = self
            .conn()
            .prepare_cached("SELECT value FROM server_state WHERE key = ?1")?
            .query_row(params![PROGRAM], |r| r.get(0))
            .optional()?;
        if have.and_then(|t| serde_json::from_str::<ProgramNote>(&t).ok()) == Some(want.clone()) {
            return Ok(false);
        }
        self.set_server_state(PROGRAM, &want, now)?;
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn snapshot(dir: &Path) -> Vec<(PathBuf, Vec<u8>)> {
        let mut out: Vec<(PathBuf, Vec<u8>)> = std::fs::read_dir(dir)
            .unwrap()
            .map(|e| {
                let p = e.unwrap().path();
                let bytes = std::fs::read(&p).unwrap();
                (p, bytes)
            })
            .collect();
        out.sort();
        out
    }

    #[test]
    fn a_copy_is_read_with_its_wal_file_and_never_written() {
        let dir = tempfile::tempdir().unwrap();
        let original = dir.path().join("original");
        std::fs::create_dir(&original).unwrap();
        let path = original.join("icloud-vault.db");
        let cat = Catalog::open(&path).unwrap();
        cat.writer().unwrap().note_program("1.2.3", 5).unwrap();
        // A change only the WAL file holds: the catalog stays open.
        let conn = Connection::open(&path).unwrap();
        conn.pragma_update(None, "wal_autocheckpoint", 0).unwrap();
        conn.execute(
            "INSERT INTO server_state (key, value, updated_at) VALUES ('wal-only', '1', 1)",
            [],
        )
        .unwrap();
        let copy = dir.path().join("copy");
        std::fs::create_dir(&copy).unwrap();
        for (from, _) in snapshot(&original) {
            std::fs::copy(&from, copy.join(from.file_name().unwrap())).unwrap();
        }
        drop(conn);
        drop(cat);
        let before = snapshot(&copy);
        assert!(
            before
                .iter()
                .any(|(p, b)| p.ends_with("icloud-vault.db-wal") && !b.is_empty())
        );
        let scratch = tempfile::tempdir().unwrap();
        let c = open_copy(&copy.join("icloud-vault.db"), scratch.path()).unwrap();
        assert!(c.with_wal && !c.upgraded());
        assert_eq!(c.found, migrations::latest_version());
        assert_eq!(c.written_by.as_ref().unwrap().version, "1.2.3");
        let r = c.catalog.reader().unwrap();
        assert_eq!(r.server_state::<i64>("wal-only").unwrap(), Some(1));
        drop(r);
        drop(c);
        assert_eq!(snapshot(&copy), before);
    }

    #[test]
    fn a_newer_copy_is_refused_and_an_older_one_upgraded_apart() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("icloud-vault.db");
        drop(Catalog::open(&path).unwrap());
        let conn = Connection::open(&path).unwrap();
        conn.execute(
            "INSERT INTO server_state (key, value, updated_at)
             VALUES ('program', '{\"version\":\"9.0.0\",\"schema\":999}', 1)",
            [],
        )
        .unwrap();
        conn.pragma_update(None, "user_version", 999).unwrap();
        drop(conn);
        let scratch = tempfile::tempdir().unwrap();
        match open_copy(&path, scratch.path()) {
            Err(CopyRefusal::TooNew {
                found: 999,
                written_by: Some(p),
                ..
            }) => assert_eq!(p.version, "9.0.0"),
            other => panic!("{:?}", other.err()),
        }

        let older = dir.path().join("older.db");
        let mut conn = Connection::open(&older).unwrap();
        conn.pragma_update(None, "journal_mode", "WAL").unwrap();
        let last = migrations::MIGRATIONS.len() - 1;
        migrations::migrate(&mut conn, &migrations::MIGRATIONS[..last], None).unwrap();
        drop(conn);
        let before = std::fs::read(&older).unwrap();
        let scratch = tempfile::tempdir().unwrap();
        let c = open_copy(&older, scratch.path()).unwrap();
        assert!(c.upgraded());
        assert_eq!(c.found, migrations::MIGRATIONS[last - 1].version);
        assert_eq!(
            c.catalog.schema_version().unwrap(),
            migrations::latest_version()
        );
        drop(c);
        assert_eq!(std::fs::read(&older).unwrap(), before);
        assert_eq!(
            crate::db::schema_version_of(&older).unwrap(),
            migrations::MIGRATIONS[last - 1].version
        );
    }

    #[test]
    fn what_is_not_a_catalog_is_said_so() {
        let dir = tempfile::tempdir().unwrap();
        let scratch = tempfile::tempdir().unwrap();
        let missing = dir.path().join("none.db");
        assert!(matches!(
            open_copy(&missing, scratch.path()),
            Err(CopyRefusal::Missing(_))
        ));
        let junk = dir.path().join("junk.db");
        std::fs::write(&junk, b"not a database at all, just some bytes").unwrap();
        let scratch = tempfile::tempdir().unwrap();
        assert!(matches!(
            open_copy(&junk, scratch.path()),
            Err(CopyRefusal::NotACatalog { .. })
        ));
        let empty = dir.path().join("empty.db");
        drop(Connection::open(&empty).unwrap());
        std::fs::write(&empty, b"").unwrap();
        let scratch = tempfile::tempdir().unwrap();
        assert!(matches!(
            open_copy(&empty, scratch.path()),
            Err(CopyRefusal::NotACatalog { .. })
        ));
    }

    #[test]
    fn the_program_is_noted_once_per_version() {
        let cat = Catalog::open_in_memory().unwrap();
        let mut w = cat.writer().unwrap();
        assert!(w.note_program("0.2.1", 1).unwrap());
        assert!(!w.note_program("0.2.1", 2).unwrap());
        assert!(w.note_program("0.3.0", 3).unwrap());
        drop(w);
        let note: ProgramNote = cat
            .reader()
            .unwrap()
            .server_state(PROGRAM)
            .unwrap()
            .unwrap();
        assert_eq!(note.version, "0.3.0");
        assert_eq!(note.schema, migrations::latest_version());
    }
}
