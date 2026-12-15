//! Connections: one writer and a small pool of readers.
//!
//! SQLite in WAL mode lets readers run while one writer commits; each
//! reader sees the snapshot of the last commit before its transaction
//! started. The catalog keeps exactly one writing connection behind a mutex
//! and opens up to [`CatalogOptions::max_readers`] read-only connections on
//! demand.
//!
//! All calls block. An async server runs them off the runtime, for example
//! `tokio::task::spawn_blocking(move || catalog.reader()?.timeline(...))`;
//! the sync engine keeps its writes on one dedicated thread (or one
//! `spawn_blocking` at a time) and batches them into large transactions.
//! [`Catalog`] is cheap to clone and can be shared freely.

use std::ops::Deref;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError, RwLock};
use std::time::Duration;

use rusqlite::trace::{TraceEvent, TraceEventCodes};
use rusqlite::{Connection, OpenFlags, Transaction, TransactionBehavior};

use crate::error::{Error, Result};
use crate::migrations::{self, MIGRATIONS, MigrationReport};
use crate::places::PlaceResolver;
use crate::time::Clock;

/// How a catalog is opened.
#[derive(Debug, Clone)]
pub struct CatalogOptions {
    /// Read connections opened at most; callers wait when all are busy.
    pub max_readers: usize,
    /// How long a connection waits for a lock before giving up.
    pub busy_timeout: Duration,
    /// Page cache per connection, in KiB.
    pub cache_size_kib: i64,
    /// Before migrating an existing database, copy it to
    /// `<file>.v<old version>.bak` (once per version).
    pub backup_before_migrate: bool,
    /// Counts the statements the connections run, for measuring. `None`
    /// (the default) counts nothing.
    pub statements: Option<Arc<StatementCounts>>,
}

impl Default for CatalogOptions {
    fn default() -> Self {
        Self {
            max_readers: 4,
            busy_timeout: Duration::from_secs(10),
            cache_size_kib: 16 * 1024,
            backup_before_migrate: true,
            statements: None,
        }
    }
}

/// The statements a catalog's connections ran since it was opened (after
/// migrating), and how long SQLite took for them: the writing connection
/// and the read connections apart. Each statement counts once per run,
/// `BEGIN` and `COMMIT` included.
#[derive(Debug, Default)]
pub struct StatementCounts {
    writer: AtomicU64,
    writer_nanos: AtomicU64,
    reader: AtomicU64,
    reader_nanos: AtomicU64,
}

/// What [`StatementCounts`] counted up to a moment.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct StatementTally {
    pub writer: u64,
    pub writer_time: Duration,
    pub reader: u64,
    pub reader_time: Duration,
}

impl StatementCounts {
    /// The counts so far.
    pub fn tally(&self) -> StatementTally {
        StatementTally {
            writer: self.writer.load(Ordering::Relaxed),
            writer_time: Duration::from_nanos(self.writer_nanos.load(Ordering::Relaxed)),
            reader: self.reader.load(Ordering::Relaxed),
            reader_time: Duration::from_nanos(self.reader_nanos.load(Ordering::Relaxed)),
        }
    }

    fn add(&self, reader: bool, took: Duration) {
        let (n, nanos) = if reader {
            (&self.reader, &self.reader_nanos)
        } else {
            (&self.writer, &self.writer_nanos)
        };
        n.fetch_add(1, Ordering::Relaxed);
        nanos.fetch_add(
            u64::try_from(took.as_nanos()).unwrap_or(u64::MAX),
            Ordering::Relaxed,
        );
    }
}

impl StatementTally {
    /// What was counted between `earlier` and this.
    pub fn since(&self, earlier: &Self) -> Self {
        Self {
            writer: self.writer - earlier.writer,
            writer_time: self.writer_time.saturating_sub(earlier.writer_time),
            reader: self.reader - earlier.reader,
            reader_time: self.reader_time.saturating_sub(earlier.reader_time),
        }
    }
}

/// Counts the statements `conn` runs, when asked to.
fn count_statements(conn: &mut Connection, options: &CatalogOptions, reader: bool) -> Result<()> {
    if let Some(counts) = options.statements.clone() {
        conn.trace_v2(
            TraceEventCodes::SQLITE_TRACE_PROFILE,
            Some(move |e: TraceEvent<'_>| {
                if let TraceEvent::Profile(_, took) = e {
                    counts.add(reader, took);
                }
            }),
        )?;
    }
    Ok(())
}

/// The catalog database. Clones share the same connections.
#[derive(Clone)]
pub struct Catalog {
    inner: Arc<Inner>,
    clock: Clock,
}

