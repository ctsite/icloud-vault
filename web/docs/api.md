# Website API contract (`/api/v1`)

This is the contract the website is written against. The in-browser mock
(`src/mocks/handlers.ts`) implements it, and the request and response types are
in `src/api/types.ts`. The server should implement the same; where it has to
differ, change this file, the types and the mock together.

The server (`crates/icv-server`) implements sessions, first-run setup, Me,
notifications, attention, the event stream and the administration of users,
settings, network and the audit log; its OpenAPI description
(`icloud-vault openapi`, or `GET /api/v1/openapi.json`) is the reference for
those. `npm run api:types` turns it into `src/api/generated/server.ts`
(committed, so the website builds without the Rust toolchain), and
`src/api/generated/compat.ts` fails the type check when the website's own
types stop matching it. The server also has the accounts, linking and
signing in again, the overview, the backup roots, notification channels and
updates. Not on the server yet, written against this document: API tokens
and webhooks, freeing iCloud space and the album site (see "By area"
below).

## Conventions

- Base path `/api/v1`, same origin as the website. The website never calls any
  other origin.
- Bodies are JSON (`Content-Type: application/json; charset=utf-8`), keys in
  camelCase. Requests without a body send no `Content-Type`.
- Times are RFC 3339 strings in UTC (`2026-11-21T03:00:00Z`). Ids are opaque
  strings. Sizes are numbers of bytes.
- Enumerations use the catalog's words: roles `super_admin`, `admin`, `user`;
  account states `new`, `ok`, `syncing`, `needs_reauth`, `error`, `disabled`.
- Success: `200` with a body, `201` for a created resource, `204` without a body.
- Text for people to read (error messages, notification titles and bodies)
  is English with `{placeholders}`, next to its arguments and a code; the
  website translates it (see "Messages and translation"). The server never
  sends text already filled in or in another language.

## Session and CSRF

- The session is a cookie set by the server: `HttpOnly`, `SameSite=Lax`, `Path=/`,
  and `Secure` when served over HTTPS. The website never reads it.
- Every session, including the one before signing in, has a CSRF token. The
  server returns it as `csrfToken` in every `Session` body. The website sends it
  back as the `X-CSRF-Token` header on every `POST`, `PUT`, `PATCH` and `DELETE`.
  A missing or wrong token is answered with `403` and code `csrf.invalid`; the
  website then reads `GET /session` once and retries the request.
- Signing in, the second step, creating the first administrator and signing out
  replace the session (new cookie, new token); the response carries the new token.
- A request that needs a signed-in session and has none gets `401` with code
  `auth.unauthenticated`. The website then reloads the session and shows sign-in.
- **Addition**: the website sends `X-Session-User: <user id>` on every request,
  the id of the user the page was made for (`user.id` of the session it last
  read). When the session is someone else by now (the super administrator
  began or stopped signing in as someone in another tab, or it ended by
  itself, see "Signing in as someone else" below), the request is refused with
  `409 auth.user_changed` and nothing is done; the website then reads
  `GET /session` and reloads. `GET /session`, `DELETE /session` and
  `DELETE /session/impersonation` are never refused for this. Without the
  header nothing is checked (the event stream, which cannot send it, ends by
  itself instead). `args.reason` (**addition** 2026-12-04) says why, as a
  stable key, so the website can say it when signing in as someone ended:
  - `stopped`: the super administrator went back to their own account (in
    another tab);
  - `idle`, `role_transferred`, `user_disabled`, `user_deleted`: it ended by
    itself (60 minutes without activity; the super administrator role moved to
    someone else; the person was disabled; the person was deleted);
  - `signed_out`: the session it was in was signed out and this browser signed
    in again (when the session is simply gone the answer is
    `401 auth.unauthenticated` instead, and no reason is given);
  - `started`: the page was the super administrator's own and they began
    signing in as someone (in another tab);
  - `null`: anything else (someone else signed in in this browser).

  All but the last two are the reasons the audit log gives the end
  (`auth.impersonation_end`); `session_expired` never comes here (an expired
  session is `401`). `args.name` is who the session is now.

## Messages and translation

Text that comes from the server (errors, notifications and, later, job
progress) arrives as an **English message** with `{placeholders}` and its
**arguments**, next to a stable machine-readable **code** for program logic.
The website translates the English message through the same translation
files as its own text (the English sentence is the key) and fills the
placeholders; when there is no translation it shows the English as it is.
So the server never formats text for a language, and adding a language is a
website-only change.

- Messages are plain, well-written English in sentence case, without the
  values in them: `"Too many tries. Try again in {minutes} minutes."` with
  `{ "minutes": 5 }`.
- Placeholder names follow the argument names, and any name works (an
  argument called `count` or `context` only fills its placeholder). The
  website formats numbers
  for the reader's language; an argument whose name ends in `Bytes` is shown
  as a size (`2.1 GB`), one ending in `At` (an RFC 3339 time) as a date.
- English needs singular and plural sentences: the server picks the right
  one (each is its own message). The website's translations of server
  messages live with the rest; `src/i18n/server-messages.ts` lists every
  message the website expects, so the translation check covers them.

## Errors

Every error response is `application/problem+json` (RFC 9457):

```json
{
  "type": "about:blank",
  "title": "The user name or password is not right. {remainingAttempts} more failed tries lock sign-in for {lockMinutes} minutes.",
  "status": 401,
  "code": "auth.invalid_credentials",
  "message": "The user name or password is not right. {remainingAttempts} more failed tries lock sign-in for {lockMinutes} minutes.",
  "args": { "remainingAttempts": 4, "lockMinutes": 15 },
  "requestId": "…"
}
```

