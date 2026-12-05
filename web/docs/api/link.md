# Linking an iCloud account and signing in to Apple again

Linking a new Apple ID (the link flow, the website's page `/link`) and
renewing Apple's sign-in for an account that has one (the website's page
`/accounts/{id}/verify`, which calls `POST /accounts/{id}/sign-in`). The
conventions, errors and the event stream are in [../api.md](../api.md); the
account model is in [accounts.md](accounts.md). Types:
`src/api/model/link.ts`; mock: `src/mocks/areas/link.ts`.

The server implements every endpoint here (`crates/icv-server`,
`src/routes/link.rs` and `src/link.rs`); this document follows it. What the
website would still like is marked **server addition**: the library's size
after the code (`library` is always null today; the folder step then says
nothing about it).

## How the Apple sign-in works

Both flows run an **Apple sign-in session** on the server, in the order
`AuthClient` needs:

1. **Start** (`POST /apple/sessions` for a new Apple ID, `POST
/accounts/{id}/sign-in` for an existing account). The server runs SRP with
   the Apple ID and password (`sign_in`). Apple answers with one of:
   - a refusal: wrong password, account locked, throttled, or a refusal with
     a code the server does not know (the answer comes back as an error;
     nothing is kept);
   - a second factor: the server refuses security keys, asks the trusted
     devices for a code (`request_device_code`) and refuses accounts without
     a trusted device (codes only by text message). The session is
     `code_sent`;
   - acceptance without a code, when a saved trust token is still valid. The
     session is `verified` at once and already over (signing in again only;
     the website then skips the code). The trust runs on as it was.

   Signing in again without a typed password, for an account that needs it
   (`needs_reauth`), first tries the stored web session: when iCloud still
   takes it, nothing is sent to Apple and the answer is `verified` with an
   **empty `id`**. The website must not ask about that session or drop it.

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
   so. Not sooner than 30 seconds after the last one, and five at most
   (`resendsLeft`).
4. **The end.** Linking: `POST /accounts` creates the account from the
   verified session. Signing in again: the account is renewed when the code is
   accepted. Either way the session is gone afterwards; `DELETE
/apple/sessions/{id}` drops it earlier (the website does when the person
   cancels or leaves, and waits for that before it starts another sign-in,
   since only one per Apple ID may run).

The password is sent once, in step 1. The server keeps it in memory for the
escrow proof while the session lives, and then either seals it with the
account (`account_secrets`, kind `password`, when `keepPassword` is true) or
forgets it. It is never sent back. Signing in again without a password uses
the sealed one.

A session belongs to the website session that started it; for anyone else it
answers `410 link.session_expired`.

Apple limits SRP attempts (about ten in a time window; more failures lock the
Apple ID). So the server records every sign-in it sends (also across
restarts) and refuses a new one itself, without asking Apple
(`apple_limits`):

| When                                                        | Answer                                          |
| ----------------------------------------------------------- | ----------------------------------------------- |
| Apple said the Apple ID is locked, within the last 24 hours | `409 apple.account_locked` until 24 h passed    |
| Apple asked to slow down, within the last 15 minutes        | `429 apple.throttled`                           |
| Apple refused two sign-ins within 24 hours (below)          | `429 link.paused` (`reason: refused_sign_ins`)  |
| Five sign-ins for the Apple ID within an hour               | `429 link.paused` (`reason: apple_id_sign_ins`) |
| Twenty sign-ins of the host within an hour                  | `429 link.paused` (`reason: host_sign_ins`)     |

The first two repeat what Apple said, in Apple's name. `link.paused` is the
server's own pause and says so (**changed** 2026-12-05: these were
`apple.throttled`, which made it look as if Apple had locked the Apple ID):
its message names Vault for iCloud, why it paused and when to try again.

Each carries `args.minutes` and `args.retryAfterSeconds` until it may go
(also `Retry-After`). `link.paused` also carries `args.reason` (above),
`args.count` (the refused sign-ins or sign-ins counted) and `args.retryAt`
(RFC 3339, when another sign-in may go). Its message is worded for the time:
for refused sign-ins "{minutes} minute" for one and "{hours} hours" over an
hour (`hours` is then set too); for the other two "{minutes} minute" for one.
So a person gets two tries at a password, then waits a day.

