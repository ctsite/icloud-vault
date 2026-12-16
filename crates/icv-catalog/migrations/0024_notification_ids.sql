-- Notification ids are never given out again. The server sends what comes
-- after the last notification it sent (server_state 'notify.cursor'),
-- pages mark notifications read by id, and the webhook channel sends the
-- id as the webhook-id receivers drop repeats by. Without AUTOINCREMENT a
-- new notification took the largest id there plus one, so after the newest
-- went with their user or account the next ones took their ids again, at
-- or below the server's position, and were kept but never sent.
--
-- The table is built again with AUTOINCREMENT, with every row and its
-- index. The runner turns foreign keys off for this step (dropping the old
-- table would otherwise delete the channel deliveries that refer to it),
-- and refuses it if it leaves a row of notifications or
-- notification_deliveries referring to a row that is not there, other
-- than those that already did. Nothing else refers to the table: no
-- trigger, no view.
CREATE TABLE notifications_new (
    id         INTEGER PRIMARY KEY AUTOINCREMENT,
    user_id    INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    kind       TEXT NOT NULL,
    severity   TEXT NOT NULL DEFAULT 'info',
    account_id INTEGER REFERENCES accounts(id) ON DELETE CASCADE,
    payload    TEXT NOT NULL DEFAULT '{}',
    created_at INTEGER NOT NULL,
    read_at    INTEGER
);

INSERT INTO notifications_new (id, user_id, kind, severity, account_id, payload, created_at,
                               read_at)
SELECT id, user_id, kind, severity, account_id, payload, created_at, read_at
FROM notifications;

DROP TABLE notifications;
ALTER TABLE notifications_new RENAME TO notifications;
CREATE INDEX notifications_user ON notifications(user_id, id);

-- The next id comes after the newest kept and after the server's position
-- (stored as JSON, a number), which may be above the newest when those
-- after it are gone already; and after any a channel delivery still names
-- (one that refers to a notification that is not there would otherwise
-- come to name a new one).
DELETE FROM sqlite_sequence WHERE name IN ('notifications', 'notifications_new');
INSERT INTO sqlite_sequence (name, seq)
SELECT 'notifications',
       max((SELECT coalesce(max(id), 0) FROM notifications),
           coalesce((SELECT CAST(value AS INTEGER) FROM server_state
                     WHERE key = 'notify.cursor'), 0),
           (SELECT coalesce(max(notification_id), 0) FROM notification_deliveries));
