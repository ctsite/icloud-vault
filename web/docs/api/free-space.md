# Freeing iCloud storage (`/api/v1/accounts/{id}/free-space`, `/api/v1/free-space`)

The only feature that writes to iCloud. It moves photos that are safely
backed up into iCloud's Recently Deleted, exactly as deleting them in the
Photos app does: they disappear from every device signed in to that Apple ID,
can be recovered there for 30 days, and iCloud then clears them by itself.
They stay in the vault, where their storage becomes "only in the vault".
Vault for iCloud never empties Recently Deleted and never deletes anything for
good in iCloud.

Conventions, errors, messages and the event stream are in
[../api.md](../api.md); the account model is in [accounts.md](accounts.md).
Types: `src/api/model/free-space.ts`; mock: `src/mocks/areas/free-space.ts`.

The server implements all of it (`crates/icv-server`: `src/routes/free_space.rs`,
`src/free_space.rs`; the batches in `icv-engine`'s `free_space.rs`; the catalog's
`free_space.rs`). Where it differs from what the website was built against,
or adds to it, the text says **server**; "Server notes" at the end lists it
all. API tokens cannot use any of it: it is for the web session only.

## Who may do what

- **Only the account's owner.** Not administrators, not the super
  administrator: nobody frees iCloud storage for someone else. (The catalog's
  `require_owner_or_super`, used for the vault's trash, is not this rule.)
- **Never in mirror mode** (photos taken out of iCloud would then be deleted
  from the vault too), **never for a disabled account** and **never for one
  that needs sign-in**.
- Every endpoint about an account checks, in this order:
  1. signed in, else `401 auth.unauthenticated`;
  2. the user may see the account (owner, viewer, administrators), else
     `404 not_found`, so ids do not leak;
  3. the user is the owner, else `403 free_space.not_owner` (args `owner`);
  4. the account allows it, else `409` with `free_space.mirror_mode`,
     `free_space.account_disabled` or `free_space.needs_reauth`.

  These are the codes and messages of `freeSpace.reason` in
  `GET /accounts/{id}` ([accounts.md](accounts.md)), which the website reads
  first, to explain instead of offering the flow.

- **Not while signed in as someone else** (**addition**): every endpoint
  here, reads included, answers `403 auth.impersonating` while the super
  administrator is signed in as another user, even as the owner
  ([../api.md](../api.md), Session). The website hides freeing space then.
- **Runs** are seen and controlled by their owner only; anyone else gets
  `404 not_found`. Cancelling and stopping check only that: a run must always
  be stoppable, even if the account changed meanwhile.
- **The password, every time.** Starting a run needs the user's website
  password in the request, even right after signing in or `POST
/session/elevate`, and never a two-step verification code, even for users
  who have it: the third confirmation is the password alone, or
  (**addition**) one of the user's passkeys given as `passkey` instead,
  answering a fresh challenge ([passkeys.md](passkeys.md)).
- **One run per account** at a time. While a run counts down or moves photos,
  the account cannot switch to mirror mode: `PATCH /accounts/{id}` with
  `policy.mode: 'mirror'` answers `409 account.freeing_space` (see
  [accounts.md](accounts.md)).

## What can be chosen

A photo or video can be chosen when all of these hold (one query over the
catalog):

- it belongs to the account and is in iCloud (`assets.icloud_state = 0`), not
  in the vault's trash (`area <> 2`) and not hidden (`hidden = 0`: hidden
  photos are left out, since their thumbnails show only after the password is
  entered again);
- **server**: it is not in a shared library, and not a Live Photo, a RAW +
  JPEG pair or part of a burst (counted as `blocked.unsupported`, below):
  what moving those to Recently Deleted does in iCloud has not been seen yet;
- **server**: its original is kept (counted as `blocked.notKept` when the
  account does not back originals up) and was written and matched iCloud's
  checksum (`checksum_ok = 1`);
