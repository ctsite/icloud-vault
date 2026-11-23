-- The first schema of the catalog.
--
-- Conventions:
-- * Times are integers: milliseconds since the Unix epoch (UTC).
-- * Columns filled from iCloud records are nullable and carry no CHECK
--   lists, because what Apple sends is not under our control and SQLite
--   cannot relax a constraint without rebuilding the table. The raw record
--   JSON is kept in raw_records, so columns can be added and back-filled
--   later without asking iCloud again.
-- * Small enumerations are stored as TEXT words (or documented integers)
--   that the Rust types translate.
-- * Secrets are stored only as ciphertext produced elsewhere, never in
--   clear; tokens and sessions only as hashes.

------------------------------------------------------------------------
-- Instance
------------------------------------------------------------------------

-- Instance-wide settings, one JSON value per key.
CREATE TABLE settings (
    key        TEXT PRIMARY KEY,
    value      TEXT NOT NULL,
    updated_at INTEGER NOT NULL
);

------------------------------------------------------------------------
-- Users, sign-in, second factor
------------------------------------------------------------------------

CREATE TABLE users (
    id                   INTEGER PRIMARY KEY,
    username             TEXT NOT NULL UNIQUE COLLATE NOCASE,
    display_name         TEXT NOT NULL,
    -- A password hash in PHC string form; NULL means no password sign-in.
    password_hash        TEXT,
    -- 'super_admin', 'admin' or 'user'. The super administrator is the one
    -- user who sees every account's photos without a grant; there is at
    -- most one (index below), and once set up always one: the role only
    -- moves by a transfer, and its holder cannot be disabled or deleted.
    role                 TEXT NOT NULL,
    locale               TEXT,
    preferences          TEXT NOT NULL DEFAULT '{}',
    must_change_password INTEGER NOT NULL DEFAULT 0,
    failed_logins        INTEGER NOT NULL DEFAULT 0,
    locked_until         INTEGER,
    disabled_at          INTEGER,
    last_login_at        INTEGER,
    created_at           INTEGER NOT NULL,
    updated_at           INTEGER NOT NULL
);

CREATE UNIQUE INDEX users_super_admin ON users(role) WHERE role = 'super_admin';

-- A user's TOTP secret (ciphertext). confirmed_at is set once the user has
-- entered a first valid code; last_used_step blocks replays.
CREATE TABLE user_totp (
    user_id        INTEGER PRIMARY KEY REFERENCES users(id) ON DELETE CASCADE,
    secret         BLOB NOT NULL,
    key_id         TEXT NOT NULL,
    confirmed_at   INTEGER,
    last_used_step INTEGER,
    created_at     INTEGER NOT NULL
);

CREATE TABLE totp_recovery_codes (
    id         INTEGER PRIMARY KEY,
    user_id    INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    code_hash  BLOB NOT NULL,
    used_at    INTEGER,
    created_at INTEGER NOT NULL
);
CREATE INDEX totp_recovery_codes_user ON totp_recovery_codes(user_id);

-- Web sessions. Only the hash of the cookie value is stored.
-- mfa_pending: the password was right but the second factor is still due;
-- such a session grants nothing. elevated_until: the user re-entered the
-- password, which unlocks the hidden area until then.
CREATE TABLE user_sessions (
    id             INTEGER PRIMARY KEY,
    user_id        INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    token_hash     BLOB NOT NULL UNIQUE,
    mfa_pending    INTEGER NOT NULL DEFAULT 0,
    elevated_until INTEGER,
    ip             TEXT,
    user_agent     TEXT,
    created_at     INTEGER NOT NULL,
    last_seen_at   INTEGER NOT NULL,
    expires_at     INTEGER NOT NULL
);
CREATE INDEX user_sessions_user ON user_sessions(user_id);
CREATE INDEX user_sessions_expires ON user_sessions(expires_at);

------------------------------------------------------------------------
-- iCloud accounts and who may see them
------------------------------------------------------------------------

