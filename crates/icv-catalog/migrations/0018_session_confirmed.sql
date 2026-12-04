-- When and how (password or passkey) the session's own user last confirmed
-- it was them, apart from the hidden area's opening (elevated_until):
-- signing in as someone, and going back, close the hidden area but leave
-- this as it is.
ALTER TABLE user_sessions ADD COLUMN confirmed_at INTEGER;
ALTER TABLE user_sessions ADD COLUMN confirmed_with TEXT;
