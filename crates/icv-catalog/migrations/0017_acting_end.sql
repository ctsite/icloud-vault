-- How a session's last stretch of signing in as someone ended, so that a
-- page still made for that person can be told why: acting_ended_as is the
-- user it was (kept when that user is deleted), acting_end_reason the
-- reason the audit log gives for the end.
ALTER TABLE user_sessions ADD COLUMN acting_ended_as INTEGER;
ALTER TABLE user_sessions ADD COLUMN acting_end_reason TEXT;
