# Website API contract (`/api/v1`)

This is the contract the website is written against. The in-browser mock
(`src/mocks/handlers.ts`) implements it, and the request and response types are
in `src/api/types.ts`. The server should implement the same; where it has to
differ, change this file, the types and the mock together.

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
- The server never sends wording for people to read in success bodies; it sends
  codes and parameters, and the website words them in the reader's language.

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

## Errors

Every error response is `application/problem+json` (RFC 9457) with a
machine-readable `code` the website translates:

```json
{
  "type": "about:blank",
  "title": "auth.invalid_credentials",
  "status": 401,
  "code": "auth.invalid_credentials",
  "params": { "remainingAttempts": 2, "lockMinutes": 15 }
}
```

- `params`: values the message uses (counts, minutes).
- `fields`: for `422 validation.failed`, a map from request field to a code,
  e.g. `{ "newPassword": "password.too_short" }`. The website shows each under
  its field.
- `detail` may carry technical text; the website shows it only under "Details".

| Code                                                                  | Status                            | When                                                         | `params`                                           |
| --------------------------------------------------------------------- | --------------------------------- | ------------------------------------------------------------ | -------------------------------------------------- |
| `auth.unauthenticated`                                                | 401                               | No signed-in session (or the second step was not done)       |                                                    |
| `auth.invalid_credentials`                                            | 401                               | Wrong username or password                                   | `remainingAttempts`, `lockMinutes` (both optional) |
| `auth.locked`                                                         | 429                               | Too many failed sign-ins                                     | `retryAfterSeconds`                                |
| `auth.totp_required`                                                  | 403                               | An endpoint needs the second step first                      |                                                    |
| `auth.totp_invalid`                                                   | 401 (sign-in) or field code (422) | Wrong or expired TOTP code                                   |                                                    |
| `auth.recovery_code_invalid`                                          | 401                               | Unknown or already used recovery code                        |                                                    |
| `auth.password_incorrect`                                             | field code (422)                  | The current password confirming an action is wrong           |                                                    |
| `auth.forbidden`                                                      | 403                               | The role may not do this                                     |                                                    |
| `csrf.invalid`                                                        | 403                               | Missing or wrong `X-CSRF-Token`                              |                                                    |
| `setup.code_invalid`                                                  | 400                               | Wrong setup code                                             |                                                    |
| `setup.code_required`                                                 | 403                               | Setup step 2 (or sign-in) before the setup code was accepted |                                                    |
| `setup.already_complete`                                              | 409                               | First-run setup was already done                             |                                                    |
| `validation.failed`                                                   | 422                               | One or more fields are invalid; see `fields`                 | `min` for lengths                                  |
| `username.taken`, `username.invalid`                                  | field codes                       |                                                              |                                                    |
| `display_name.required`                                               | field code                        |                                                              |                                                    |
| `password.too_short`, `password.too_long`, `password.same_as_current` | field codes                       | Passwords need at least 12 characters (Unicode code points)  | `min`                                              |
| `totp.not_enabled`, `totp.already_enabled`, `totp.setup_expired`      | 409                               | TOTP state does not allow the request                        |                                                    |
| `not_found`                                                           | 404                               |                                                              |                                                    |
| `rate_limited`                                                        | 429                               | Too many requests                                            | `retryAfterSeconds`                                |
| `server.error`                                                        | 500                               |                                                              |                                                    |
| `server.unavailable`                                                  | 503                               | Restarting, upgrading                                        |                                                    |

The website also uses `network.unreachable` itself when a request fails before
any answer. Responses without a JSON body get a code from their status
(`401` → `auth.unauthenticated`, `404` → `not_found`, `503` →
`server.unavailable`, other `5xx` → `server.error`).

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
}
```

`setup_required` means no administrator exists yet; until then every endpoint
except `GET /session` and `/setup*` answers `403 setup.code_required` (signing
in included).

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
(`username.invalid`, `username.taken`, `display_name.required`,
`password.too_short`).

Steps 3 (TOTP) and 4 (an iCloud account) happen signed in, with the endpoints
below.

### The signed-in user

`GET /me` → `200 CurrentUser`

```ts
{
  id, username, displayName, avatarColor: 0 | 1 | 2 | 3,
  role: 'super_admin' | 'admin' | 'user',
  totp: { enabled: boolean, recoveryCodesRemaining: number | null },
  preferences: { language: 'zh-TW' | 'en' | null, theme: 'system' | 'light' | 'dark' },
  mustChangePassword: boolean
}
```

`language: null` means "follow the browser".

`PATCH /me/preferences` `{ language?, theme? }` → `200 Preferences`.

`POST /me/password` `{ currentPassword, newPassword }` → `204`.
Errors: `422` with `fields.currentPassword = auth.password_incorrect`,
`fields.newPassword = password.too_short | password.same_as_current`.

`POST /me/totp/setup` → `200 { secret, otpauthUri }`. Starts (or restarts)
enrolment; `secret` is base32, `otpauthUri` is
`otpauth://totp/Vault%20for%20iCloud:<username>?secret=…&issuer=Vault%20for%20iCloud&algorithm=SHA1&digits=6&period=30`.
The website draws the QR code itself. Error: `409 totp.already_enabled`.

