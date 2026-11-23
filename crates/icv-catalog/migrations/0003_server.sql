-- What the server needs for managing iCloud accounts beyond the engine:
-- who started a run and why it failed (as a code the website words), when
-- an account entered its state and when Apple's trust is expected to run
-- out, the record behind the limits on Apple sign-ins, people's choices of
-- the external notification channels and what was sent through them, and
-- the server's own bookkeeping.

-- A manual run: who asked for it.
ALTER TABLE sync_runs ADD COLUMN started_by INTEGER REFERENCES users(id) ON DELETE SET NULL;
-- Why a run failed, as a stable code and its arguments (JSON). error
-- stays the technical English text, for logs and details.
ALTER TABLE sync_runs ADD COLUMN error_code TEXT;
ALTER TABLE sync_runs ADD COLUMN error_args TEXT;

-- When the account entered its status (kept by the trigger below).
ALTER TABLE accounts ADD COLUMN status_since INTEGER;
-- Why the account is in its status, as a code and its arguments (JSON);
-- status_detail stays technical English.
ALTER TABLE accounts ADD COLUMN status_code TEXT;
ALTER TABLE accounts ADD COLUMN status_args TEXT;
-- The last time someone signed in to Apple for the account (password and
-- code), and when the trust that sign-in gave is expected to run out.
ALTER TABLE accounts ADD COLUMN signed_in_at INTEGER;
ALTER TABLE accounts ADD COLUMN trust_expires_at INTEGER;

UPDATE accounts SET status_since = updated_at;

CREATE TRIGGER accounts_status_since_insert AFTER INSERT ON accounts
BEGIN
    UPDATE accounts SET status_since = NEW.created_at WHERE id = NEW.id;
END;

CREATE TRIGGER accounts_status_since_update AFTER UPDATE OF status ON accounts
WHEN OLD.status IS NOT NEW.status
BEGIN
    UPDATE accounts SET status_since = NEW.updated_at WHERE id = NEW.id;
END;

-- Every sign-in to Apple (SRP) the service started, for the limits that
-- keep Apple from locking an Apple ID. apple_key is the SHA-256 of the
-- Apple ID in lower case; outcome is NULL while it runs, then ok,
-- second_factor, escrow, wrong_password, locked, throttled or error.
CREATE TABLE apple_sign_ins (
    id         INTEGER PRIMARY KEY,
    apple_key  TEXT NOT NULL,
    account_id INTEGER REFERENCES accounts(id) ON DELETE SET NULL,
    user_id    INTEGER REFERENCES users(id) ON DELETE SET NULL,
    at         INTEGER NOT NULL,
    outcome    TEXT
);
CREATE INDEX apple_sign_ins_key ON apple_sign_ins(apple_key, at);
CREATE INDEX apple_sign_ins_at ON apple_sign_ins(at);

-- Who receives an external channel, and where (an ntfy topic, an e-mail
-- address) when the channel lets each person choose.
CREATE TABLE channel_subscriptions (
    channel_id INTEGER NOT NULL REFERENCES notification_channels(id) ON DELETE CASCADE,
    user_id    INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    enabled    INTEGER NOT NULL,
    address    TEXT,
    updated_at INTEGER NOT NULL,
    PRIMARY KEY (channel_id, user_id)
) WITHOUT ROWID;

-- What was sent through the external channels. status: sent or failed.
-- test: a "send a test" message (no notification behind it).
CREATE TABLE notification_deliveries (
    id              INTEGER PRIMARY KEY,
    notification_id INTEGER REFERENCES notifications(id) ON DELETE CASCADE,
    channel_id      INTEGER NOT NULL REFERENCES notification_channels(id) ON DELETE CASCADE,
    user_id         INTEGER REFERENCES users(id) ON DELETE CASCADE,
    test            INTEGER NOT NULL DEFAULT 0,
    status          TEXT NOT NULL,
    attempts        INTEGER NOT NULL DEFAULT 1,
    error           TEXT,
    created_at      INTEGER NOT NULL
);
CREATE INDEX notification_deliveries_channel ON notification_deliveries(channel_id, id);

-- The server's own bookkeeping (positions, not settings people change):
-- one JSON value per key.
CREATE TABLE server_state (
    key        TEXT PRIMARY KEY,
    value      TEXT NOT NULL,
    updated_at INTEGER NOT NULL
) WITHOUT ROWID;
