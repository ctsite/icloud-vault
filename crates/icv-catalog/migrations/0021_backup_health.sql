-- What checking a written file again found wrong with it, kept until the
-- file is confirmed again or written anew: 'missing', 'size' (not the
-- recorded size) or 'hash' (not the recorded content), and when that was
-- first found. A file with a problem whose item is still in iCloud waits to
-- be downloaded again; one whose item is no longer there can only come back
-- from the NAS's own backups. The backup health summary counts both, and
-- lists the second.
ALTER TABLE asset_files ADD COLUMN check_problem TEXT;
ALTER TABLE asset_files ADD COLUMN check_failed_at INTEGER;

-- Checks before this version noted the problem only in last_error (until a
-- failed download replaced it): what is still there is taken over, found
-- when the row last changed.
UPDATE asset_files
SET check_problem = CASE
        WHEN last_error LIKE 'verification: missing%' THEN 'missing'
        WHEN last_error LIKE 'verification: size%' THEN 'size'
        ELSE 'hash'
    END,
    check_failed_at = updated_at
WHERE local_path IS NOT NULL AND verified_at IS NULL
  AND (last_error LIKE 'verification: missing%' OR last_error LIKE 'verification: size%'
       OR last_error LIKE 'verification: hash%');

-- The summary of the written files of the photos and shared albums (not
-- the cache), read from the index alone (the columns of the condition are
-- in it too, for SQLite to see that): when each was last confirmed, and
-- whether its download was compared with iCloud's checksum.
CREATE INDEX asset_files_health ON asset_files(account_id, destination, verified_at,
        checksum_ok, state, check_problem, local_path IS NOT NULL)
    WHERE destination IN ('backup', 'shared_albums') AND local_path IS NOT NULL
      AND state IN ('downloaded', 'verified') AND check_problem IS NULL;
-- The files with a problem (few).
CREATE INDEX asset_files_problems ON asset_files(account_id, destination)
    WHERE check_problem IS NOT NULL;