`POST /me/totp/enable` `{ code }` → `200 { recoveryCodes: string[] }` (8 codes,
shown once). Errors: `422 fields.code = auth.totp_invalid`, `409
totp.setup_expired`, `409 totp.already_enabled`.

`POST /me/totp/disable` `{ password }` → `204`. Error: `422 fields.password =
auth.password_incorrect`, `409 totp.not_enabled`.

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
  needsActionCount: number    // the number on the bell and on Me in the tab bar
}
Notification = {
  id, kind, severity: 'info' | 'success' | 'warning' | 'error',
  needsAction: boolean, createdAt, readAt: string | null,
  account: { id, name } | null,
  params: Record<string, string | number>,
  link: { kind: 'account', accountId } | { kind: 'system', section: 'network' | 'security' | 'storage' | 'notifications' } | { kind: 'about' } | null
}
```

Kinds the website words today, with their `params`:

| Kind                     | Params                                              |
| ------------------------ | --------------------------------------------------- |
| `account.needs_reauth`   | `owner` (display name)                              |
| `account.deletions_held` | `count`                                             |
| `sync.failed`            | `failures`, `reason` (`disk_full` adds `freeBytes`) |
| `sync.completed`         | `added`, `updated`                                  |
| `sync.started`           | `owner`, `first` (1 for the first sync)             |
| `tls.expiring`           | `domain`, `days`, `expiresAt`                       |
| `update.available`       | `version`                                           |

Other kinds show a generic title until the website learns them.

`POST /notifications/{id}/read` → `204`. `POST /notifications/read-all` → `204`.

### Accounts, vault, attention

`GET /accounts` → `200 { items: AccountSummary[] }`, the iCloud accounts the
user may see (owned, shared with them, or every account for the super
administrator):

```ts
{
  id, name, appleId,
  owner: UserSummary, viewers: UserSummary[],
  access: 'owner' | 'viewer' | 'all',
  status, statusSince: string | null,
  itemCount: number, lastSuccessAt: string | null, nextRunAt: string | null
}
```

`GET /vault/summary` → `200 { freedBytes, onlyInVaultCount, trashCount }` for
the accounts the user owns.

`GET /attention` → `200`

```ts
{
  accounts: { id, name, status: 'needs_reauth' | 'error' }[],  // administrators: every account; users: their own
  systemWarnings: number,                // administrators only, else 0
  update: { version } | null             // administrators only
}
```

Used for the badges in the navigation.

### Events (server-sent events)

`GET /events` (`text/event-stream`), for progress and notifications. Each event
has an `id`; after a dropped connection the browser sends `Last-Event-ID`, and
after the website reconnects on its own it passes `?lastEventId=<id>`. Events
are named (`event: notification`, `event: sync.progress`, …) and carry JSON in
`data`. The helper is `src/api/sse.ts`; the website does not subscribe yet.

## Security headers

The website is a static bundle with no inline script. The server should send:

```
Content-Security-Policy: default-src 'self'; script-src 'self'; style-src 'self'; style-src-elem 'self' 'unsafe-inline'; style-src-attr 'none'; img-src 'self' blob:; font-src 'self'; connect-src 'self'; worker-src 'self'; manifest-src 'self'; media-src 'self' blob:; object-src 'none'; base-uri 'self'; form-action 'self'; frame-ancestors 'none'
```

The same string is in `csp.ts`; `vite preview` sends it and the end-to-end
tests fail on any violation. `style-src-elem` allows inline `<style>` elements
because the dialogs' scroll lock inserts one whose content depends on the
scrollbar width; style attributes in markup stay blocked. Also send
`X-Content-Type-Options: nosniff`, `Referrer-Policy: same-origin` and, over
HTTPS, `Strict-Transport-Security`.

Serving the bundle: `index.html` and `theme-init.js` with `Cache-Control:
no-cache`; files under `/assets/` (hashed names) with `Cache-Control: public,
max-age=31536000, immutable`; any other path that is not a file and not under
`/api/` answers with `index.html` so the website can route it.