struct Inner {
    writer: Mutex<Connection>,
    /// `None` for an in-memory catalog, whose single connection serves
    /// reads too.
    readers: Option<ReaderPool>,
    path: Option<PathBuf>,
    migration: MigrationReport,
    /// Names the places of items from their coordinates, once set.
    places: RwLock<Option<Arc<dyn PlaceResolver>>>,
}

impl Catalog {
    /// Opens (creating if needed) the catalog at `path` and migrates it.
    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        Self::open_with(path, CatalogOptions::default())
    }

    pub fn open_with(path: impl AsRef<Path>, options: CatalogOptions) -> Result<Self> {
        let path = path.as_ref().to_path_buf();
        let mut writer = Connection::open_with_flags(
            &path,
            OpenFlags::SQLITE_OPEN_READ_WRITE
                | OpenFlags::SQLITE_OPEN_CREATE
                | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )?;
        configure(&writer, &options, false)?;
        let backup = if options.backup_before_migrate {
            let version = migrations::current_version(&writer)?;
            let mut name = path.as_os_str().to_owned();
            name.push(format!(".v{version}.bak"));
            Some(PathBuf::from(name))
        } else {
            None
        };
        let migration = migrations::migrate(&mut writer, MIGRATIONS, backup.as_deref())?;
        count_statements(&mut writer, &options, false)?;
        Ok(Self {
            inner: Arc::new(Inner {
                writer: Mutex::new(writer),
                readers: Some(ReaderPool {
                    path: path.clone(),
                    options: options.clone(),
                    state: Mutex::new(PoolState {
                        idle: Vec::new(),
                        open: 0,
                    }),
                    freed: Condvar::new(),
                }),
                path: Some(path),
                migration,
                places: RwLock::new(None),
            }),
            clock: Clock::system(),
        })
    }

    /// A private in-memory catalog with a single connection, for tests and
    /// tools. A [`Reader`] and a [`Writer`] cannot be held at the same time
    /// on one thread: they share the connection.
    pub fn open_in_memory() -> Result<Self> {
        let mut conn = Connection::open_in_memory()?;
        configure(&conn, &CatalogOptions::default(), false)?;
        let migration = migrations::migrate(&mut conn, MIGRATIONS, None)?;
        Ok(Self {
            inner: Arc::new(Inner {
                writer: Mutex::new(conn),
                readers: None,
                path: None,
                migration,
                places: RwLock::new(None),
            }),
            clock: Clock::system(),
        })
    }

    /// The same catalog, judging time windows (sessions, the hidden
    /// area, API tokens) by `clock`.
    pub fn with_clock(&self, clock: Clock) -> Self {
        Self {
            inner: self.inner.clone(),
            clock,
        }
    }

    /// The clock time windows are judged by.
    pub fn clock(&self) -> &Clock {
        &self.clock
    }

    /// The database file, unless in memory.
    pub fn path(&self) -> Option<&Path> {
        self.inner.path.as_deref()
    }

    /// What opening the catalog migrated.
    pub fn migration(&self) -> &MigrationReport {
        &self.inner.migration
    }

    /// A read-only connection. Blocks while all readers are in use.
    pub fn reader(&self) -> Result<Reader<'_>> {
        let conn = match &self.inner.readers {
            Some(pool) => ReadConn::Pooled {
                conn: Some(pool.take()?),
                pool,
            },
            None => ReadConn::Shared(lock(&self.inner.writer)),
        };
        Ok(Reader {
            conn,
            clock: self.clock.clone(),
        })
    }

    /// The writing connection. Blocks while another writer is held.
    pub fn writer(&self) -> Result<Writer<'_>> {
        Ok(Writer {
            conn: lock(&self.inner.writer),
            places: self.place_resolver(),
            clock: self.clock.clone(),
        })
    }

    /// Lets the catalog name the places of items from their coordinates:
    /// the batches a sync writes from now on, and [`Writer::fill_places`]
    /// for the rest. Shared by every clone of the catalog.
    pub fn set_place_resolver(&self, resolver: Arc<dyn PlaceResolver>) {
        *self
            .inner
            .places
            .write()
            .unwrap_or_else(PoisonError::into_inner) = Some(resolver);
    }

    /// The resolver [`Catalog::set_place_resolver`] set.
    pub fn place_resolver(&self) -> Option<Arc<dyn PlaceResolver>> {
        self.inner
            .places
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// The schema version of this catalog.
    pub fn schema_version(&self) -> Result<i64> {
        migrations::current_version(&lock(&self.inner.writer))
    }

    /// Writes a consistent copy of the catalog to `to` (`VACUUM INTO`),
    /// replacing a file already there. Writers wait while it runs.
    pub fn backup_to(&self, to: &Path) -> Result<()> {
        let conn = lock(&self.inner.writer);
        match std::fs::remove_file(to) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => {
                return Err(Error::Invalid(format!(
                    "cannot replace {}: {e}",
                    to.display()
                )));
            }
        }
        let target = to
            .to_str()
            .ok_or_else(|| Error::Invalid(format!("{} is not UTF-8", to.display())))?;
        conn.execute("VACUUM INTO ?1", [target])?;
        Ok(())
    }
}

