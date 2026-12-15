-- The bytes the vault's files added to their disks and removed from them,
-- by day (UTC, days since 1970-01-01), account and kind: 'originals' (the
-- photos folder), 'shared_albums' (the shared-albums folder), 'drive' (the
-- files of iCloud Drive), 'cache' (Apple's renditions and the derivatives
-- made here, in the cache). The capacity forecast reads the last 30 days;
-- rows older than 400 days are pruned.
--
-- The triggers below keep it, and storage_totals with it: a file counts
-- while the catalog records it with a path, so a file written, replaced by
-- a new download or removed (a purged item, a cleared shared album, an
-- earlier version of a file of iCloud Drive, a derivative made again) adds
-- or removes its recorded size on the day the catalog records it, by the
-- system clock. A file that only moves (another path, the same download)
-- changes nothing. Rows of an account go with it; while an account is
-- deleted its files are not counted as removed.
CREATE TABLE storage_days (
    day        INTEGER NOT NULL,
    account_id INTEGER NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
    kind       TEXT NOT NULL,
    added      INTEGER NOT NULL DEFAULT 0,
    removed    INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (day, account_id, kind)
) WITHOUT ROWID;
CREATE INDEX storage_days_account ON storage_days(account_id);

-- What each account's files take now, by kind: the sum of the sizes of the
-- files counted above, kept by the same triggers (so the figures need not
-- add up every file each time).
CREATE TABLE storage_totals (
    account_id INTEGER NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
    kind       TEXT NOT NULL,
    bytes      INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (account_id, kind)
) WITHOUT ROWID;

INSERT INTO storage_totals (account_id, kind, bytes)
SELECT account_id,
       CASE destination WHEN 'backup' THEN 'originals'
                        WHEN 'shared_albums' THEN 'shared_albums' ELSE 'cache' END,
       sum(coalesce(local_size, 0))
FROM asset_files WHERE local_path IS NOT NULL
GROUP BY 1, 2;

INSERT INTO storage_totals (account_id, kind, bytes)
SELECT account_id, 'cache', sum(coalesce(size, 0))
FROM derivatives WHERE source = 'local' AND path IS NOT NULL
GROUP BY 1
ON CONFLICT (account_id, kind) DO UPDATE SET bytes = bytes + excluded.bytes;

INSERT INTO storage_totals (account_id, kind, bytes)
SELECT account_id, 'drive', sum(coalesce(local_size, 0))
FROM drive_files WHERE local_path IS NOT NULL
GROUP BY 1;

-- The files of photos and shared albums, and Apple's renditions in the
-- cache.
CREATE TRIGGER asset_files_bytes_insert AFTER INSERT ON asset_files
WHEN NEW.local_path IS NOT NULL
BEGIN
    INSERT INTO storage_days (day, account_id, kind, added, removed)
    SELECT CAST(strftime('%s', 'now') AS INTEGER) / 86400, NEW.account_id,
           CASE NEW.destination WHEN 'backup' THEN 'originals'
                                WHEN 'shared_albums' THEN 'shared_albums' ELSE 'cache' END,
           coalesce(NEW.local_size, 0), 0
    WHERE EXISTS (SELECT 1 FROM accounts WHERE id = NEW.account_id)
    ON CONFLICT (day, account_id, kind) DO UPDATE SET added = added + excluded.added;
    INSERT INTO storage_totals (account_id, kind, bytes)
    SELECT NEW.account_id,
           CASE NEW.destination WHEN 'backup' THEN 'originals'
                                WHEN 'shared_albums' THEN 'shared_albums' ELSE 'cache' END,
           coalesce(NEW.local_size, 0)
    WHERE EXISTS (SELECT 1 FROM accounts WHERE id = NEW.account_id)
    ON CONFLICT (account_id, kind) DO UPDATE SET bytes = bytes + excluded.bytes;
END;