- every wanted backup file of the asset and of its master is written and
  verified (`asset_files.state = 'verified'`);
- each of those files was checked recently: `verified_at` within the re-check
  window (`limits.recheckDays`, 60 days).

**Server**: every sync checks again, in full (size and SHA-256), up to 500
backup files (about 8 GiB) whose last check is more than 30 days old, the
oldest first; so a vault keeps its files confirmed within the window by
itself. Right before each batch the server also checks each item again: the
same conditions, its files still on disk with their recorded size, and in
iCloud (`records/lookup`) still in the library with the change tag and the
master the vault last saw. An item that fails is not sent (`changed`, or
`gone`, in the run).

Items that match the conditions but fail one of these are counted, not
offered, in three groups:

| Group           | In the catalog                                                                                                                                           | The website says                                                              |
| --------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------- | ----------------------------------------------------------------------------- |
| `notDownloaded` | a wanted file is `pending`, `downloading`, `failed`, or written but not verified (`downloaded`); or the original has no match with iCloud's checksum yet | the next sync downloads them; once downloaded and verified they can be chosen |
| `verifyFailed`  | a file whose last check failed (`checksum_ok = 0`, or a check's `last_error`, "verification: …")                                                         | the vault's files differ from iCloud's and will be downloaded again           |
| `notRechecked`  | `verified_at` older than the re-check window                                                                                                             | when they were last confirmed (`oldestCheckAt`); the next sync checks         |
| `unsupported`   | **server**: a Live Photo, a RAW + JPEG pair or part of a burst                                                                                           | not offered yet: they stay in iCloud; the vault keeps them                    |
| `notKept`       | **server**: the account does not keep the original                                                                                                       | the account's versions do not include originals                               |

An item is counted in the first group that applies, in the order
`unsupported`, `notKept`, `verifyFailed`, `notDownloaded`, `notRechecked`.

Sizes are the asset's files in iCloud (`asset_files.remote_size` of every
file of the asset and its master that the backup folder could hold, wanted or
not), so the space that will be freed is "about" that much.

## The conditions

```ts
FreeSpaceCriteria = {
  taken: 'year' | 'two_years' | 'range', // taken more than a year / two years ago, or between two dates
  from: 'YYYY-MM-DD' | null, // 'range' only, inclusive; null: no lower bound
  to: 'YYYY-MM-DD' | null, // 'range' only, inclusive; null: up to today
  kind: 'all' | 'videos' | 'photos',
  largeOnly: boolean, // only items larger than limits.largeBytes (100 MB)
  includeFavorites: boolean, // default false: favourites are left out
  includeShared: boolean, // default false: shared-library items are left out
  // (server: never offered yet; true changes nothing, see limits.sharedLibrary)
}
```

On `GET` they are query parameters of the same names (`largeOnly=true`…).
`taken=year` means taken before the same date a year ago (the server's time
zone), compared with the local capture day. Items without a date never match
`year` or `two_years`, nor `range` with either bound (**server**).

`422 validation.failed` with `fields.to.code` `free_space.range_invalid` when
`to` is before `from`; **server**: `value.invalid` on `taken`, `kind`, `from`
or `to` for a value it does not know, and on `limit` outside 1–96.

## Limits

`GET /free-space/limits` → `200 FreeSpaceLimits` (any signed-in user)

```ts
FreeSpaceLimits = {
  maxPerRun: number, // 10,000 items in one run
  batchSize: number, // 200; each batch waits for iCloud's answer before the next
  countdownSeconds: number, // 10; a run can be cancelled before anything moves
  recentlyDeletedDays: number, // 30; how long iCloud keeps Recently Deleted
  largeBytes: number, // 100 MB, for "only larger than"
  recheckDays: number, // 60; the re-check window above
  sharedLibrary: boolean, // server addition: false; shared-library items cannot be chosen yet
  unsupportedKinds: string[], // server addition: ['live_photo', 'raw', 'burst'], never offered yet
}
```

