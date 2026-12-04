-- One folder per iCloud account (the account folder), with fixed
-- subfolders: photos/, files/ and shared-albums/.
--
-- base_dir is the account folder; NULL for an account that still has the
-- older layout (a photos folder and a files folder of its own), which the
-- service moves once it is safe to. backup_dir and files_dir stay the
-- folders the catalog's relative paths are relative to; with a base_dir
-- they are always <base_dir>/photos and <base_dir>/files.
--
-- base_custom: a person chose the folder (it is not the default
-- <root>/<owner's user name>/<Apple ID>), so it stays where it is when the
-- owner changes.
ALTER TABLE accounts ADD COLUMN base_dir TEXT;
ALTER TABLE accounts ADD COLUMN base_custom INTEGER NOT NULL DEFAULT 0;
CREATE UNIQUE INDEX accounts_base_dir ON accounts(base_dir) WHERE base_dir IS NOT NULL;

-- Moves of an account's folders, and their journal. A move is planned
-- (waiting), then runs (moving; its steps are written before the first
-- one), and ends done, or failed after its steps were undone (the account
-- stays where it was). stuck: undoing failed, a person has to look.
CREATE TABLE folder_moves (
    id           INTEGER PRIMARY KEY,
    account_id   INTEGER NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
    -- upgrade (to the account folder after an upgrade), owner (to the new
    -- owner's folder), choose (to a folder a person chose), restore (back
    -- to the older layout, before going back to an older version).
    cause        TEXT NOT NULL,
    -- waiting, moving, undoing, done, failed, stuck.
    state        TEXT NOT NULL,
    -- The order of the moves planned together after an upgrade, and the
    -- group: 1 vacates a path another account needs, 2 in place, 3 other.
    plan_seq     INTEGER NOT NULL DEFAULT 0,
    plan_group   INTEGER NOT NULL DEFAULT 3,
    from_base    TEXT,
    from_photos  TEXT NOT NULL,
    from_files   TEXT,
    to_base      TEXT,
    to_photos    TEXT NOT NULL,
    to_files     TEXT,
    to_custom    INTEGER NOT NULL DEFAULT 0,
    -- Why it did not move: a code and its arguments.
    reason       TEXT,
    reason_args  TEXT,
    not_before   INTEGER NOT NULL DEFAULT 0,
    created_by   INTEGER REFERENCES users(id) ON DELETE SET NULL,
    owner_before INTEGER,
    owner_after  INTEGER,
    created_at   INTEGER NOT NULL,
    started_at   INTEGER,
    finished_at  INTEGER,
    dismissed_at INTEGER
);
CREATE INDEX folder_moves_account ON folder_moves(account_id, id);
CREATE UNIQUE INDEX folder_moves_open ON folder_moves(account_id)
    WHERE state IN ('waiting', 'moving', 'undoing', 'stuck');

-- The steps of a move, written before the first runs. Each is marked
-- started before it runs and done after; undoing marks undoing and undone.
CREATE TABLE folder_move_steps (
    move_id INTEGER NOT NULL REFERENCES folder_moves(id) ON DELETE CASCADE,
    seq     INTEGER NOT NULL,
    -- mkdir, rename (src to dst) or rmdir.
    op      TEXT NOT NULL,
    src     TEXT,
    dst     TEXT NOT NULL,
    -- pending, started, done, undoing, undone.
    state   TEXT NOT NULL DEFAULT 'pending',
    PRIMARY KEY (move_id, seq)
);
