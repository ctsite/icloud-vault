-- Freeing iCloud space: runs that move photos the vault has safely backed
-- up to iCloud's Recently Deleted, one per account at a time, and the items
-- of each run with what became of them.
CREATE TABLE free_space_runs (
    id             INTEGER PRIMARY KEY,
    account_id     INTEGER NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
    -- The owner who started it.
    user_id        INTEGER REFERENCES users(id) ON DELETE SET NULL,
    -- 'countdown', 'running', 'stopping', 'finished' or 'cancelled'.
    state          TEXT NOT NULL,
    -- Finished runs: 'done' (nothing left to try again) or 'partial'.
    outcome        TEXT,
    created_at     INTEGER NOT NULL,
    -- The end of the countdown: nothing is sent to iCloud before.
    starts_at      INTEGER NOT NULL,
    finished_at    INTEGER,
    -- The run whose remaining items this one tries again.
    retry_of       INTEGER REFERENCES free_space_runs(id) ON DELETE SET NULL,
    stop_requested INTEGER NOT NULL DEFAULT 0,
    dismissed      INTEGER NOT NULL DEFAULT 0,
    batch_size     INTEGER NOT NULL,
    -- JSON: the batches as the website shows them (the server's shape).
    batches        TEXT NOT NULL DEFAULT '[]',
    updated_at     INTEGER NOT NULL
);
CREATE INDEX free_space_runs_account ON free_space_runs(account_id, id);
CREATE INDEX free_space_runs_user ON free_space_runs(user_id, id);
CREATE UNIQUE INDEX free_space_runs_active ON free_space_runs(account_id)
    WHERE state IN ('countdown', 'running', 'stopping');

CREATE TABLE free_space_items (
    run_id      INTEGER NOT NULL REFERENCES free_space_runs(id) ON DELETE CASCADE,
    -- Oldest first, from 0.
    position    INTEGER NOT NULL,
    asset_id    INTEGER REFERENCES assets(id) ON DELETE SET NULL,
    library_id  INTEGER REFERENCES libraries(id) ON DELETE SET NULL,
    record_name TEXT NOT NULL,
    -- Its files in iCloud when it was chosen.
    bytes       INTEGER NOT NULL,
    -- When it was taken (UTC milliseconds), if known.
    taken_at    INTEGER,
    batch       INTEGER NOT NULL,
    -- 'pending', 'sending', 'moved', 'gone' (iCloud no longer had it in its
    -- library), 'changed' (no longer safe to move: changed in iCloud or in
    -- the vault since it was chosen), 'busy', 'stopped', 'signed_out'.
    state       TEXT NOT NULL DEFAULT 'pending',
    PRIMARY KEY (run_id, position)
) WITHOUT ROWID;
CREATE INDEX free_space_items_asset ON free_space_items(asset_id);
