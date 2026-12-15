-- When a sync last saw iCloud's version of a file change (another
-- fingerprint, checksum or size). A copy on the disk written before that
-- is older than iCloud's version: it waits to be replaced, and a check
-- that finds it as it was written does not put it back in place of the
-- newer one (which is still downloaded, or, no longer in iCloud, lost).
ALTER TABLE asset_files ADD COLUMN remote_changed_at INTEGER;

-- Copies kept from before this version while their file is not written
-- (queued again, failed, skipped, or its item gone): whether iCloud's
-- version changed since they were written is not known. One whose
-- download had matched iCloud's checksum did not (a new version clears
-- that); the others are taken as older, as of their last change, so that
-- a check does not put them back (before this version they were always
-- downloaded again).
UPDATE asset_files SET remote_changed_at = updated_at
WHERE local_path IS NOT NULL AND state NOT IN ('downloaded', 'verified')
  AND checksum_ok IS NULL;