- `title`: the message key, as RFC 9457 wants a title (the website reads
  `message`).
- `requestId`: the request's id, also in the `X-Request-Id` header and the log.
- A `429` also has `retryAfterSeconds` in `args`, beside `minutes`.

- `code`: machine-readable; the website decides what to do with it (mark the
  password field, start TOTP setup again…).
- `message`, `args`: what to tell the person, as above. Required.
- `fields`: for `422 validation.failed`, what is wrong with each request
  field, each with its own code, message and arguments:
  `{ "newPassword": { "code": "password.same_as_current", "message": "The new password is the same as the current one." } }`.
  The website shows each under its field.
- `detail` may carry technical text; the website shows it only under "Details".

| Code                            | Status                       | When                                                                                                    | Message (English key)                                                                                                                                                                                                                                                                                     | `args`                             |
| ------------------------------- | ---------------------------- | ------------------------------------------------------------------------------------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ---------------------------------- |
| `auth.unauthenticated`          | 401                          | No signed-in session (or the second step was not done)                                                  | Your sign-in has expired. Please sign in again.                                                                                                                                                                                                                                                           |                                    |
| `auth.invalid_credentials`      | 401                          | Wrong user name or password                                                                             | The user name or password is not right. — or, with tries left before a lock: The user name or password is not right. One more failed try locks sign-in for {lockMinutes} minutes. / The user name or password is not right. {remainingAttempts} more failed tries lock sign-in for {lockMinutes} minutes. | `remainingAttempts`, `lockMinutes` |
| `auth.locked`                   | 429                          | Too many failed sign-ins                                                                                | Too many failed sign-ins, so sign-in is locked for now. Try again in {minutes} minutes, or ask an administrator.                                                                                                                                                                                          | `minutes`                          |
| `auth.reauth_required`          | 403                          | `POST /me/totp/setup`, `POST /me/passkeys/options` without a recent proof                               | Enter your password again to continue.                                                                                                                                                                                                                                                                    |                                    |
| `auth.totp_invalid`             | 401 (sign-in) or field (422) | Wrong or expired TOTP code                                                                              | That code is wrong or has expired. Check the current digits in the app and try again.                                                                                                                                                                                                                     |                                    |
| `auth.recovery_code_invalid`    | 401                          | Unknown or already used recovery code                                                                   | That recovery code is wrong or has been used.                                                                                                                                                                                                                                                             |                                    |
| `auth.password_incorrect`       | field (422)                  | The current password confirming an action is wrong                                                      | That password is not right.                                                                                                                                                                                                                                                                               |                                    |
| `auth.forbidden`                | 403                          | The role may not do this                                                                                | You don't have permission to do that.                                                                                                                                                                                                                                                                     |                                    |
| `auth.account_disabled`         | 403                          | Signing in as a disabled user (after a right password)                                                  | This user is disabled. Ask an administrator to enable it.                                                                                                                                                                                                                                                 |                                    |
| `auth.password_change_required` | 403                          | A restriction is set (see Session)                                                                      | Choose a new password before you continue.                                                                                                                                                                                                                                                                |                                    |
| `auth.totp_enrollment_required` | 403                          | A restriction is set (see Session)                                                                      | Set up two-step verification before you continue.                                                                                                                                                                                                                                                         |                                    |
| `auth.impersonating`            | 403                          | **Addition**: not available while the super administrator is signed in as someone else (see Session)    | You're signed in as {name}, so this isn't available. Return to your account to do it.                                                                                                                                                                                                                     | `name`                             |
| `auth.user_changed`             | 409                          | **Addition**: the session is someone else than `X-Session-User` says, or signing in as someone ended    | This browser is now signed in as {name}. Reload the page to continue.                                                                                                                                                                                                                                     | `name`, `reason`                   |
| `csrf.invalid`                  | 403                          | Missing or wrong `X-CSRF-Token`                                                                         | This page has expired. Reload it and try again.                                                                                                                                                                                                                                                           |                                    |
| `setup.code_invalid`            | 400                          | Wrong setup code                                                                                        | That setup code is not right. Copy it again from the container log or the QTS page.                                                                                                                                                                                                                       |                                    |
| `setup.code_required`           | 403                          | Before the setup code was accepted (also every endpoint but `GET /session` and `/setup*` before setup)  | Enter the setup code first.                                                                                                                                                                                                                                                                               |                                    |
| `setup.already_complete`        | 409                          | First-run setup was already done                                                                        | This host is already set up. Sign in instead.                                                                                                                                                                                                                                                             |                                    |
| `validation.failed`             | 422                          | One or more fields are invalid; see `fields`                                                            | Some fields need fixing.                                                                                                                                                                                                                                                                                  |                                    |
| `username.taken`                | field                        |                                                                                                         | That user name is taken.                                                                                                                                                                                                                                                                                  |                                    |
| `username.invalid`              | field                        | 2–32 characters of `a-z 0-9 . _ -`                                                                      | Use 2 to 32 lowercase letters, digits, dots, underscores or hyphens.                                                                                                                                                                                                                                      |                                    |
| `display_name.required`         | field                        |                                                                                                         | Enter a display name.                                                                                                                                                                                                                                                                                     |                                    |
| `password.too_short`            | field                        | Not sent any more (**change**: there is no minimum length); kept translated while servers still send it | Use at least {min} characters.                                                                                                                                                                                                                                                                            | `min`                              |
| `password.required`             | field                        | **Addition**: an empty new password                                                                     | Enter a password.                                                                                                                                                                                                                                                                                         |                                    |
| `password.too_long`             | field                        | Over 1024 bytes (UTF-8), the technical limit                                                            | That password is too long.                                                                                                                                                                                                                                                                                |                                    |
| `password.same_as_current`      | field                        |                                                                                                         | The new password is the same as the current one.                                                                                                                                                                                                                                                          |                                    |
| `totp.not_enabled`              | 409                          |                                                                                                         | Two-step verification is off.                                                                                                                                                                                                                                                                             |                                    |
| `totp.already_enabled`          | 409                          |                                                                                                         | Two-step verification is already on.                                                                                                                                                                                                                                                                      |                                    |
| `totp.setup_expired`            | 409                          | Enrolment timed out; start again                                                                        | Setup timed out. Start again.                                                                                                                                                                                                                                                                             |                                    |
| `not_found`                     | 404                          |                                                                                                         | That item wasn't found.                                                                                                                                                                                                                                                                                   |                                    |
| `rate_limited`                  | 429                          | Too many requests                                                                                       | Too many tries. Try again in {minutes} minutes.                                                                                                                                                                                                                                                           | `minutes`                          |
| `server.error`                  | 500                          |                                                                                                         | The server ran into an error. Try again later; if it keeps happening, check the service log.                                                                                                                                                                                                              |                                    |
| `server.unavailable`            | 503                          | Restarting, upgrading                                                                                   | The service is unavailable for the moment, perhaps restarting. Try again shortly.                                                                                                                                                                                                                         |                                    |

