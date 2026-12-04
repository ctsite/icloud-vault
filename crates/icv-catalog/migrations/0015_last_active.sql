-- When each user last used the website: written when one of their web
-- sessions is used (at most once a minute per session), so it outlives
-- the session. API tokens do not count, nor does the super administrator
-- signed in as the user (that is the super administrator's own session).
ALTER TABLE users ADD COLUMN last_active_at INTEGER;
UPDATE users SET last_active_at = (
    SELECT max(s.last_seen_at) FROM user_sessions s
    WHERE s.user_id = users.id AND s.mfa_pending = 0
);
