# iCloud accounts (`/api/v1/accounts`)

One iCloud account in full: its current sync, sync history and failures,
schedule, sync mode, Apple sign-in, backup folder and who can see it. The
conventions, errors and the list (`GET /accounts`) are in
[../api.md](../api.md). Types: `src/api/model/accounts.ts`; mock:
`src/mocks/areas/accounts.ts`.

The shapes follow the catalog (`accounts`, `sync_runs`, `sync_failures`) and
the engine (`AccountOptions`, `Schedule`, `Versions`, `Filters`, `Counters`,
`Phase`). Fields the engine does not supply yet are marked **server addition**.

## Who may do what

- **Open an account** (`GET /accounts/{id}` and its history): administrators
  any account; the owner and viewers their own. Others get `404 not_found`
  (not `403`, so ids do not leak).
- **Manage it** (sync now, pause, resume, cancel, retry failures, schedule,
  sync mode, versions, filters, name, held deletions, viewers): administrators
  and the owner. `canManage` in the detail says which. Viewers get `403
auth.forbidden`.
- **Turn it off and on** (`enabled`) and **remove it**: administrators only;
  the owner gets `403 auth.forbidden`. (The catalog's `update_account` would
  let the owner change `enabled` too; the website follows the rule that an
  administrator turns an account off.)
- **Free iCloud space**: the owner only, and never in mirror mode (see
  `freeSpace` below and [free-space.md](free-space.md)).
- **Sign in again** (`/accounts/{id}/verify`, [link.md](link.md)):
  administrators and the owner; the code goes to the owner's trusted devices.

## The account in full

`GET /accounts/{id}` → `200 AccountDetail`

```ts
AccountDetail = AccountSummary & {
  statusDetail: Message | null,        // why: needs_reauth, error
  createdAt: string,
  policy: VaultPolicy,
  schedule: Schedule,
  versions: Versions,
  filters: Filters,
  signIn: {
    state: 'valid' | 'expired',
    trustExpiresAt: string | null,     // when Apple's trust runs out, if known
    passwordStored: boolean,           // the Apple ID password is kept (encrypted)
    realm: 'global' | 'china'
  },
  backupFolder: { path, usedBytes, freeBytes, template },   // freeBytes: free on its disk
  vault: { freedBytes, onlyInVaultCount },                   // this account's share
  freeSpace: { allowed: boolean, reason: Message | null },
  sync: SyncProgress | null,
  held: HeldDeletions | null,
  canManage: boolean
}

Message = { code: string, message: string, args: Record<string, unknown> }

VaultPolicy = {
  mode: 'vault' | 'mirror',
  mirrorAfterDays: number,   // mirror mode: days after a photo left iCloud before it goes to the trash (0: at once)
  trashDays: number,         // days in the vault's trash before the purge (the instance's)
  mirrorSince: string | null // when mirror mode was turned on (the catalog's mirror_since); null in vault mode
}

Schedule = {
  enabled: boolean,
  everyMinutes: number | null,         // 1440: once a day
  cron: string | null,
  windows: { start: 'HH:MM', end: 'HH:MM' }[]   // runs start within these (local time)
}

Versions = { originals, edited, liveVideos, rawPairs, renditions, recentlyDeleted }  // booleans

Filters = {
  albums: string[],            // by name; empty: every album
  from: 'YYYY-MM-DD' | null,   // taken on or after
  to: 'YYYY-MM-DD' | null,     // taken on or before
  media: ('photo' | 'video' | 'live')[],   // empty: every kind
  recent: number | null        // only the most recent so many items
}
```

`freeSpace.reason` codes: `free_space.not_owner` (args `owner`),
`free_space.mirror_mode`, `free_space.account_disabled`,
`free_space.needs_reauth`.

`statusDetail` codes so far: `account.session_expired` (args `expiredAt`,
`owner`), `sync.disk_full` (args `freeBytes`, `failures`).

## The sync in progress

```ts
SyncProgress = {
  runId: string,
  stage: 'listing' | 'downloading' | 'organizing' | 'previews',
  state: 'running' | 'paused',
  cause: 'schedule' | 'manual' | 'startup' | 'retry',
  startedAt: string,
  startedBy: UserSummary | null, // a manual run
  done: number, // files downloaded in this run
  total: number | null, // server addition: files this run will download, after listing
  bytesDownloaded: number,
  bytesPerSecond: number | null, // server addition (or the website derives it)
  secondsLeft: number | null, // server addition
  currentFile: string | null, // server addition: relative to the backup folder
}
```

