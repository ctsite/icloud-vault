//! Versioned, forward-only schema migrations.
//!
//! The schema version is SQLite's `user_version`; `schema_migrations` keeps
//! the history. Each migration runs in its own `IMMEDIATE` transaction
//! together with the version bump, so a failure leaves the database at the
//! previous version. A database whose version is newer than the newest
//! migration this build knows is refused rather than guessed at.
//!
//! Rules for new migrations:
//! * Never edit a released migration; add the next one.
//! * Foreign keys are enforced on every connection and `PRAGMA
//!   foreign_keys` cannot change inside a transaction. A migration that has
//!   to rebuild a table follows SQLite's twelve-step procedure, which the
//!   runner would have to support by turning foreign keys off around it.

use std::path::{Path, PathBuf};

use rusqlite::{Connection, TransactionBehavior};

use crate::error::{Error, Result};
use crate::time::now_ms;

/// One step of the schema.
#[derive(Debug, Clone, Copy)]
pub struct Migration {
    pub version: i64,
    pub name: &'static str,
    pub sql: &'static str,
}

/// The migrations of this build, in order.
pub const MIGRATIONS: &[Migration] = &[
    Migration {
        version: 1,
        name: "initial",
        sql: include_str!("../migrations/0001_initial.sql"),
    },
    Migration {
        version: 2,
        name: "engine",
        sql: include_str!("../migrations/0002_engine.sql"),
    },
    Migration {
        version: 3,
        name: "server",
        sql: include_str!("../migrations/0003_server.sql"),
    },
    Migration {
        version: 4,
        name: "album_site",
        sql: include_str!("../migrations/0004_album_site.sql"),
    },
    Migration {
        version: 5,
        name: "passkeys",
        sql: include_str!("../migrations/0005_passkeys.sql"),
    },
    Migration {
        version: 6,
        name: "account_verified",
        sql: include_str!("../migrations/0006_account_verified.sql"),
    },
    Migration {
        version: 7,
        name: "free_space",
        sql: include_str!("../migrations/0007_free_space.sql"),
    },
    Migration {
        version: 8,
        name: "drive",
        sql: include_str!("../migrations/0008_drive.sql"),
    },
    Migration {
        version: 9,
        name: "drive_round2",
        sql: include_str!("../migrations/0009_drive_round2.sql"),
    },
    Migration {
        version: 10,
        name: "video_durations",
        sql: include_str!("../migrations/0010_video_durations.sql"),
    },
    Migration {
        version: 11,
        name: "media_replan",
        sql: include_str!("../migrations/0011_media_replan.sql"),
    },
    Migration {
        version: 12,
        name: "places",
        sql: include_str!("../migrations/0012_places.sql"),
    },
    Migration {
        version: 13,
        name: "people",
        sql: include_str!("../migrations/0013_people.sql"),
    },
    Migration {
        version: 14,
        name: "impersonation",
        sql: include_str!("../migrations/0014_impersonation.sql"),
    },
    Migration {
        version: 15,
        name: "last_active",
        sql: include_str!("../migrations/0015_last_active.sql"),
    },
    Migration {
        version: 16,
        name: "no_self_grants",
        sql: include_str!("../migrations/0016_no_self_grants.sql"),
    },
    Migration {
        version: 17,
        name: "acting_end",
        sql: include_str!("../migrations/0017_acting_end.sql"),
    },
    Migration {
        version: 18,
        name: "session_confirmed",
        sql: include_str!("../migrations/0018_session_confirmed.sql"),
    },
    Migration {
        version: 19,
        name: "account_folders",
        sql: include_str!("../migrations/0019_account_folders.sql"),
    },
    Migration {
        version: 20,
        name: "shared_albums",
        sql: include_str!("../migrations/0020_shared_albums.sql"),
    },
    Migration {
        version: 21,
        name: "backup_health",
        sql: include_str!("../migrations/0021_backup_health.sql"),
    },
    Migration {
        version: 22,
        name: "remote_changed",
        sql: include_str!("../migrations/0022_remote_changed.sql"),
    },
    Migration {
        version: 23,
        name: "storage_days",
        sql: include_str!("../migrations/0023_storage_days.sql"),
    },
];

/// The schema version this build writes.
pub fn latest_version() -> i64 {
    MIGRATIONS.last().map_or(0, |m| m.version)
}

/// What [`migrate`] did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MigrationReport {
    pub from: i64,
    pub to: i64,
    /// The copy made before migrating an existing database, if any.
    pub backup: Option<PathBuf>,
}

/// The schema version of a database.
pub fn current_version(conn: &Connection) -> Result<i64> {
    Ok(conn.pragma_query_value(None, "user_version", |r| r.get(0))?)
}