## Choosing photos

`GET /accounts/{id}/free-space/candidates?<conditions>&cursor=<c>&limit=48` →
`200 CandidatePage`. `limit` is 1–96 (default 48).

```ts
CandidatePage = {
  criteria: FreeSpaceCriteria,      // as the server understood them
  takenBefore: 'YYYY-MM-DD' | null, // the cut-off of 'year' and 'two_years'
  matching: {                       // every item that can be chosen with these conditions
    count: number,
    bytes: number,
    takenFrom: string | null,       // the oldest and newest of them
    takenTo: string | null,
  },
  leftOut: {                        // of the items matching the other conditions:
    favorites: number,              //   favourites (left out while includeFavorites is false)
    shared: number,                 //   in the shared library (left out while includeShared is false)
  },
  blocked: {                        // matching the conditions, but not safely backed up
    notDownloaded: number,
    verifyFailed: number,
    notRechecked: number,
    oldestCheckAt: string | null,   // the oldest verified_at among notRechecked
    unsupported: number,            // server addition: Live Photos, RAW pairs, bursts
    notKept: number,                // server addition: the account keeps no original of them
  },
  items: FreeSpaceCandidate[],      // oldest first
  next: string | null,              // for ?cursor=; null at the end
  health: BackupHealth,             // (addition 2026-12-15) the account's backup health (accounts.md, "Backup health")
}

FreeSpaceCandidate = {
  id: string,                       // the asset's id
  fileName: string,                 // as in iCloud (IMG_4790.HEIC)
  takenAt: string | null,
  kind: 'photo' | 'video',
  bytes: number,                    // its files in iCloud
  durationMs: number | null,        // videos
  favorite: boolean,
  shared: boolean,                  // in the shared library (libraries.kind = 'shared')
  thumbnail: string | null,         // the album's grid thumbnail (/api/v1/assets/{id}/thumb/{v}); null until there is one
}
```

The page starts with every candidate chosen; the person leaves some out. What
is chosen is sent as a **selection**: the conditions and the ids left out, or
what a finished run did not move.

```ts
FreeSpaceSelection =
  | { criteria: FreeSpaceCriteria, exclude: string[] } // ids not in the match are ignored
  | { retryOf: string }                                 // the retryable items of that run (see notMoved)
```

**Server**: the criteria of a selection may leave fields out (their defaults
apply). A selection with `retryOf` and `criteria` or `exclude` answers `422`
(`fields.selection.code` `value.invalid`). `retryOf` names a finished run of
the same user and account, else `404`; of its `busy`, `stopped` and
`signed_out` items, those that can still be chosen are taken.

## Dry run

`POST /accounts/{id}/free-space/dry-run` `{ selection }` → `200 FreeSpacePlan`.
It works the run out without moving anything: the same checks, the same
batches. It changes nothing and is not audited.

```ts
FreeSpacePlan = {
  count: number,
  bytes: number,
  batches: number,                  // of limits.batchSize
  takenFrom: string | null,
  takenTo: string | null,
  byYear: { year: number | null, count: number, bytes: number }[], // newest first; null: no date
}
```

Errors: those of starting a run, except the password and the count.

## Runs

`POST /accounts/{id}/free-space/runs` `{ selection, count, password }` →
`201 FreeSpaceRun`, in state `countdown`.

- `count` is the number the person typed at the second confirmation. The
  server works the selection out again and starts only when it is the same.
- `password` is the website password, checked like `POST /session/elevate`:
  a lock is checked first; a wrong password counts towards it and is audited
  as `auth.password_confirm_failed`; the fifth wrong one in a row locks
  sign-in for 15 minutes. Or `passkey` instead ([passkeys.md](passkeys.md));
  neither, or both, answers `422`.
- **Server** order: the account checks, `free_space.run_active`, the
  password, then the selection (`free_space.retry_nothing`, `empty`,
  `too_many`) and the count.