The website words two situations itself: a request that fails before any
answer (code `network.unreachable`), and an answer without a JSON body, worded
by its status.

## Endpoints

### Session

`GET /session` → `200 Session`

```ts
{
  state: 'setup_required' | 'anonymous' | 'totp_required' | 'authenticated'
  csrfToken: string
  user: CurrentUser | null            // when authenticated
  superAdministrator: { id, displayName } | null   // when authenticated
  pendingUsername: string | null      // when totp_required
  restriction: 'auth.password_change_required' | 'auth.totp_enrollment_required' | null  // when authenticated
  elevatedUntil: string | null        // until when hidden photos are open
  expiresAt: string | null            // when the session ends unless used
  impersonator: { id, displayName } | null  // addition: the super administrator, while signed in as `user`
  actingSince: string | null          // addition: since when
}
```

`confirmedAt` and `confirmedWith` (**addition** 2026-12-04, when and how
the session's own user last proved it was them, for beginning to sign in
as someone without a password) are gone (**changed** 2026-12-15): beginning
asks for no password any more ([api/users.md](api/users.md)).

**Restrictions.** A signed-in user may have something to do before anything
else, given in `restriction`:

- `auth.password_change_required`: an administrator set the password (a new
  user, or a reset) and `mustChangePassword` is true. `POST /me/password` with
  the temporary password as `currentPassword` clears it.
- `auth.totp_enrollment_required`: the site requires two-step verification
  (`requireTotp` in the instance settings) and the user has none. Enabling
  it (`POST /me/totp/setup`, then `/me/totp/enable`) clears it.

The password comes first; the second step of signing in (TOTP, for users who
have it) comes before both. While a restriction is set, only `GET /session`,
`DELETE /session`, `GET /me`, `PATCH /me/preferences`, `POST /me/password`,
`POST /me/totp/setup` and `POST /me/totp/enable` answer; every other endpoint
answers `403` with the restriction as its code (and the message below). The
website then reloads the session and shows the page for what is due
(`/required`), which every other page leads to until it is done.

`setup_required` means no administrator exists yet; until then every endpoint
except `GET /session`, `/setup*`, `GET /health`, `GET /openapi.json`,
`GET /instance` and `POST /password/strength` answers `403
setup.code_required` (signing in included).

A half-signed-in session (state `totp_required`) counts as signed out: other
endpoints answer `401 auth.unauthenticated`.

`POST /session/elevate` `{ password }` → `200 Session` with `elevatedUntil`
set (15 minutes; the session cookie is renewed). Errors: `422` with
`fields.password.code` `auth.password_incorrect`, `429 auth.locked`. It opens
hidden photos and counts as a recent proof of the password. **Addition**:
`{ passkey }` in place of `{ password }`, and signing in with a passkey
(`POST /session/passkey`), in [api/passkeys.md](api/passkeys.md).

**Signing in as someone else (addition).** The super administrator may sign
in as any other enabled user, administrators included
(`POST /users/{id}/impersonate`, [api/users.md](api/users.md)), with no
password or passkey (**changed** 2026-12-15: from 2026-12-04 it took one
unless the super administrator had confirmed it's them within the last 15
minutes; see there). The browser's
own session then is that user's: `user` is theirs, and so is everything every
endpoint answers and allows, as if they had signed in themself (their photos,
their settings, their role), with three differences:

- `impersonator` and `actingSince` say who is at the keyboard and since when.
  The website shows it on every page, with a way back.
- What would let the super administrator take the person's sign-in over or act
  in their name outside the site is not available: their password, two-step
  verification and recovery codes, passkeys and signed-in browsers (and those
  of other users, as an administrator), freeing iCloud space, creating,
  changing or testing API tokens and webhooks, and testing notification
  channels. These answer `403 auth.impersonating` right after the session
  and its CSRF token are checked, whatever else the request says (also where
  the person's role would refuse it). The API description marks each of them with
  `"x-while-impersonating": "unavailable"`; the website keeps each of them in
  its place, not available (disabled or replaced by the reason), with the
  reason and a way back to the super administrator's own account (**changed**
  2026-12-04: it no longer hides them).
- The person's own restrictions do not apply; `restriction` is the super
  administrator's. Confirming it's them (`POST /session/elevate`, and every
  `{ password }` or `{ passkey }` confirmation) takes the super
  administrator's own password or passkey, and a wrong one counts towards
  the super administrator's sign-in lock.