/// Brings a database up to the last of `migrations`.
///
/// When `backup_to` is given and the database already holds a schema that
/// is about to change, a consistent copy is written there first (`VACUUM
/// INTO`).
pub fn migrate(
    conn: &mut Connection,
    migrations: &[Migration],
    backup_to: Option<&Path>,
) -> Result<MigrationReport> {
    check_order(migrations)?;
    let latest = migrations.last().map_or(0, |m| m.version);
    let from = current_version(conn)?;
    if from > latest {
        return Err(Error::SchemaTooNew {
            found: from,
            supported: latest,
        });
    }
    let pending: Vec<&Migration> = migrations.iter().filter(|m| m.version > from).collect();
    if pending.is_empty() {
        return Ok(MigrationReport {
            from,
            to: from,
            backup: None,
        });
    }

    let backup = match backup_to {
        Some(path) if from > 0 => {
            let path = unused_name(path)?;
            let target = path
                .to_str()
                .ok_or_else(|| Error::Invalid("backup path is not UTF-8".into()))?;
            conn.execute("VACUUM INTO ?1", [target])?;
            Some(path)
        }
        _ => None,
    };

    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS schema_migrations (
             version    INTEGER PRIMARY KEY,
             name       TEXT NOT NULL,
             applied_at INTEGER NOT NULL
         )",
    )?;

    for m in pending {
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let step = || -> rusqlite::Result<()> {
            tx.execute_batch(m.sql)?;
            tx.execute(
                "INSERT INTO schema_migrations (version, name, applied_at) VALUES (?1, ?2, ?3)",
                rusqlite::params![m.version, m.name, now_ms()],
            )?;
            tx.pragma_update(None, "user_version", m.version)?;
            Ok(())
        };
        step().map_err(|source| Error::Migration {
            version: m.version,
            name: m.name,
            source,
        })?;
        tx.commit().map_err(|source| Error::Migration {
            version: m.version,
            name: m.name,
            source,
        })?;
    }

    Ok(MigrationReport {
        from,
        to: latest,
        backup,
    })
}

/// `path`, or `path.1`, `path.2`, ... when it exists (a backup left by an
/// earlier attempt is kept).
fn unused_name(path: &Path) -> Result<PathBuf> {
    if !path.exists() {
        return Ok(path.to_path_buf());
    }
    for n in 1..1000 {
        let mut name = path.as_os_str().to_owned();
        name.push(format!(".{n}"));
        let candidate = PathBuf::from(name);
        if !candidate.exists() {
            return Ok(candidate);
        }
    }
    Err(Error::Invalid(format!(
        "too many backups next to {}",
        path.display()
    )))
}

