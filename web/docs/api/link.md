# Linking an iCloud account and signing in to Apple again

Linking a new Apple ID (the link flow, `/link` on the website) and renewing
Apple's sign-in for an account that has one (`/accounts/{id}/verify`). The
conventions, errors and the event stream are in [../api.md](../api.md); the
account model is in [accounts.md](accounts.md). Types:
`src/api/model/link.ts`; mock: `src/mocks/areas/link.ts`.

The server has none of these endpoints yet, so everything here is an
**addition**. The shapes follow what the catalog (`create_account`,
`NewAccount`, `account_secrets`, `grant_access`) and the engine
(`AccountOptions`, `Schedule`, `Filters`, `Template`, `check_backup_dir`) hold,
and the Apple sign-in follows what `icv-icloud`'s `AuthClient` does. Fields the
server cannot fill from those yet are marked **server addition**.

## How the Apple sign-in works

Both flows run an **Apple sign-in session** on the server, in the order
`AuthClient` needs:

1. **Start** (`POST /apple/sessions` for a new Apple ID, `POST
/accounts/{id}/sign-in` for an existing account). The server runs SRP with
   the Apple ID and password (`sign_in`). Apple answers with one of:
   - a refusal: wrong password, account locked, throttled (the answer comes
     back as an error; nothing is kept);
   - a second factor: the server reads the second-factor options
     (`two_factor_options`), refuses security keys and accounts without a
     trusted device (codes only by text message), and asks the trusted devices
     for a code (`request_device_code`). The session is `code_sent`;
   - acceptance without a code, when a saved trust token is still valid. The
     session is `verified` at once (signing in again only; the website then
     skips the code).
2. **The code** (`POST /apple/sessions/{id}/verify`). The server sends it on
   (`submit_device_code`). A wrong code and an expired one are the same answer
   from Apple (`Rejected`), so they are one error here. When Apple accepts it,
   the server completes the escrow proof if Apple asks for one
   (`complete_escrow`, with the password it still holds), asks for a trust
   token (`trust`) and logs in to iCloud (`account_login`). Only then does it
   learn about Advanced Data Protection, access to iCloud data on the web and
   the realm, so those refusals come at this step and end the session.
3. **Another code** (`POST /apple/sessions/{id}/code`) asks the devices again.
   Apple then forgets the code before; the website clears the boxes and says
   so. Not sooner than 30 seconds after the last one.
4. **The end.** Linking: `POST /accounts` creates the account from the
   verified session. Signing in again: the account is renewed when the code is
   accepted. Either way the session is gone afterwards; `DELETE
/apple/sessions/{id}` drops it earlier (the website does when the person
   cancels or leaves).

The password is sent once, in step 1. The server keeps it in memory for the
escrow proof while the session lives, and then either seals it with the
account (`account_secrets`, kind `password`, when `keepPassword` is true) or
forgets it. It is never sent back. Signing in again without a password uses
the sealed one.

A session belongs to the website session that started it; for anyone else it
answers `410 link.session_expired`.

Apple limits SRP attempts (about ten in a time window; more failures lock the
Apple ID). The server counts wrong passwords per Apple ID and after five
answers `429 apple.throttled` itself for 15 minutes, without asking Apple.

These endpoints never ask for the website password: they are not step-up
actions (`POST /session/elevate` does not apply).

### Session states and lifetime

| State       | Means                                               | Dropped                                      |
| ----------- | --------------------------------------------------- | -------------------------------------------- |
| `code_sent` | The trusted devices show a code                     | 10 minutes after the last code was asked for |
| `verified`  | Apple accepted the sign-in; waiting for the account | 30 minutes after verification (linking only) |

`expiresAt` says when. A dropped session answers `410 link.session_expired`
everywhere; the website then goes back to signing in and keeps the person's
other choices. Five wrong codes end the session (`409 apple.too_many_codes`).