The person is not told. Their last sign-in, their signed-in browsers and
what they have read do not change (a notification is marked read only when
marked); a download made meanwhile, a link to iCloud under way and the event
stream are the session's for that time only. The audit log has an entry when it
begins (`auth.impersonation_start`) and when it ends
(`auth.impersonation_end`, with the reason), and names both people in every
entry in between ([api/audit.md](api/audit.md)).
Everywhere outside the audit log that says who did something (a sync's
`startedBy`, a removed photo's or file's `trashedBy`, who added a viewer or
linked an account, who began a change of the port) names the person, as if
they had done it themself, never the super administrator (**decided**
2026-12-04).

It ends with `DELETE /session/impersonation` → `200 Session` (the super
administrator's own again; nothing to do when not signed in as anyone), and by
itself: after 60 minutes without activity (the website's own polls of
`GET /session`, `/events`, `/attention` and `/notifications` are not
activity), when the session ends (signing out, expiry), when the role moves to
someone else, and when the person is disabled or deleted. Beginning and ending
close hidden photos (`elevatedUntil` null). The request that finds it over by
itself is refused with `409 auth.user_changed`, as if it carried
`X-Session-User`. Signing in as someone else again, or as another person,
needs going back first (`403 auth.impersonating`). The cookie and the CSRF
token never change for any of it.

`GET /instance` → `200 { name, defaultLanguage: string | null, version, setupRequired }`.

`POST /session` `{ username, password }` → `200 Session` with state
`authenticated`, or `totp_required` when the user has TOTP.
Errors: `401 auth.invalid_credentials`, `429 auth.locked`. After 5 failures in a
row the account is locked for 15 minutes.

`POST /session/totp` `{ code }` or `{ recoveryCode }` → `200 Session`
(`authenticated`). Only in state `totp_required`. Recovery codes are compared
case-insensitively, ignoring spaces, and work once. Errors: `401
auth.totp_invalid`, `401 auth.recovery_code_invalid`, `401
auth.unauthenticated` (no pending second step).

`DELETE /session` → `204`. Signs out (also cancels a pending second step).

### First-run setup

`GET /setup` → `200 { step: 'code' | 'admin' | 'done' }`

`POST /setup/code` `{ code }` → `200 { step: 'admin' }`. The code is printed in
the container log and shown on the QTS page; compared case-insensitively,
ignoring spaces and dashes; remembered in the session. Errors: `400
setup.code_invalid`, `409 setup.already_complete`, `429 rate_limited`.

`POST /setup/admin` `{ username, displayName, password }` → `201 Session`,
signed in as the new user, whose role is `super_admin`. Usernames are 2–32
characters of `a-z 0-9 . _ -`, stored in lower case. Errors: `403
setup.code_required`, `409 setup.already_complete`, `422 validation.failed`
(`fields.username`, `fields.displayName`, `fields.password` with codes
`username.invalid`, `username.taken`, `display_name.required`,
`password.required`, `password.too_long`).

**Passwords** (**change**): any password that is not empty is accepted, up to
1024 bytes of UTF-8; there is no minimum length. The strength the website
shows (and `POST /password/strength`, whose `acceptable` is then true for
any such password) is advice and never blocks. The same rule holds for
`POST /me/password`, `POST /users` and `POST /users/{id}/password`.

Steps 3 (TOTP) and 4 (an iCloud account) happen signed in, with the endpoints
below.

### The signed-in user

`GET /me` → `200 CurrentUser`

```ts
{
  id, username, displayName, avatarColor: 0 | 1 | 2 | 3,
  role: 'super_admin' | 'admin' | 'user',
  totp: { enabled: boolean, recoveryCodesRemaining: number | null },
  preferences: {
    language: string | null, theme: 'system' | 'light' | 'dark',
    notifications: { accountProblems: boolean, syncReports: boolean, system: boolean }  // what to be told about
  },
  mustChangePassword: boolean
}
```

`language: null` means "follow the browser"; otherwise a language tag the
website has a translation for (`en`, `zh-TW`). The server stores it without
judging it.

`PATCH /me/preferences` `{ language?, theme?, notifications? }` → `200 Preferences`
(the `preferences` object above). A field left out stays as it is, but
`notifications` is replaced as a whole: a kind left out of it takes its
default, not its saved value. So the website always sends all three kinds,
as they are shown, even the ones the user did not change (and `system` for a
user, who is never sent system notices). Errors: `422 validation.failed`
with `fields.language.code` `language.invalid` (not a language tag), or
without fields for a body of the wrong shape (an unknown field, a value of
the wrong type; `detail` says which); `400 request.invalid_json` for a body
that is not JSON.

**Notification choices** (`preferences.notifications`). Who is told what is
the server's (crates/icv-server `src/notify.rs`); the choices only narrow it:

| Kind              | Default | What                                                                                                                                                                                                                                                           | Who                                                                                                   | Where                                                                      |
| ----------------- | ------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ----------------------------------------------------------------------------------------------------- | -------------------------------------------------------------------------- |
| `accountProblems` | on      | An iCloud account needs signing in again, is on hold, or stopped after repeated failures; freeing iCloud storage ended early (`free_space.partial`, to the owner); a disk with an account's folder is running low (`storage.running_low`, the owner's version) | The account's owner and every administrator                                                           | Always in the notification centre; on: also on the user's outside channels |
| `syncReports`     | off     | A sync finished (`sync.completed`); the first sync of a newly linked account (`sync.started`); freeing iCloud storage finished (`free_space.finished`, to the owner, always in the notification centre)                                                        | Finished syncs: the owner and the administrators; first syncs: the administrators who did not link it | Only when on: in the notification centre and on the outside channels       |
| `system`          | on      | HTTPS certificates (`tls.*`), network settings (`network.*`), updates (`update.*`) and disks running low (`storage.running_low`, the administrators' version)                                                                                                  | Administrators only                                                                                   | Always in the notification centre; on: also on the user's outside channels |

The outside channels are the ones an administrator set up (System settings,
`docs/api/system.md`) and the user receives (`/me/notification-channels`
below). Each channel is off for every user, administrators included, until
they turn it on; giving an address of one's own turns it on, and email goes
only to an address of one's own. The website saves a choice as soon as a
switch changes, shows it at once, and puts the switch back if the save fails.
It offers `system` to administrators only.

Security notices (`security.passkey_added`, `security.password_changed`,
`security.password_reset`, docs/api/passkeys.md) are not one of these kinds:
no choice turns them off. They go to the notification centre and to the
user's own addresses only, never to a channel's shared one.

**Signed-in browsers.** Each sign-in is a session: a browser signed in as the
user. A session ends 7 days after its last use, and 30 days after signing in
at most; signing out, a new password (`POST /me/password` ends every other
session) and an administrator (`DELETE /users/{id}/sessions`, disabling the
user, setting their password) end them too. These need a full sign-in: with
a restriction set they answer `403` with its code (see Session).

`GET /me/sessions` → `200 { items: SessionInfo[] }`, the user's sessions, this
browser's included, newest sign-in first, without sign-ins still waiting for
their second step and without expired ones.

```ts
SessionInfo = {
  id: string, // opaque (the server's are numbers written as strings)
  current: boolean, // this browser's session
  createdAt: string, // when it signed in
  lastSeenAt: string, // the last request, kept to within about a minute
  expiresAt: string, // when it ends unless used: lastSeenAt + 7 days, createdAt + 30 days at most
  ip: string | null, // where it signed in from (the client's, behind a trusted proxy)
  userAgent: string | null, // the browser's User-Agent, its first 256 characters
}
```

The website reads the browser and the system from `userAgent` itself, and
lists this browser first, then the rest by last use.

`DELETE /me/sessions` → `200 { count }`: signs out every other session of the
user and says how many. Audited as `auth.sessions_revoke` ("{actor} signed
{target} out of every browser.").

`DELETE /me/sessions/{id}` → `204`: signs out one of the user's sessions.
Audited as `auth.session_revoke` ("{actor} signed out one of their
browsers."). The current session's id signs this browser out (the cookie is
cleared, as `DELETE /session` does); the website does not offer that from the
list, where signing out does it. Errors: `404 not_found` for an id that is not
a positive number, another user's session or one already ended (the website
then drops it from the list and says it was already signed out).

No event is sent: a browser that was signed out finds out with its next
request (`401 auth.unauthenticated`).

Nothing about the notification choices or the signed-in browsers is an
addition: the server implements all of it as written here.

`POST /me/password` `{ currentPassword, newPassword }` → `200 { passkeys:
number }`, the passkeys that still sign in as the user (a new password does
not remove them; the website says how many and that they are removed in
Sign-in and security). The session is renewed (new cookie and CSRF token: read
`GET /session` again), other sessions of the user end, and
`mustChangePassword` becomes false.
Errors: `422` with `fields.currentPassword.code` `auth.password_incorrect`,
`fields.newPassword.code` `password.required`, `password.too_long` or
`password.same_as_current`.

`POST /me/totp/setup` → `200 { secret, otpauthUri }`. Starts (or restarts)
enrolment; `secret` is base32, `otpauthUri` is
`otpauth://totp/Vault%20for%20iCloud:<username>?secret=…&issuer=Vault%20for%20iCloud&algorithm=SHA1&digits=6&period=30`.
The website draws the QR code itself. It needs a recent proof of the
password: a sign-in or `POST /session/elevate` within the last 15 minutes,
otherwise `{ password }` in the body; without either it answers `403
auth.reauth_required`, and the website asks for the password and sends it
(first-run setup has just signed in, so it never asks there). Errors: `409
totp.already_enabled`, `403 auth.reauth_required`, `422` with
`fields.password.code` `auth.password_incorrect`.

`POST /me/totp/enable` `{ code }` → `200 { recoveryCodes: string[] }` (8 codes,
shown once). Errors: `422` with `fields.code.code` `auth.totp_invalid`, `409
totp.setup_expired`, `409 totp.already_enabled`.

`POST /me/totp/disable` `{ password }` → `204`. Errors: `422` with `fields.password.code`
`auth.password_incorrect`, `409 totp.not_enabled`.

`POST /me/totp/recovery-codes` `{ password }` → `200 { recoveryCodes }`; the old
codes stop working. Same errors as disabling.

`GET /me/notification-channels` → `200 { items: NotificationChannel[] }`

```ts
{ id, kind: 'ntfy' | 'email' | 'telegram' | 'discord' | 'webhook', name, address: string | null, enabled: boolean }
```

The channels an administrator set up, and whether this user receives them.

`PATCH /me/notification-channels/{id}` `{ enabled }` → `200 NotificationChannel`.

### Notifications

`GET /notifications?filter=all|needs_action` → `200`

```ts
{
  items: Notification[],      // unread items that need action first, oldest first; then the rest, newest first
  unreadCount: number,
  needsActionCount: number    // unread items that need action: the number on the bell and on Me in the tab bar
}
Notification = {
  id,
  code: string,               // for program logic (the icon): 'account.needs_reauth', 'sync.failed', …
  title: string,              // English message with {placeholders}, translated by the website
  body: string | null,        // the same
  args: Record<string, unknown>,   // fills the placeholders (strings and numbers; some codes add lists, see storage.running_low); includes `account` (its name) when there is one
  severity: 'info' | 'success' | 'warning' | 'error',
  needsAction: boolean, createdAt, readAt: string | null,
  account: { id, name } | null,
  link: { kind: 'account', accountId } | { kind: 'system', section: 'network' | 'security' | 'storage' | 'notifications' } | { kind: 'about' }
      | { kind: 'overview', section: 'storage' } | { kind: 'vault' } | null   // (addition 2026-12-16) the overview's storage; the vault page
}
```

Messages the website translates today (more can come; untranslated ones show
in English):

| Code                          | Title                                                      | Body                                                                                                                                                           | `args`                              |
| ----------------------------- | ---------------------------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------- | ----------------------------------- |
| `account.needs_reauth`        | {account} needs sign-in                                    | Apple's sign-in expired and syncing is paused. The code will go to {owner}'s trusted devices.                                                                  | `account`, `owner`                  |
| `account.deletions_held`      | {account} is on hold                                       | {count} photos were deleted in iCloud at once, so mirror mode paused until you decide.                                                                         | `account`, `count`                  |
| `files.deletions_held`        | {account} is on hold                                       | {count} files were deleted in iCloud at once, so mirror mode paused until you decide.                                                                          | `account`, `count`                  |
| `shared_album.deletions_held` | {account} is on hold                                       | {count} items left a shared album in iCloud at once, so they stay in the vault until you decide. (A whole album: [api/shared-albums.md](api/shared-albums.md)) | `account`, `count`                  |
| `sync.failed`                 | {account} stopped after repeated failures                  | Syncing failed {failures} times in a row and is paused. See the reason on the account, then retry.                                                             | `account`, `failures`               |
| `sync.failed` (disk full)     | {account} stopped after repeated failures                  | Only {freeBytes} is left on the backup folder's disk; {failures} writes in a row failed.                                                                       | `account`, `freeBytes`, `failures`  |
| `sync.completed`              | {account} finished syncing                                 | {added} added, {updated} updated.                                                                                                                              | `account`, `added`, `updated`       |
| `sync.started`                | {account} started its first sync                           | {owner} just linked this account. Photos will appear as they arrive.                                                                                           | `account`, `owner`                  |
| `upgrade.succeeded`           | Upgraded to {version}                                      | Syncing has continued. See what's new in About and updates.                                                                                                    | `version`                           |
| `upgrade.rolled_back`         | The upgrade to {version} didn't finish                     | {from} was put back and nothing changed. See why in About and updates.                                                                                         | `version`, `from`                   |
| `tls.expiring`                | HTTPS certificate expires in {days} days                   | The certificate for {domain} expires on {expiresAt}. Replace the files and it reloads by itself.                                                               | `days`, `domain`, `expiresAt`       |
| `update.available`            | Version {version} is available                             | See what's new in About and updates.                                                                                                                           | `version`                           |
| `account.folder_moved`        | The folders of {account} moved                             | They are now in {folder}. Update backup jobs or other programs that used the old place.                                                                        | `account`, `folder`                 |
| `account.folder_move_failed`  | The folders of {account} did not move                      | By reason ([api/accounts.md](api/accounts.md), "Messages")                                                                                                     | `account`, `path`, `name`, `reason` |
| `storage.running_low`         | {path} is on a disk that will be full in about {days} days | (Below)                                                                                                                                                        | (Below)                             |

**A disk running low** (`storage.running_low`, addition 2026-12-16;
[api/overview.md](api/overview.md), "Storage"). Severity `warning`, no
`account`. Sent once per disk when it is expected to be full within 30 days
or has less than 5 % free (`threshold: 'month'`), and once more within 7
days (`threshold: 'week'`, which `needsAction`; it is marked read when the
disk has room again). `audience` says which version it is:

- `administrators`: in `system`, `link: { kind: 'overview', section: 'storage' }`.
- `owner`: to each owner of an account with a folder on the disk who is not
  an administrator, only about their accounts, in `accountProblems`,
  `link: { kind: 'vault' }`.

The title says the days when under 30, else the share free to
administrators, and to owners only that the disk is almost full (with the
free bytes they get, the share would give the disk's size and how much is
used on it, which [api/overview.md](api/overview.md) keeps from them;
change 2026-12-16):

| Title                                                      | When                                                           |
| ---------------------------------------------------------- | -------------------------------------------------------------- |
| {path} is on a disk that will be full in about {days} days | 2 to 29 days                                                   |
| {path} is on a disk that will be full in about {days} day  | 1 day                                                          |
| {path} is on a disk that may be full within a day          | 0 days                                                         |
| {path} is on a disk with only {percent}% free              | administrators: under 5 % free, 30 days or more or no estimate |
| {path} is on a disk that is almost full                    | owners: under 5 % free, 30 days or more or no estimate         |

| Body (administrators)                                                                                                                                                                                                           | When                                 |
| ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------ |
| {freeBytes} free, growing {dailyBytes} a day on average over the last 30 days. You can empty the trash, move thumbnails and previews to another disk, or use a larger disk.                                                     | days in the title                    |
| {freeBytes} free, growing {dailyBytes} a day on average over the last 30 days; at this pace the disk is full in about {days} days. You can empty the trash, move thumbnails and previews to another disk, or use a larger disk. | share in the title, with an estimate |
| {freeBytes} free. You can empty the trash, move thumbnails and previews to another disk, or use a larger disk.                                                                                                                  | no estimate                          |

The owner's body starts with "Your account "{account}" is on this disk and
uses {usedBytes}." (one account) or "{count} of your accounts are on this
disk and use {usedBytes} together." (several), then "The disk has
{freeBytes} free" followed by the same three cases ("and grows {dailyBytes}
a day on average over the last 30 days." / "…; at this pace it is full in
about {days} days." / "."), and ends "Once it is full, new photos cannot be
backed up. What you can do is empty your own trash. The rest is up to the
administrators, who were notified too." (each the full message key in
crates/icv-server `messages.json`).

