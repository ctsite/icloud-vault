-- The backup of iCloud Drive ("files"): each account's switch, folder and
-- choice of folders, who sees the files, the drive's CloudKit zones and
-- their tokens, every folder and file with its state in iCloud and in the
-- vault, the contents downloaded (the current one and those kept for a
-- while after a change), tombstones and the search index.

-- The files folder: absolute, never the same as, inside or around any
-- account's photos folder or another files folder (checked on write); set
-- once. files_options: JSON whose shape belongs to the sync engine (the
-- top-level folders chosen, whether new ones are taken too, exclusions,
-- a size limit). files_state: NULL, or 'unavailable' while iCloud Drive
-- cannot be read on the web for the account (Advanced Data Protection).
ALTER TABLE accounts ADD COLUMN files_enabled INTEGER NOT NULL DEFAULT 0;
ALTER TABLE accounts ADD COLUMN files_dir TEXT;
ALTER TABLE accounts ADD COLUMN files_options TEXT NOT NULL DEFAULT '{}';
ALTER TABLE accounts ADD COLUMN files_state TEXT;
-- The last sync that read the drive, and when the first complete listing
-- of every zone was taken in.
ALTER TABLE accounts ADD COLUMN files_synced_at INTEGER;
ALTER TABLE accounts ADD COLUMN files_first_sync_at INTEGER;
CREATE UNIQUE INDEX accounts_files_dir ON accounts(files_dir) WHERE files_dir IS NOT NULL;

-- Whether a viewer sees the account's files too (photos alone otherwise).
-- Owners see them whatever this says; the super administrator sees every
-- account's.
ALTER TABLE account_access ADD COLUMN files INTEGER NOT NULL DEFAULT 0;
UPDATE account_access SET files = 1 WHERE role = 'owner';

-- The CloudKit zones of the drive's container (com.apple.clouddocs): the
-- user's own drive (com.apple.CloudDocs) and each app's library. app_name:
-- the name of an app's folder in the drive's top level; visible: the folder
-- service shows it there now.
CREATE TABLE drive_zones (
    id            INTEGER PRIMARY KEY,
    account_id    INTEGER NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
    ck_database   TEXT NOT NULL,
    zone_name     TEXT NOT NULL,
    app_name      TEXT,
    visible       INTEGER NOT NULL DEFAULT 1,
    -- The zone's change token, saved in the transaction that applied the
    -- changes it covers; full listings as for photo libraries.
    sync_token    TEXT,
    sync_token_at INTEGER,
    enumeration   INTEGER NOT NULL DEFAULT 0,
    enumerating   INTEGER NOT NULL DEFAULT 0,
    full_sync_at  INTEGER,
    created_at    INTEGER NOT NULL,
    updated_at    INTEGER NOT NULL
);
CREATE UNIQUE INDEX drive_zones_zone ON drive_zones(account_id, ck_database, zone_name);

-- The container's changes/database token per account and database.
CREATE TABLE drive_database_tokens (
    account_id  INTEGER NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
    ck_database TEXT NOT NULL,
    token       TEXT,
    updated_at  INTEGER NOT NULL,
    PRIMARY KEY (account_id, ck_database)
) WITHOUT ROWID;

