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

The server has none of this yet: **every endpoint, field, event and message
in this document is an addition.** The shapes follow what the catalog holds
(`assets`, `masters`, `asset_files`, `libraries`); what it cannot supply today
is marked **server addition**.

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

A photo or video can be chosen when all of these hold (server addition: one
query over the catalog):

- it belongs to the account and is in iCloud (`assets.icloud_state = 0`), not
  in the vault's trash (`area <> 2`) and not hidden (`hidden = 0`: hidden
  photos are left out, since their thumbnails show only after the password is
  entered again);
- every wanted backup file of the asset and of its master is written and
  verified (`asset_files.state = 'verified'`);
- each of those files was checked recently: `verified_at` within the re-check
  window (`limits.recheckDays`, a server setting).

Items that match the conditions but fail one of these are counted, not
offered, in three groups:

| Group           | In the catalog                                                                              | The website says                                                              |
| --------------- | ------------------------------------------------------------------------------------------- | ----------------------------------------------------------------------------- |
| `notDownloaded` | a wanted file is `pending`, `downloading`, or `failed` with retries left                    | the next sync downloads them; once downloaded and verified they can be chosen |
| `verifyFailed`  | a file whose last check failed (`last_error` with `verified_at` NULL, or `checksum_ok = 0`) | the vault's files differ from iCloud's and will be downloaded again           |
| `notRechecked`  | `verified_at` older than the re-check window                                                | when they were last confirmed (`oldestCheckAt`); the next sync checks         |

Sizes are the asset's files in iCloud (`asset_files.remote_size` of the
original and the versions iCloud stores), so the space that will be freed is
"about" that much.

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
}
```

On `GET` they are query parameters of the same names (`largeOnly=true`…).
`taken=year` means taken before the same date a year ago (the server's time
zone). Items without a date never match `year` or `two_years`.

`422 validation.failed` with `fields.to.code` `free_space.range_invalid` when
`to` is before `from`.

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
  },
  items: FreeSpaceCandidate[],      // oldest first
  next: string | null,              // for ?cursor=; null at the end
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
  thumbnail: string,                // server addition: the album's grid thumbnail (same origin)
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
  sign-in for 15 minutes.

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
    reason: 'busy' | 'stopped' | 'gone',
    count: number,
    bytes: number,
    retryable: boolean,               // busy and stopped: "try the remaining again"
    batch: number | null,             // busy: the batch that stayed busy; stopped: the last one sent
  }[],
  clearsAt: string | null,            // when iCloud empties them from Recently Deleted
  dismissed: boolean,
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
| `POST /free-space/runs/{runId}/cancel`  | `200 FreeSpaceRun` (`cancelled`) | `409 free_space.started` once the countdown is over                                                |
| `POST /free-space/runs/{runId}/stop`    | `200 FreeSpaceRun` (`stopping`)  | `409 free_space.counting_down` during the countdown (cancel instead), `409 free_space.not_running` |
| `POST /free-space/runs/{runId}/dismiss` | `204`                            | The owner has read the result: the page stops showing it on return                                 |

Stopping lets the batch in flight finish, then ends the run (`partial`, the
rest `stopped`). A run waiting to send a busy batch again ends at once.

When the page is opened again it shows the account's run that is counting
down or moving, else its newest run that finished in the last 24 hours and
is not `dismissed`.

## When a run ends

- The moved items are in iCloud's Recently Deleted (`icloud_state = 1`; the
  next sync confirms it). They leave the candidates and count as "only in the
  vault": the account's `vault` figures (`GET /accounts/{id}`) and the owner's
  `GET /vault/summary` grow by the moved items and their bytes.
- The audit log gets one entry, with the ids of the moved items in `detail`.
- If the next sync does not find a moved item in Recently Deleted, the owner
  should be told (server addition, later).

## Events

| Event                 | `data`                             | Who gets it  | The website                                 |
| --------------------- | ---------------------------------- | ------------ | ------------------------------------------- |
| `free_space.progress` | `{ accountId, run: FreeSpaceRun }` | the owner    | shows it in place, about once a second      |
| `free_space.finished` | `{ accountId, runId }`             | the owner    | reloads the run, the accounts and the vault |
| `account.updated`     | `{ accountId }`                    | as in api.md | also sent when a run ends                   |

While a run is active the page also reads `GET /free-space/runs/{runId}`
every few seconds, so it keeps up when the stream drops.

## Audit

| Action                         | Message                                                                       | `detail`                               |
| ------------------------------ | ----------------------------------------------------------------------------- | -------------------------------------- |
| `free_space.run`               | {actor} freed iCloud storage: {count} photos from {account}.                  | `runId`, `moved`, `notMoved`, `assets` |
|                                | (one item) {actor} freed iCloud storage: {count} photo from {account}.        |                                        |
| `free_space.cancel`            | {actor} cancelled freeing iCloud storage for {account} before anything moved. | `runId`, `total`                       |
| `auth.password_confirm_failed` | {target} entered a wrong password to confirm an action.                       |                                        |

## Messages

| Code                          | Message                                                                                                  |
| ----------------------------- | -------------------------------------------------------------------------------------------------------- |
| `free_space.not_owner`        | Only the owner, {owner}, can free iCloud space; the photos stay in the vault.                            |
| `free_space.mirror_mode`      | Not in mirror mode: photos taken out of iCloud would be deleted from the vault too.                      |
| `free_space.account_disabled` | This account is turned off. Turn it on first.                                                            |
| `free_space.needs_reauth`     | Sign in to Apple again before this account can sync.                                                     |
| `free_space.range_invalid`    | The end date is before the start date.                                                                   |
| `free_space.count_mismatch`   | The choice now has {count} photos, not the number you typed. Check the choice and type the number again. |
| `free_space.empty`            | Choose at least one photo.                                                                               |
| `free_space.too_many`         | At most {max} photos can be moved in one run. Narrow the conditions.                                     |
| `free_space.run_active`       | iCloud storage is already being freed for this account.                                                  |
| `free_space.retry_nothing`    | Nothing is left to try again from that run.                                                              |
| `free_space.started`          | The countdown is over and photos are moving. Stop the run instead.                                       |
| `free_space.counting_down`    | The run hasn't started yet. Cancel it instead.                                                           |
| `free_space.not_running`      | This run has already ended.                                                                              |
| `free_space.running`          | iCloud storage is being freed for this account. Change the sync mode after it ends.                      |