CREATE TABLE accounts (
    id              INTEGER PRIMARY KEY,
    display_name    TEXT NOT NULL,
    apple_id        TEXT NOT NULL,
    -- 'global' or 'china'.
    realm           TEXT NOT NULL DEFAULT 'global',
    -- Absolute path of the backup folder; unique and never nested in
    -- another account's (checked on write).
    backup_dir      TEXT NOT NULL UNIQUE,
    layout_template TEXT NOT NULL,
    -- JSON objects whose shape belongs to the sync engine.
    schedule        TEXT NOT NULL DEFAULT '{}',
    filters         TEXT NOT NULL DEFAULT '{}',
    options         TEXT NOT NULL DEFAULT '{}',
    save_password   INTEGER NOT NULL DEFAULT 1,
    enabled         INTEGER NOT NULL DEFAULT 1,
    -- 'new', 'ok', 'syncing', 'needs_reauth', 'error' or 'disabled'.
    status          TEXT NOT NULL DEFAULT 'new',
    status_detail   TEXT,
    last_sync_at    INTEGER,
    last_success_at INTEGER,
    created_by      INTEGER REFERENCES users(id) ON DELETE SET NULL,
    created_at      INTEGER NOT NULL,
    updated_at      INTEGER NOT NULL
);
CREATE UNIQUE INDEX accounts_apple_id ON accounts(apple_id COLLATE NOCASE, realm);

-- Encrypted credentials of an account: the Apple ID password (optional),
-- the web session and the trust token. kind names the secret; the blob is
-- opaque here (nonce, ciphertext and tag as the encrypting code lays them
-- out) and key_id names the key that sealed it.
CREATE TABLE account_secrets (
    account_id INTEGER NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
    kind       TEXT NOT NULL,
    ciphertext BLOB NOT NULL,
    key_id     TEXT NOT NULL,
    updated_at INTEGER NOT NULL,
    PRIMARY KEY (account_id, kind)
);

-- Who may see an account's photos: one owner and any number of viewers.
-- This is the only source of photo access for users other than the super
-- administrator, who sees every account; other administrators are not
-- exempt. Every change is written to audit_log in the same transaction.
CREATE TABLE account_access (
    account_id INTEGER NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
    user_id    INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    -- 'owner' or 'viewer'.
    role       TEXT NOT NULL,
    granted_by INTEGER REFERENCES users(id) ON DELETE SET NULL,
    granted_at INTEGER NOT NULL,
    PRIMARY KEY (account_id, user_id)
) WITHOUT ROWID;
CREATE INDEX account_access_user ON account_access(user_id, account_id);
CREATE UNIQUE INDEX account_access_owner ON account_access(account_id) WHERE role = 'owner';

------------------------------------------------------------------------
-- Libraries (CloudKit zones) and their sync state
------------------------------------------------------------------------

-- One row per zone of an account: the personal library (PrimarySync) and
-- any shared library (SharedSync-<UUID>). A shared library joined by two
-- accounts is stored once per account until de-duplication is decided.
CREATE TABLE libraries (
    id            INTEGER PRIMARY KEY,
    account_id    INTEGER NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
    -- CloudKit database: 'private' or 'shared'.
    ck_database   TEXT NOT NULL,
    zone_name     TEXT NOT NULL,
    zone_owner    TEXT,
    zone_type     TEXT,
    -- 'primary' or 'shared'.
    kind          TEXT NOT NULL,
    -- The zone's change token, saved in the transaction that applied the
    -- changes it covers.
    sync_token    TEXT,
    sync_token_at INTEGER,
    -- Full enumerations: the generation of the latest one, whether one is
    -- running, and when one last completed.
    enumeration   INTEGER NOT NULL DEFAULT 0,
    enumerating   INTEGER NOT NULL DEFAULT 0,
    full_sync_at  INTEGER,
    -- The library's counters (CPLLibraryInfo) as JSON.
    info          TEXT,
    removed_at    INTEGER,
    created_at    INTEGER NOT NULL,
    updated_at    INTEGER NOT NULL
);
CREATE UNIQUE INDEX libraries_zone ON libraries(account_id, ck_database, zone_name);

-- The change token of a whole CloudKit database (changes/database).
CREATE TABLE database_tokens (
    account_id  INTEGER NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
    ck_database TEXT NOT NULL,
    token       TEXT NOT NULL,
    updated_at  INTEGER NOT NULL,
    PRIMARY KEY (account_id, ck_database)
);