A refused sign-in is a 401 from Apple's `signin/complete` with any code but
`-20209` (a locked Apple ID): without a reason or with Apple's `-20101` it is
a wrong password (`apple.wrong_password`); with another code it is `409
apple.refused`, which counts all the same, since Apple's code for a wrong
password may be another. The server signs in by itself with a stored password
only when no sign-in of the Apple ID was refused within 24 hours. It logs
Apple's codes (not its messages) with each refusal.

At most one sign-in per Apple ID runs at a time (`409 link.in_progress`), two
per person and 32 in all (`429 link.too_many`).

These endpoints never ask for the website password: they are not step-up
actions (`POST /session/elevate` does not apply).

### Session states and lifetime

| State       | Means                                               | Dropped                                      |
| ----------- | --------------------------------------------------- | -------------------------------------------- |
| `code_sent` | The trusted devices show a code                     | 10 minutes after the last code was asked for |
| `verified`  | Apple accepted the sign-in; waiting for the account | 30 minutes after verification (linking only) |

`expiresAt` says when. A dropped session answers `410 link.session_expired`
everywhere; the website then goes back to signing in and keeps the person's
other choices. Five wrong codes end the session (`409 apple.too_many_codes`);
`attemptsLeft` counts down, and the website reads the session again after a
wrong code to show how many are left. A code is accepted for five minutes
after it was asked for; an older one is refused as wrong without asking
Apple (and without counting).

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
  // always null for now (server addition: CloudKit's counts after verification)
  firstName: string | null, // after verification, when accountLogin's dsInfo has it
  attemptsLeft: number, // wrong codes left before the session ends (5, counting down)
  resendsLeft: number, // new codes that may still be asked for (5, counting down)
}
```

`state` is `code_sent` or `verified` in every answer the website gets (the
server's `signing_in` and `failed` exist only while a step runs). Every step
runs to its end on the server even when the browser goes away; the session's
state then tells how it ended.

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
  people: UserSummary[],           // administrators: every enabled user; otherwise []
  roots: LinkRoot[],               // [] when not allowed
  defaults: {
    template: string,              // "{yyyy}/{mm}/{dd}/{filename}"
    policy: { mode: 'vault' | 'mirror', mirrorAfterDays: number },   // vault, 7
    schedule: Schedule,            // once a day, starting between 02:00 and 06:00
    versions: Versions             // everything
  }
}

LinkRoot = { path, totalBytes, freeBytes, folders: LinkFolder[] }  // the engine's allowed roots
LinkFolder = { path, name, inUse: boolean }  // direct subfolders; inUse: equals, contains or lies inside an account's folders
```

A root's disk sizes are 0 when the disk cannot be read. Only real folders are
listed (no links, nothing starting with a dot), at most 2,000 per root.

## Starting a sign-in

`POST /apple/sessions` `{ appleId, password, realm?, keepPassword? }` →
`201 AppleSession` (`purpose: 'link'`). `realm` defaults to `global`,
`keepPassword` to true. The server checks, in this order, answering the first
problem only: linking allowed, the Apple ID, the password (at most 1,024
bytes), the realm, the Apple ID not linked yet (in that realm), no other
sign-in of it under way, the limits above; then Apple.

`POST /accounts/{id}/sign-in` `{ password?, keepPassword? }` (the body may be
left out) → `201 AppleSession` (`purpose: 'sign_in_again'`). Without
`password` the sealed one is used. With one, `keepPassword` (default true)
decides whether it replaces the sealed one or the account stops keeping a
password.