```ts
AppleSession = {
  id: string,
  purpose: 'link' | 'sign_in_again',
  accountId: string | null, // signing in again
  appleId: string,
  realm: 'global' | 'china',
  keepPassword: boolean,
  state: 'code_sent' | 'verified',
  codeLength: number, // 6
  codeSentAt: string | null,
  resendAt: string | null, // another code not before this
  expiresAt: string,
  library: { itemCount: number | null, approxBytes: number | null } | null,
  // after verification, when known (server addition: CloudKit's counts)
  firstName: string | null, // after verification (server addition: accountLogin's dsInfo)
}
```

## Who may do what

- **Link an Apple ID**: administrators always, for any owner. Users only for
  themselves, and only while the instance setting `usersMayLinkAccounts` is on
  (the catalog's `users_may_link_accounts`); otherwise `GET /link` says so and
  the other endpoints answer `403 link.not_allowed`. A user naming another
  owner gets `403 auth.forbidden`.
- **Choose the owner and viewers** while linking: administrators. `viewerIds`
  from a user are accepted too (the owner may add viewers), but the website
  asks only administrators.
- **Sign an account in again**: its owner and administrators. Viewers get
  `403 auth.forbidden`; anyone who can't see the account gets `404 not_found`.
- A session is used only by the user who started it.

## The flow's context

`GET /link` → `200 LinkContext`

```ts
LinkContext = {
  allowed: boolean,                // may this user link now
  reason: Message | null,          // `link.not_allowed` when not
  canChooseOwner: boolean,         // administrators
  people: UserSummary[],           // administrators: every user; otherwise []
  roots: LinkRoot[],
  defaults: {
    template: string,              // "{yyyy}/{mm}/{dd}/{filename}"
    policy: { mode: 'vault' | 'mirror', mirrorAfterDays: number },   // vault, 7
    schedule: Schedule,            // once a day, starting between 02:00 and 06:00
    versions: Versions             // everything
  }
}

LinkRoot = { path, totalBytes, freeBytes, folders: LinkFolder[] }  // the engine's allowed roots
LinkFolder = { path, name, inUse: boolean }  // direct subfolders; inUse: equals, contains or lies inside an account's backup folder
```

The folder listing and the disk sizes are server additions (the engine only
checks a path against the roots).

## Starting a sign-in

`POST /apple/sessions` `{ appleId, password, realm, keepPassword }` →
`201 AppleSession` (`purpose: 'link'`)

`POST /accounts/{id}/sign-in` `{ password?, keepPassword? }` →
`201 AppleSession` (`purpose: 'sign_in_again'`). Without `password` the sealed
one is used. With one, `keepPassword` (default true) decides whether it
replaces the sealed one or the account stops keeping a password.

| Status | Code                   | When                                                                                            | Message                                                                                                                                                                   | `args`    |
| ------ | ---------------------- | ----------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | --------- |
| 422    | `validation.failed`    | `fields.appleId`: `apple_id.required`, `apple_id.invalid`                                       | Enter the Apple ID. / Enter the Apple ID as an email address or a phone number.                                                                                           |           |
| 422    | `validation.failed`    | `fields.password`: `apple.password_required` (also signing in again when no password is stored) | Enter the Apple ID's password.                                                                                                                                            |           |
| 422    | `validation.failed`    | `fields.password`: `apple.wrong_password` (SRP answered 401)                                    | Apple didn't accept this Apple ID and password. Check them by signing in at icloud.com, then try again.                                                                   |           |
| 422    | `validation.failed`    | `fields.password`: `apple.stored_password_wrong` (signing in again with the sealed one)         | Apple didn't accept the stored password; it may have been changed. Enter the current password.                                                                            |           |
| 409    | `apple.already_linked` | The Apple ID belongs to an account the user can see                                             | This Apple ID is already linked as {account}.                                                                                                                             | `account` |
| 409    | `apple.already_linked` | … to one the user can't see                                                                     | This Apple ID is already linked to Vault for iCloud. Ask an administrator about it.                                                                                       |           |
| 409    | `apple.account_locked` | Apple's `-20209`                                                                                | Apple has locked this Apple ID for security. Unlock it at iforgot.apple.com, then try again.                                                                              |           |
| 409    | `apple.security_key`   | The second factor is a security key                                                             | This Apple ID signs in with a security key, which Vault for iCloud can't use yet, so it can't be linked.                                                                  |           |
| 409    | `apple.sms_only`       | No trusted device: codes only by text message                                                   | This Apple ID gets its codes only by text message, which Vault for iCloud can't use yet. Sign in to it on an iPhone, iPad or Mac first, so that device can show the code. |           |
| 429    | `apple.throttled`      | Apple's `THROTTLED` / `retryAfter`, or five wrong passwords                                     | Apple is limiting sign-ins for this Apple ID. Wait {minutes} minutes before trying again; trying sooner can lock it.                                                      | `minutes` |
| 502    | `apple.unavailable`    | Apple answered something else, or not at all                                                    | Apple's sign-in service didn't answer. Try again in a few minutes.                                                                                                        |           |
| 403    | `link.not_allowed`     | A user while linking is off (linking only)                                                      | Only administrators can link iCloud accounts on this site. Ask an administrator to add yours.                                                                             |           |
| 403    | `auth.forbidden`       | A viewer signing in again                                                                       | (core)                                                                                                                                                                    |           |
| 404    | `not_found`            | Signing in again an account the user can't see                                                  | (core)                                                                                                                                                                    |           |

## The code

`POST /apple/sessions/{id}/verify` `{ code }` → `200 AppleSession`
(`verified`). Repeating it on a verified session answers the session again.
Signing in again: the account is renewed now (below) and the session ends.

| Status | Code                   | When                                                            | Message                                                                                                                                                                                                |
| ------ | ---------------------- | --------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| 422    | `validation.failed`    | `fields.code`: `apple.code_wrong` (wrong or expired)            | That code is not right. Check the digits shown on the device and enter them again.                                                                                                                     |
| 409    | `apple.too_many_codes` | The fifth wrong code; the session ends                          | Too many wrong codes, so Apple stopped this sign-in. Wait a few minutes, then sign in again for a new code.                                                                                            |
| 409    | `apple.adp`            | `iCDPEnabled`; the session ends                                 | This Apple ID has Advanced Data Protection on, so its photos can't be read through iCloud on the web. Vault for iCloud can't back it up while that is on.                                              |
| 409    | `apple.web_access_off` | `isWebAccessAllowed` is false; the session ends                 | Access to iCloud data on the web is off for this Apple ID. Turn it on in the iCloud settings of an iPhone, iPad or Mac, then link again.                                                               |
| 409    | `apple.wrong_region`   | `domainToUse` names the other realm (linking); the session ends | This Apple ID uses iCloud in China mainland. Choose China mainland as the region and sign in again. / This Apple ID uses iCloud outside China mainland. Choose Global as the region and sign in again. |
| 410    | `link.session_expired` | No such session, another user's, or dropped                     | Apple's sign-in for this account timed out. Sign in again to continue.                                                                                                                                 |
| 502    | `apple.unavailable`    |                                                                 | Apple's sign-in service didn't answer. Try again in a few minutes.                                                                                                                                     |

`POST /apple/sessions/{id}/code` → `200 AppleSession` with a new `codeSentAt`
and `resendAt`. Errors: `429 apple.code_too_soon` (`args.seconds`) "Wait
{seconds} seconds before asking for another code.", `410 link.session_expired`.

`GET /apple/sessions/{id}` → `200 AppleSession`, or `410 link.session_expired`.

`DELETE /apple/sessions/{id}` → `204`, also when it is already gone.

### What signing in again changes

When Apple accepts the code (or the trust token) for `POST
/accounts/{id}/sign-in`:

- the account's trust runs from now (`signIn.trustExpiresAt`; Apple sets its
  trust cookie for 30 days);