fn check_order(migrations: &[Migration]) -> Result<()> {
    let mut last = 0;
    for m in migrations {
        if m.version <= last {
            return Err(Error::Invalid(format!(
                "migration {} ({}) is out of order",
                m.version, m.name
            )));
        }
        last = m.version;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const STEP_1: Migration = Migration {
        version: 1,
        name: "one",
        sql: "CREATE TABLE a (x INTEGER);",
    };
    const STEP_2: Migration = Migration {
        version: 2,
        name: "two",
        sql: "ALTER TABLE a ADD COLUMN y TEXT; INSERT INTO a (x, y) VALUES (1, 'kept');",
    };
    const BROKEN_3: Migration = Migration {
        version: 3,
        name: "broken",
        sql: "CREATE TABLE b (z INTEGER); INSERT INTO no_such_table VALUES (1);",
    };

    fn tables(conn: &Connection) -> Vec<String> {
        let mut stmt = conn
            .prepare("SELECT name FROM sqlite_schema WHERE type = 'table' ORDER BY name")
            .unwrap();
        stmt.query_map([], |r| r.get(0))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap()
    }

    #[test]
    fn applies_steps_once_and_in_order() {
        let mut conn = Connection::open_in_memory().unwrap();
        let r = migrate(&mut conn, &[STEP_1], None).unwrap();
        assert_eq!((r.from, r.to), (0, 1));
        let r = migrate(&mut conn, &[STEP_1, STEP_2], None).unwrap();
        assert_eq!((r.from, r.to), (1, 2));
        // Running again changes nothing.
        let r = migrate(&mut conn, &[STEP_1, STEP_2], None).unwrap();
        assert_eq!((r.from, r.to), (2, 2));
        let y: String = conn.query_row("SELECT y FROM a", [], |r| r.get(0)).unwrap();
        assert_eq!(y, "kept");
        let history: Vec<(i64, String)> = conn
            .prepare("SELECT version, name FROM schema_migrations ORDER BY version")
            .unwrap()
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap();
        assert_eq!(history, vec![(1, "one".into()), (2, "two".into())]);
    }

    #[test]
    fn a_failed_step_leaves_the_previous_version() {
        let mut conn = Connection::open_in_memory().unwrap();
        migrate(&mut conn, &[STEP_1, STEP_2], None).unwrap();
        let err = migrate(&mut conn, &[STEP_1, STEP_2, BROKEN_3], None).unwrap_err();
        assert!(matches!(err, Error::Migration { version: 3, .. }), "{err}");
        assert_eq!(current_version(&conn).unwrap(), 2);
        assert!(!tables(&conn).contains(&"b".to_string()));
    }

    #[test]
    fn refuses_a_newer_database() {
        let mut conn = Connection::open_in_memory().unwrap();
        migrate(&mut conn, &[STEP_1, STEP_2], None).unwrap();
        let err = migrate(&mut conn, &[STEP_1], None).unwrap_err();
        assert!(matches!(
            err,
            Error::SchemaTooNew {
                found: 2,
                supported: 1
            }
        ));
    }

    #[test]
    fn refuses_unordered_steps() {
        let mut conn = Connection::open_in_memory().unwrap();
        assert!(migrate(&mut conn, &[STEP_2, STEP_1], None).is_err());
        assert_eq!(current_version(&conn).unwrap(), 0);
    }

    #[test]
    fn backs_up_before_changing_an_existing_schema() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("c.db");
        let backup = dir.path().join("c.db.v1.bak");
        let mut conn = Connection::open(&db).unwrap();
        // A new database needs no backup.
        let r = migrate(&mut conn, &[STEP_1], Some(&backup)).unwrap();
        assert_eq!(r.backup, None);
        assert!(!backup.exists());
        conn.execute("INSERT INTO a (x) VALUES (7)", []).unwrap();
        let r = migrate(&mut conn, &[STEP_1, STEP_2], Some(&backup)).unwrap();
        assert_eq!(r.backup.as_deref(), Some(backup.as_path()));
        let old = Connection::open(&backup).unwrap();
        assert_eq!(current_version(&old).unwrap(), 1);
        let x: i64 = old.query_row("SELECT x FROM a", [], |r| r.get(0)).unwrap();
        assert_eq!(x, 7);
    }

    #[test]
    fn video_durations_are_read_again_in_milliseconds() {
        let mut conn = Connection::open_in_memory().unwrap();
        conn.pragma_update(None, "foreign_keys", true).unwrap();
        migrate(&mut conn, &MIGRATIONS[..9], None).unwrap();
        conn.execute_batch(
            "INSERT INTO accounts (id, display_name, apple_id, backup_dir, layout_template,
                 created_at, updated_at)
             VALUES (1, 'A', 'a@example.invalid', '/b', '{yyyy}/{filename}', 0, 0);
             INSERT INTO libraries (id, account_id, ck_database, zone_name, kind, created_at,
                 updated_at)
             VALUES (1, 1, 'private', 'PrimarySync', 'primary', 0, 0);",
        )
        .unwrap();
        // What earlier versions stored (a thousand times too long) and the
        // record each came from.
        let items: &[(&str, Option<i64>, Option<&str>)] = &[
            (
                "v1",
                Some(4_250_000),
                Some(r#"{"type":"INT64","value":4250}"#),
            ),
            (
                "v2",
                Some(612_000),
                Some(r#"{"type":"DOUBLE","value":611.6}"#),
            ),
            ("v3", Some(9_000_000), None),
            ("v4", Some(1_234_567), Some("not a record")),
            ("p1", None, Some(r#"{"type":"INT64","value":0}"#)),
        ];
        for (i, (name, stored, duration)) in items.iter().enumerate() {
            conn.execute(
                "INSERT INTO assets (id, library_id, account_id, record_name, sort_key, area,
                     duration_ms, first_seen_at, updated_at)
                 VALUES (?1, 1, 1, ?2, 0, 0, ?3, 0, 0)",
                rusqlite::params![i as i64 + 1, name, stored],
            )
            .unwrap();
            if let Some(d) = duration {
                let record = if d.starts_with('{') {
                    format!(r#"{{"recordName":"{name}","fields":{{"duration":{d}}}}}"#)
                } else {
                    (*d).to_owned()
                };
                conn.execute(
                    "INSERT INTO raw_records (library_id, record_name, record_type, record,
                         updated_at)
                     VALUES (1, ?1, 'CPLAsset', ?2, 0)",
                    rusqlite::params![name, record],
                )
                .unwrap();
            }
        }
        migrate(&mut conn, MIGRATIONS, None).unwrap();
        let got: Vec<(String, Option<i64>)> = conn
            .prepare("SELECT record_name, duration_ms FROM assets ORDER BY id")
            .unwrap()
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap();
        assert_eq!(
            got,
            vec![
                ("v1".to_owned(), Some(4250)),
                ("v2".to_owned(), Some(612)),
                ("v3".to_owned(), Some(9000)),
                ("v4".to_owned(), Some(1235)),
                ("p1".to_owned(), None),
            ]
        );
    }

    #[test]
    fn places_take_the_role_of_the_address_text() {
        let mut conn = Connection::open_in_memory().unwrap();
        conn.pragma_update(None, "foreign_keys", true).unwrap();
        migrate(&mut conn, &MIGRATIONS[..11], None).unwrap();
        conn.execute_batch(
            "INSERT INTO accounts (id, display_name, apple_id, backup_dir, layout_template,
                 created_at, updated_at)
             VALUES (1, 'A', 'a@example.invalid', '/b', '{yyyy}/{filename}', 0, 0);
             INSERT INTO libraries (id, account_id, ck_database, zone_name, kind, created_at,
                 updated_at)
             VALUES (1, 1, 'private', 'PrimarySync', 'primary', 0, 0);
             INSERT INTO assets (id, library_id, account_id, record_name, sort_key, area,
                 latitude, longitude, place, first_seen_at, updated_at)
             VALUES (1, 1, 1, 'a', 0, 0, 25.03, 121.56, 'Somewhere', 0, 0),
                    (2, 1, 1, 'b', 0, 0, NULL, NULL, NULL, 0, 0);",
        )
        .unwrap();
        migrate(&mut conn, MIGRATIONS, None).unwrap();
        let columns: Vec<String> = conn
            .prepare("SELECT name FROM pragma_table_info('assets')")
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap();
        assert!(!columns.iter().any(|c| c == "place"));
        assert!(columns.iter().any(|c| c == "place_id"));
        // The item with coordinates is due; the other is not.
        let due: Vec<i64> = conn
            .prepare("SELECT id FROM assets WHERE latitude IS NOT NULL AND place_version IS NOT 3")
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap();
        assert_eq!(due, [1]);
        let plan: String = conn
            .query_row(
                "EXPLAIN QUERY PLAN SELECT id FROM assets
                 WHERE latitude IS NOT NULL AND place_version IS NOT 3 LIMIT 10",
                [],
                |r| r.get(3),
            )
            .unwrap();
        assert!(plan.contains("assets_place_due"), "{plan}");
    }

    #[test]
    fn the_search_index_takes_people_and_keeps_its_text() {
        let mut conn = Connection::open_in_memory().unwrap();
        conn.pragma_update(None, "foreign_keys", true).unwrap();
        migrate(&mut conn, &MIGRATIONS[..12], None).unwrap();
        conn.execute_batch(
            "INSERT INTO accounts (id, display_name, apple_id, backup_dir, layout_template,
                 created_at, updated_at)
             VALUES (1, 'A', 'a@example.invalid', '/b', '{yyyy}/{filename}', 0, 0);
             INSERT INTO libraries (id, account_id, ck_database, zone_name, kind, created_at,
                 updated_at)
             VALUES (1, 1, 'private', 'PrimarySync', 'primary', 0, 0);
             INSERT INTO assets (id, library_id, account_id, record_name, sort_key, area,
                 first_seen_at, updated_at)
             VALUES (7, 1, 1, 'a', 0, 0, 0, 0);
             INSERT INTO assets_fts (rowid, title, description, keywords, filename, albums,
                 places, annotations)
             VALUES (7, 'harbour walk', '', '', 'IMG_0001.HEIC', '', '', '');
             INSERT INTO people (library_id, account_id, record_name, full_name,
                 first_seen_at, updated_at)
             VALUES (1, 1, 'P1', 'Alex Example', 0, 0);
             INSERT INTO raw_records (library_id, record_name, record_type, record, updated_at)
             VALUES (1, 'P1', 'CPLPerson',
                     '{\"recordName\":\"P1\",\"fields\":{\"contactDescriptor\":{\"type\":\"BYTES\",\"value\":\"AAAA\"},\"verifiedType\":{\"type\":\"INT64\",\"value\":1}}}', 0);",
        )
        .unwrap();
        migrate(&mut conn, MIGRATIONS, None).unwrap();
        // The old text is still found, the new column is there and empty.
        let found: i64 = conn
            .query_row(
                "SELECT rowid FROM assets_fts WHERE assets_fts MATCH 'harbour'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(found, 7);
        let people: String = conn
            .query_row("SELECT people FROM assets_fts WHERE rowid = 7", [], |r| {
                r.get(0)
            })
            .unwrap();
        assert_eq!(people, "");
        // Removing the asset still removes its row of the index.
        conn.execute("DELETE FROM assets WHERE id = 7", []).unwrap();
        let left: i64 = conn
            .query_row("SELECT count(*) FROM assets_fts", [], |r| r.get(0))
            .unwrap();
        assert_eq!(left, 0);
        // A person stands for itself; contact details are gone, the rest kept.
        let canonical: String = conn
            .query_row("SELECT canonical FROM people", [], |r| r.get(0))
            .unwrap();
        assert_eq!(canonical, "P1");
        let raw: String = conn
            .query_row("SELECT record FROM raw_records", [], |r| r.get(0))
            .unwrap();
        assert!(
            !raw.contains("contactDescriptor") && raw.contains("verifiedType"),
            "{raw}"
        );
    }

    #[test]
    fn access_administrators_gave_themselves_is_taken_back() {
        let mut conn = Connection::open_in_memory().unwrap();
        conn.pragma_update(None, "foreign_keys", true).unwrap();
        migrate(&mut conn, &MIGRATIONS[..15], None).unwrap();
        conn.execute_batch(
            "INSERT INTO users (id, username, display_name, role, created_at, updated_at)
             VALUES (1, 'root', 'Root', 'super_admin', 0, 0), (2, 'ada', 'Ada', 'admin', 0, 0),
                    (3, 'ann', 'Ann', 'user', 0, 0), (4, 'bea', 'Bea', 'admin', 0, 0),
                    (5, 'cid', 'Cid', 'admin', 0, 0);
             INSERT INTO accounts (id, display_name, apple_id, backup_dir, layout_template,
                 created_by, created_at, updated_at)
             VALUES (1, 'A', 'a@example.invalid', '/a', '{yyyy}/{filename}', 3, 10, 10);
             -- ann linked it herself; then ada was made the owner, and ann
             -- stayed a viewer with the files.
             INSERT INTO account_access (account_id, user_id, role, granted_by, granted_at, files)
             VALUES (1, 3, 'viewer', 3, 10, 1), (1, 2, 'owner', 1, 20, 1),
             -- root gave themself access.
                    (1, 1, 'viewer', 1, 30, 0),
             -- ada added bea; bea let herself see the files.
                    (1, 4, 'viewer', 2, 40, 1),
             -- ada added cid; cid let himself see the files, ada took them
             -- away and gave them again.
                    (1, 5, 'viewer', 2, 40, 1);
             INSERT INTO audit_log (at, actor_user_id, actor_name, action, target_type,
                 target_id, account_id, detail)
             VALUES (10, 3, 'ann', 'account.create', 'account', 1, 1, '{\"owner\":3}'),
                    (20, 1, 'root', 'account.owner_change', 'user', 2, 1,
                     '{\"role\":\"owner\",\"previousOwnerId\":3}'),
                    (30, 1, 'root', 'access.self_grant', 'user', 1, 1, '{\"role\":\"viewer\"}'),
                    (40, 2, 'ada', 'access.grant', 'user', 4, 1, '{\"role\":\"viewer\"}'),
                    (40, 2, 'ada', 'access.grant', 'user', 5, 1, '{\"role\":\"viewer\"}'),
                    (50, 4, 'bea', 'access.self_grant', 'user', 4, 1,
                     '{\"role\":\"viewer\",\"files\":true}'),
                    (50, 5, 'cid', 'access.self_grant', 'user', 5, 1,
                     '{\"role\":\"viewer\",\"files\":true}'),
                    (60, 2, 'ada', 'access.files_revoke', 'user', 5, 1,
                     '{\"role\":\"viewer\",\"files\":false}'),
                    (70, 2, 'ada', 'access.files_grant', 'user', 5, 1,
                     '{\"role\":\"viewer\",\"files\":true}');",
        )
        .unwrap();
        migrate(&mut conn, MIGRATIONS, None).unwrap();
        let access: Vec<(i64, String, bool)> = conn
            .prepare("SELECT user_id, role, files FROM account_access ORDER BY user_id")
            .unwrap()
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap();
        assert_eq!(
            access,
            vec![
                (2, "owner".to_owned(), true),
                (3, "viewer".to_owned(), true),
                (4, "viewer".to_owned(), false),
                (5, "viewer".to_owned(), true),
            ]
        );
        let entries: Vec<(Option<i64>, String, String, i64, i64, String)> = conn
            .prepare(
                "SELECT actor_user_id, actor_name, action, target_id, account_id, detail
                 FROM audit_log WHERE id > 9 ORDER BY id",
            )
            .unwrap()
            .query_map([], |r| {
                Ok((
                    r.get(0)?,
                    r.get(1)?,
                    r.get(2)?,
                    r.get(3)?,
                    r.get(4)?,
                    r.get(5)?,
                ))
            })
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap();
        assert_eq!(entries.len(), 2, "{entries:?}");
        assert_eq!(
            (
                &entries[0].0,
                entries[0].1.as_str(),
                entries[0].2.as_str(),
                entries[0].3
            ),
            (&None, "system", "access.revoke", 1)
        );
        assert_eq!(
            (
                &entries[1].0,
                entries[1].1.as_str(),
                entries[1].2.as_str(),
                entries[1].3
            ),
            (&None, "system", "access.files_revoke", 4)
        );
        let detail: serde_json::Value = serde_json::from_str(&entries[0].5).unwrap();
        assert_eq!(detail["reason"], "self_grant");
        assert_eq!(detail["targetName"], "root");
        let detail: serde_json::Value = serde_json::from_str(&entries[1].5).unwrap();
        assert_eq!(detail["files"], false);
        assert_eq!(detail["targetName"], "bea");
    }

    #[test]
    fn the_last_activity_starts_from_the_sessions() {
        let mut conn = Connection::open_in_memory().unwrap();
        conn.pragma_update(None, "foreign_keys", true).unwrap();
        migrate(&mut conn, &MIGRATIONS[..14], None).unwrap();
        conn.execute_batch(
            "INSERT INTO users (id, username, display_name, role, last_login_at, created_at,
                 updated_at)
             VALUES (1, 'root', 'Root', 'super_admin', 100, 0, 0),
                    (2, 'ann', 'Ann', 'user', 100, 0, 0), (3, 'bob', 'Bob', 'user', NULL, 0, 0);
             INSERT INTO user_sessions (id, user_id, token_hash, mfa_pending, created_at,
                 last_seen_at, expires_at)
             VALUES (1, 1, X'01', 0, 100, 500, 9000), (2, 1, X'02', 0, 100, 300, 9000),
                    (3, 2, X'03', 1, 100, 700, 9000);",
        )
        .unwrap();
        migrate(&mut conn, MIGRATIONS, None).unwrap();
        let got: Vec<Option<i64>> = conn
            .prepare("SELECT last_active_at FROM users ORDER BY id")
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap();
        // Half signed in does not count.
        assert_eq!(got, vec![Some(500), None, None]);
    }

    #[test]
    fn problems_found_by_earlier_checks_are_taken_over() {
        let mut conn = Connection::open_in_memory().unwrap();
        conn.pragma_update(None, "foreign_keys", true).unwrap();
        migrate(&mut conn, &MIGRATIONS[..20], None).unwrap();
        conn.execute_batch(
            "INSERT INTO accounts (id, display_name, apple_id, backup_dir, layout_template,
                 created_at, updated_at)
             VALUES (1, 'A', 'a@example.invalid', '/b', '{yyyy}/{filename}', 0, 0);
             INSERT INTO libraries (id, account_id, ck_database, zone_name, kind, created_at,
                 updated_at)
             VALUES (1, 1, 'private', 'PrimarySync', 'primary', 0, 0);
             INSERT INTO masters (id, library_id, account_id, record_name, first_seen_at,
                 updated_at)
             VALUES (1, 1, 1, 'm1', 0, 0), (2, 1, 1, 'm2', 0, 0), (3, 1, 1, 'm3', 0, 0),
                    (4, 1, 1, 'm4', 0, 0), (5, 1, 1, 'm5', 0, 0), (6, 1, 1, 'm6', 0, 0);
             INSERT INTO asset_files (id, account_id, library_id, master_id, kind, destination,
                 state, last_error, local_path, verified_at, created_at, updated_at)
             VALUES
                 (1, 1, 1, 1, 'original', 'backup', 'pending', 'verification: hash', 'a', NULL,
                  0, 10),
                 (2, 1, 1, 2, 'original', 'backup', 'verified',
                  'verification: missing; no longer in iCloud', 'b', NULL, 0, 20),
                 (3, 1, 1, 3, 'original', 'shared_albums', 'downloaded',
                  'verification: size; no longer in iCloud', 'c', NULL, 0, 30),
                 -- Downloaded again since, or another error took its place.
                 (4, 1, 1, 4, 'original', 'backup', 'verified', NULL, 'd', 40, 0, 40),
                 (5, 1, 1, 5, 'original', 'backup', 'failed', 'http 500', 'e', NULL, 0, 50),
                 -- Confirmed again later.
                 (6, 1, 1, 6, 'original', 'backup', 'verified', 'verification: hash', 'f', 60,
                  0, 60);",
        )
        .unwrap();
        migrate(&mut conn, MIGRATIONS, None).unwrap();
        let got: Vec<(Option<String>, Option<i64>)> = conn
            .prepare("SELECT check_problem, check_failed_at FROM asset_files ORDER BY id")
            .unwrap()
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap();
        assert_eq!(
            got,
            vec![
                (Some("hash".to_owned()), Some(10)),
                (Some("missing".to_owned()), Some(20)),
                (Some("size".to_owned()), Some(30)),
                (None, None),
                (None, None),
                (None, None),
            ]
        );
    }

    #[test]
    fn copies_kept_while_not_written_are_taken_as_older_unless_they_matched_icloud() {
        let mut conn = Connection::open_in_memory().unwrap();
        conn.pragma_update(None, "foreign_keys", true).unwrap();
        migrate(&mut conn, &MIGRATIONS[..21], None).unwrap();
        conn.execute_batch(
            "INSERT INTO accounts (id, display_name, apple_id, backup_dir, layout_template,
                 created_at, updated_at)
             VALUES (1, 'A', 'a@example.invalid', '/b', '{yyyy}/{filename}', 0, 0);
             INSERT INTO libraries (id, account_id, ck_database, zone_name, kind, created_at,
                 updated_at)
             VALUES (1, 1, 'private', 'PrimarySync', 'primary', 0, 0);
             INSERT INTO masters (id, library_id, account_id, record_name, first_seen_at,
                 updated_at)
             VALUES (1, 1, 1, 'm1', 0, 0), (2, 1, 1, 'm2', 0, 0), (3, 1, 1, 'm3', 0, 0),
                    (4, 1, 1, 'm4', 0, 0), (5, 1, 1, 'm5', 0, 0);
             INSERT INTO asset_files (id, account_id, library_id, master_id, kind, destination,
                 state, local_path, checksum_ok, check_problem, downloaded_at, created_at,
                 updated_at)
             VALUES
                 -- Waiting for a new version, or queued again: not known.
                 (1, 1, 1, 1, 'original', 'backup', 'pending', 'a', NULL, NULL, 5, 0, 10),
                 (2, 1, 1, 2, 'original', 'backup', 'removed', 'b', NULL, 'missing', 5, 0, 20),
                 -- Queued again after a download that matched iCloud's checksum.
                 (3, 1, 1, 3, 'original', 'backup', 'pending', 'c', 1, 'hash', 5, 0, 30),
                 -- Written, or never written.
                 (4, 1, 1, 4, 'original', 'backup', 'verified', 'd', NULL, NULL, 5, 0, 40),
                 (5, 1, 1, 5, 'original', 'backup', 'pending', NULL, NULL, NULL, NULL, 0, 50);",
        )
        .unwrap();
        migrate(&mut conn, MIGRATIONS, None).unwrap();
        let got: Vec<Option<i64>> = conn
            .prepare("SELECT remote_changed_at FROM asset_files ORDER BY id")
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap();
        assert_eq!(got, [Some(10), Some(20), None, None, None]);
    }

    #[test]
    fn the_last_30_days_of_written_files_are_counted_on_their_days() {
        let mut conn = Connection::open_in_memory().unwrap();
        conn.pragma_update(None, "foreign_keys", true).unwrap();
        migrate(&mut conn, &MIGRATIONS[..22], None).unwrap();
        let day = 86_400_000i64;
        let today = now_ms() / day;
        // Midday of `n` days ago.
        let at = |n: i64| (today - n) * day + day / 2;
        conn.execute_batch(&format!(
            "INSERT INTO accounts (id, display_name, apple_id, backup_dir, layout_template,
                 created_at, updated_at)
             VALUES (1, 'A', 'a@example.invalid', '/b', '{{yyyy}}/{{filename}}', 0, 0),
                    (2, 'B', 'b@example.invalid', '/c', '{{yyyy}}/{{filename}}', 0, 0);
             INSERT INTO libraries (id, account_id, ck_database, zone_name, kind, created_at,
                 updated_at)
             VALUES (1, 1, 'private', 'PrimarySync', 'primary', 0, 0),
                    (2, 2, 'private', 'PrimarySync', 'primary', 0, 0);
             INSERT INTO masters (id, library_id, account_id, record_name, first_seen_at,
                 updated_at)
             VALUES (1, 1, 1, 'm1', 0, 0), (2, 1, 1, 'm2', 0, 0), (3, 1, 1, 'm3', 0, 0),
                    (4, 1, 1, 'm4', 0, 0), (5, 1, 1, 'm5', 0, 0), (6, 1, 1, 'm6', 0, 0),
                    (7, 2, 2, 'm7', 0, 0);
             INSERT INTO assets (id, library_id, account_id, record_name, master_record,
                 sort_key, area, first_seen_at, updated_at)
             VALUES (1, 1, 1, 'a1', 'm1', 1, 0, 0, 0);
             INSERT INTO asset_files (id, account_id, library_id, master_id, kind, destination,
                 state, local_path, local_size, downloaded_at, created_at, updated_at)
             VALUES
                 (1, 1, 1, 1, 'original', 'backup', 'verified', 'a', 100, {d0}, 0, 0),
                 (2, 1, 1, 2, 'original', 'backup', 'verified', 'b', 20, {d0}, 0, 0),
                 (3, 1, 1, 3, 'original', 'shared_albums', 'verified', 'c', 7, {d29}, 0, 0),
                 (4, 1, 1, 4, 'thumb', 'cache', 'verified', 'd', 3, {d5}, 0, 0),
                 -- Older than 30 days, never written, or no longer kept.
                 (5, 1, 1, 5, 'original', 'backup', 'verified', 'e', 1000, {d30}, 0, 0),
                 (6, 1, 1, 6, 'original', 'backup', 'pending', NULL, NULL, NULL, 0, 0),
                 (7, 2, 2, 7, 'original', 'backup', 'pending', NULL, 50, {d0}, 0, 0);
             INSERT INTO derivatives (asset_id, account_id, purpose, source, path, size, state,
                 created_at, updated_at)
             VALUES (1, 1, 'thumb', 'local', 'x.webp', 9, 'ready', 0, {d5}),
                    (1, 1, 'preview', 'apple', NULL, 400, 'ready', 0, {d5}),
                    (1, 1, 'video', 'local', 'y.mp4', 80, 'ready', 0, {d40});
             INSERT INTO drive_zones (id, account_id, ck_database, zone_name, created_at,
                 updated_at)
             VALUES (1, 2, 'private', 'com.apple.CloudDocs', 0, 0);
             INSERT INTO drive_items (id, account_id, zone_id, doc, kind, first_seen_at,
                 updated_at)
             VALUES (1, 2, 1, 'doc1', 'file', 0, 0);
             INSERT INTO drive_files (item_id, account_id, state, local_path, local_size,
                 downloaded_at, created_at)
             VALUES (1, 2, 'verified', 'f.pdf', 11, {d1}, 0),
                    (1, 2, 'verified', 'f.v1.pdf', 5, {d1}, 0);",
            d0 = at(0),
            d1 = at(1),
            d5 = at(5),
            d29 = at(29),
            d30 = at(30),
            d40 = at(40),
        ))
        .unwrap();
        migrate(&mut conn, MIGRATIONS, None).unwrap();
        let got: Vec<(i64, i64, String, i64, i64)> = conn
            .prepare(
                "SELECT ?1 - day, account_id, kind, added, removed FROM storage_days
                 ORDER BY day DESC, account_id, kind",
            )
            .unwrap()
            .query_map([today], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
            })
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap();
        let row = |ago: i64, account: i64, kind: &str, added: i64| {
            (ago, account, kind.to_owned(), added, 0)
        };
        assert_eq!(
            got,
            vec![
                row(0, 1, "originals", 120),
                row(1, 2, "drive", 16),
                // Apple's rendition in the cache and a derivative made here.
                row(5, 1, "cache", 12),
                row(29, 1, "shared_albums", 7),
            ]
        );
        let since: String = conn
            .query_row(
                "SELECT value FROM server_state WHERE key = 'storage.since_day'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(since.parse::<i64>().unwrap(), today - 29);
        // What every kept file takes, whenever it was written.
        let totals = |conn: &Connection| -> Vec<(i64, String, i64)> {
            conn.prepare("SELECT account_id, kind, bytes FROM storage_totals ORDER BY 1, 2")
                .unwrap()
                .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
                .unwrap()
                .collect::<rusqlite::Result<_>>()
                .unwrap()
        };
        let total = |account: i64, kind: &str, bytes: i64| (account, kind.to_owned(), bytes);
        assert_eq!(
            totals(&conn),
            vec![
                total(1, "cache", 3 + 9 + 80),
                total(1, "originals", 100 + 20 + 1000),
                total(1, "shared_albums", 7),
                total(2, "drive", 16),
            ]
        );
        // From now on the triggers count; a file that only moves does not.
        conn.execute_batch(
            "UPDATE asset_files SET local_path = 'moved' WHERE id = 1;
             UPDATE asset_files SET local_path = 'g', local_size = 40, downloaded_at = 1
             WHERE id = 6;
             DELETE FROM masters WHERE id = 2;",
        )
        .unwrap();
        let (added, removed): (i64, i64) = conn
            .query_row(
                "SELECT added, removed FROM storage_days
                 WHERE day = ?1 AND account_id = 1 AND kind = 'originals'",
                [today],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert_eq!((added, removed), (160, 20));
        assert_eq!(
            totals(&conn),
            vec![
                total(1, "cache", 92),
                total(1, "originals", 1120 + 40 - 20),
                total(1, "shared_albums", 7),
                total(2, "drive", 16),
            ]
        );
    }

    #[test]
    fn the_real_schema_applies_from_empty() {
        let mut conn = Connection::open_in_memory().unwrap();
        conn.pragma_update(None, "foreign_keys", true).unwrap();
        let r = migrate(&mut conn, MIGRATIONS, None).unwrap();
        assert_eq!(r.to, latest_version());
        let names = tables(&conn);
        for t in [
            "settings",
            "users",
            "user_totp",
            "totp_recovery_codes",
            "user_sessions",
            "accounts",
            "account_secrets",
            "account_access",
            "libraries",
            "database_tokens",
            "raw_records",
            "masters",
            "assets",
            "asset_files",
            "derivatives",
            "asset_exif",
            "albums",
            "album_members",
            "people",
            "face_crops",
            "asset_faces",
            "assets_fts",
            "sync_runs",
            "sync_failures",
            "jobs",
            "api_tokens",
            "api_token_scopes",
            "api_token_accounts",
            "events",
            "integrations",
            "integration_accounts",
            "deliveries",
            "annotations",
            "notifications",
            "notification_channels",
            "audit_log",
            "apple_sign_ins",
            "channel_subscriptions",
            "notification_deliveries",
            "server_state",
            "storage_days",
            "storage_totals",
            "schema_migrations",
        ] {
            assert!(names.contains(&t.to_string()), "missing table {t}");
        }
        let fk: Vec<(String, i64)> = conn
            .prepare("PRAGMA foreign_key_check")
            .unwrap()
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap();
        assert!(fk.is_empty());
    }
}
