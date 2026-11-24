-- Passkeys (WebAuthn credentials) that users sign in or confirm with, and
-- how each web session was signed in.

-- One row per passkey. credential_id is the authenticator's id (unique for
-- everyone); public_key the COSE key from the attested credential data,
-- alg its COSE algorithm (-7 ES256, -8 EdDSA, -257 RS256). sign_count is
-- the authenticator's signature counter (0: it keeps none). rp_id is the
-- host name it was made for: it is used only there. backup_eligible and
-- backed_up are the BE and BS flags (BS as last seen). transports is a
-- JSON array of the transport hints. Nothing in it is secret.
CREATE TABLE user_passkeys (
    id              INTEGER PRIMARY KEY,
    user_id         INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    credential_id   BLOB NOT NULL UNIQUE,
    public_key      BLOB NOT NULL,
    alg             INTEGER NOT NULL,
    sign_count      INTEGER NOT NULL DEFAULT 0,
    transports      TEXT NOT NULL DEFAULT '[]',
    backup_eligible INTEGER NOT NULL,
    backed_up       INTEGER NOT NULL,
    aaguid          BLOB,
    rp_id           TEXT NOT NULL,
    name            TEXT NOT NULL,
    user_handle     BLOB NOT NULL,
    created_at      INTEGER NOT NULL,
    last_used_at    INTEGER
);
CREATE INDEX user_passkeys_user ON user_passkeys(user_id);

-- The WebAuthn user handle of a user: 32 random bytes, made with the first
-- passkey; never the user name or id.
ALTER TABLE users ADD COLUMN webauthn_user_handle BLOB;
CREATE UNIQUE INDEX users_webauthn_user_handle ON users(webauthn_user_handle)
    WHERE webauthn_user_handle IS NOT NULL;

-- How a web session was signed in: password, password_totp,
-- password_recovery_code, passkey or setup. NULL for sessions from before.
ALTER TABLE user_sessions ADD COLUMN sign_in_method TEXT;