CREATE TRIGGER asset_files_bytes_update
AFTER UPDATE OF local_path, local_size, downloaded_at, destination, account_id ON asset_files
WHEN (OLD.local_path IS NULL) <> (NEW.local_path IS NULL)
  OR (OLD.local_path IS NOT NULL
      AND (OLD.local_size IS NOT NEW.local_size OR OLD.downloaded_at IS NOT NEW.downloaded_at
           OR OLD.destination IS NOT NEW.destination OR OLD.account_id IS NOT NEW.account_id))
BEGIN
    INSERT INTO storage_days (day, account_id, kind, added, removed)
    SELECT CAST(strftime('%s', 'now') AS INTEGER) / 86400, OLD.account_id,
           CASE OLD.destination WHEN 'backup' THEN 'originals'
                                WHEN 'shared_albums' THEN 'shared_albums' ELSE 'cache' END,
           0, coalesce(OLD.local_size, 0)
    WHERE OLD.local_path IS NOT NULL AND EXISTS (SELECT 1 FROM accounts WHERE id = OLD.account_id)
    ON CONFLICT (day, account_id, kind) DO UPDATE SET removed = removed + excluded.removed;
    INSERT INTO storage_totals (account_id, kind, bytes)
    SELECT OLD.account_id,
           CASE OLD.destination WHEN 'backup' THEN 'originals'
                                WHEN 'shared_albums' THEN 'shared_albums' ELSE 'cache' END,
           -coalesce(OLD.local_size, 0)
    WHERE OLD.local_path IS NOT NULL AND EXISTS (SELECT 1 FROM accounts WHERE id = OLD.account_id)
    ON CONFLICT (account_id, kind) DO UPDATE SET bytes = bytes + excluded.bytes;
    INSERT INTO storage_days (day, account_id, kind, added, removed)
    SELECT CAST(strftime('%s', 'now') AS INTEGER) / 86400, NEW.account_id,
           CASE NEW.destination WHEN 'backup' THEN 'originals'
                                WHEN 'shared_albums' THEN 'shared_albums' ELSE 'cache' END,
           coalesce(NEW.local_size, 0), 0
    WHERE NEW.local_path IS NOT NULL AND EXISTS (SELECT 1 FROM accounts WHERE id = NEW.account_id)
    ON CONFLICT (day, account_id, kind) DO UPDATE SET added = added + excluded.added;
    INSERT INTO storage_totals (account_id, kind, bytes)
    SELECT NEW.account_id,
           CASE NEW.destination WHEN 'backup' THEN 'originals'
                                WHEN 'shared_albums' THEN 'shared_albums' ELSE 'cache' END,
           coalesce(NEW.local_size, 0)
    WHERE NEW.local_path IS NOT NULL AND EXISTS (SELECT 1 FROM accounts WHERE id = NEW.account_id)
    ON CONFLICT (account_id, kind) DO UPDATE SET bytes = bytes + excluded.bytes;
END;

CREATE TRIGGER asset_files_bytes_delete AFTER DELETE ON asset_files
WHEN OLD.local_path IS NOT NULL
BEGIN
    INSERT INTO storage_days (day, account_id, kind, added, removed)
    SELECT CAST(strftime('%s', 'now') AS INTEGER) / 86400, OLD.account_id,
           CASE OLD.destination WHEN 'backup' THEN 'originals'
                                WHEN 'shared_albums' THEN 'shared_albums' ELSE 'cache' END,
           0, coalesce(OLD.local_size, 0)
    WHERE EXISTS (SELECT 1 FROM accounts WHERE id = OLD.account_id)
    ON CONFLICT (day, account_id, kind) DO UPDATE SET removed = removed + excluded.removed;
    INSERT INTO storage_totals (account_id, kind, bytes)
    SELECT OLD.account_id,
           CASE OLD.destination WHEN 'backup' THEN 'originals'
                                WHEN 'shared_albums' THEN 'shared_albums' ELSE 'cache' END,
           -coalesce(OLD.local_size, 0)
    WHERE EXISTS (SELECT 1 FROM accounts WHERE id = OLD.account_id)
    ON CONFLICT (account_id, kind) DO UPDATE SET bytes = bytes + excluded.bytes;
