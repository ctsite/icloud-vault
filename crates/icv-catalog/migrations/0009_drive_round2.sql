-- What a second look at a real iCloud Drive showed, and mirror mode's hold
-- for files.

-- Items in iCloud's Recently Deleted: when iCloud empties them from it.
ALTER TABLE drive_items ADD COLUMN icloud_expires_at INTEGER;
-- icloud_state comes from a folder above (it went to Recently Deleted or
-- left iCloud with what is in it), not from the item's own record.
ALTER TABLE drive_items ADD COLUMN icloud_inherited INTEGER NOT NULL DEFAULT 0;
-- The zone's hidden `.Trash` folder, where iCloud keeps Recently Deleted.
ALTER TABLE drive_items ADD COLUMN trash_dir INTEGER NOT NULL DEFAULT 0;

-- A cleared folder's name and place, so that it comes back (empty but for
-- what is new) when iCloud adds something to it.
ALTER TABLE drive_purged ADD COLUMN kind TEXT;
ALTER TABLE drive_purged ADD COLUMN name TEXT;
ALTER TABLE drive_purged ADD COLUMN parent_doc TEXT;

-- Mirror mode: set while unusually many files wait for someone to confirm
-- or dismiss their move to the files' trash.
ALTER TABLE accounts ADD COLUMN files_held_at INTEGER;
