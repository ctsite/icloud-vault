-- What the sync engine needs beyond the first schema: each account's
-- vault policy, held deletions, tombstones of purged items, the kind of
-- item a master is, and when an item's media work was planned.

-- What iCloud deletions do here. 'vault' (the default): nothing; the NAS
-- keeps every photo it backed up. 'mirror': a photo that left iCloud goes
-- to the vault's trash mirror_after_days later. Photos stay in the trash
-- trash_days before they are purged, whatever the mode.
ALTER TABLE accounts ADD COLUMN vault_mode TEXT NOT NULL DEFAULT 'vault';
ALTER TABLE accounts ADD COLUMN mirror_after_days INTEGER NOT NULL DEFAULT 0;
ALTER TABLE accounts ADD COLUMN trash_days INTEGER NOT NULL DEFAULT 30;
-- Mirror mode: when it was turned on. Only photos that leave iCloud after
-- that follow iCloud; those that had left before stay where they are.
ALTER TABLE accounts ADD COLUMN mirror_since INTEGER;
-- Mirror mode only: set while unusually many deletions wait for someone to
-- confirm or dismiss them.
ALTER TABLE accounts ADD COLUMN deletions_held_at INTEGER;

-- When the engine last looked at the item's files to plan metadata and
-- derivatives; NULL means due (a new file of it was written).
ALTER TABLE assets ADD COLUMN media_planned_at INTEGER;

-- The kind of item a master holds (MediaKind code) and the flags it
-- implies (Live Photo, RAW), as the engine decided them from its type and
-- files. An asset that arrives without knowing its kind takes them.
ALTER TABLE masters ADD COLUMN media_kind INTEGER NOT NULL DEFAULT 0;
ALTER TABLE masters ADD COLUMN flags INTEGER NOT NULL DEFAULT 0;

-- Record names the vault does not take (back): items purged from the
-- vault, and items that were no longer in iCloud when first seen (nothing
-- of them was ever backed up). Later deliveries of them are ignored.
CREATE TABLE purged_records (
    library_id  INTEGER NOT NULL REFERENCES libraries(id) ON DELETE CASCADE,
    record_name TEXT NOT NULL,
    record_type TEXT NOT NULL,
    purged_at   INTEGER NOT NULL,
    PRIMARY KEY (library_id, record_name)
) WITHOUT ROWID;

CREATE INDEX assets_left_icloud ON assets(account_id, left_icloud_at) WHERE icloud_state <> 0;
CREATE INDEX assets_trash ON assets(account_id, trashed_at) WHERE area = 2;
CREATE INDEX assets_media_due ON assets(account_id, id) WHERE media_planned_at IS NULL;
CREATE INDEX album_members_removed ON album_members(library_id) WHERE icloud_removed_at IS NOT NULL;
CREATE INDEX asset_files_local ON asset_files(account_id, destination, local_path COLLATE NOCASE)
    WHERE local_path IS NOT NULL;
