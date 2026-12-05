-- iCloud's shared albums.
--
-- Each shared album an account sees is a library of the account, one per
-- album: kind 'shared_collection' for the newer kind (a CloudKit
-- SharedCollection zone: in the private database for an album the account
-- owns, in the shared database for one it subscribes to) or
-- 'shared_stream' for the older kind (sharedstreams: zone_name is the
-- album's guid, ck_database 'shared', sync_token the album's ctag at the
-- last complete listing). Their items are assets like a library's, kept
-- apart from the timeline. Their files go to the account's shared-albums
-- folder: asset_files.destination 'shared_albums', local_path relative to
-- <base_dir>/shared-albums.

-- The account's switch for its shared albums (on, for new and existing
-- accounts), and whether the vault follows iCloud's deletions there (off).
-- shared_follow_since: when following was turned on; what left iCloud
-- before is not followed.
ALTER TABLE accounts ADD COLUMN shared_albums INTEGER NOT NULL DEFAULT 1;
ALTER TABLE accounts ADD COLUMN shared_follow INTEGER NOT NULL DEFAULT 0;
ALTER TABLE accounts ADD COLUMN shared_follow_since INTEGER;

CREATE TABLE shared_albums (
    library_id    INTEGER PRIMARY KEY REFERENCES libraries(id) ON DELETE CASCADE,
    account_id    INTEGER NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
    -- The same album in another account has the same key: the zone name
    -- (newer kind) or the guid (older kind).
    album_key     TEXT NOT NULL,
    name          TEXT,
    -- The account owns the album.
    owned         INTEGER NOT NULL DEFAULT 0,
    -- The owner as Apple names them (a user record name or a person id),
    -- and their name when known.
    owner_id      TEXT,
    owner_name    TEXT,
    -- The members as JSON: [{"id", "name", "owner", "accepted"}], names
    -- only (no contact details).
    members       TEXT,
    -- Members other than the owner may add items; the album has a public
    -- web page.
    allow_contributions INTEGER,
    public        INTEGER,
    icloud_created_at INTEGER,
    -- The files are reduced copies (the older kind), not originals.
    reduced       INTEGER NOT NULL DEFAULT 0,
    -- Its folder in the shared-albums folder, chosen once; folder_key is
    -- the folder folded the way case-insensitive file systems compare.
    folder        TEXT,
    folder_key    TEXT,
    -- Not shared with the account now, since when; NULL while it is.
    unshared_at   INTEGER,
    -- The last listing that saw it shared with the account.
    seen_at       INTEGER,
    -- The older kind: until when the download links of its last listing
    -- work (its files wait for a listing after that; the links cannot be
    -- looked up one by one).
    urls_until    INTEGER,
    -- Why the last run could not sync it: a code; NULL when it could.
    error         TEXT,
    error_at      INTEGER,
    -- Following iCloud's deletions: what waits for a person to confirm
    -- (since when, how many items, whether the whole album left).
    held_at       INTEGER,
    held_items    INTEGER,
    held_whole    INTEGER NOT NULL DEFAULT 0,
    -- A person chose to keep the album when it left iCloud: it stays
    -- until it is shared again.
    kept_at       INTEGER,
    -- The album's own record (the share, or the list's entry) without
    -- keys and links.
    raw           TEXT,
    created_at    INTEGER NOT NULL,
    updated_at    INTEGER NOT NULL
);
CREATE INDEX shared_albums_key ON shared_albums(album_key);
CREATE INDEX shared_albums_account ON shared_albums(account_id);
CREATE UNIQUE INDEX shared_albums_folder ON shared_albums(account_id, folder_key)
    WHERE folder_key IS NOT NULL;

-- What a shared album says about each of its items.
CREATE TABLE shared_album_items (
    asset_id    INTEGER PRIMARY KEY REFERENCES assets(id) ON DELETE CASCADE,
    library_id  INTEGER NOT NULL REFERENCES libraries(id) ON DELETE CASCADE,
    -- Who added it, as Apple names them (see shared_albums.members).
    contributor TEXT,
    -- Items added together share a batch; when the batch was made.
    batch       TEXT,
    batch_at    INTEGER,
    -- Its place in the album.
    position    INTEGER,
    likes       INTEGER
);
CREATE INDEX shared_album_items_library ON shared_album_items(library_id, batch_at);