/// The schema version of the catalog file at `path`, read without changing
/// it (and without migrating it).
pub fn schema_version_of(path: &Path) -> Result<i64> {
    let conn = Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )?;
    migrations::current_version(&conn)
}

/// The newest schema version this build knows.
pub fn latest_schema_version() -> i64 {
    MIGRATIONS.iter().map(|m| m.version).max().unwrap_or(0)
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    // A panic while a connection was held leaves no open transaction
    // behind (rusqlite rolls back on drop), so the connection is usable.
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

fn configure(conn: &Connection, options: &CatalogOptions, read_only: bool) -> Result<()> {
    conn.busy_timeout(options.busy_timeout)?;
    conn.set_prepared_statement_cache_capacity(128);
    if !read_only {
        let mode: String =
            conn.pragma_update_and_check(None, "journal_mode", "WAL", |r| r.get(0))?;
        // In-memory databases answer "memory".
        if !mode.eq_ignore_ascii_case("wal") && !mode.eq_ignore_ascii_case("memory") {
            return Err(Error::Invalid(format!("journal_mode is {mode}, not WAL")));
        }
    }
    conn.execute_batch(&format!(
        "PRAGMA foreign_keys = ON;
         PRAGMA synchronous = NORMAL;
         PRAGMA temp_store = MEMORY;
         PRAGMA trusted_schema = OFF;
         PRAGMA cache_size = -{};",
        options.cache_size_kib.max(512)
    ))?;
    if read_only {
        conn.pragma_update(None, "query_only", true)?;
    }
    Ok(())
}

struct ReaderPool {
    path: PathBuf,
    options: CatalogOptions,
    state: Mutex<PoolState>,
    freed: Condvar,
}

struct PoolState {
    idle: Vec<Connection>,
    open: usize,
}

impl ReaderPool {
    fn take(&self) -> Result<Connection> {
        let mut state = lock(&self.state);
        loop {
            if let Some(conn) = state.idle.pop() {
                return Ok(conn);
            }
            if state.open < self.options.max_readers.max(1) {
                state.open += 1;
                drop(state);
                return self.open_one().inspect_err(|_| {
                    lock(&self.state).open -= 1;
                    self.freed.notify_one();
                });
            }
            state = self
                .freed
                .wait(state)
                .unwrap_or_else(PoisonError::into_inner);
        }
    }

    fn open_one(&self) -> Result<Connection> {
        let mut conn = Connection::open_with_flags(
            &self.path,
            // Read-write at the file level so the WAL index can always be
            // mapped; query_only makes the connection refuse writes.
            OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )?;
        configure(&conn, &self.options, true)?;
        count_statements(&mut conn, &self.options, true)?;
        Ok(conn)
    }

    fn give_back(&self, conn: Connection) {
        // A connection left inside a transaction (after a panic) is not
        // reused.
        let mut state = lock(&self.state);
        if conn.is_autocommit() {
            state.idle.push(conn);
        } else {
            state.open -= 1;
        }
        self.freed.notify_one();
    }
}

enum ReadConn<'a> {
    Pooled {
        conn: Option<Connection>,
        pool: &'a ReaderPool,
    },
    Shared(MutexGuard<'a, Connection>),
}

impl Deref for ReadConn<'_> {
    type Target = Connection;

    fn deref(&self) -> &Connection {
        match self {
            Self::Pooled { conn, .. } => conn.as_ref().expect("connection present until drop"),
            Self::Shared(guard) => guard,
        }
    }
}

impl Drop for ReadConn<'_> {
    fn drop(&mut self) {
        if let Self::Pooled { conn, pool } = self
            && let Some(conn) = conn.take()
        {
            pool.give_back(conn);
        }
    }
}

/// A read connection. Every read of photos takes a [`Viewer`] and runs in
/// one read transaction, so it sees a single consistent snapshot.
///
/// [`Viewer`]: crate::Viewer
pub struct Reader<'a> {
    conn: ReadConn<'a>,
    pub(crate) clock: Clock,
}

