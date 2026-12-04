# Passkeys (WebAuthn)

Signing in with a passkey instead of a password, confirming it's you with a
passkey wherever the website asks for the password again, and managing
passkeys on Me and in the users area. The server implements all of it
(`crates/icv-server`: `src/routes/passkeys.rs`, `src/webauthn/`). Conventions, errors and the event stream are
in [../api.md](../api.md). Types: `src/api/model/passkeys.ts`; calls:
`src/api/passkeys.ts`; mock: `src/mocks/areas/passkeys.ts` (a working
relying party, `src/mocks/webauthn/`).

## The relying party

- **RP ID**: the host name the website is opened on (the request's `Host`,
  or `X-Forwarded-Host` behind a trusted proxy), without the port. Each
  passkey is stored with the RP ID it was made for and works only there:
  after the site moves to another host name (another certificate, another
  address), its passkeys stop working, and their users sign in with their
  password and add new ones. `GET /settings/passkeys` says how many there
  are per host name, so the network settings can warn first.
- **Origin**: the scheme, host and port the page was opened on
  (`https://photos.example.com`, `https://nas.local:8443`); `clientDataJSON`
  must carry exactly it.
- **RP name**: the instance's name (`InstanceSettings.name`).
- Browsers offer passkeys only in a secure context and only for a host name:
  HTTPS, or `http://localhost`. Opened by an IP address or over plain HTTP
  elsewhere, the browser refuses before any request is made. The website
  then shows the feature disabled with the reason (it never hides it), and
  sends administrators to System settings › Network and HTTPS.
- **What is asked for**: a discoverable credential (resident key
  `required`), user verification `required` (a fingerprint, face or device
  PIN), attestation `none`, and the algorithms ES256 (−7), EdDSA (−8) and
  RS256 (−257), in that order. No vendor certificate chain is needed or
  checked: the attestation statement is ignored whatever its format, and
  the public key is read from the attested credential data.
- **What is checked**, in every ceremony: the challenge (issued here, used
  once, at most 5 minutes old, bound to the session as below); `type`
  (`webauthn.create` or `webauthn.get`), `challenge` and `origin` in
  `clientDataJSON`; the SHA-256 of the RP ID in the authenticator data; the
  user-present and user-verified flags (both required); for assertions, the
  signature over `authenticatorData ‖ SHA-256(clientDataJSON)` with the
  stored key, and the signature counter, which must grow unless both the
  stored and the new value are 0 (synced passkeys report 0).
- **Stored per passkey**: credential id, COSE public key and algorithm, sign
  count, transports, the backup-eligible (BE) and backup-state (BS) flags
  (BS updated at each use), AAGUID, RP ID, the user's name for it, the user
  handle, when it was made and last used.
- **User handle**: 32 random bytes per user, made on the first registration;
  never the user name or id. A discoverable sign-in finds the user by the
  credential id; a user handle in the assertion must match.

### Challenges and sessions

| Purpose      | Issued by                       | Bound to                                                                    |
| ------------ | ------------------------------- | --------------------------------------------------------------------------- |
| Sign-in      | `POST /session/passkey/options` | the browser's pre-session (`icv_anon`), as the CSRF token before signing in |
| Registration | `POST /me/passkeys/options`     | the signed-in session (a new sign-in ends it)                               |
| Confirmation | `POST /session/elevate/options` | the signed-in session                                                       |

Each session holds at most one challenge per purpose: a new one replaces the
last. A challenge is used up by the first request that presents an answer to
it, whether that answer passes or not. A missing, used or expired challenge
is `409 passkey.challenge_expired`.

## Types

```ts
// The platform's JSON forms (WebAuthn Level 3), as the browser makes them:
PasskeyCreationOptions = PublicKeyCredentialCreationOptionsJSON
PasskeyRequestOptions = PublicKeyCredentialRequestOptionsJSON
PasskeyRegistration = RegistrationResponseJSON       // credential.toJSON() after create()
PasskeyAssertion = AuthenticationResponseJSON        // credential.toJSON() after get()

Passkey = {
  id: string,                 // the credential id, base64url
  name: string,               // the user's name for it, 1–64 characters
  createdAt: string,
  lastUsedAt: string | null,  // the last sign-in or confirmation with it
  backupEligible: boolean,    // BE: it can be synced or backed up
  backedUp: boolean,          // BS: it is synced or backed up now (as last seen)
  transports: string[],       // 'internal', 'hybrid', 'usb', 'nfc', 'ble'
  rpId: string                // the host name it was made for
}

// Proof that the person at the keyboard is the signed-in user.
Confirmation = { password: string } | { passkey: PasskeyAssertion }
```

