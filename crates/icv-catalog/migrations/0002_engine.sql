-- What the sync engine needs beyond the first schema: how long items
-- deleted from iCloud are kept, deletions held back for confirmation,
-- tombstones of purged items, the kind of item a master is, and when an
-- item's media work was planned.

-- What happens to the local copy of an item once iCloud has deleted it for
-- good: 'keep' (the default), 'purge_after' (retention_days after iCloud
-- removed it) or 'mirror' (at once). Items in Recently Deleted are never
-- purged.
ALTER TABLE accounts ADD COLUMN retention_mode TEXT NOT NULL DEFAULT 'keep';
ALTER TABLE accounts ADD COLUMN retention_days INTEGER;
-- Set while deletions a sync found wait for someone to confirm them
-- (too many at once); cleared when they are confirmed or dismissed.
ALTER TABLE accounts ADD COLUMN deletions_held_at INTEGER;

-- 1: the owner chose to keep this item although iCloud deleted it; no
-- automatic purge touches it.
ALTER TABLE assets ADD COLUMN retained INTEGER NOT NULL DEFAULT 0;
-- When the engine last looked at the item's files to plan metadata and
-- derivatives; NULL or older than its newest file means due again.
ALTER TABLE assets ADD COLUMN media_planned_at INTEGER;

-- The kind of item a master holds (MediaKind code) and the flags it
-- implies (Live Photo, RAW), as the engine decided them from its type and
-- files. An asset that arrives without knowing its kind takes them.
ALTER TABLE masters ADD COLUMN media_kind INTEGER NOT NULL DEFAULT 0;
ALTER TABLE masters ADD COLUMN flags INTEGER NOT NULL DEFAULT 0;

-- Deletions a sync found but has not applied: the asset stays where it
-- was until they are released (below the threshold, or confirmed). Kept
-- across runs, so an interrupted run's deletions still count.
-- target_state is the icloud_state to move to: 1 Recently Deleted,
-- 2 expunged, 3 gone.
CREATE TABLE deletion_holds (
    library_id    INTEGER NOT NULL REFERENCES libraries(id) ON DELETE CASCADE,
    record_name   TEXT NOT NULL,
    account_id    INTEGER NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
    asset_id      INTEGER NOT NULL REFERENCES assets(id) ON DELETE CASCADE,
    target_state  INTEGER NOT NULL,
    date_expunged INTEGER,
    run_id        INTEGER,
    detected_at   INTEGER NOT NULL,
    PRIMARY KEY (library_id, record_name)
);
CREATE INDEX deletion_holds_account ON deletion_holds(account_id, asset_id);

-- Record names of items whose local copy was purged. A later listing of
-- the zone still returns their deleted records for a while; those are
-- ignored instead of bringing the item back. A record that comes back
-- live removes its tombstone.
CREATE TABLE purged_records (
    library_id  INTEGER NOT NULL REFERENCES libraries(id) ON DELETE CASCADE,
    record_name TEXT NOT NULL,
    record_type TEXT NOT NULL,
    purged_at   INTEGER NOT NULL,
    PRIMARY KEY (library_id, record_name)
) WITHOUT ROWID;

CREATE INDEX assets_removed ON assets(account_id, area, removed_at);
CREATE INDEX assets_media_due ON assets(account_id, id) WHERE media_planned_at IS NULL;
CREATE INDEX asset_files_local ON asset_files(account_id, destination, local_path COLLATE NOCASE)
    WHERE local_path IS NOT NULL;