`args`: `audience`, `threshold`, `path` (the first of `paths`), `paths`
(administrators: every path on the disk, [api/overview.md](api/overview.md);
owners: the backup roots and own folders they are shown on the vault page),
`freeBytes`, `percent` (administrators only, with the share title),
`days` and `dailyBytes` (with an estimate); owners also `count`,
`usedBytes` (their accounts' photos, shared albums and files on the disk),
`accounts: { id, name, usedBytes }[]` and, with one account, `account`.
An owner's notice never has `percent`, nor the disk's size or used bytes.

`POST /notifications/{id}/read` → `204`. `POST /notifications/read-all` → `204`.

### Accounts, vault, attention

`GET /accounts` → `200 { items: AccountSummary[] }`, the iCloud accounts the
user may see (owned or shared with them; the same for administrators and the
super administrator, **changed** 2026-12-04: the super administrator no longer
sees every account, and sees someone else's only by signing in as them).
Administrators pass `?scope=manage` for every account, also those whose photos
they cannot see (`access: 'none'`): its settings, status, counts and sync,
without photos, file names or album names of its library; for anyone else
that is `403 auth.forbidden`.

```ts
{
  id, name, appleId,
  owner: UserSummary, viewers: UserSummary[],
  access: 'owner' | 'viewer' | 'none',   // 'all' is no longer sent (2026-12-04)
  status, statusSince: string | null,
  statusDetail: Message | null,      // why: needs_reauth, error (docs/api/accounts.md)
  syncWait: SyncWait | null,         // Apple asked to slow down: manual syncs wait until then (docs/api/accounts.md)
  itemCount: number, lastSuccessAt: string | null, nextRunAt: string | null,
  mode: 'vault' | 'mirror',
  lastVerifiedAt: string | null,     // the last verification with a code from a trusted device; null: never
  sync: SyncProgress | null,         // the run in progress (docs/api/accounts.md)
  heldCount: number | null,          // mirror mode: deletions waiting for a decision
  files: AccountFiles | null,        // the backup of iCloud Drive; null for those who do not see its files (docs/api/accounts.md)
  fileViewers: string[],             // ids of the viewers who see the files too
  folderMove: { cause, state, reason: string | null } | null,  // (addition 2026-12-04) a move of its folders (docs/api/accounts.md, "The account folder")
  backupHealth: BackupHealth         // (addition 2026-12-15) its photos and videos: how recently confirmed, what is missing (docs/api/accounts.md, "Backup health")
}
```

One account in full, its sync, history, settings and viewers:
[docs/api/accounts.md](api/accounts.md).

`GET /vault/summary` → `200 { freedBytes, onlyInVaultCount, trashCount, trashDays, files, backupHealth, space }`
for the accounts the user owns. `files` (addition) is `{ onlyInVaultCount,
onlyInVaultBytes, trashCount }` of their files ([api/files.md](api/files.md));
the vault page shows "Files only in the vault" from it. `backupHealth`
(addition 2026-12-15) is one row per account whose photos the user sees,
and for administrators per account (`access: 'none'` where they do not see
its photos): `{ id, name, access: 'owner' | 'viewer' | 'none', status,
health: BackupHealth }` ([api/accounts.md](api/accounts.md), "Backup
health"). `trashDays` (addition) is the instance's
trash period: how long removed photos wait in the vault's trash before they
are deleted from the NAS ([api/trash.md](api/trash.md), which also says how
the figures follow the trash). `space` (addition 2026-12-16) is
`{ disks: VaultDisk[] }`: the disks holding a folder of an account whose
photos the user sees (the disk expected to fill up first comes first), each
with only those accounts:

```ts
VaultDisk = {
  paths: string[],          // the backup roots on this disk holding those folders; an own folder elsewhere as itself
  freeBytes: number,
  forecast: StorageForecast,   // as in GET /storage (api/overview.md)
  state: 'full' | 'urgent' | 'low' | 'ok',   // as in GET /storage
  accounts: {
    id, name, access: 'owner' | 'viewer',
    photosBytes: number, sharedAlbumsBytes: number,   // its folders on this disk (else 0)
    filesBytes: number | null,   // null for a viewer who does not see its files
    usedBytes: number
  }[]
}
```

`state` is the disk's as administrators see it, so the vault page can say
that a disk is almost full (`low`, `urgent`) or full; as in the owners'
notice of a disk running low, the share free that `low` may come from is
not given. It never carries a disk's size, what is used on it, its share
free, other data, the cache, the trash, whose sync a full disk stopped or
other people's accounts; those are in `GET /storage`, for administrators.
An administrator sees only the accounts shared with them here, like anyone
else; signed in as someone, it is what that person sees.

`GET /attention` → `200`

```ts
{
  accounts: { id, name, status: 'needs_reauth' | 'error' }[],  // administrators: every account; users: their own
  systemWarnings: number,                // administrators only, else 0
  update: { version } | null,            // administrators only
  held: { id, name }[],                  // mirror mode: deletions waiting for a decision (accounts the user may act on)
  folders: { id, name, state: 'failed' | 'stuck', reason: string | null }[],  // (addition 2026-12-04) folders that did not move (until put away) or stopped half way (docs/api/accounts.md)
  storage: { path, paths: string[], days: number }[]   // (addition 2026-12-16) administrators only: disks expected to be full within 7 days (docs/api/overview.md)
}
```

Used for the badges in the navigation.

### Events (server-sent events)

`GET /events` (`text/event-stream`) keeps the website current. Each event has
an `id`; after a dropped connection the browser sends `Last-Event-ID`, and
after the website reconnects on its own it passes `?lastEventId=<id>`. Events
are named and carry JSON in `data`. The website opens one stream while signed
in (`src/api/events.ts`), reconnecting with backoff (`src/api/sse.ts`). The
server replays the events missed since that id from a bounded buffer (the
progress of runs comes as it is now instead), or sends `lagged` when it no
longer has them (also after it restarted). The website also reloads what it
shows after reconnecting, which costs little and covers every case.

| Event             | `data`                                                           | Who gets it                                                                      | The website                                                                             |
| ----------------- | ---------------------------------------------------------------- | -------------------------------------------------------------------------------- | --------------------------------------------------------------------------------------- |
| `ready`           | `{ user_id }` (the server's, in snake case; the mock sends `{}`) | the user, first                                                                  | —                                                                                       |
| `notification`    | a `Notification`                                                 | its user                                                                         | reloads notifications and attention                                                     |
| `lagged`          | the number of events dropped                                     | the user                                                                         | reloads everything shown                                                                |
| `sync.progress`   | `{ accountId, progress: SyncProgress \| null }`                  | those who can see or manage the account, about once a second while a run goes on | shows it in place                                                                       |
| `sync.finished`   | `{ accountId, runId }`                                           | the same                                                                         | reloads the account                                                                     |
| `account.updated` | `{ accountId }`                                                  | the same                                                                         | reloads the account                                                                     |
| `updates.changed` | `{}`                                                             | administrators                                                                   | reloads the update status, the upgrade and attention ([api/updates.md](api/updates.md)) |
| `files.changed`   | `{ accountId, reason }`                                          | those who see the account's files                                                | reloads the files pages ([api/files.md](api/files.md))                                  |

Each area adds its events to its own document below.

### By area

The rest of the API is described per area; the backend is written from these
documents too.

| Area                                                                | Document                                     |
| ------------------------------------------------------------------- | -------------------------------------------- |
| iCloud accounts: detail, sync, history, settings, viewers           | [api/accounts.md](api/accounts.md)           |
| Linking an iCloud account, signing in to Apple again                | [api/link.md](api/link.md)                   |
| Users and access                                                    | [api/users.md](api/users.md)                 |
| Passkeys: signing in, confirming it's you, managing them (addition) | [api/passkeys.md](api/passkeys.md)           |
| API tokens and webhooks                                             | [api/integrations.md](api/integrations.md)   |
| Audit log                                                           | [api/audit.md](api/audit.md)                 |
| System settings, network and HTTPS                                  | [api/system.md](api/system.md)               |
| About, update checks, upgrading                                     | [api/updates.md](api/updates.md)             |
| Freeing iCloud space                                                | [api/free-space.md](api/free-space.md)       |
| Administration overview                                             | [api/overview.md](api/overview.md)           |
| Photo lists (every grid), thumbnails                                | [api/library.md](api/library.md)             |
| Albums, smart albums, search, the hidden photos                     | [api/albums.md](api/albums.md)               |
| Shared albums: the list, an album, following iCloud's deletions     | [api/shared-albums.md](api/shared-albums.md) |
| The viewer: detail, files, downloads                                | [api/viewer.md](api/viewer.md)               |
| Removing from the vault, the trash, what left iCloud                | [api/trash.md](api/trash.md)                 |
| Files: the backup of iCloud Drive, its trash, settings, search      | [api/files.md](api/files.md)                 |

Where the server already has an endpoint (see its OpenAPI description,
`GET /api/v1/openapi.json`), these documents follow it and mark what they
add.

## Security headers

The website is a static bundle with no inline script. The server should send:

```
Content-Security-Policy: default-src 'self'; script-src 'self'; style-src 'self'; style-src-elem 'self' 'unsafe-inline'; style-src-attr 'none'; img-src 'self' blob:; font-src 'self'; connect-src 'self'; worker-src 'self'; manifest-src 'self'; media-src 'self' blob:; object-src 'none'; base-uri 'self'; form-action 'self'; frame-ancestors 'none'
```

The same string is in `csp.ts`; `vite preview` sends it and the end-to-end
tests fail on any violation. Installed by the QNAP package, the server adds
the host the request came in on, on any port, to `connect-src`
(`connect-src 'self' http://<host>:* https://<host>:*`, for a host name or
an IPv4 address): after a port change the page asks the new address
whether it is up before it moves there ([api/system.md](api/system.md#ports-through-the-qnap-package)).
`GET /health` answers with `Cross-Origin-Resource-Policy: cross-origin` so
that such a request (`mode: 'no-cors'`) gets through; every other answer
keeps `same-origin`. `style-src-elem` allows inline `<style>` elements
because the dialogs' scroll lock inserts one whose content depends on the
scrollbar width; style attributes in markup stay blocked. Also send
`X-Content-Type-Options: nosniff` and `Referrer-Policy: same-origin`. No
`Strict-Transport-Security`: on a NAS other services share the host name, and
HSTS would force them all to HTTPS.

Serving the bundle: `index.html` and `theme-init.js` with `Cache-Control:
no-cache`; files under `/assets/` (hashed names) with `Cache-Control: public,
max-age=31536000, immutable`; any other path that is not a file and not under
`/api/` answers with `index.html` so the website can route it.