## Signing in

`POST /session/passkey/options` (no body) → `200 PasskeyRequestOptions`:

```json
{
  "challenge": "<32 random bytes, base64url>",
  "rpId": "photos.example.com",
  "timeout": 300000,
  "userVerification": "required"
}
```

No `allowCredentials`: the browser offers every passkey it has for the RP
ID, so the person needs no user name. The website asks for these options
both for its "Sign in with a passkey" button and for the browser's autofill
on the user name field (`autocomplete="username webauthn"`, `mediation:
'conditional'`); it asks again before the 5 minutes run out while the page
stays open.

`POST /session/passkey` `{ credential: PasskeyAssertion }` → `200 Session`,
state `authenticated`. A passkey with user verification is a complete
sign-in: **there is no two-step verification step**, also for users who have
TOTP. The session is replaced (new cookie, new CSRF token) as with `POST
/session`, and counts as a recent proof of the password for 15 minutes. A
restriction (`auth.password_change_required`,
`auth.totp_enrollment_required`) applies as after a password sign-in.

| Status | Code                        | When                                                                                                                         |
| ------ | --------------------------- | ---------------------------------------------------------------------------------------------------------------------------- |
| `409`  | `passkey.challenge_expired` | No sign-in challenge for this pre-session, or it was used or expired                                                         |
| `401`  | `passkey.not_registered`    | No passkey with that credential id for this RP ID (removed, or made at another host name), or the user handle does not match |
| `401`  | `passkey.invalid`           | A check above failed (signature, origin, RP ID, flags, counter)                                                              |
| `403`  | `auth.account_disabled`     | The passkey checked out, but its user is disabled                                                                            |
| `429`  | `rate_limited`              | Too many sign-in requests from this address (args `minutes`, `retryAfterSeconds`)                                            |
| `403`  | `setup.code_required`       | Before first-run setup                                                                                                       |

The website tells the browser's password manager about a passkey the server
answered `passkey.not_registered` for (`PublicKeyCredential.signalUnknownCredential`),
so it stops offering it.

## Confirming it's you

Wherever the website asks for the password again, a passkey of the user's
does instead. **Every request whose body carries `password` to confirm the
user takes `passkey` instead**: an assertion answering a challenge from
`POST /session/elevate/options`. Exactly one of the two is sent; a passkey
proves it for that one request only:

| Request                               | Body                                                                   |
| ------------------------------------- | ---------------------------------------------------------------------- |
| `POST /session/elevate`               | `Confirmation`                                                         |
| `POST /me/totp/setup`                 | `Confirmation`, when the sign-in is not recent                         |
| `POST /me/totp/disable`               | `Confirmation`                                                         |
| `POST /me/totp/recovery-codes`        | `Confirmation`                                                         |
| `POST /me/passkeys/options`           | `Confirmation`, when the sign-in is not recent                         |
| `POST /super-admin/transfer`          | `{ userId } & Confirmation`                                            |
| `POST /accounts/{id}/free-space/runs` | `{ selection, count } & Confirmation` ([free-space.md](free-space.md)) |

`POST /session/elevate/options` (no body) → `200 PasskeyRequestOptions` with
`allowCredentials` listing the user's passkeys for this RP ID (id and
transports) and `userVerification: 'required'`. Signed in only. Errors:
`409 passkey.none` (the user has no passkey for this host name), `429
rate_limited`.

`POST /session/elevate` `{ passkey }` → `200 Session` with `elevatedUntil`
15 minutes ahead, exactly as with the password: it opens the hidden photos
and counts as a recent proof for setting up two-step verification and adding
a passkey.

**Addition**: while the super administrator is signed in as someone else
([../api.md](../api.md), Session), the passkeys offered and accepted here,
and the password, are the super administrator's own, and a wrong password
counts towards their lock. Managing passkeys (`/me/passkeys*`,
`/users/{id}/passkeys`) answers `403 auth.impersonating` then.