-- Every record kept from iCloud, as received. Also tells what a record name
-- was when only the name comes back (a record deleted for good).
CREATE TABLE raw_records (
    library_id  INTEGER NOT NULL REFERENCES libraries(id) ON DELETE CASCADE,
    record_name TEXT NOT NULL,
    record_type TEXT,
    change_tag  TEXT,
    record      TEXT NOT NULL,
    updated_at  INTEGER NOT NULL,
    PRIMARY KEY (library_id, record_name)
);

------------------------------------------------------------------------
-- Photos and videos
------------------------------------------------------------------------

-- icloud_state, used by masters and assets: where the record is in iCloud.
-- 0 in the library, 1 in iCloud's Recently Deleted, 2 no longer in iCloud
-- (expunged, deleted for good, or missing from a full listing). It does
-- not decide where an asset is shown: the NAS keeps it (see assets).

-- CPLMaster: the original file and Apple's renditions of it. Several
-- assets may share one master, and either may arrive first.
CREATE TABLE masters (
    id                   INTEGER PRIMARY KEY,
    library_id           INTEGER NOT NULL REFERENCES libraries(id) ON DELETE CASCADE,
    account_id           INTEGER NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
    record_name          TEXT NOT NULL,
    change_tag           TEXT,
    filename             TEXT,
    item_type            TEXT,
    width                INTEGER,
    height               INTEGER,
    original_orientation INTEGER,
    icloud_state         INTEGER NOT NULL DEFAULT 0,
    extract_version      INTEGER NOT NULL DEFAULT 0,
    seen_enumeration     INTEGER NOT NULL DEFAULT 0,
    first_seen_at        INTEGER NOT NULL,
    updated_at           INTEGER NOT NULL
);
CREATE UNIQUE INDEX masters_record ON masters(library_id, record_name);

-- CPLAsset: one item of the library as the user sees it.
--
-- sort_key is the local wall-clock time of capture in milliseconds
-- (taken_at plus the time zone offset; added_at or first_seen_at when the
-- capture date is missing). The timeline is ordered by it and its day and
-- month groups are cut from it, so groups are always contiguous.
--
-- area: 0 library, 1 hidden, 2 the vault's trash. An asset's area does not
-- follow its state in iCloud: once backed up it stays in the library (or
-- hidden) when iCloud deletes it. Only a person (or an account in mirror
-- mode) moves it to the trash, from where it is purged after a while.
-- hidden stays set in the trash so hidden photos never leak through it.
--
-- media_kind: 0 unknown, 1 photo, 2 video. flags: MediaFlags bits
-- (Live Photo, screenshot, panorama, ...), decided by the sync engine.
CREATE TABLE assets (
    id               INTEGER PRIMARY KEY,
    library_id       INTEGER NOT NULL REFERENCES libraries(id) ON DELETE CASCADE,
    account_id       INTEGER NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
    record_name      TEXT NOT NULL,
    change_tag       TEXT,
    master_record    TEXT,
    taken_at         INTEGER,
    added_at         INTEGER,
    tz_offset        INTEGER,
    tz_name          TEXT,
    sort_key         INTEGER NOT NULL,
    area             INTEGER NOT NULL,
    media_kind       INTEGER NOT NULL DEFAULT 0,
    flags            INTEGER NOT NULL DEFAULT 0,
    favorite         INTEGER NOT NULL DEFAULT 0,
    hidden           INTEGER NOT NULL DEFAULT 0,
    icloud_state     INTEGER NOT NULL DEFAULT 0,
    -- When it last left iCloud's library; NULL while it is there.
    left_icloud_at   INTEGER,
    -- When iCloud empties it from Recently Deleted (dateExpunged).
    icloud_expires_at INTEGER,
    -- In the vault's trash: since when, put there by whom, and why
    -- ('removed' by a person, 'mirror' by an account in mirror mode).
    trashed_at       INTEGER,
    trashed_by       INTEGER REFERENCES users(id) ON DELETE SET NULL,
    trash_reason     TEXT,
    -- Mirror mode: kept although it left iCloud (the held deletions were
    -- dismissed). Cleared when it is back in iCloud.
    mirror_keep      INTEGER NOT NULL DEFAULT 0,
    width            INTEGER,
    height           INTEGER,
    orientation      INTEGER,
    duration_ms      INTEGER,
    title            TEXT,
    description      TEXT,
    -- JSON array of strings.
    keywords         TEXT,
    latitude         REAL,
    longitude        REAL,
    altitude         REAL,
    place            TEXT,
    burst_id         TEXT,
    burst_flags      INTEGER,
    subtype          INTEGER,
    subtype_v2       INTEGER,
    hdr_type         INTEGER,
    edited           INTEGER NOT NULL DEFAULT 0,
    -- JSON: how the asset was edited.
    adjustment       TEXT,
    -- JSON array: who added it to a shared library.
    contributors     TEXT,
    -- Hash of the metadata a user sees; a change sends asset.updated.
    meta_hash        INTEGER,
    -- When asset.added was sent (its backup files were all written).
    announced_at     INTEGER,
    extract_version  INTEGER NOT NULL DEFAULT 0,
    seen_enumeration INTEGER NOT NULL DEFAULT 0,
    first_seen_at    INTEGER NOT NULL,
    updated_at       INTEGER NOT NULL
);
CREATE UNIQUE INDEX assets_record ON assets(library_id, record_name);
CREATE INDEX assets_master ON assets(library_id, master_record);
-- The timeline, the areas, smart albums and day/month groups all read this
-- index without touching the table.
CREATE INDEX assets_timeline ON assets(library_id, area, sort_key, id, media_kind, flags, favorite, hidden);