impl Reader<'_> {
    /// Runs `f` inside one read transaction. Inside one already open (see
    /// [`Reader::consistent`]) it joins that one.
    pub(crate) fn snapshot<T>(&self, f: impl FnOnce(&Connection) -> Result<T>) -> Result<T> {
        if !self.conn.is_autocommit() {
            return f(&self.conn);
        }
        let tx = self.conn.unchecked_transaction()?;
        let out = f(&tx)?;
        tx.finish()?;
        Ok(out)
    }

    /// Runs several reads in one read transaction, so they all see the
    /// same snapshot even when a write commits between them (an account
    /// and its latest folder move, for example).
    pub fn consistent<T>(&self, f: impl FnOnce(&Self) -> Result<T>) -> Result<T> {
        self.snapshot(|_| f(self))
    }

    #[cfg(test)]
    pub(crate) fn conn(&self) -> &Connection {
        &self.conn
    }

    /// Bytes used by each table and index, largest first (for an "about"
    /// page and for sizing).
    pub fn storage_stats(&self) -> Result<Vec<(String, i64)>> {
        self.snapshot(|c| {
            let mut stmt =
                c.prepare("SELECT name, sum(pgsize) FROM dbstat GROUP BY name ORDER BY 2 DESC, 1")?;
            Ok(stmt
                .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
                .collect::<rusqlite::Result<_>>()?)
        })
    }
}

/// The writing connection. Writes run in `IMMEDIATE` transactions so they
/// never fail half way on a lock upgrade.
pub struct Writer<'a> {
    conn: MutexGuard<'a, Connection>,
    pub(crate) places: Option<Arc<dyn PlaceResolver>>,
    /// What time it is, for what a write records by itself (the end of
    /// signing in as someone when a session goes).
    pub(crate) clock: Clock,
}