- with a typed password, `signIn.passwordStored` follows `keepPassword`;
- an account in `needs_reauth` goes back to `ok` (or `new` before its first
  sync), its `statusDetail` is cleared and the schedule resumes (`nextRunAt`).
  Other states stay as they are: signing in early only renews the trust;
- the account's `account.needs_reauth` notifications stop needing action;
- the stream sends `account.updated` (and `notification` to the users whose
  notifications changed).

The catalog has no audit action for this yet; the mock writes none.

## Creating the account

`POST /accounts` → `201 AccountDetail` ([accounts.md](accounts.md))

```ts
NewAccountRequest = {
  session: string,           // a verified `link` session of this user
  name: string,              // the account's display name
  ownerId: string,           // users: themselves
  viewerIds: string[],
  backupFolder: string,      // absolute, strictly inside a root; made when missing
  template: string,          // the engine's layout template
  policy: { mode: 'vault' | 'mirror', mirrorAfterDays: number },
  schedule: Schedule,
  versions: Versions,
  filters: Filters,
  firstRun: 'sync' | 'dry_run'
}
```

- The account is created with its owner and viewers (each grant as the
  catalog writes it), the password sealed or forgotten, and the trust from the
  session, and it starts at once. `firstRun: 'sync'` runs a full sync
  (`kind: 'full'`, `cause: 'manual'`, status `syncing`). `'dry_run'` runs a dry
  run that lists what would be downloaded and downloads nothing
  (`kind: 'dry_run'`); the account is then `new` until its first real sync, at
  the next scheduled time or when someone starts one.