| Status              | Code                        | When                                                           |
| ------------------- | --------------------------- | -------------------------------------------------------------- |
| `422`               | `validation.failed`         | `fields.password.code` `auth.password_incorrect`               |
| `429`               | `auth.locked`               | Too many wrong passwords (args `minutes`, `retryAfterSeconds`) |
| `409`               | `free_space.count_mismatch` | The selection has another number of items now (args `count`)   |
| `422`               | `free_space.empty`          | Nothing to move                                                |
| `422`               | `free_space.too_many`       | More than `limits.maxPerRun` (args `max`)                      |
| `409`               | `free_space.run_active`     | The account already has a run counting down or moving          |
| `409`               | `free_space.retry_nothing`  | `retryOf` names a run with nothing left to try again           |
| `403`, `404`, `409` |                             | "Who may do what", above                                       |

A run counts down `countdownSeconds` first; nothing is sent to iCloud before
`startsAt`. Then it moves the items oldest first, in batches of `batchSize`
(CloudKit `records/modify`), each waiting for iCloud's answer. A batch iCloud
answers as busy is sent again after 10 and then 20 seconds; after three busy
answers the run ends and the rest waits for "try again". An item iCloud no
longer has is skipped (`gone`). Leaving the page changes nothing: the run
belongs to the server.

**Server**: "busy" is iCloud throttling (HTTP 429/503, `THROTTLED`), a busy
zone (`TRY_AGAIN_LATER`), a rejected session that still validates, or an
answer that could not be read. When iCloud asks for a longer wait the server
waits that long (up to a minute; longer ends the run at once, `busy`). Only
the items still waiting in the batch are sent again. While a sync of the
account runs the run waits for it to end (up to 30 minutes, then `busy`);
no sync starts while the run sends. If the Apple sign-in turns out to have
expired, the run ends and the rest is `signed_out` (the account needs a
sign-in; "try again" afterwards). Items that changed since they were chosen
(in iCloud: another change tag or master; in the vault: no longer safe, a
file missing on disk) are `changed` and not sent; a missing file is queued
for download.

```ts
FreeSpaceRun = {
  id: string,
  account: { id: string, name: string, appleId: string },
  state: 'countdown' | 'running' | 'stopping' | 'finished' | 'cancelled',
  outcome: 'done' | 'partial' | null, // finished: done when nothing retryable is left
  createdAt: string,
  startsAt: string,                   // the end of the countdown
  finishedAt: string | null,          // finished or cancelled
  startedBy: UserSummary,             // always the owner
  total: number,                      // items in the run
  bytes: number,
  takenFrom: string | null,
  takenTo: string | null,
  moved: number,
  movedBytes: number,
  batchSize: number,
  batches: FreeSpaceBatch[],          // every batch, in order
  stopRequested: boolean,
  notMoved: {                         // finished runs
    reason: 'busy' | 'stopped' | 'gone' | 'changed' | 'signed_out', // server: changed (not retryable), signed_out (retryable)
    count: number,
    bytes: number,
    retryable: boolean,               // busy and stopped: "try the remaining again"
    batch: number | null,             // busy: the batch that stayed busy; stopped: the last one sent
  }[],
  clearsAt: string | null,            // when iCloud empties them from Recently Deleted
  dismissed: boolean,
  retryOf: string | null,             // server addition: the run whose remaining items this one tries again
}

FreeSpaceBatch = {
  number: number,                     // from 1
  size: number,
  state: 'pending' | 'sending' | 'retrying' | 'done' | 'busy' | 'skipped',
  moved: number,
  gone: number,
  attempts: number,                   // answers so far, busy ones included
  retryAt: string | null,             // retrying: when it is sent again
  startedAt: string | null,
  finishedAt: string | null,
}
```

`clearsAt` is an estimate (`finishedAt` plus `recentlyDeletedDays`) until the
next sync reads iCloud's own date for them (`assets.icloud_expires_at`).