| Status | Code                   | When                                                                                              | Message                                                                                                                                                                                                                                                   | `args`                        |
| ------ | ---------------------- | ------------------------------------------------------------------------------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ----------------------------- |
| 422    | `validation.failed`    | `fields.appleId`: `apple_id.required`, `apple_id.invalid`                                         | Enter the Apple ID. / Enter the Apple ID as an email address or a phone number.                                                                                                                                                                           |                               |
| 422    | `validation.failed`    | `fields.password`: `apple.password_required` (also signing in again when no password is stored)   | Enter the Apple ID's password.                                                                                                                                                                                                                            |                               |
| 422    | `validation.failed`    | `fields.password`: `apple.wrong_password` (SRP answered 401 without a reason, or with `-20101`)   | Apple didn't accept this Apple ID and password. Check them by signing in at icloud.com, then try again.                                                                                                                                                   |                               |
| 422    | `validation.failed`    | `fields.password`: `apple.stored_password_wrong` (signing in again with the sealed one)           | Apple didn't accept the stored password; it may have been changed. Enter the current password.                                                                                                                                                            |                               |
| 409    | `apple.already_linked` | The Apple ID belongs to an account the user can see                                               | This Apple ID is already linked as {account}.                                                                                                                                                                                                             | `account`                     |
| 409    | `apple.already_linked` | … to one the user can't see                                                                       | This Apple ID is already linked to Vault for iCloud. Ask an administrator about it.                                                                                                                                                                       |                               |
| 422    | `validation.failed`    | `fields.password` or `fields.realm`: `value.invalid` (a password over 1,024 bytes, another realm) | This value is not valid.                                                                                                                                                                                                                                  |                               |
| 409    | `link.in_progress`     | Another sign-in to this Apple ID is under way here (anyone's)                                     | Someone is already signing in to this Apple ID here. Finish or cancel that first.                                                                                                                                                                         |                               |
| 429    | `link.too_many`        | This user has two sign-ins under way, or the host 32                                              | Too many sign-ins to Apple are under way. Try again in {minutes} minutes.                                                                                                                                                                                 | `minutes` (1)                 |
| 409    | `apple.account_locked` | Apple's `-20209` (also with a 401), or Apple said so within the last 24 hours                     | Apple has locked this Apple ID for security. Unlock it at iforgot.apple.com, then try again.                                                                                                                                                              |                               |
| 409    | `apple.security_key`   | The second factor is a security key                                                               | This Apple ID signs in with a security key, which Vault for iCloud can't use yet, so it can't be linked.                                                                                                                                                  |                               |
| 409    | `apple.sms_only`       | No trusted device: codes only by text message                                                     | This Apple ID gets its codes only by text message, which Vault for iCloud can't use yet. Sign in to it on an iPhone, iPad or Mac first, so that device can show the code.                                                                                 |                               |
| 429    | `apple.throttled`      | Apple's `THROTTLED` / `retryAfter`, or Apple asked so within the last 15 minutes                  | Apple is limiting sign-ins for this Apple ID. Wait {minutes} minutes before trying again; trying sooner can lock it.                                                                                                                                      | `minutes`                     |
| 429    | `link.paused`          | `args.reason` `refused_sign_ins`: Apple refused two sign-ins within 24 hours                      | Vault for iCloud paused signing in to this Apple ID after Apple refused {count} sign-ins to it in the last 24 hours. Check the password by signing in at icloud.com, then try again in {minutes} minutes. The wait keeps Apple from locking the Apple ID. | `count`, `minutes`, `retryAt` |
| 429    | `link.paused`          | `args.reason` `apple_id_sign_ins`: five sign-ins for the Apple ID within an hour                  | Vault for iCloud paused signing in to this Apple ID after {count} sign-ins to it in the last hour. Try again in {minutes} minutes. The wait keeps Apple from locking the Apple ID.                                                                        | `count`, `minutes`, `retryAt` |
| 429    | `link.paused`          | `args.reason` `host_sign_ins`: twenty sign-ins of the host within an hour                         | Vault for iCloud paused signing in to Apple after {count} sign-ins in the last hour, for all Apple IDs together. Try again in {minutes} minutes. The wait keeps Apple from limiting sign-ins from here.                                                   | `count`, `minutes`, `retryAt` |
| 409    | `apple.refused`        | SRP answered 401 with a code the server does not know; counted as a wrong password is             | Apple refused this sign-in with code {appleCode}, which Vault for iCloud doesn't know. Sign in at icloud.com to see why, then try again.                                                                                                                  | `appleCode`                   |
| 502    | `apple.unavailable`    | Apple answered something else, or not at all                                                      | Apple's sign-in service didn't answer. Try again in a few minutes.                                                                                                                                                                                        |                               |
| 403    | `link.not_allowed`     | A user while linking is off (linking only)                                                        | Only administrators can link iCloud accounts on this site. Ask an administrator to add yours.                                                                                                                                                             |                               |
| 403    | `auth.forbidden`       | A viewer signing in again                                                                         | (core)                                                                                                                                                                                                                                                    |                               |
| 404    | `not_found`            | Signing in again an account the user can't see                                                    | (core)                                                                                                                                                                                                                                                    |                               |

## The code

`POST /apple/sessions/{id}/verify` `{ code }` → `200 AppleSession`
(`verified`). Spaces and dashes are left out; anything but 4 to 8 digits is
a wrong code that is not sent to Apple. Repeating it on a verified session
answers the session again. Signing in again: the account is renewed now
(below) and the session ends.

| Status | Code                   | When                                                            | Message                                                                                                                                                                                                |
| ------ | ---------------------- | --------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| 422    | `validation.failed`    | `fields.code`: `apple.code_wrong` (wrong or expired)            | That code is not right. Check the digits shown on the device and enter them again.                                                                                                                     |
| 409    | `apple.too_many_codes` | The fifth wrong code; the session ends                          | Too many wrong codes, so Apple stopped this sign-in. Wait a few minutes, then sign in again for a new code.                                                                                            |
| 409    | `apple.adp`            | `iCDPEnabled`; the session ends                                 | This Apple ID has Advanced Data Protection on, so its photos can't be read through iCloud on the web. Vault for iCloud can't back it up while that is on.                                              |
| 409    | `apple.web_access_off` | `isWebAccessAllowed` is false; the session ends                 | Access to iCloud data on the web is off for this Apple ID. Turn it on in the iCloud settings of an iPhone, iPad or Mac, then link again.                                                               |
| 409    | `apple.wrong_region`   | `domainToUse` names the other realm; the session ends           | This Apple ID uses iCloud in China mainland. Choose China mainland as the region and sign in again. / This Apple ID uses iCloud outside China mainland. Choose Global as the region and sign in again. |
| 409    | `apple.repair_needed`  | iCloud asks for something first (new terms); the session ends   | This Apple ID needs attention at icloud.com first, for example new terms to accept. Sign in there, then try again.                                                                                     |
| 409    | `link.wrong_step`      | The session is not waiting for a code (a code is being checked) | This step does not fit where the sign-in is now. Reload and continue.                                                                                                                                  |
| 410    | `link.session_expired` | No such session, another user's or browser's, or dropped        | Apple's sign-in for this account timed out. Sign in again to continue.                                                                                                                                 |
| 429    | `apple.throttled`      | Apple asked to slow down; the session stays                     | (above)                                                                                                                                                                                                |
| 502    | `apple.unavailable`    | Apple answered something else; the session ends                 | Apple's sign-in service didn't answer. Try again in a few minutes.                                                                                                                                     |

Any other refusal after the code ends the session too (`apple.account_locked`
from the escrow proof, or `link.paused` before it). The website reads the session again after an answer
it did not expect, and starts over when it is gone.

`POST /apple/sessions/{id}/code` → `200 AppleSession` with a new `codeSentAt`
and `resendAt`, and one fewer `resendsLeft`. Errors: `429 apple.code_too_soon`
(`args.seconds`) "Wait {seconds} seconds before asking for another code.";
`429 link.resend_limit` "No more codes can be sent for this sign-in. Cancel
it and start again later." after five; `409 link.wrong_step` for a session
that is not waiting for a code (a verified one); `410 link.session_expired`.
When Apple refuses to send it (codes only by text message, too many sent)
the session ends with that error.

`GET /apple/sessions/{id}` → `200 AppleSession`, or `410 link.session_expired`.

`DELETE /apple/sessions/{id}` → `204`, also when it is already gone.

### What signing in again changes

When Apple accepts the code (or the trust token, or the stored web session
still works) for `POST /accounts/{id}/sign-in`:

- after a code, the account's `lastVerifiedAt` becomes now; with the trust
  token or the stored web session it stays as it was;
- with a typed password, `signIn.passwordStored` follows `keepPassword`;
- an account in `needs_reauth` or `error` goes back to `ok` (or `new` before
  its first sync) and its `statusDetail` is cleared. Other states stay as
  they are;
- **a sync starts at once** (cause `manual`, `startedBy` null), unless one is
  running or the account is turned off. So the website's last screen leads
  to the account, where the sync shows; it offers no "Sync now";
- the account's `account.needs_reauth` notifications stop needing action;
- the audit log gets `account.sign_in`, "{actor} signed in to Apple for an
  iCloud account." (args `actor`);
- the stream sends `account.updated` (and `notification` to the users whose
  notifications changed).

## The account folder

**Changed** 2026-12-04: an account no longer gets a backup folder of its own
choosing for its photos and another beside it for its files. Each account has
one **account folder**, by default `<root>/<owner's user name>/<Apple ID>`
(the first allowed root; the Apple ID in full, lower-cased, with `-china`
after it for the China realm, always: **changed** 2026-12-05), with three
fixed subfolders: `photos/` (the photos, by the layout template), `files/`
(iCloud Drive, once turned on) and
`shared-albums/` (shared albums, one folder each). The flow's folder step
comes after the owner, since the default depends on them.

`GET /link/folder?session=&ownerId=&folder=` → `200 LinkFolderCheck`
(addition): the default for the owner and the Apple ID signed in, and the
check of `folder` (the default when left out), as the website shows it
while the person types.

```ts
LinkFolderCheck = {
  default: string | null, // <first root>/<owner's user name>/<Apple ID>; null without roots
  path: string | null, // the folder checked
  custom: boolean, // not the default: it stays where it is when the owner changes
  new: boolean, // not there yet (made when the account is linked)
  photos: string | null, // <path>/photos
  files: string | null, // <path>/files
  sharedAlbums: string | null, // <path>/shared-albums
  freeBytes: number, // on its disk (or its nearest existing parent's); 0 if unreadable
  error: FieldError | null, // why it cannot be used: a `fields.accountFolder` code below
}
```

`session` must be a verified `link` session of the caller (`410
link.session_expired`, `409 link.session_not_verified`, as for
`POST /accounts`); `ownerId` is the caller for users (`403 auth.forbidden`
for another), any enabled user for administrators (`422` `fields.ownerId`
`owner.required`). A folder that exists may be used only empty.

## Creating the account

`POST /accounts` → `201 AccountDetail` ([accounts.md](accounts.md))

```ts
NewAccountRequest = {
  session: string,           // a verified `link` session of this user
  name: string,              // the account's display name
  ownerId: string,           // users: themselves
  viewerIds?: string[],      // default []
  accountFolder?: string,    // absolute, strictly inside a root, new or empty; default <first root>/<owner's user name>/<Apple ID>
  backupFolder?: never,      // replaced by accountFolder: refused (`folder.field_replaced`)
  template?: string,         // the engine's layout template; default "{yyyy}/{mm}/{dd}/{filename}"
  policy?: { mode: 'vault' | 'mirror', mirrorAfterDays: number },   // default vault, 7
  schedule?: Schedule,       // default once a day, starting between 02:00 and 06:00
  versions?: Versions,       // default everything
  filters?: Filters,         // default none
  firstRun?: 'sync' | 'dry_run' | 'none',  // default sync
  sharedAlbums?: boolean     // (addition) sync its shared albums; default true (shared-albums.md)
}
```

The website sends every field, as the person chose them.

- The server first checks the session (`410`, `409 link.session_not_verified`),
  then every field at once, then that the Apple ID is still not linked.
- The account folder and its `photos/`, `files/` and `shared-albums/` are
  made before the account (an account never lacks them). The account's
  `folder.custom` is true when it is not the default.
- The account is created with its owner and viewers (each grant as the
  catalog writes it), the password sealed or forgotten, the trust from the
  session, and the instance's trash period (`policy.trashDays`, 30).
  `firstRun: 'sync'` runs a full sync (`kind: 'full'`, `cause: 'manual'`,
  status `syncing`). `'dry_run'` runs a dry run that lists what would be
  downloaded and downloads nothing (`kind: 'dry_run'`); the account is then
  `new` until its first real sync, at the next scheduled time or when
  someone starts one. `'none'` (the server's own addition; the website does
  not offer it) starts nothing: the schedule runs the first sync.
- `sharedAlbums: false` (**addition**) links the account with the switch
  for its shared albums off ([shared-albums.md](shared-albums.md)); it can
  be turned on later in its settings.
- The audit log gets `account.create`, "{actor} added an iCloud account."
  (args `actor`), `account.vault_policy` ("{actor} changed an iCloud
  account.") for the sync mode, and a grant per viewer (`access.grant`).
  The caller cannot be among `viewerIds` of an account someone else owns
  (`422` `fields.viewerIds` `access.self_grant_forbidden`, **changed**
  2026-12-04; earlier this was allowed and audited as `access.self_grant`).
- A first sync (`sync` only) notifies with `sync.started` ("{account}
  started its first sync") the administrators who did not link it and chose
  sync reports (`preferences.notifications.syncReports`); not the owner.
- The stream sends `account.updated` for the new account.

| Status | Code                        | When                                                                                                                                                                 | Message                                                                               |
| ------ | --------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------- |
| 422    | `validation.failed`         | `fields.name`: `account.name_required`                                                                                                                               | Enter a name for this iCloud account.                                                 |
| 422    | `validation.failed`         | `fields.ownerId`: `owner.required` (no such user, or a disabled one)                                                                                                 | Choose who owns this iCloud account.                                                  |
| 422    | `validation.failed`         | `fields.viewerIds`, `fields.firstRun`, `fields['policy.mode']`: `value.invalid`                                                                                      | This value is not valid.                                                              |
| 422    | `validation.failed`         | `fields['policy.mirrorAfterDays']`: `policy.days_invalid`; `fields['schedule.*']`, `fields['filters.*']` as for `PATCH /accounts/{id}` ([accounts.md](accounts.md))  | (there)                                                                               |
| 422    | `validation.failed`         | `fields.accountFolder`: `folder.outside_roots` (also: no root at all for the default)                                                                                | Choose a folder inside one of the allowed folders.                                    |
| 422    | `validation.failed`         | `fields.accountFolder`: `folder.name_invalid` (a part that is only dots, a backslash)                                                                                | Use a folder name without slashes, and not only dots.                                 |
| 422    | `validation.failed`         | `fields.accountFolder`: `folder.not_empty` (it exists and holds something, or is a file)                                                                             | This folder already exists and is not empty. Choose a new or empty folder.            |
| 422    | `validation.failed`         | `fields.accountFolder`: `folder.in_use` (equals, contains or lies inside another account's folders; checked with the other fields, and again as the account is made) | This folder overlaps another iCloud account's backup folder. Choose another.          |
| 422    | `validation.failed`         | `fields.accountFolder`: a `backup.*` code of the folder check (a link on the way)                                                                                    | ([accounts.md](accounts.md))                                                          |
| 422    | `validation.failed`         | `fields.backupFolder`: `folder.field_replaced` (the field of earlier versions)                                                                                       | The backup folder is now the account folder. Send it as accountFolder.                |
| 422    | `validation.failed`         | `fields.template`: `template.invalid`                                                                                                                                | This file layout template can't be used. Check it against the fields listed under it. |
| 409    | `link.session_not_verified` | The code was not entered yet                                                                                                                                         | Enter the code from the trusted device first.                                         |
| 409    | `apple.already_linked`      | Linked meanwhile                                                                                                                                                     | This Apple ID is already linked to Vault for iCloud. Ask an administrator about it.   |
| 410    | `link.session_expired`      |                                                                                                                                                                      | Apple's sign-in for this account timed out. Sign in again to continue.                |
| 403    | `link.not_allowed`          | A user while linking is off                                                                                                                                          | (above)                                                                               |
| 403    | `auth.forbidden`            | A user naming another owner                                                                                                                                          | (core)                                                                                |

### Previewing the file layout

`POST /accounts/layout-preview` `{ template, accountFolder?, backupFolder? }` →
`200 { template, examples: string[] }`: where three made-up files would go (a
HEIC photo taken 2026-11-23 10:12, a JPEG of 2025-08-10 18:40 in the album
"Summer", a video of 2025-01-01 12:00), with `<accountFolder>/photos` in front
when given (addition), else `backupFolder` (a photos folder) when given; `{account}` is filled with "iCloud" and `{id}` from made-up item
names. `422` with `fields.template.code` `template.invalid` for a template
that cannot be used (also over 300 characters). Any signed-in user. The
link flow's sync settings show these examples as they are, so they match
what the server will do; it asks a quarter of a second after the person
stops typing, and keeps the examples before while the next ones load.

The website checks the template the way the engine does
(`src/features/link/template.ts`): the fields `{yyyy} {yy} {mm} {dd} {hh} {mi}
{ss} {filename} {name} {ext} {album} {account} {media} {id}`, a relative path,
no empty or dots-only parts, at most 12 levels, and a last part with
`{filename}` or `{name}`, so it can say at once what is wrong; the server's
refusal shows under the field too.

## Messages

Every message above is in `linkMessages` (`src/api/model/link.ts`), so the
translation check covers them.