The four stages people see map the engine's six phases: `connecting` and
`listing` → `listing`; `downloading` → `downloading`; `deletions` →
`organizing`; `media` → `previews`; `done` ends the run. The engine's
`Counters` give `done` (`files_downloaded`) and `bytesDownloaded`; `total`,
the speed, the time left and the current file are server additions. Pausing
is a server addition too (the engine can only cancel today).

While a run goes on, the stream sends `sync.progress` about once a second and
`sync.finished` at the end (see the events in [../api.md](../api.md)).

| Request                           | Answer                             | Errors                                                                                |
| --------------------------------- | ---------------------------------- | ------------------------------------------------------------------------------------- |
| `POST /accounts/{id}/sync`        | `202 SyncProgress` (a manual run)  | `409 sync.already_running`, `409 account.needs_reauth`, `409 account.disabled`, `403` |
| `POST /accounts/{id}/sync/pause`  | `200 SyncProgress`                 | `409 sync.not_running`, `403`                                                         |
| `POST /accounts/{id}/sync/resume` | `200 SyncProgress`                 | `409 sync.not_running`, `403`                                                         |
| `POST /accounts/{id}/sync/cancel` | `204`; the run ends as `cancelled` | `409 sync.not_running`, `403`                                                         |

Each sends `account.updated`. An account in `error` is retried with `POST
/accounts/{id}/sync` (the website's "Retry"); the run clears the error when it
succeeds.

## History and failures

`GET /accounts/{id}/runs?before=<runId>&limit=20` → `200 { items: SyncRun[], next: string | null }`, newest first.

```ts
SyncRun = {
  id,
  kind: 'full' | 'incremental' | 'dry_run',
  cause: 'schedule' | 'manual' | 'startup' | 'retry',
  status: 'running' | 'succeeded' | 'failed' | 'cancelled' | 'interrupted',
  startedAt,
  finishedAt: string | null,
  startedBy: UserSummary | null,
  counts: { added, updated, leftIcloud, failed }, // leftIcloud: now only in the vault
  error: Message | null,
}
```

A run that `succeeded` with `counts.failed > 0` is shown as partly failed.

`GET /accounts/{id}/failures` → `200 { items: SyncFailure[] }`, the items still
failing:

```ts
SyncFailure = {
  id,
  runId: string | null,
  fileName: string,
  stage: 'download' | 'verify' | 'write' | string,
  reason: Message,
  retryable: boolean,
  createdAt,
}
```

Failure reasons so far: `sync.download_timeout` (args `attempts`),
`sync.size_mismatch`.

`POST /accounts/{id}/failures/retry` `{ ids: string[] | null }` → `200 {
queued: number }` (**addition**; the catalog's `retry_failed_downloads`):
queues the given failures again (`null`: every retryable one). They leave
the failures list; when no run is going on, a run with cause `retry` starts
at once and downloads them (it shows through `sync.progress` like any run),
otherwise the next run takes them. Failures that are not retryable, or not
found, are skipped. Errors: `409 account.needs_reauth`, `409
account.disabled`, `403` (viewers), `404`.

## Changing an account (addition)

`PATCH /accounts/{id}` → `200 AccountDetail`. Fields left out stay as they
are; each one given replaces the old value whole (except `versions`, which
merges).

```ts
AccountUpdate = {
  name?: string,                 // 1–100 characters, trimmed
  schedule?: Schedule,           // with cron set, everyMinutes is ignored
  policy?: { mode: 'vault' | 'mirror', mirrorAfterDays: number },  // 0–365
  confirmMirror?: boolean,       // must be true when policy turns mirror mode on
  versions?: Partial<Versions>,
  filters?: Filters,
  enabled?: boolean              // administrators only
}
```

The catalog's `update_account` takes the name, schedule, options (versions),
filters and `enabled`; `set_vault_policy` takes the sync mode. Each is
audited as the catalog does: `account.update` and `account.vault_policy`,
both "{actor} changed an iCloud account." (args `actor`), with the changed
keys in `detail`. The answer is the account as the caller now sees it, and
`account.updated` goes to everyone who can see or manage it.

Rules:

- **Mirror mode is turned on deliberately.** Without `confirmMirror: true`
  the server answers `409 account.mirror_unconfirmed` (the command line asks
  for `--yes`). It starts from now: `policy.mirrorSince` is set, and only
  photos that leave iCloud after it go to the vault's trash, after
  `mirrorAfterDays`. Photos that had already left iCloud stay in the vault;
  turning it on never removes anything at once. Changing only the delay
  keeps `mirrorSince`.
- **Not while freeing space.** While the account is freeing up iCloud
  storage ([free-space.md](free-space.md)), turning mirror mode on answers
  `409 account.freeing_space`.
- **Back to vault mode** clears `mirrorSince` and ends a hold: the held
  photos stay in the vault (as with "keep").
- **Turning off** (`enabled: false`) stops a run in progress (it ends as
  `cancelled`), sets the status to `disabled` and `nextRunAt` to null. Turning
  on again goes back to `needs_reauth` or `error` if the account was in it,
  else to `ok` (`new` before its first sync), and schedules the next run.
- The schedule's next run (`nextRunAt`) follows a new schedule at once.

Errors: `422 validation.failed` with `fields`:

| Field                    | Code                        | Message                                                                 |
| ------------------------ | --------------------------- | ----------------------------------------------------------------------- |
| `name`                   | `name.invalid`              | Enter a name of 1 to 100 characters.                                    |
| `schedule.everyMinutes`  | `schedule.interval_invalid` | Sync at most every 15 minutes and at least once a week.                 |
| `schedule.windows`       | `schedule.window_invalid`   | Use a start and an end time such as 02:00 and 06:00, not the same time. |
| `policy.mirrorAfterDays` | `policy.days_invalid`       | Use 0 to 365 days.                                                      |
| `filters.from`, `.to`    | `filters.date_invalid`      | Use a date such as 2024-01-31.                                          |
| `filters.to`             | `filters.range_invalid`     | The first day must come before the last day.                            |
| `filters.recent`         | `filters.recent_invalid`    | Use a whole number above 0.                                             |
| `filters.media`          | `filters.media_invalid`     | Choose photos, videos or Live Photos.                                   |

and `409 account.mirror_unconfirmed`, `409 account.freeing_space`, `403
auth.forbidden` (viewers; the owner sending `enabled`), `404`.

## Removing an account (addition)

`DELETE /accounts/{id}` → `204`. Administrators only (the catalog's
`delete_account`). A run in progress stops. The account, its sync history,
its viewers and everything the catalog knows about its photos are removed,
so they leave the album; **the files in its backup folder stay on the disk**
(delete them by hand if they are no longer wanted). Its notifications go
too. Audited as `account.delete`, "{actor} removed an iCloud account." (args
`actor`), and `account.updated` is sent (reading the account then answers
`404`). Errors: `403 auth.forbidden` (the owner, viewers), `404`.

## Who can see it

| Request                                  | Answer              | Errors                                          |
| ---------------------------------------- | ------------------- | ----------------------------------------------- |
| `PUT /accounts/{id}/viewers/{userId}`    | `200 AccountDetail` | `404`, `409 account.owner_is_not_viewer`, `403` |
| `DELETE /accounts/{id}/viewers/{userId}` | `200 AccountDetail` | `404`, `403`                                    |

Adding is idempotent. An administrator adding themself is written to the audit
log as `access.self_grant` ("{actor} gave themself access to an iCloud
account."); others as `access.grant` ("{actor} gave {target} access to an
iCloud account."), removals as `access.revoke` ("{actor} removed the access
of {target} to an iCloud account."). Each sends `account.updated`.

**Server addition:** the owner is told when someone else is given access
(the website's confirmation says so); the notification is not specified yet.

`GET /accounts/{id}/viewer-candidates` → `200 { items: UserSummary[] }`
(**addition**): the users who could be added, for the picker: every user
except the owner, the current viewers and the super administrator (who sees
every account anyway). `GET /users` is for administrators only, but owners add
viewers too. Errors: `404`, `403` (viewers).

## Mirror mode: held deletions

```ts
HeldDeletions = {
  count: number,           // photos deleted in iCloud at once
  heldAt: string,          // when the sync found them
  usualPerDay: number,     // a typical day's deletions, for the explanation
  notified: UserSummary[]  // who was told
}
```

`POST /accounts/{id}/held/confirm` and `POST /accounts/{id}/held/keep` →
`200 AccountDetail` (**addition**; the catalog's `resolve_held_deletions`).
Administrators and the owner.

- **confirm**: the held photos go to the vault's trash (where they can be
  restored for `policy.trashDays`, then are purged); `itemCount` and
  `vault.onlyInVaultCount` drop by `count`.
- **keep**: the held photos stay in the vault for good; they are counted
  again only if they come back to iCloud and leave it once more.

Both end the hold (`held` becomes null) and are audited as the catalog does:
`deletions.confirm` and `deletions.dismiss`. The server's audit text for
these is the generic "{actor}: {action}." (args `actor`, `action`) today;
**server addition**: wordings of their own, such as "{actor} let the photos
held for an iCloud account go to the trash." and "{actor} kept the photos
held for an iCloud account." A hold also ends by itself when what it waits
for is back in iCloud, and when the account goes back to vault mode.
Errors: `409 account.nothing_held`, `403` (viewers), `404`.

The notification `account.deletions_held` (title "{account} is on hold",
body "{count} photos were deleted in iCloud at once, so mirror mode paused
until you decide.") goes to the owner and the administrators when a hold
starts; `notified` lists who was told.

## Messages

| Code                          | Message                                                                                                                                             |
| ----------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------- |
| `account.session_expired`     | Apple's sign-in expired on {expiredAt} and syncing is paused. The code will go to {owner}'s trusted devices.                                        |
| `sync.disk_full`              | Only {freeBytes} is left on the backup folder's disk; {failures} writes in a row failed. Free up space or choose another backup folder, then retry. |
| `sync.download_timeout`       | Download: the connection timed out, retried {attempts} times.                                                                                       |
| `sync.size_mismatch`          | Verify: the size differs from iCloud's, so the file was not written.                                                                                |
| `sync.already_running`        | A sync is already running for this account.                                                                                                         |
| `sync.not_running`            | No sync is running for this account.                                                                                                                |
| `account.needs_reauth`        | Sign in to Apple again before this account can sync.                                                                                                |
| `account.disabled`            | This account is turned off. Turn it on first.                                                                                                       |
| `free_space.not_owner`        | Only the owner, {owner}, can free iCloud space; the photos stay in the vault.                                                                       |
| `free_space.mirror_mode`      | Not in mirror mode: photos taken out of iCloud would be deleted from the vault too.                                                                 |
| `account.owner_is_not_viewer` | The owner sees the account already.                                                                                                                 |
| `account.mirror_unconfirmed`  | Confirm turning on mirror mode: photos deleted in iCloud will then be deleted here too.                                                             |
| `account.freeing_space`       | This account is freeing up iCloud storage. Turn on mirror mode once that has finished.                                                              |
| `account.nothing_held`        | Nothing is waiting for a decision on this account.                                                                                                  |

The last three are additions, as are the field messages under "Changing an
account" (`name.invalid` is the server's own).

## Events

Nothing new: `sync.progress`, `sync.finished` and `account.updated` (see
[../api.md](../api.md)). Every change on this page sends `account.updated`
for the account, also its removal.

## Audit log

| Action                 | When                                                | Message                                                      |
| ---------------------- | --------------------------------------------------- | ------------------------------------------------------------ |
| `account.update`       | name, schedule, versions, filters, turned off or on | {actor} changed an iCloud account.                           |
| `account.vault_policy` | sync mode or its delay                              | {actor} changed an iCloud account.                           |
| `account.delete`       | removed                                             | {actor} removed an iCloud account.                           |
| `deletions.confirm`    | held deletions confirmed                            | {actor}: {action}. (see "Mirror mode: held deletions")       |
| `deletions.dismiss`    | held photos kept                                    | {actor}: {action}.                                           |
| `access.grant`         | a viewer added                                      | {actor} gave {target} access to an iCloud account.           |
| `access.self_grant`    | an administrator added themself                     | {actor} gave themself access to an iCloud account.           |
| `access.revoke`        | a viewer removed                                    | {actor} removed the access of {target} to an iCloud account. |

Starting, pausing and cancelling a sync and retrying failures are not
audited (the sync history records runs).