A passkey given as proof fails with `409 passkey.challenge_expired`, `401
passkey.not_registered` (not one of this user's passkeys for this host name)
or `401 passkey.invalid`. These answers never sign the user out (the website
reloads the session only on `auth.unauthenticated`).

## Managing passkeys (Me)

| Request                     | Body                                               | Answer                                   |
| --------------------------- | -------------------------------------------------- | ---------------------------------------- |
| `GET /me/passkeys`          |                                                    | `200 { items: Passkey[] }`, newest first |
| `POST /me/passkeys/options` | `Confirmation`, or none when the sign-in is recent | `200 PasskeyCreationOptions`             |
| `POST /me/passkeys`         | `{ name, credential: PasskeyRegistration }`        | `201 Passkey`                            |
| `PATCH /me/passkeys/{id}`   | `{ name }`                                         | `200 Passkey`                            |
| `DELETE /me/passkeys/{id}`  |                                                    | `204`                                    |

**Registration options** need a recent proof, as `POST /me/totp/setup` does:
a sign-in (with the password or a passkey) or `POST /session/elevate` within
the last 15 minutes; otherwise a `Confirmation` in the body; without either,
`403 auth.reauth_required`. A wrong password counts towards the lock as
everywhere (`422`, `fields.password.code` `auth.password_incorrect`; `429
auth.locked`).

```json
{
  "rp": { "id": "photos.example.com", "name": "Vault for iCloud" },
  "user": { "id": "<user handle>", "name": "ming", "displayName": "Ming Wang" },
  "challenge": "<32 random bytes, base64url>",
  "pubKeyCredParams": [
    { "type": "public-key", "alg": -7 },
    { "type": "public-key", "alg": -8 },
    { "type": "public-key", "alg": -257 }
  ],
  "timeout": 300000,
  "excludeCredentials": [{ "type": "public-key", "id": "…", "transports": ["internal", "hybrid"] }],
  "authenticatorSelection": {
    "residentKey": "required",
    "requireResidentKey": true,
    "userVerification": "required"
  },
  "attestation": "none",
  "extensions": { "credProps": true }
}
```

`excludeCredentials` lists the user's passkeys for this RP ID, so a device
that already has one says so instead of making another (the browser reports
`InvalidStateError`).

**Adding** checks the credential as above and stores it. `name` is trimmed
and 1–64 characters; the website suggests one from the browser and system,
such as "Mac (Chrome)" or "iPhone (Safari)". Errors:

| Status | Code                         | When                                                            |
| ------ | ---------------------------- | --------------------------------------------------------------- |
| `422`  | `validation.failed`          | `fields.name.code` `passkey.name_invalid`                       |
| `409`  | `passkey.challenge_expired`  | No registration challenge for this session, or used, or expired |
| `422`  | `passkey.invalid`            | A check failed (client data, RP ID, flags, attested data)       |
| `422`  | `passkey.algorithm`          | A key of another algorithm than the three above                 |
| `409`  | `passkey.already_registered` | That credential id is already stored (for anyone)               |
| `409`  | `passkey.limit`              | The user has 20 passkeys (args `max`)                           |

**Renaming**: `404 not_found` for an id that is not one of the user's;
`422` `fields.name.code` `passkey.name_invalid`. **Removing**: `404
not_found` likewise. Removing never asks for confirmation on the server; the
password always remains, so there is no "last way in" to protect.

While a restriction is set, these endpoints answer `403` with it, like every
endpoint outside the short list in [../api.md](../api.md); the website offers
only the password there.

## Administrators

| Request                       | Answer                                 |
| ----------------------------- | -------------------------------------- |
| `GET /users/{id}/passkeys`    | `200 { items: Passkey[] }`             |
| `DELETE /users/{id}/passkeys` | `200 { count }`: how many were removed |
| `GET /settings/passkeys`      | `200 PasskeySummary`                   |

```ts
PasskeySummary = {
  count: number,                          // every user's passkeys
  users: number,                          // users with at least one
  hosts: { rpId: string, count: number }[] // by the host name they were made for
}
```

Administrators only (`403 auth.forbidden`); an unknown user is `404
not_found`. The protections are those of two-step verification
([users.md](users.md)): **nobody but the super administrator removes the
super administrator's passkeys** (`403 user.super_admin_protected`); the
holder may (the website sends everyone to Me for their own). On the host,
`icloud-vault user remove-passkeys <username>` removes any user's passkeys,
the super administrator's included (server addition).

## Notices, and new passwords

Someone with a stolen session could add a passkey of their own and come
back later, even after the password is changed. So the person always hears
of a new passkey, and a new password says which passkeys still sign in.
Neither removes anything by itself.

**A passkey is added**: its user gets the notification
`security.passkey_added` (severity `warning`, `link: null`):

| Title                  | Body                                                                                                                                                                    | `args`                                        |
| ---------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------- | --------------------------------------------- |
| New passkey for {user} | The passkey {name} can now sign in as {user} at {host}. If you didn't add it, remove it in Settings and administration › Sign-in and security and change your password. | `user` (display name), `name`, `host` (RP ID) |

**A new password while passkeys remain** (the count is of all the user's
passkeys, every host name):

- `POST /me/password` answers **`200 { passkeys: number }`** (it answered
  `204` before; the session cookie is renewed as before), and when the count
  is above 0 the user gets `security.password_changed`.
- `POST /users/{id}/password` answers `200 { generatedPassword, passkeys }`
  ([users.md](users.md)): the administrator reads how many remain (they
  remove them with `DELETE /users/{id}/passkeys`); the user gets
  `security.password_reset`.
- `icloud-vault user reset-password <username>` prints how many remain and
  the command that removes them (`icloud-vault user remove-passkeys
<username>`); the user gets `security.password_reset`.

| Code                        | Title                       | Body (`count` 1 / more)                                                                                                                                                                                                                                                 |
| --------------------------- | --------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `security.password_changed` | Password changed for {user} | {count} passkey still signs in as {user}. If you don't recognise it, remove it in Settings and administration › Sign-in and security. / {count} passkeys still sign in as {user}. Remove any you don't recognise in Settings and administration › Sign-in and security. |
| `security.password_reset`   | New password for {user}     | the same                                                                                                                                                                                                                                                                |

`args`: `user` (display name), `count`. Severity `info`, `link: null`.

These **security notices** belong to none of the notification choices
(account problems, sync reports, system) and cannot be turned off: they
always go to the notification centre, and, in the user's language, to the
user's own addresses (their ntfy topic, Telegram chat or email address) on
channels they turned on ([system.md](system.md)). They never go to a shared
address (a shared topic or chat, Discord, a webhook), where others read. The website words
them from the keys like any notification; it has no translation for them
yet.

## Limits and the sign-in lock

- **Sign-in**: `POST /session/passkey/options` and `POST /session/passkey`
  count towards the per-address sign-in limit (30 requests in 5 minutes),
  then `429 rate_limited` with `minutes` and `retryAfterSeconds`.
- **Options while signed in**: registration and confirmation options, 10 per
  session in 5 minutes, then `429 rate_limited`.
- **The lock** (5 wrong passwords or codes in a row lock signing in for 15
  minutes) is about guessing, and a passkey can't be guessed. So a failed
  passkey (`passkey.invalid`, `passkey.not_registered`) does not count
  towards it; a locked user can still sign in or confirm with a passkey; and
  a passkey sign-in neither resets the count nor lifts the lock, so the
  password stays locked for whoever is guessing it.
- **Per user**: at most 20 passkeys.

## Audit log

| Action                 | When                                                         | Message                                     |
| ---------------------- | ------------------------------------------------------------ | ------------------------------------------- |
| `passkey.add`          | A user added a passkey (`detail`: name, RP ID)               | {actor} added a passkey.                    |
| `passkey.remove`       | A user removed one of their passkeys (`detail`: name)        | {actor} removed a passkey.                  |
| `passkey.remove_all`   | An administrator removed a user's passkeys (`detail`: count) | {actor} removed the passkeys of {target}.   |
| `auth.sign_in`         | Signed in with a passkey (`detail.method: 'passkey'`, name)  | {actor} signed in.                          |
| `auth.passkey_failed`  | A known passkey's assertion failed a check                   | A passkey sign-in as {target} failed.       |
| `auth.sign_in_refused` | A disabled user's passkey checked out                        | {target} tried to sign in but is disabled.  |
| `auth.elevate`         | Confirmed with a passkey (`detail.method: 'passkey'`)        | {actor} confirmed it's them with a passkey. |

Renaming is not audited.

## Errors

| Code                         | Status   | Message                                                                                  | `args` |
| ---------------------------- | -------- | ---------------------------------------------------------------------------------------- | ------ |
| `passkey.challenge_expired`  | 409      | The passkey request timed out. Try again.                                                |        |
| `passkey.not_registered`     | 401      | This passkey isn't registered here. It may have been removed; use your password instead. |        |
| `passkey.invalid`            | 401, 422 | The passkey's answer couldn't be verified. Try again, or use your password.              |        |
| `passkey.already_registered` | 409      | This passkey is already added.                                                           |        |
| `passkey.none`               | 409      | You have no passkeys here yet.                                                           |        |
| `passkey.limit`              | 409      | You have {max} passkeys, the most allowed. Remove one first.                             | `max`  |
| `passkey.name_invalid`       | field    | Give the passkey a name of 1 to 64 characters.                                           |        |
| `passkey.algorithm`          | 422      | This kind of passkey isn't accepted here. Try another device or password manager.        |        |

What the browser reports is worded by the website: no passkey was used
(`NotAllowedError`: cancelled, timed out, or no passkey on this device for
this site; browsers don't say which), the device already has one
(`InvalidStateError`), the address can't use passkeys (`SecurityError`),
and the device can't make one (`NotSupportedError`).

## Events

None.
