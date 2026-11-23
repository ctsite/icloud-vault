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
- **Manage it** (sync now, pause, cancel, schedule, sync mode, viewers):
  administrators and the owner. `canManage` in the detail says which.
  Viewers get `403 auth.forbidden`.
- **Free iCloud space**: the owner only, and never in mirror mode (see
  `freeSpace` below and [free-space.md](free-space.md)).

## The account in full

`GET /accounts/{id}` → `200 AccountDetail`

```ts
AccountDetail = AccountSummary & {
  statusDetail: Message | null,        // why: needs_reauth, error
  createdAt: string,
  policy: { mode: 'vault' | 'mirror', mirrorAfterDays: number, trashDays: number },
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

Message = { code: string, message: string, args: Record<string, string | number> }

Schedule = {
  enabled: boolean,
  everyMinutes: number | null,         // 1440: once a day
  cron: string | null,
  windows: { start: 'HH:MM', end: 'HH:MM' }[]   // runs start within these (local time)
}

Versions = { originals, edited, liveVideos, rawPairs, renditions, recentlyDeleted }  // booleans

Filters = { albums: string[], from: 'YYYY-MM-DD' | null, to: 'YYYY-MM-DD' | null, media: string[] }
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
| `POST /accounts/{id}/sync/pause`  | `200 SyncProgress`                 | `409 sync.not_running`                                                                |
| `POST /accounts/{id}/sync/resume` | `200 SyncProgress`                 | `409 sync.not_running`                                                                |
| `POST /accounts/{id}/sync/cancel` | `204`; the run ends as `cancelled` | `409 sync.not_running`                                                                |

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

## Who can see it

| Request                                  | Answer              | Errors                                          |
| ---------------------------------------- | ------------------- | ----------------------------------------------- |
| `PUT /accounts/{id}/viewers/{userId}`    | `200 AccountDetail` | `404`, `409 account.owner_is_not_viewer`, `403` |
| `DELETE /accounts/{id}/viewers/{userId}` | `200 AccountDetail` | `404`, `403`                                    |

Adding is idempotent. An administrator adding themself is written to the audit
log as `account.viewer_self_grant` ("{actor} gave themself access to an
iCloud account."); others as `account.viewer_grant`, removals as
`account.viewer_revoke`.

## Mirror mode: held deletions

```ts
HeldDeletions = {
  count: number,           // photos deleted in iCloud at once
  heldAt: string,          // when the sync found them
  usualPerDay: number,     // a typical day's deletions, for the explanation
  notified: UserSummary[]  // who was told
}
```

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

<!-- The accounts page adds below: changing the schedule, sync mode, versions and
filters (PATCH /accounts/{id}), turning an account off and on, removing it,
deciding on held deletions, retrying failures. -->