-- The files of an asset: each resource iCloud has for it, owned by the
-- master (original, RAW + JPEG alternate, Live Photo video, Apple's
-- renditions) or by the asset (edited versions and their renditions).
--
-- kind: original, original_alt, live_video, full, large, medium, thumb,
-- video_full, video_medium, video_small, live_video_edited, sidecar (or a
-- later word). destination: 'backup' (the account's backup folder) or
-- 'cache' (renditions kept only for the website).
--
-- state: pending, downloading, downloaded (written, not verified),
-- verified, failed (gave up; needs a retry), skipped (not wanted),
-- removed (gone from iCloud before it was downloaded).
CREATE TABLE asset_files (
    id                INTEGER PRIMARY KEY,
    account_id        INTEGER NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
    library_id        INTEGER NOT NULL REFERENCES libraries(id) ON DELETE CASCADE,
    asset_id          INTEGER REFERENCES assets(id) ON DELETE CASCADE,
    master_id         INTEGER REFERENCES masters(id) ON DELETE CASCADE,
    kind              TEXT NOT NULL,
    destination       TEXT NOT NULL,
    uti               TEXT,
    width             INTEGER,
    height            INTEGER,
    remote_size       INTEGER,
    fingerprint       TEXT,
    -- iCloud's fileChecksum (base64).
    checksum          TEXT,
    state             TEXT NOT NULL,
    attempts          INTEGER NOT NULL DEFAULT 0,
    next_attempt_at   INTEGER,
    lease_until       INTEGER,
    last_error        TEXT,
    -- A partly written temporary file, to resume with a Range request.
    partial_path      TEXT,
    partial_bytes     INTEGER,
    -- Relative to the destination root.
    local_path        TEXT,
    local_size        INTEGER,
    sha256            BLOB,
    -- NULL not checked, 1 matched iCloud's checksum, 0 did not.
    checksum_ok       INTEGER,
    downloaded_at     INTEGER,
    verified_at       INTEGER,
    -- No longer in iCloud's record; the local copy is kept.
    remote_removed_at INTEGER,
    created_at        INTEGER NOT NULL,
    updated_at        INTEGER NOT NULL,
    CHECK ((asset_id IS NULL) <> (master_id IS NULL))
);
CREATE UNIQUE INDEX asset_files_asset ON asset_files(asset_id, kind) WHERE asset_id IS NOT NULL;
CREATE UNIQUE INDEX asset_files_master ON asset_files(master_id, kind) WHERE master_id IS NOT NULL;
CREATE INDEX asset_files_queue ON asset_files(account_id, state, next_attempt_at);

-- What the website shows instead of an original: grid thumbnails, viewer
-- previews, web video, video posters. source 'apple' points at a downloaded
-- Apple rendition (file_id); 'local' was made here. state: pending, ready,
-- failed. content_hash goes into URLs so they can be cached for long.
CREATE TABLE derivatives (
    id           INTEGER PRIMARY KEY,
    asset_id     INTEGER NOT NULL REFERENCES assets(id) ON DELETE CASCADE,
    account_id   INTEGER NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
    purpose      TEXT NOT NULL,
    source       TEXT NOT NULL,
    file_id      INTEGER REFERENCES asset_files(id) ON DELETE CASCADE,
    path         TEXT,
    format       TEXT,
    width        INTEGER,
    height       INTEGER,
    size         INTEGER,
    content_hash TEXT,
    state        TEXT NOT NULL,
    error        TEXT,
    created_at   INTEGER NOT NULL,
    updated_at   INTEGER NOT NULL,
    UNIQUE (asset_id, purpose, source)
);

-- Metadata read from the file itself (EXIF, QuickTime). Common fields as
-- columns, the rest as JSON.
CREATE TABLE asset_exif (
    asset_id          INTEGER PRIMARY KEY REFERENCES assets(id) ON DELETE CASCADE,
    file_id           INTEGER REFERENCES asset_files(id) ON DELETE SET NULL,
    camera_make       TEXT,
    camera_model      TEXT,
    lens              TEXT,
    focal_length      REAL,
    focal_length_35mm REAL,
    f_number          REAL,
    exposure_time     REAL,
    iso               INTEGER,
    taken_at          INTEGER,
    tz_offset         INTEGER,
    latitude          REAL,
    longitude         REAL,
    altitude          REAL,
    width             INTEGER,
    height            INTEGER,
    duration_ms       INTEGER,
    video_codec       TEXT,
    frame_rate        REAL,
    extra             TEXT,
    extracted_at      INTEGER NOT NULL
);
CREATE INDEX asset_exif_camera ON asset_exif(camera_model COLLATE NOCASE);

------------------------------------------------------------------------
-- Albums, folders, people
------------------------------------------------------------------------

-- CPLAlbum. kind is albumType as received (0 album, 3 folder). internal
-- marks the hidden root folders. Parents are record names, resolved when
-- read, because a child may arrive before its parent. An album deleted in
-- iCloud (icloud_state 2) is kept while it holds photos that live only in
-- the vault.
CREATE TABLE albums (
    id               INTEGER PRIMARY KEY,
    library_id       INTEGER NOT NULL REFERENCES libraries(id) ON DELETE CASCADE,
    account_id       INTEGER NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
    record_name      TEXT NOT NULL,
    change_tag       TEXT,
    name             TEXT,
    kind             INTEGER,
    internal         INTEGER NOT NULL DEFAULT 0,
    parent_record    TEXT,
    position         INTEGER,
    sort_ascending   INTEGER,
    sort_type        INTEGER,
    icloud_state     INTEGER NOT NULL DEFAULT 0,
    extract_version  INTEGER NOT NULL DEFAULT 0,
    seen_enumeration INTEGER NOT NULL DEFAULT 0,
    first_seen_at    INTEGER NOT NULL,
    updated_at       INTEGER NOT NULL
);
CREATE UNIQUE INDEX albums_record ON albums(library_id, record_name);
CREATE INDEX albums_parent ON albums(library_id, parent_record);

-- CPLContainerRelation: an asset in an album. Keyed by record names on both
-- sides, so it can arrive before the album or the asset. iCloud drops the
-- relations of photos it deletes; the vault keeps them: icloud_removed_at
-- marks a relation iCloud no longer has, and the end of each sync removes
-- only those whose photo is still in iCloud (a real removal).
CREATE TABLE album_members (
    id               INTEGER PRIMARY KEY,
    library_id       INTEGER NOT NULL REFERENCES libraries(id) ON DELETE CASCADE,
    record_name      TEXT NOT NULL,
    album_record     TEXT NOT NULL,
    asset_record     TEXT NOT NULL,
    position         INTEGER,
    is_key           INTEGER NOT NULL DEFAULT 0,
    icloud_removed_at INTEGER,
    seen_enumeration INTEGER NOT NULL DEFAULT 0,
    updated_at       INTEGER NOT NULL
);
CREATE UNIQUE INDEX album_members_record ON album_members(library_id, record_name);
CREATE INDEX album_members_album ON album_members(library_id, album_record, position);
CREATE INDEX album_members_asset ON album_members(library_id, asset_record);

-- CPLPerson and CPLFaceCrop, kept as records only: which photos show whom
-- is not known yet.
CREATE TABLE people (
    id                INTEGER PRIMARY KEY,
    library_id        INTEGER NOT NULL REFERENCES libraries(id) ON DELETE CASCADE,
    account_id        INTEGER NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
    record_name       TEXT NOT NULL,
    change_tag        TEXT,
    display_name      TEXT,
    full_name         TEXT,
    person_type       INTEGER,
    verified_type     INTEGER,
    detection_type    INTEGER,
    manual_sort_order INTEGER,
    extract_version   INTEGER NOT NULL DEFAULT 0,
    seen_enumeration  INTEGER NOT NULL DEFAULT 0,
    first_seen_at     INTEGER NOT NULL,
    updated_at        INTEGER NOT NULL
);
CREATE UNIQUE INDEX people_record ON people(library_id, record_name);

CREATE TABLE face_crops (
    id                INTEGER PRIMARY KEY,
    library_id        INTEGER NOT NULL REFERENCES libraries(id) ON DELETE CASCADE,
    account_id        INTEGER NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
    record_name       TEXT NOT NULL,
    change_tag        TEXT,
    person_record     TEXT,
    crop_type         INTEGER,
    image_size        INTEGER,
    image_fingerprint TEXT,
    image_checksum    TEXT,
    extract_version   INTEGER NOT NULL DEFAULT 0,
    seen_enumeration  INTEGER NOT NULL DEFAULT 0,
    first_seen_at     INTEGER NOT NULL,
    updated_at        INTEGER NOT NULL
);
CREATE UNIQUE INDEX face_crops_record ON face_crops(library_id, record_name);
CREATE INDEX face_crops_person ON face_crops(library_id, person_record);

------------------------------------------------------------------------
-- Full-text search
------------------------------------------------------------------------

-- One row per asset (rowid = assets.id). Text is prepared in Rust before it
-- is stored: CJK characters are split into single-character tokens so that
-- phrase queries find words inside unspaced text.
CREATE VIRTUAL TABLE assets_fts USING fts5(
    title, description, keywords, filename, albums, places, annotations,
    tokenize = 'unicode61 remove_diacritics 2'
);

CREATE TRIGGER assets_fts_delete AFTER DELETE ON assets BEGIN
    DELETE FROM assets_fts WHERE rowid = old.id;
END;

------------------------------------------------------------------------
-- Sync history, background work
------------------------------------------------------------------------

-- kind: full, incremental, dry_run. cause: schedule, manual, startup,
-- retry. status: running, succeeded, failed, cancelled, interrupted.
CREATE TABLE sync_runs (
    id           INTEGER PRIMARY KEY,
    account_id   INTEGER NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
    kind         TEXT NOT NULL,
    cause        TEXT NOT NULL,
    status       TEXT NOT NULL,
    phase        TEXT,
    counts       TEXT NOT NULL DEFAULT '{}',
    error        TEXT,
    started_at   INTEGER NOT NULL,
    heartbeat_at INTEGER,
    finished_at  INTEGER
);
CREATE INDEX sync_runs_account ON sync_runs(account_id, started_at);

-- What went wrong with single items during a run. The current retry state
-- of a file is on asset_files; this is the history the website lists.
CREATE TABLE sync_failures (
    id          INTEGER PRIMARY KEY,
    run_id      INTEGER REFERENCES sync_runs(id) ON DELETE CASCADE,
    account_id  INTEGER NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
    file_id     INTEGER REFERENCES asset_files(id) ON DELETE CASCADE,
    record_name TEXT,
    stage       TEXT NOT NULL,
    error       TEXT NOT NULL,
    retryable   INTEGER NOT NULL,
    created_at  INTEGER NOT NULL,
    resolved_at INTEGER
);
CREATE INDEX sync_failures_run ON sync_failures(run_id);
CREATE INDEX sync_failures_account ON sync_failures(account_id, resolved_at);

-- Background jobs: media processing, re-layout and the like.
-- state: queued, running, done, failed, cancelled.
CREATE TABLE jobs (
    id           INTEGER PRIMARY KEY,
    kind         TEXT NOT NULL,
    account_id   INTEGER REFERENCES accounts(id) ON DELETE CASCADE,
    asset_id     INTEGER REFERENCES assets(id) ON DELETE CASCADE,
    payload      TEXT NOT NULL DEFAULT '{}',
    state        TEXT NOT NULL,
    priority     INTEGER NOT NULL DEFAULT 0,
    attempts     INTEGER NOT NULL DEFAULT 0,
    max_attempts INTEGER NOT NULL DEFAULT 5,
    run_after    INTEGER NOT NULL,
    lease_until  INTEGER,
    progress     REAL,
    error        TEXT,
    dedupe_key   TEXT,
    created_at   INTEGER NOT NULL,
    started_at   INTEGER,
    finished_at  INTEGER,
    updated_at   INTEGER NOT NULL
);
CREATE INDEX jobs_queue ON jobs(state, priority, run_after);
CREATE UNIQUE INDEX jobs_dedupe ON jobs(dedupe_key)
    WHERE dedupe_key IS NOT NULL AND state IN ('queued', 'running');

------------------------------------------------------------------------
-- Integrations
------------------------------------------------------------------------

CREATE TABLE api_tokens (
    id           INTEGER PRIMARY KEY,
    name         TEXT NOT NULL,
    token_hash   BLOB NOT NULL UNIQUE,
    -- The first characters of the token, to recognise it in a list.
    hint         TEXT,
    -- The annotation namespace this token writes to.
    namespace    TEXT,
    created_by   INTEGER REFERENCES users(id) ON DELETE SET NULL,
    created_at   INTEGER NOT NULL,
    expires_at   INTEGER,
    last_used_at INTEGER,
    revoked_at   INTEGER
);

-- catalog:read, files:read, annotations:write.
CREATE TABLE api_token_scopes (
    token_id INTEGER NOT NULL REFERENCES api_tokens(id) ON DELETE CASCADE,
    scope    TEXT NOT NULL,
    PRIMARY KEY (token_id, scope)
) WITHOUT ROWID;

-- Required: a token sees only these accounts, and only while its creator
-- may still see them.
CREATE TABLE api_token_accounts (
    token_id   INTEGER NOT NULL REFERENCES api_tokens(id) ON DELETE CASCADE,
    account_id INTEGER NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
    PRIMARY KEY (token_id, account_id)
) WITHOUT ROWID;

-- The outbox. Written in the same transaction as the change it reports.
-- AUTOINCREMENT keeps ids (the pull cursor) from being reused after old
-- events are pruned. hidden: the asset was hidden when the event was
-- written; such events reach only viewers that may see hidden photos.
CREATE TABLE events (
    id         INTEGER PRIMARY KEY AUTOINCREMENT,
    uid        TEXT NOT NULL UNIQUE,
    kind       TEXT NOT NULL,
    account_id INTEGER REFERENCES accounts(id) ON DELETE CASCADE,
    asset_id   INTEGER,
    run_id     INTEGER,
    hidden     INTEGER NOT NULL DEFAULT 0,
    payload    TEXT NOT NULL,
    created_at INTEGER NOT NULL
);
CREATE INDEX events_account ON events(account_id, id);
CREATE INDEX events_run ON events(run_id, kind) WHERE run_id IS NOT NULL;

-- Webhooks. secret is the ciphertext of the signing key. event_kinds is a
-- JSON array (empty: all); filter holds further JSON conditions. The
-- delivery fan-out has read the events up to event_cursor.
CREATE TABLE integrations (
    id           INTEGER PRIMARY KEY,
    name         TEXT NOT NULL,
    url          TEXT NOT NULL,
    secret       BLOB NOT NULL,
    key_id       TEXT NOT NULL,
    event_kinds  TEXT NOT NULL DEFAULT '[]',
    filter       TEXT NOT NULL DEFAULT '{}',
    batch        INTEGER NOT NULL DEFAULT 0,
    enabled      INTEGER NOT NULL DEFAULT 1,
    event_cursor INTEGER NOT NULL DEFAULT 0,
    created_by   INTEGER REFERENCES users(id) ON DELETE SET NULL,
    created_at   INTEGER NOT NULL,
    updated_at   INTEGER NOT NULL
);

-- Required, like a token's accounts.
CREATE TABLE integration_accounts (
    integration_id INTEGER NOT NULL REFERENCES integrations(id) ON DELETE CASCADE,
    account_id     INTEGER NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
    PRIMARY KEY (integration_id, account_id)
) WITHOUT ROWID;

-- state: pending, delivering, delivered, failed.
CREATE TABLE deliveries (
    id               INTEGER PRIMARY KEY,
    integration_id   INTEGER NOT NULL REFERENCES integrations(id) ON DELETE CASCADE,
    event_id         INTEGER NOT NULL REFERENCES events(id) ON DELETE CASCADE,
    state            TEXT NOT NULL,
    attempts         INTEGER NOT NULL DEFAULT 0,
    next_attempt_at  INTEGER,
    lease_until      INTEGER,
    last_status      INTEGER,
    last_error       TEXT,
    response_excerpt TEXT,
    duration_ms      INTEGER,
    created_at       INTEGER NOT NULL,
    delivered_at     INTEGER,
    updated_at       INTEGER NOT NULL,
    UNIQUE (integration_id, event_id)
);
CREATE INDEX deliveries_queue ON deliveries(state, next_attempt_at);
CREATE INDEX deliveries_event ON deliveries(event_id);

-- What third parties wrote back, one JSON document per asset and
-- namespace. text is the searchable text taken from it.
CREATE TABLE annotations (
    id         INTEGER PRIMARY KEY,
    asset_id   INTEGER NOT NULL REFERENCES assets(id) ON DELETE CASCADE,
    namespace  TEXT NOT NULL,
    token_id   INTEGER REFERENCES api_tokens(id) ON DELETE SET NULL,
    body       TEXT NOT NULL,
    text       TEXT,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL,
    UNIQUE (asset_id, namespace)
);
CREATE INDEX annotations_namespace ON annotations(namespace, asset_id);

------------------------------------------------------------------------
-- Notifications and audit
------------------------------------------------------------------------

-- The website's notification centre.
CREATE TABLE notifications (
    id         INTEGER PRIMARY KEY,
    user_id    INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    kind       TEXT NOT NULL,
    severity   TEXT NOT NULL DEFAULT 'info',
    account_id INTEGER REFERENCES accounts(id) ON DELETE CASCADE,
    payload    TEXT NOT NULL DEFAULT '{}',
    created_at INTEGER NOT NULL,
    read_at    INTEGER
);
CREATE INDEX notifications_user ON notifications(user_id, id);

-- External notification channels (ntfy, Telegram, e-mail, ...). config is
-- the ciphertext of a JSON document, which usually holds a secret.
CREATE TABLE notification_channels (
    id          INTEGER PRIMARY KEY,
    kind        TEXT NOT NULL,
    name        TEXT NOT NULL,
    config      BLOB NOT NULL,
    key_id      TEXT NOT NULL,
    event_kinds TEXT NOT NULL DEFAULT '[]',
    enabled     INTEGER NOT NULL DEFAULT 1,
    created_at  INTEGER NOT NULL,
    updated_at  INTEGER NOT NULL
);

-- Administrative actions and sensitive access. Actor names are copied so
-- the entry still says who it was after the user is deleted.
CREATE TABLE audit_log (
    id             INTEGER PRIMARY KEY,
    at             INTEGER NOT NULL,
    actor_user_id  INTEGER REFERENCES users(id) ON DELETE SET NULL,
    actor_token_id INTEGER REFERENCES api_tokens(id) ON DELETE SET NULL,
    actor_name     TEXT,
    action         TEXT NOT NULL,
    target_type    TEXT,
    target_id      INTEGER,
    account_id     INTEGER,
    ip             TEXT,
    detail         TEXT NOT NULL DEFAULT '{}'
);
CREATE INDEX audit_log_at ON audit_log(at);
CREATE INDEX audit_log_account ON audit_log(account_id, at);
CREATE INDEX audit_log_action ON audit_log(action, at);