impl Writer<'_> {
    pub(crate) fn tx(&mut self) -> Result<Transaction<'_>> {
        Ok(self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?)
    }

    pub(crate) fn conn(&self) -> &Connection {
        &self.conn
    }

    /// Lets SQLite refresh its query planner statistics. Cheap; call it
    /// after large syncs and now and then (for example hourly).
    pub fn optimize(&mut self) -> Result<()> {
        self.conn.execute_batch("PRAGMA optimize;")?;
        Ok(())
    }

    /// Moves the write-ahead log back into the database file.
    pub fn checkpoint(&mut self) -> Result<()> {
        self.conn
            .query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()))?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn readers_see_the_last_commit_while_a_write_is_open() {
        let dir = tempfile::tempdir().unwrap();
        let catalog = Catalog::open(dir.path().join("c.db")).unwrap();
        {
            let mut w = catalog.writer().unwrap();
            let tx = w.tx().unwrap();
            tx.execute(
                "INSERT INTO settings (key, value, updated_at) VALUES ('a', '1', 0)",
                [],
            )
            .unwrap();
            tx.commit().unwrap();
        }
        let mut w = catalog.writer().unwrap();
        let tx = w.tx().unwrap();
        tx.execute("UPDATE settings SET value = '2' WHERE key = 'a'", [])
            .unwrap();
        // The write transaction is open and holds the write lock; a reader
        // is not blocked and sees the committed value.
        let r = catalog.reader().unwrap();
        let v: String = r
            .snapshot(|c| {
                Ok(
                    c.query_row("SELECT value FROM settings WHERE key = 'a'", [], |r| {
                        r.get(0)
                    })?,
                )
            })
            .unwrap();
        assert_eq!(v, "1");
        tx.commit().unwrap();
        let v: String = r
            .snapshot(|c| {
                Ok(
                    c.query_row("SELECT value FROM settings WHERE key = 'a'", [], |r| {
                        r.get(0)
                    })?,
                )
            })
            .unwrap();
        assert_eq!(v, "2");
    }

    #[test]
    fn reads_in_one_consistent_call_keep_their_snapshot_while_a_write_commits() {
        let dir = tempfile::tempdir().unwrap();
        let catalog = Catalog::open(dir.path().join("c.db")).unwrap();
        let set = |sql: &str| {
            let mut w = catalog.writer().unwrap();
            let tx = w.tx().unwrap();
            tx.execute(sql, []).unwrap();
            tx.commit().unwrap();
        };
        let read = |r: &Reader<'_>| -> Result<String> {
            r.snapshot(|c| {
                Ok(
                    c.query_row("SELECT value FROM settings WHERE key = 'a'", [], |r| {
                        r.get(0)
                    })?,
                )
            })
        };
        set("INSERT INTO settings (key, value, updated_at) VALUES ('a', '1', 0)");
        let r = catalog.reader().unwrap();
        let (before, after) = r
            .consistent(|r| {
                let before = read(r)?;
                // A write commits between two reads of the same call.
                set("UPDATE settings SET value = '2' WHERE key = 'a'");
                Ok((before, read(r)?))
            })
            .unwrap();
        assert_eq!((before.as_str(), after.as_str()), ("1", "1"));
        // Once the call ends, reads see the commit; a failed call ends its
        // transaction too.
        assert!(r.conn().is_autocommit());
        assert_eq!(read(&r).unwrap(), "2");
        let err = r
            .consistent(|r| {
                read(r)?;
                Err::<(), _>(Error::Invalid("stop".into()))
            })
            .unwrap_err();
        assert!(matches!(err, Error::Invalid(_)), "{err}");
        assert!(r.conn().is_autocommit());
    }

    #[test]
    fn readers_cannot_write_and_foreign_keys_are_on() {
        let dir = tempfile::tempdir().unwrap();
        let catalog = Catalog::open(dir.path().join("c.db")).unwrap();
        let r = catalog.reader().unwrap();
        let err = r
            .conn()
            .execute(
                "INSERT INTO settings (key, value, updated_at) VALUES ('a', '1', 0)",
                [],
            )
            .unwrap_err();
        assert!(err.to_string().contains("readonly"), "{err}");
        let fk: bool = r
            .conn()
            .pragma_query_value(None, "foreign_keys", |r| r.get(0))
            .unwrap();
        assert!(fk);
        let w = catalog.writer().unwrap();
        let fk: bool = w
            .conn()
            .pragma_query_value(None, "foreign_keys", |r| r.get(0))
            .unwrap();
        assert!(fk);
        let mode: String = w
            .conn()
            .pragma_query_value(None, "journal_mode", |r| r.get(0))
            .unwrap();
        assert_eq!(mode, "wal");
    }

    #[test]
    fn the_pool_waits_for_a_free_reader() {
        let dir = tempfile::tempdir().unwrap();
        let catalog = Catalog::open_with(
            dir.path().join("c.db"),
            CatalogOptions {
                max_readers: 1,
                ..CatalogOptions::default()
            },
        )
        .unwrap();
        let first = catalog.reader().unwrap();
        let other = catalog.clone();
        let handle = std::thread::spawn(move || {
            let r = other.reader().unwrap();
            r.snapshot(|c| Ok(c.query_row("SELECT 1", [], |r| r.get::<_, i64>(0))?))
                .unwrap()
        });
        std::thread::sleep(Duration::from_millis(50));
        assert!(!handle.is_finished());
        drop(first);
        assert_eq!(handle.join().unwrap(), 1);
    }

    #[test]
    fn statements_are_counted_per_connection_when_asked() {
        let dir = tempfile::tempdir().unwrap();
        let counts = Arc::new(StatementCounts::default());
        let catalog = Catalog::open_with(
            dir.path().join("c.db"),
            CatalogOptions {
                statements: Some(counts.clone()),
                ..CatalogOptions::default()
            },
        )
        .unwrap();
        // Opening and migrating are not counted.
        assert_eq!(counts.tally(), StatementTally::default());
        {
            let mut w = catalog.writer().unwrap();
            let tx = w.tx().unwrap();
            tx.execute(
                "INSERT INTO settings (key, value, updated_at) VALUES ('a', '1', 0)",
                [],
            )
            .unwrap();
            tx.commit().unwrap();
        }
        let after_write = counts.tally();
        // BEGIN IMMEDIATE, INSERT, COMMIT.
        assert_eq!((after_write.writer, after_write.reader), (3, 0));
        let r = catalog.reader().unwrap();
        r.snapshot(|c| {
            Ok(c.query_row("SELECT value FROM settings", [], |r| r.get::<_, String>(0))?)
        })
        .unwrap();
        let read = counts.tally().since(&after_write);
        // BEGIN, SELECT, COMMIT.
        assert_eq!((read.writer, read.reader), (0, 3));
        // Not asked: nothing is counted.
        let other = Catalog::open(dir.path().join("d.db")).unwrap();
        other.reader().unwrap().storage_stats().unwrap();
        assert_eq!(counts.tally().since(&after_write).reader, 3);
    }

    #[test]
    fn reopening_keeps_data_and_does_not_migrate_again() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("c.db");
        let catalog = Catalog::open(&path).unwrap();
        assert_eq!(catalog.migration().from, 0);
        drop(catalog);
        let catalog = Catalog::open(&path).unwrap();
        let m = catalog.migration();
        assert_eq!(m.from, m.to);
        assert_eq!(m.backup, None);
        assert!(!dir.path().join("c.db.v1.bak").exists());
    }
}