| Request                                 | Answer                           | Notes and errors                                                                                   |
| --------------------------------------- | -------------------------------- | -------------------------------------------------------------------------------------------------- |
| `GET /free-space/runs?account=<id>`     | `200 { items: FreeSpaceRun[] }`  | The user's own runs, newest first (at most 20); `account` narrows them                             |
| `GET /free-space/runs/{runId}`          | `200 FreeSpaceRun`               | `404`                                                                                              |
| `POST /free-space/runs/{runId}/cancel`  | `200 FreeSpaceRun` (`cancelled`) | `409 free_space.started` once the countdown is over (also for a run that has ended)                |
| `POST /free-space/runs/{runId}/stop`    | `200 FreeSpaceRun` (`stopping`)  | `409 free_space.counting_down` during the countdown (cancel instead), `409 free_space.not_running` |
| `POST /free-space/runs/{runId}/dismiss` | `204`                            | The owner has read the result: the page stops showing it on return                                 |

Stopping lets the batch in flight finish, then ends the run (`partial`, the
rest `stopped`). A run waiting to send a busy batch again ends at once.

When the page is opened again it shows the account's run that is counting
down or moving, else its newest run that finished in the last 24 hours and
is not `dismissed`.

**Server**: after a restart nothing is sent again by itself. A run that was
counting down is `cancelled` (audited by `system`); one that was moving is
`finished`, `partial`, with what it had not sent (and anything whose answer
it had not recorded) `stopped`, for "try again", which looks each item up
before sending.

## When a run ends

- The moved items are in iCloud's Recently Deleted (`icloud_state = 1`; the
  next sync confirms it). **Server**: right after each batch it looks the
  moved items up and takes them in as a sync would, so the catalog says so at
  once, with iCloud's own date for `icloud_expires_at`, and integrations get
  `asset.deleted_in_icloud`. They leave the candidates and count as "only in the
  vault": the account's `vault` figures (`GET /accounts/{id}`) and the owner's
  `GET /vault/summary` grow by the moved items and their bytes.
- The audit log gets one entry, with the ids of the moved items in `detail`.
- The owner gets a notification (below).
- If the next sync does not find a moved item in Recently Deleted, the owner
  should be told (not done yet).

## Events

| Event                 | `data`                             | Who gets it  | The website                                                                                           |
| --------------------- | ---------------------------------- | ------------ | ----------------------------------------------------------------------------------------------------- |
| `free_space.progress` | `{ accountId, run: FreeSpaceRun }` | the owner    | shows it in place (server: at each change of a batch, not on a timer; not replayed after a reconnect) |
| `free_space.finished` | `{ accountId, runId }`             | the owner    | reloads the run, the accounts and the vault                                                           |
| `account.updated`     | `{ accountId }`                    | as in api.md | also sent when a run starts moving and when it ends                                                   |
| `library.changed`     | `{ reason: 'freed' }`              | as in api.md | server addition: when a run moved something; the lists reload                                         |

## Notifications (server addition)

When a run finishes, its owner gets one in the notification centre (and on
their channels: `free_space.finished` with the sync reports, `free_space.partial`
with the account problems):

| Code                  | Severity  | Title                                            | Body                                                                                                                                                           |
| --------------------- | --------- | ------------------------------------------------ | -------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `free_space.finished` | `success` | iCloud storage freed for {account}               | {count} photos are in Recently Deleted in iCloud, which clears them after {days} days. The vault keeps them. (one: "{count} photo is … clears it … keeps it.") |
| `free_space.partial`  | `warning` | Freeing iCloud storage for {account} ended early | {moved} of {total} photos are in Recently Deleted in iCloud. Try the rest again on the account's page.                                                         |

While a run is active the page also reads `GET /free-space/runs/{runId}`
every few seconds, so it keeps up when the stream drops.

## Audit