-- A folder or a file, by its zone and document id. Names are as iCloud
-- sends them (without the extension). icloud_state: 0 in iCloud Drive, 1
-- in its Recently Deleted, 2 no longer in iCloud; nothing moves when it
-- changes (the vault keeps what it backed up). area: 0 in the vault, 2 in
-- the files' trash. local_path: where it is under the files folder, once
-- placed. in_tree: below the drive's visible top level (an app library's
-- own root and what is outside its documents folder are not shown);
-- selected: within what the account backs up.
CREATE TABLE drive_items (
    id               INTEGER PRIMARY KEY,
    account_id       INTEGER NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
    zone_id          INTEGER NOT NULL REFERENCES drive_zones(id) ON DELETE CASCADE,
    doc              TEXT NOT NULL,
    kind             TEXT NOT NULL,
    parent_doc       TEXT,
    name             TEXT NOT NULL DEFAULT '',
    extension        TEXT,
    size             INTEGER,
    birth_ms         INTEGER,
    mtime_ms         INTEGER,
    opened_ms        INTEGER,
    structure_tag    TEXT,
    content_tag      TEXT,
    -- iCloud's checksum of the current content, and its preview image.
    checksum         TEXT,
    thumb_checksum   TEXT,
    thumb_size       INTEGER,
    -- Folders: the bytes (previews included) and files below, as iCloud counts.
    count_bytes      INTEGER,
    count_files      INTEGER,
    icloud_state     INTEGER NOT NULL DEFAULT 0,
    left_icloud_at   INTEGER,
    -- The full listing (of its zone) that last returned it.
    seen_enumeration INTEGER NOT NULL DEFAULT 0,
    area             INTEGER NOT NULL DEFAULT 0,
    trashed_at       INTEGER,
    trashed_by       INTEGER REFERENCES users(id) ON DELETE SET NULL,
    trash_reason     TEXT,
    -- The chosen item whose removal took this one along (itself when chosen).
    trash_root       INTEGER,
    mirror_keep      INTEGER NOT NULL DEFAULT 0,
    local_path       TEXT,
    in_tree          INTEGER NOT NULL DEFAULT 0,
    selected         INTEGER NOT NULL DEFAULT 1,
    -- file.added was sent.
    announced        INTEGER NOT NULL DEFAULT 0,
    first_seen_at    INTEGER NOT NULL,
    updated_at       INTEGER NOT NULL
);
CREATE UNIQUE INDEX drive_items_doc ON drive_items(zone_id, doc);
CREATE INDEX drive_items_parent ON drive_items(zone_id, parent_doc, area);
CREATE INDEX drive_items_account ON drive_items(account_id, area, kind);
CREATE INDEX drive_items_left ON drive_items(account_id, left_icloud_at) WHERE icloud_state <> 0;
CREATE INDEX drive_items_trash ON drive_items(account_id, trashed_at) WHERE area = 2;
CREATE INDEX drive_items_local ON drive_items(account_id, local_path COLLATE NOCASE)
    WHERE local_path IS NOT NULL;

-- The contents of a file the vault has or wants: the current one
-- (superseded_at NULL) and earlier ones kept until purge_after. state: the
-- words of asset_files (pending, downloading, downloaded, verified, failed,
-- skipped, removed). local_path: relative to the files folder.
CREATE TABLE drive_files (
    id              INTEGER PRIMARY KEY,
    item_id         INTEGER NOT NULL REFERENCES drive_items(id) ON DELETE CASCADE,
    account_id      INTEGER NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
    content_tag     TEXT,
    size            INTEGER,
    checksum        TEXT,
    mtime_ms        INTEGER,
    state           TEXT NOT NULL DEFAULT 'pending',
    attempts        INTEGER NOT NULL DEFAULT 0,
    next_attempt_at INTEGER,
    last_error      TEXT,
    partial_path    TEXT,
    partial_bytes   INTEGER,
    local_path      TEXT,
    local_size      INTEGER,
    sha256          BLOB,
    checksum_ok     INTEGER,
    downloaded_at   INTEGER,
    verified_at     INTEGER,
    superseded_at   INTEGER,
    purge_after     INTEGER,
    created_at      INTEGER NOT NULL
);
CREATE INDEX drive_files_item ON drive_files(item_id, superseded_at);
CREATE INDEX drive_files_queue ON drive_files(account_id, state, next_attempt_at);
CREATE INDEX drive_files_old ON drive_files(account_id, purge_after) WHERE superseded_at IS NOT NULL;

-- Items the vault does not take (back): cleared from the trash, or no
-- longer in iCloud when first seen.
CREATE TABLE drive_purged (
    zone_id   INTEGER NOT NULL REFERENCES drive_zones(id) ON DELETE CASCADE,
    doc       TEXT NOT NULL,
    purged_at INTEGER NOT NULL,
    PRIMARY KEY (zone_id, doc)
) WITHOUT ROWID;

-- Names and the folders above them, for search (rowid = drive_items.id).
CREATE VIRTUAL TABLE drive_fts USING fts5(
    name, path,
    tokenize = 'unicode61 remove_diacritics 2'
);

CREATE TRIGGER drive_fts_delete AFTER DELETE ON drive_items BEGIN
    DELETE FROM drive_fts WHERE rowid = old.id;
END;
