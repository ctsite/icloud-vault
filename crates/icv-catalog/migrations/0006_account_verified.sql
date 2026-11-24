-- When an account last completed Apple's verification with a code from a
-- trusted device (linking, or signing in again through the code step). A
-- sign-in that reused the trust token without a code leaves it as it was;
-- an account whose session was imported has none until its first code.
ALTER TABLE accounts ADD COLUMN last_verified_at INTEGER;