- The audit log gets `account.create`, "{actor} added an iCloud account."
  (args `actor`), and a grant per viewer (`account.viewer_grant`, or
  `account.viewer_self_grant` when an administrator adds themself).
- A first sync notifies the owner and the administrators (except whoever
  linked it) with `sync.started` ("{account} started its first sync").
- The stream sends `account.updated` for the new account.

| Status | Code                        | When                                                                                 | Message                                                                               |
| ------ | --------------------------- | ------------------------------------------------------------------------------------ | ------------------------------------------------------------------------------------- |
| 422    | `validation.failed`         | `fields.name`: `account.name_required`                                               | Enter a name for this iCloud account.                                                 |
| 422    | `validation.failed`         | `fields.ownerId`: `owner.required` (no such user)                                    | Choose who owns this iCloud account.                                                  |
| 422    | `validation.failed`         | `fields.backupFolder`: `folder.outside_roots`                                        | Choose a folder inside one of the allowed folders.                                    |
| 422    | `validation.failed`         | `fields.backupFolder`: `folder.name_invalid` (a part that is only dots, a backslash) | Use a folder name without slashes, and not only dots.                                 |
| 422    | `validation.failed`         | `fields.backupFolder`: `folder.in_use` (equals, contains or lies inside another's)   | This folder overlaps another iCloud account's backup folder. Choose another.          |
| 422    | `validation.failed`         | `fields.template`: `template.invalid`                                                | This file layout template can't be used. Check it against the fields listed under it. |
| 409    | `link.session_not_verified` | The code was not entered yet                                                         | Enter the code from the trusted device first.                                         |
| 409    | `apple.already_linked`      | Linked meanwhile                                                                     | This Apple ID is already linked to Vault for iCloud. Ask an administrator about it.   |
| 410    | `link.session_expired`      |                                                                                      | Apple's sign-in for this account timed out. Sign in again to continue.                |
| 403    | `link.not_allowed`          | A user while linking is off                                                          | (above)                                                                               |
| 403    | `auth.forbidden`            | A user naming another owner                                                          | (core)                                                                                |

The website checks the template the way the engine does
(`src/features/link/template.ts`): the fields `{yyyy} {yy} {mm} {dd} {hh} {mi}
{ss} {filename} {name} {ext} {album} {account} {media} {id}`, a relative path,
no empty or dots-only parts, at most 12 levels, and a last part with
`{filename}` or `{name}`.

## Messages

Every message above is in `linkMessages` (`src/api/model/link.ts`), so the
translation check covers them.