| Action                         | Message                                                                       | `detail`                                                         |
| ------------------------------ | ----------------------------------------------------------------------------- | ---------------------------------------------------------------- |
| `free_space.run`               | {actor} freed iCloud storage: {count} photos from {account}.                  | `runId`, `count`, `moved`, `notMoved`, `assets` (every moved id) |
|                                | (one item) {actor} freed iCloud storage: {count} photo from {account}.        |                                                                  |
| `free_space.cancel`            | {actor} cancelled freeing iCloud storage for {account} before anything moved. | `runId`, `total`                                                 |
| `auth.password_confirm_failed` | {target} entered a wrong password to confirm an action.                       |                                                                  |

## Messages

| Code                          | Message                                                                                                                                                              |
| ----------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `free_space.not_owner`        | Only the owner, {owner}, can free iCloud space; the photos stay in the vault.                                                                                        |
| `free_space.mirror_mode`      | Not in mirror mode: photos taken out of iCloud would be deleted from the vault too.                                                                                  |
| `free_space.account_disabled` | This account is turned off. Turn it on first.                                                                                                                        |
| `free_space.needs_reauth`     | Sign in to Apple again before this account can sync.                                                                                                                 |
| `free_space.range_invalid`    | The end date is before the start date.                                                                                                                               |
| `free_space.count_mismatch`   | The choice now has {count} photos, not the number you typed. Check the choice and type the number again.                                                             |
| `free_space.empty`            | Choose at least one photo.                                                                                                                                           |
| `free_space.too_many`         | At most {max} photos can be moved in one run. Narrow the conditions.                                                                                                 |
| `free_space.run_active`       | iCloud storage is already being freed for this account.                                                                                                              |
| `free_space.retry_nothing`    | Nothing is left to try again from that run.                                                                                                                          |
| `free_space.started`          | The countdown is over and photos are moving. Stop the run instead.                                                                                                   |
| `free_space.counting_down`    | The run hasn't started yet. Cancel it instead.                                                                                                                       |
| `free_space.not_running`      | This run has already ended.                                                                                                                                          |
| `account.freeing_space`       | This account is freeing up iCloud storage. Turn on mirror mode once that has finished. (the server sends this, not `free_space.running`, for `PATCH /accounts/{id}`) |

## Server notes (2026-11-27)

What the server does beyond, or unlike, what the website was built against:

- Additions: `limits.sharedLibrary`, `limits.unsupportedKinds`;
  `blocked.unsupported`, `blocked.notKept`; `notMoved.reason` `changed` and
  `signed_out`; `FreeSpaceRun.retryOf`; `library.changed` with reason
  `freed`; the two notifications.
- `includeShared: true` is accepted and changes nothing: shared-library items
  are never offered yet (their behaviour in iCloud is unverified), and
  `leftOut.shared` counts them whatever the switch says.
- Live Photos, RAW + JPEG pairs and bursts are never offered yet
  (`blocked.unsupported`).
- `thumbnail` can be null.
- `free_space.not_available` is gone: the owner's `freeSpace.allowed` is true
  when nothing else stands in the way ([accounts.md](accounts.md)).
- `free_space.running` is never sent; turning mirror mode on during a run is
  `409 account.freeing_space`.
- Progress events come at each change, not once a second, and are not kept
  for streams that reconnect: the page reads the run when it comes back.
- The request to iCloud is the one icloudpd and pyicloud send: `update` of
  each `CPLAsset` setting only `isDeleted` to 1 with its current change tag,
  `atomic: true`. A batch that fails as a whole because of some of its items
  is sent once more without them. iCloud's answer to it has not been seen on
  a real account yet (not for one item, nor for several, nor an atomic
  failure): the fake iCloud of the tests assumes CloudKit's conventions. A
  deletion made on an Apple device looks as the server expects (the asset's
  `isDeleted` 1, `trashReason` 1, `dateExpunged` 30 days later).