END;

-- Derivatives made here (those of Apple's point at a file above).
CREATE TRIGGER derivatives_bytes_insert AFTER INSERT ON derivatives
WHEN NEW.source = 'local' AND NEW.path IS NOT NULL
BEGIN
    INSERT INTO storage_days (day, account_id, kind, added, removed)
    SELECT CAST(strftime('%s', 'now') AS INTEGER) / 86400, NEW.account_id, 'cache',
           coalesce(NEW.size, 0), 0
    WHERE EXISTS (SELECT 1 FROM accounts WHERE id = NEW.account_id)
    ON CONFLICT (day, account_id, kind) DO UPDATE SET added = added + excluded.added;
    INSERT INTO storage_totals (account_id, kind, bytes)
    SELECT NEW.account_id, 'cache',
           coalesce(NEW.size, 0)
    WHERE EXISTS (SELECT 1 FROM accounts WHERE id = NEW.account_id)
    ON CONFLICT (account_id, kind) DO UPDATE SET bytes = bytes + excluded.bytes;
END;

CREATE TRIGGER derivatives_bytes_update
AFTER UPDATE OF source, path, size, content_hash, account_id ON derivatives
WHEN (OLD.source = 'local' AND OLD.path IS NOT NULL) <> (NEW.source = 'local' AND NEW.path IS NOT NULL)
  OR (OLD.source = 'local' AND OLD.path IS NOT NULL
      AND (OLD.path IS NOT NEW.path OR OLD.size IS NOT NEW.size
           OR OLD.content_hash IS NOT NEW.content_hash OR OLD.account_id IS NOT NEW.account_id))
BEGIN
    INSERT INTO storage_days (day, account_id, kind, added, removed)
    SELECT CAST(strftime('%s', 'now') AS INTEGER) / 86400, OLD.account_id, 'cache',
           0, coalesce(OLD.size, 0)
    WHERE OLD.source = 'local' AND OLD.path IS NOT NULL
      AND EXISTS (SELECT 1 FROM accounts WHERE id = OLD.account_id)
    ON CONFLICT (day, account_id, kind) DO UPDATE SET removed = removed + excluded.removed;
    INSERT INTO storage_totals (account_id, kind, bytes)
    SELECT OLD.account_id, 'cache',
           -coalesce(OLD.size, 0)
    WHERE OLD.source = 'local' AND OLD.path IS NOT NULL
      AND EXISTS (SELECT 1 FROM accounts WHERE id = OLD.account_id)
    ON CONFLICT (account_id, kind) DO UPDATE SET bytes = bytes + excluded.bytes;
    INSERT INTO storage_days (day, account_id, kind, added, removed)
    SELECT CAST(strftime('%s', 'now') AS INTEGER) / 86400, NEW.account_id, 'cache',
           coalesce(NEW.size, 0), 0
    WHERE NEW.source = 'local' AND NEW.path IS NOT NULL
      AND EXISTS (SELECT 1 FROM accounts WHERE id = NEW.account_id)
    ON CONFLICT (day, account_id, kind) DO UPDATE SET added = added + excluded.added;
    INSERT INTO storage_totals (account_id, kind, bytes)
    SELECT NEW.account_id, 'cache',
           coalesce(NEW.size, 0)
    WHERE NEW.source = 'local' AND NEW.path IS NOT NULL
      AND EXISTS (SELECT 1 FROM accounts WHERE id = NEW.account_id)
    ON CONFLICT (account_id, kind) DO UPDATE SET bytes = bytes + excluded.bytes;
END;

CREATE TRIGGER derivatives_bytes_delete AFTER DELETE ON derivatives
WHEN OLD.source = 'local' AND OLD.path IS NOT NULL
BEGIN
    INSERT INTO storage_days (day, account_id, kind, added, removed)
    SELECT CAST(strftime('%s', 'now') AS INTEGER) / 86400, OLD.account_id, 'cache',
           0, coalesce(OLD.size, 0)
    WHERE EXISTS (SELECT 1 FROM accounts WHERE id = OLD.account_id)
    ON CONFLICT (day, account_id, kind) DO UPDATE SET removed = removed + excluded.removed;
    INSERT INTO storage_totals (account_id, kind, bytes)
    SELECT OLD.account_id, 'cache',
           -coalesce(OLD.size, 0)
    WHERE EXISTS (SELECT 1 FROM accounts WHERE id = OLD.account_id)
    ON CONFLICT (account_id, kind) DO UPDATE SET bytes = bytes + excluded.bytes;
END;

-- The files of iCloud Drive, earlier versions kept included.
CREATE TRIGGER drive_files_bytes_insert AFTER INSERT ON drive_files
WHEN NEW.local_path IS NOT NULL
BEGIN
    INSERT INTO storage_days (day, account_id, kind, added, removed)
    SELECT CAST(strftime('%s', 'now') AS INTEGER) / 86400, NEW.account_id, 'drive',
           coalesce(NEW.local_size, 0), 0
    WHERE EXISTS (SELECT 1 FROM accounts WHERE id = NEW.account_id)
    ON CONFLICT (day, account_id, kind) DO UPDATE SET added = added + excluded.added;
    INSERT INTO storage_totals (account_id, kind, bytes)
    SELECT NEW.account_id, 'drive',
           coalesce(NEW.local_size, 0)
    WHERE EXISTS (SELECT 1 FROM accounts WHERE id = NEW.account_id)
    ON CONFLICT (account_id, kind) DO UPDATE SET bytes = bytes + excluded.bytes;
END;

CREATE TRIGGER drive_files_bytes_update
AFTER UPDATE OF local_path, local_size, downloaded_at, account_id ON drive_files
WHEN (OLD.local_path IS NULL) <> (NEW.local_path IS NULL)
  OR (OLD.local_path IS NOT NULL
      AND (OLD.local_size IS NOT NEW.local_size OR OLD.downloaded_at IS NOT NEW.downloaded_at
           OR OLD.account_id IS NOT NEW.account_id))
BEGIN
    INSERT INTO storage_days (day, account_id, kind, added, removed)
    SELECT CAST(strftime('%s', 'now') AS INTEGER) / 86400, OLD.account_id, 'drive',
           0, coalesce(OLD.local_size, 0)
    WHERE OLD.local_path IS NOT NULL AND EXISTS (SELECT 1 FROM accounts WHERE id = OLD.account_id)
    ON CONFLICT (day, account_id, kind) DO UPDATE SET removed = removed + excluded.removed;
    INSERT INTO storage_totals (account_id, kind, bytes)
    SELECT OLD.account_id, 'drive',
           -coalesce(OLD.local_size, 0)
    WHERE OLD.local_path IS NOT NULL AND EXISTS (SELECT 1 FROM accounts WHERE id = OLD.account_id)
    ON CONFLICT (account_id, kind) DO UPDATE SET bytes = bytes + excluded.bytes;
    INSERT INTO storage_days (day, account_id, kind, added, removed)
    SELECT CAST(strftime('%s', 'now') AS INTEGER) / 86400, NEW.account_id, 'drive',
           coalesce(NEW.local_size, 0), 0
    WHERE NEW.local_path IS NOT NULL AND EXISTS (SELECT 1 FROM accounts WHERE id = NEW.account_id)
    ON CONFLICT (day, account_id, kind) DO UPDATE SET added = added + excluded.added;
    INSERT INTO storage_totals (account_id, kind, bytes)
    SELECT NEW.account_id, 'drive',
           coalesce(NEW.local_size, 0)
    WHERE NEW.local_path IS NOT NULL AND EXISTS (SELECT 1 FROM accounts WHERE id = NEW.account_id)
    ON CONFLICT (account_id, kind) DO UPDATE SET bytes = bytes + excluded.bytes;
END;

CREATE TRIGGER drive_files_bytes_delete AFTER DELETE ON drive_files
WHEN OLD.local_path IS NOT NULL
BEGIN
    INSERT INTO storage_days (day, account_id, kind, added, removed)
    SELECT CAST(strftime('%s', 'now') AS INTEGER) / 86400, OLD.account_id, 'drive',
           0, coalesce(OLD.local_size, 0)
    WHERE EXISTS (SELECT 1 FROM accounts WHERE id = OLD.account_id)
    ON CONFLICT (day, account_id, kind) DO UPDATE SET removed = removed + excluded.removed;
    INSERT INTO storage_totals (account_id, kind, bytes)
    SELECT OLD.account_id, 'drive',
           -coalesce(OLD.local_size, 0)
    WHERE EXISTS (SELECT 1 FROM accounts WHERE id = OLD.account_id)
    ON CONFLICT (account_id, kind) DO UPDATE SET bytes = bytes + excluded.bytes;
END;

-- What the catalog already knows: the files it holds that were written in
-- the last 30 days (today included), on the day they were written, so
-- that the forecast need not start from nothing. What was removed in that
-- time is not known. Derivatives count from when they were last made.
INSERT INTO storage_days (day, account_id, kind, added, removed)
SELECT downloaded_at / 86400000, account_id,
       CASE destination WHEN 'backup' THEN 'originals'
                        WHEN 'shared_albums' THEN 'shared_albums' ELSE 'cache' END,
       sum(coalesce(local_size, 0)), 0
FROM asset_files
WHERE local_path IS NOT NULL
  AND downloaded_at >= (CAST(strftime('%s', 'now') AS INTEGER) / 86400 - 29) * 86400000
  AND downloaded_at < (CAST(strftime('%s', 'now') AS INTEGER) / 86400 + 1) * 86400000
GROUP BY 1, 2, 3
ON CONFLICT (day, account_id, kind) DO UPDATE SET added = added + excluded.added;

INSERT INTO storage_days (day, account_id, kind, added, removed)
SELECT updated_at / 86400000, account_id, 'cache', sum(coalesce(size, 0)), 0
FROM derivatives
WHERE source = 'local' AND path IS NOT NULL
  AND updated_at >= (CAST(strftime('%s', 'now') AS INTEGER) / 86400 - 29) * 86400000
  AND updated_at < (CAST(strftime('%s', 'now') AS INTEGER) / 86400 + 1) * 86400000
GROUP BY 1, 2
ON CONFLICT (day, account_id, kind) DO UPDATE SET added = added + excluded.added;

INSERT INTO storage_days (day, account_id, kind, added, removed)
SELECT downloaded_at / 86400000, account_id, 'drive', sum(coalesce(local_size, 0)), 0
FROM drive_files
WHERE local_path IS NOT NULL
  AND downloaded_at >= (CAST(strftime('%s', 'now') AS INTEGER) / 86400 - 29) * 86400000
  AND downloaded_at < (CAST(strftime('%s', 'now') AS INTEGER) / 86400 + 1) * 86400000
GROUP BY 1, 2
ON CONFLICT (day, account_id, kind) DO UPDATE SET added = added + excluded.added;

-- The first day the table covers: the backfilled 30 days. An account
-- counts from this day or the day it was linked, whichever is later.
INSERT INTO server_state (key, value, updated_at)
VALUES ('storage.since_day', CAST(CAST(strftime('%s', 'now') AS INTEGER) / 86400 - 29 AS TEXT),
        CAST(strftime('%s', 'now') AS INTEGER) * 1000)
ON CONFLICT (key) DO UPDATE SET value = excluded.value, updated_at = excluded.updated_at;
