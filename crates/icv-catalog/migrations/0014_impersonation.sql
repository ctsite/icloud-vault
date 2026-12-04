-- The super administrator signing in as another user. The identity hangs on
-- the super administrator's own session: acting_as is the user the session
-- acts as, acting_since when that began (it also tells one such stretch
-- from the next), acting_seen_at its last activity, for the idle limit.
-- All three are NULL while the session is its own user's. Ending clears
-- them; the catalog writes the end into the audit log before a user acted
-- as is deleted, so ON DELETE SET NULL is only a safety net.
ALTER TABLE user_sessions ADD COLUMN acting_as INTEGER REFERENCES users(id) ON DELETE SET NULL;
ALTER TABLE user_sessions ADD COLUMN acting_since INTEGER;
ALTER TABLE user_sessions ADD COLUMN acting_seen_at INTEGER;
CREATE INDEX user_sessions_acting_as ON user_sessions(acting_as) WHERE acting_as IS NOT NULL;

-- What was done while signed in as someone names both people: actor_* is
-- the super administrator who did it, acting_as_* the user it was done as
-- (whose permissions applied).
ALTER TABLE audit_log ADD COLUMN acting_as_user_id INTEGER REFERENCES users(id) ON DELETE SET NULL;
ALTER TABLE audit_log ADD COLUMN acting_as_name TEXT;
