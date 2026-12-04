# iCloud accounts (`/api/v1/accounts`)

One iCloud account in full: its current sync, sync history and failures,
schedule, sync mode, Apple sign-in, backup folder and who can see it. The
conventions, errors and the list (`GET /accounts`) are in
[../api.md](../api.md). Types: `src/api/model/accounts.ts`; mock:
`src/mocks/areas/accounts.ts`.

The server implements every endpoint here (`crates/icv-server`,
`src/routes/accounts.rs`); this document follows it and is checked against
its types in `src/api/generated/compat.ts`. What the website would still
like is marked **server addition**; what the website's mock does beyond the
server is marked **addition**.

## Who may do what

- **Open an account** (`GET /accounts/{id}` and its history): administrators
  any account; the owner and viewers their own. Others get `404 not_found`
  (not `403`, so ids do not leak).
- **Manage without seeing** (**changed** 2026-12-04: the super administrator
  too): an administrator who is neither the owner nor a viewer
  (`access: 'none'`) gets what running the account needs and nothing that
  names what is in it:
  - `GET /accounts`, `GET /accounts/{id}`: the status, sign-in, schedule,
    settings, backup folder and the vault's counts and bytes, as for anyone;
    the current sync's figures without `currentFile` (null) or `files`
    (null); `filters.albums` reads `[]` (see `Filters`); held deletions as
    counts (`held`), but `GET /accounts/{id}/held/items` answers `403`.
  - `GET /accounts/{id}/runs`, `GET /accounts/{id}/runs/{runId}`: each run's
    counts and error; `counts.files` null; a dry run's `plan` without
    `sample_paths`.
  - `GET /accounts/{id}/failures`: each failure with its kind (`stage`),
    error code (`reason.code`), time (`createdAt`), `retryable` and `runId`
    only: `fileName` empty, `detail` null (no file names or paths); how many
    is the list's length. Retrying them works.
  - The event stream's `sync.progress` and `account.updated`: as the detail.
  - The account's notifications (sign in again, a sync that stopped, held
    deletions, finished syncs) carry counts only.
  - `GET /accounts/{id}/files` and `…/files/estimate` ([files.md](files.md)):
    the settings, figures and totals, without the top-level folders' names.

  Its photos, albums, files, people, places, search and trash are not theirs
  (`404`, or left out of lists), as for any user it is not shared with.

- **Manage it** (sync now, pause, resume, cancel, retry failures, schedule,
  sync mode, versions, filters, name, held deletions, viewers): administrators
  and the owner. `canManage` in the detail says which. Viewers get `403
auth.forbidden`.
- **Turn it off and on** (`enabled`), **remove it** and **give it another
  owner**: administrators only; the owner gets `403 auth.forbidden`. For
  removing and the owner the server checks the role before anything else, so
  a user gets `403` even for an account they cannot see.
- **Free iCloud space**: the owner only, and never in mirror mode (see
  `freeSpace` below and [free-space.md](free-space.md)).
- **Sign in again** (`POST /accounts/{id}/sign-in`, [link.md](link.md); the
  website's page is `/accounts/{id}/verify`): administrators and the owner;
  the code goes to the Apple ID's trusted devices.

## The account in full

`GET /accounts/{id}` → `200 AccountDetail`

```ts
AccountDetail = AccountSummary & {
  // AccountSummary.owner is null for an account without one (its user was
  // deleted, or never set): the website then says "No owner" and offers
  // administrators to choose one.
  // statusDetail and syncWait are on the summary (so the list carries
  // them too); see "Why an account is in its state" below.
  createdAt: string,
  enabled: boolean,                    // (the website reads `status: 'disabled'`)
  concurrency: number | null,          // requests to iCloud at a time; null: the service's default
  // signIn.signedInAt, vault.trashCount and a failure's `detail` (below)
  // are sent too; the website's types leave them out, as it does not show them.
  policy: VaultPolicy,
  schedule: Schedule,
  versions: Versions,
  filters: Filters,
  signIn: {
    state: 'valid' | 'expired',
    passwordStored: boolean,           // the Apple ID password is kept (encrypted)
    realm: 'global' | 'china',
    signedInAt: string | null          // the last sign-in to Apple
  },
  backupFolder: { path, usedBytes, freeBytes: number | null, template },
  // freeBytes: free on its disk. The server sends 0 when it cannot read the
  // disk; the website takes null as unknown (server addition: send null).
  vault: { freedBytes, onlyInVaultCount, trashCount },       // this account's share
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

**Album names are the library's** (**changed** 2026-12-04): for an
administrator who does not see the account's photos (`access: 'none'`, the
super administrator included), `filters.albums` reads `[]`, and a change of
`filters` from them keeps the albums as they are (whatever `albums` it
sends).

`freeSpace.reason` codes: `free_space.not_owner` (args `owner`, the owner's
display name; "?" when the account has no owner), `free_space.mirror_mode`,
`free_space.account_disabled` ("This account is turned off. Turn it on
first."), `free_space.needs_reauth` ("Sign in to Apple again before this
account can sync."); null with `allowed: true` for the owner when none
applies. (`free_space.not_available` is no longer sent: the server frees
iCloud space, [free-space.md](free-space.md).) The website shows the reason
under the card's disabled button and as the free-space page's explanation.

`lastVerifiedAt` (on the summary, so on the list and the detail): when the account last completed verification with
a code from a trusted device, or null when it never did here (a session
imported from the command line). How long Apple trusts a verification is not
known and the trust is not renewed by itself, so the website states only
this fact ("Last verified: {date}", or "Not verified with a code yet") and
promises no reminder before an expiry. Signing in again with a code sets it;
the trust token or a stored web session leaves it as it was
([link.md](link.md)).

## Why an account is in its state

The summary (so `GET /accounts` and the detail alike) carries why an account
needs someone, and how long manual syncs wait after Apple asked to slow down,
so a list of accounts needs no detail of each:

```ts
AccountSummary += {
  statusDetail: Message | null, // why: needs_reauth, error; null in any other state
  syncWait: SyncWait | null, // Apple asked to slow down: manual syncs wait until then
}

SyncWait = {
  until: string, // manual syncs (and retrying failures) are refused until then
  fromApple: boolean, // Apple said how long; false: it did not, and the service waits 15 minutes
}
```

`statusDetail` codes: `account.session_expired` (args `expiredAt`, `owner`;
"?" without an owner), `sync.disk_full` (args `freeBytes`, `failures`),
`sync.throttled` (args `retryAfterSeconds`: the seconds Apple asked for when
the run stopped, null when it gave none; the time left is in `syncWait`),
`sync.session_rejected`, `sync.paused_failures` (args `failures`),
`sync.write_failed`, `sync.config_invalid`, `sync.icloud_error`,
`sync.cancelled`, `sync.interrupted`, and `sync.failed` for anything else.

`syncWait` is set while the account is in `error` with `sync.throttled`: a
run stopped because Apple kept asking to slow down. It lasts as long as Apple
asked for (as it said, without a cap), or 15 minutes when Apple gave no time
(as after a sign-in Apple slowed down, [link.md](link.md)), counted from when
the run stopped (`statusSince`). Once the time has passed it is null again,
though the account stays in `error` until a run succeeds. No event marks the
end of the wait: the website compares `until` with its own clock. While it
lasts, `POST /accounts/{id}/sync` (also a dry run) and `POST
/accounts/{id}/failures/retry` answer `429 sync.too_soon` and send nothing to
Apple; trying sooner would only make Apple wait longer. A run asked for
alongside another change (`PUT /accounts/{id}/files` with `startSync`,
letting held deletions go) is left to the schedule meanwhile, and the change
itself goes through. Scheduled runs are not held back: the next one tries
again at its usual time (`nextRunAt`), and a run that succeeds clears the
error and the wait. Signing in to Apple again ([link.md](link.md)) is not held
either, nor the run that follows it.

## The sync in progress

```ts
SyncProgress = {
  runId: string,
  stage: 'listing' | 'downloading' | 'organizing' | 'previews' | 'files',
  state: 'running' | 'paused',
  cause: 'schedule' | 'manual' | 'startup' | 'retry',
  startedAt: string,
  startedBy: UserSummary | null, // a manual run
  done: number, // files downloaded in this run
  total: number | null, // server addition: files this run will download, after listing
  bytesDownloaded: number,
  bytesPerSecond: number | null, // server addition (or the website derives it)
  secondsLeft: number | null, // server addition
  currentFile: string | null, // server addition: relative to the backup folder; photos only
  files: FilesProgress | null, // the backup of files in this run (files.md); null for those who do not see the account's files
  waitingUntil: string | null, // Apple asked to slow down: no request goes out before then, and the run goes on by itself
}

FileCounts = { added, updated, leftIcloud, failed }

FilesProgress = {
  done: number, // files of iCloud Drive downloaded in this run
  total: number | null, // files this run will download, once the drive was read
  bytesDone: number,
  bytesTotal: number | null,
}
```

The four stages people see map the engine's six phases: `connecting` and
`listing` → `listing`; `downloading` → `downloading`; `deletions` →
`organizing`; `media` → `previews`; `done` ends the run. An account that
backs up its files ([files.md](files.md)) reads and downloads them after
the photos, in the stage `files` (`files` carries its figures; those who
do not see the account's files see the stage but not the figures). The engine's
`Counters` give `done` (`files_downloaded`) and `bytesDownloaded`; `total`,
the speed, the time left and the current file are server additions. Pausing
is a server addition too (the engine can only cancel today).

While a run goes on, the stream sends `sync.progress` about once a second and
`sync.finished` at the end (see the events in [../api.md](../api.md)).

When Apple asks to slow down during a run (HTTP 429 or 503, or a throttling
code in an answer), the run waits as long as Apple asked (at most 10 minutes
at a time; a growing backoff when Apple gave no time) and goes on by itself:
it stays `running`, and `waitingUntil` says until when nothing moves. The
stream sends `sync.progress` when the wait starts and again when it ends
(with `waitingUntil` null); the website also drops a `waitingUntil` that has
passed by its own clock. After five waits in a row without an answer that
went through, the run stops and the account is in `error` with
`sync.throttled` (see `syncWait` above); Apple slowing down the check of the
session at the start of a run stops it at once.

| Request                           | Answer                             | Errors                                                                                                     |
| --------------------------------- | ---------------------------------- | ---------------------------------------------------------------------------------------------------------- |
| `POST /accounts/{id}/sync`        | `202 SyncProgress` (a manual run)  | `409 sync.already_running`, `409 account.needs_reauth`, `409 account.disabled`, `429 sync.too_soon`, `403` |
| `POST /accounts/{id}/sync/pause`  | `200 SyncProgress`                 | `409 sync.not_running`, `403`                                                                              |
| `POST /accounts/{id}/sync/resume` | `200 SyncProgress`                 | `409 sync.not_running`, `403`                                                                              |
| `POST /accounts/{id}/sync/cancel` | `204`; the run ends as `cancelled` | `409 sync.not_running`, `403`                                                                              |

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
  // leftIcloud: now only in the vault. files: the backup of files' part;
  // null when the run did not read the drive or the caller does not see its files
  counts: { added, updated, leftIcloud, failed, files: FileCounts | null },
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
  fileName: string, // empty for an administrator who may not see the photos
  stage: 'download' | 'verify' | 'write' | 'media' | 'files' | 'files_phase' | string,
  reason: Message,
  retryable: boolean,
  createdAt,
  detail: string | null, // technical English; null for those who may not see the photos
}
```

A failure of the backup of files (`stage` `files`) names the file only for
those who see the account's files: anyone else gets an empty `fileName`
and a null `detail`, as for photos they may not see. `files_phase`: the
backup of files as a whole failed in that run (the photos' part went on);
its `fileName` is empty and its `detail` is for those who see the files.

Failure reasons: `sync.download_timeout` (args `attempts`),
`sync.download_failed` (args `attempts`), `sync.size_mismatch`,
`sync.verify_failed`, `sync.file_write_failed`, `sync.media_failed`,
`sync.step_failed` (args `stage`: the engine's step, never text from the
error, which may name the file). Without file names the website says once
above the list that names are hidden because the photos are not theirs to
see, and labels each row "File name hidden".

`POST /accounts/{id}/failures/retry` `{ ids: string[] | null }` → `200 {
queued: number, sync: SyncProgress | null }` (the catalog's
`retry_failed_downloads`; `sync` is the run that started, the website reads
it from the account):
queues the given failures again (`null`: every retryable one). They leave
the failures list; when no run is going on, a run with cause `retry` starts
at once and downloads them (it shows through `sync.progress` like any run),
otherwise the next run takes them. Failures that are not retryable, or not
found, are skipped. Errors: `409 account.needs_reauth`, `409
account.disabled`, `429 sync.too_soon` (while `syncWait` lasts: nothing is
queued, so the failures stay listed for a retry after it), `403` (viewers),
`404`.

## Files

The backup of the account's iCloud Drive is set on its own tab, through
`GET`/`PUT /accounts/{id}/files` and `GET /accounts/{id}/files/estimate`
([files.md](files.md), "An account's files settings"). The summary (so the
list and the detail) carries:

```ts
files: {
  enabled: boolean,
  state: 'off' | 'first_sync' | 'ok' | 'needs_reauth' | 'unavailable',
  fileCount: number,           // in the vault, not in the trash
  bytes: number,
  onlyInVaultCount: number,
  heldAt: string | null,       // mirror mode: files waiting for a decision since then (files.md)
} | null,                      // null for those who do not see the account's files
fileViewers: string[],         // the user ids of viewers who see the files too (a part of `viewers`)
```

The overview's figure "Files" is `files.fileCount`.

## Changing an account

`PATCH /accounts/{id}` → `200 AccountDetail`. Fields left out stay as they
are; each one given replaces the old value whole (except `versions`, which
merges). Unknown fields are refused.

```ts
AccountUpdate = {
  name?: string,                 // 1–100 characters, trimmed
  schedule?: Schedule,           // with cron set, everyMinutes is ignored
  policy?: { mode: 'vault' | 'mirror', mirrorAfterDays: number, trashDays?: number },
  // mirrorAfterDays 0–365; trashDays 1–365, left out: unchanged
  confirmMirror?: boolean,       // must be true when policy turns mirror mode on
  versions?: Partial<Versions>,
  filters?: Filters,
  enabled?: boolean,             // administrators only
  template?: string,             // the file layout for files from now on
  concurrency?: number | null,   // 1 to the service's limit (4 by default); null: the default
  savePassword?: boolean         // false forgets the stored password; true only while one is kept
}
```

The website changes the name, schedule, sync mode, versions, filters and
`enabled`; it does not offer the template, the concurrency, the trash period
or forgetting the password yet (the types and the mock take them).

The catalog's `update_account` takes the name, template, schedule, filters,
options (versions, concurrency) and `savePassword`; `set_vault_policy` the
sync mode and trash period; `set_account_enabled` turning it off or on. Each
is audited as the catalog does: `account.update` and `account.vault_policy`,
both "{actor} changed an iCloud account." (args `actor`), with the changed
keys in `detail`; `account.disable` "{actor} turned off an iCloud account."
and `account.enable` "{actor} turned on an iCloud account.". The answer is
the account as the caller now sees it, and `account.updated` goes to
everyone who can see or manage it.

Rules:

- **Mirror mode is turned on deliberately.** Without `confirmMirror: true`
  the server answers `409 account.mirror_unconfirmed` (the command line asks
  for `--yes`). It starts from now: `policy.mirrorSince` is set, and only
  photos that leave iCloud after it go to the vault's trash, after
  `mirrorAfterDays`. Photos that had already left iCloud stay in the vault;
  turning it on never removes anything at once. Changing only the delay
  keeps `mirrorSince`.
- **Not while freeing space**. While the account is freeing up iCloud storage
  (a run counts down or moves, [free-space.md](free-space.md)), turning
  mirror mode on answers `409 account.freeing_space`.
- **Back to vault mode** clears `mirrorSince` and ends a hold: the held
  photos stay in the vault (as with "keep").
- **Turning off** (`enabled: false`) stops a run in progress (it ends as
  `cancelled`), sets the status to `disabled` and `nextRunAt` to null. Turning
  on again goes back to `needs_reauth` or `error` if the account was in it,
  else to `ok` (`new` before its first sync), and schedules the next run.
- The schedule's next run (`nextRunAt`) follows a new schedule at once.

Errors: `422 validation.failed` with `fields`:

| Field                    | Code                        | Message                                                                                        |
| ------------------------ | --------------------------- | ---------------------------------------------------------------------------------------------- |
| `name`                   | `name.invalid`              | Enter a name of 1 to 100 characters.                                                           |
| `schedule.everyMinutes`  | `schedule.interval_invalid` | Sync at most every 15 minutes and at least once a week. (Also when it is null without a cron.) |
| `schedule.cron`          | `schedule.cron_invalid`     | Use a cron expression of five fields, such as 30 2 * * *.                                      |
| `schedule.windows`       | `schedule.window_invalid`   | Use a start and an end time such as 02:00 and 06:00, not the same time.                        |
| `policy.mode`            | `value.invalid`             | This value is not valid.                                                                       |
| `policy.mirrorAfterDays` | `policy.days_invalid`       | Use 0 to 365 days.                                                                             |
| `policy.trashDays`       | `range.invalid`             | Use a number from {min} to {max}. (`min` 1, `max` 365)                                         |
| `concurrency`            | `range.invalid`             | Use a number from {min} to {max}. (`min` 1, `max` the limit)                                   |
| `template`               | `template.invalid`          | This file layout template can't be used. Check it against the fields listed under it.          |
| `savePassword`           | `value.invalid`             | This value is not valid. (true while no password is kept)                                      |
| `filters.albums`         | `value.invalid`             | This value is not valid. (over 100 names, an empty or long one)                                |
| `filters.from`, `.to`    | `filters.date_invalid`      | Use a date such as 2024-01-31.                                                                 |
| `filters.to`             | `filters.range_invalid`     | The first day must come before the last day.                                                   |
| `filters.recent`         | `filters.recent_invalid`    | Use a whole number above 0.                                                                    |
| `filters.media`          | `filters.media_invalid`     | Choose photos, videos or Live Photos.                                                          |

The schedule's problems show under "How often" and the window in the
schedule dialog (a stored cron the server no longer takes shows there too).
After the fields: `409 account.mirror_unconfirmed`, `409
account.freeing_space`, `403 auth.forbidden` (viewers; the owner
sending `enabled`), `404`.

## Removing an account

`GET /accounts/{id}/removal` → `200 { name, backupFolder, items, files,
backupBytes, filesFolder, driveFiles, driveBytes }`: what removing would
take away (`files`: the files this service wrote into the backup folder;
`filesFolder`, `driveFiles`, `driveBytes`: the same for the backup of
iCloud Drive, `filesFolder` null when it was never turned on).
Administrators only.

`DELETE /accounts/{id}`, optionally with `{ files: 'keep' | 'erase',
confirmName? }`. Administrators only (the catalog's `delete_account`). A run
in progress stops first (`409 sync.already_running` if it does not within
ten seconds). The account, its sync history, its viewers, its Apple sessions
and everything the catalog knows about its photos are removed, so they leave
the album; its notifications go too.

- Without a body, or with `files: 'keep'`, **the files in its backup folder
  stay on the disk**. Without a body the answer is `204`; with one, `200 {
filesErased: 0, filesKept }`.
- With `files: 'erase'` and `confirmName` equal to the account's name
  (trimmed), the files this service wrote there are deleted (nothing else in
  the folder; no links followed), folders left empty below it, and its cache.
  The files folder of the account's iCloud Drive is treated the same way:
  kept with `keep`, the service's files in it erased with `erase`.
  The answer is `200 { filesErased, filesKept }`. A wrong or missing name is
  `422` with `fields.confirmName.code` `account.remove_confirmation` ("Type
  the account's name to confirm."); another `files` value is `422
value.invalid`.

The website's dialog asks which, keeping them by default, shows the preview's
file count and size for erasing, and always asks for the name (it sends
`{ files: 'keep' }` or `{ files: 'erase', confirmName }`). Audited as
`account.delete`, "{actor} removed an iCloud account." (args `actor`), and
`account.updated` is sent (reading the account then answers `404`). Errors:
`403 auth.forbidden` (anyone but administrators, before anything else),
`404`.

## Who can see it

| Request                                  | Body                  | Answer              | Errors                                                                                                    |
| ---------------------------------------- | --------------------- | ------------------- | --------------------------------------------------------------------------------------------------------- |
| `PUT /accounts/{id}/viewers/{userId}`    | `{ files?: boolean }` | `200 AccountDetail` | `404` (also a disabled user), `409 account.owner_is_not_viewer`, `403 access.self_grant_forbidden`, `403` |
| `DELETE /accounts/{id}/viewers/{userId}` |                       | `200 AccountDetail` | `404`, `403`                                                                                              |
| `PUT /accounts/{id}/owner`               | `{ userId }`          | `200 AccountDetail` | `422` `fields.userId` `owner.required`, `403 access.self_grant_forbidden`, `403`, `404`                   |

Adding is idempotent. **Photos, or photos and files** (addition): a
viewer sees the account's photos, and its files only with `files: true`
([files.md](files.md)). Without a body, a new viewer sees the photos only
and an existing one keeps what they had; with `files`, it is set (`false`
takes the files away and leaves the photos). So a viewer who saw the photos
does not start seeing the files when the owner turns the backup of files
on. Changing only the files of an existing viewer is
audited as `access.files_grant` ("{actor} let {target} see the files of an
iCloud account.") or `access.files_revoke` ("{actor} stopped {target}
seeing the files of an iCloud account."); `access.grant` carries
`detail.files` too. Adding is written to the audit log as `access.grant`
("{actor} gave {target} access to an iCloud account."), removals as
`access.revoke` ("{actor} removed the access of {target} to an iCloud
account."). Each sends `account.updated`. Nobody is
notified: the owner is not told when someone is given access, and the
website's confirmations say only that it is written to the audit log.

**Another owner** (`PUT /accounts/{id}/owner`, administrators only): any
enabled user (else `422 owner.required`, "Choose who owns this iCloud
account."). The owner before stays as a viewer, so nobody loses sight of the
photos unasked (they keep the files too: they become a viewer with files);
the new owner stops being a viewer and, as owner, sees both. The same owner again
changes nothing. Audited as `access.grant` with `detail.role` `owner`, which
the audit log words "{actor} made {target} the owner of an iCloud account."
(args `actor`, `target`). The website offers it on the "Who can see it" tab ("Change
owner…", or "Choose an owner…" for an account without one), picks from `GET
/users` (enabled users but the owner) and says before it is done that the
owner before stays as a viewer.

**Nobody gives themself access** (**changed** 2026-12-04, replacing the
administrators' self-grant): adding yourself as a viewer (`PUT
…/viewers/{your id}`, also to change your own files) or making yourself the
owner answers `403 access.self_grant_forbidden` ("You can't give yourself
access to an iCloud account. Its owner can share it with you."), for
administrators and the super administrator alike; while the super
administrator is signed in as someone, neither of the two may be chosen.
Removing yourself (`DELETE`) still works. Administrators go on managing
every account's viewers and owner otherwise. Access administrators had given
themselves before is taken back by the update: viewers they added themselves
as (`access.revoke`), and files they let themselves see while that was still
the last word on them (`access.files_revoke`), each written to the audit log
by the system with `detail.reason: 'self_grant'` ("The update removed the
access {target} had given themself to an iCloud account." / "The update
stopped {target} seeing the files of an iCloud account, which they had let
themself see."). Owners, and owners before who stayed viewers, keep theirs.

`GET /accounts/{id}/viewer-candidates` → `200 { items: UserSummary[] }`: the
users who could be added, for the picker: every enabled user except the
owner, the current viewers and the caller (and, while signed in as someone,
the super administrator), by display name. The super administrator is a
candidate like anyone else now. `GET /users` is for administrators only,
but owners add viewers too. Errors: `404`, `403` (viewers).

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
`deletions.confirm` ("{actor} let the photos held for an iCloud account go to
the trash.") and `deletions.dismiss` ("{actor} kept the photos held for an
iCloud account."). A hold also ends by itself when what it waits for is back
in iCloud, and when the account goes back to vault mode. `GET
/accounts/{id}/held/items` lists the held photos (see the server's
description).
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
| `sync.too_soon`               | Apple asked to slow down. Wait {minutes} minutes before syncing this account again; trying sooner only makes the wait longer.                       |
| `account.needs_reauth`        | Sign in to Apple again before this account can sync.                                                                                                |
| `account.disabled`            | This account is turned off. Turn it on first.                                                                                                       |
| `free_space.not_owner`        | Only the owner, {owner}, can free iCloud space; the photos stay in the vault.                                                                       |
| `free_space.mirror_mode`      | Not in mirror mode: photos taken out of iCloud would be deleted from the vault too.                                                                 |
| `account.no_session`          | No Apple sign-in is kept for this account. Sign in to Apple again.                                                                                  |
| `account.remove_confirmation` | Type the account's name to confirm.                                                                                                                 |
| `account.owner_is_not_viewer` | The owner sees the account already.                                                                                                                 |
| `access.self_grant_forbidden` | You can't give yourself access to an iCloud account. Its owner can share it with you.                                                               |
| `account.mirror_unconfirmed`  | Confirm turning on mirror mode: photos deleted in iCloud will then be deleted here too.                                                             |
| `account.freeing_space`       | This account is freeing up iCloud storage. Turn on mirror mode once that has finished.                                                              |
| `account.nothing_held`        | Nothing is waiting for a decision on this account.                                                                                                  |

Every one is the server's.

`429 sync.too_soon` carries the time left as `retryAfterSeconds` (also in
`Retry-After`) and `minutes`, and the end of the wait as `retryAt` (RFC 3339,
the same as the account's `syncWait.until`). Like `apple.throttled`, its
message is worded for the time: "{minutes} minute" for one, "{hours} hour" and
"{hours} hours" over an hour, "{days} days" from two days (`hours`, `days` are
then set too).

## Events

Nothing new: `sync.progress`, `sync.finished` and `account.updated` (see
[../api.md](../api.md)). Every change on this page sends `account.updated`
for the account, also its removal.

## Audit log

| Action                                                | When                                                                         | Message                                                                                             |
| ----------------------------------------------------- | ---------------------------------------------------------------------------- | --------------------------------------------------------------------------------------------------- |
| `account.update`                                      | name, template, schedule, versions, concurrency, filters, password forgotten | {actor} changed an iCloud account.                                                                  |
| `account.vault_policy`                                | sync mode, its delay, the trash period                                       | {actor} changed an iCloud account.                                                                  |
| `account.disable`                                     | turned off                                                                   | {actor} turned off an iCloud account.                                                               |
| `account.enable`                                      | turned on                                                                    | {actor} turned on an iCloud account.                                                                |
| `account.delete`                                      | removed                                                                      | {actor} removed an iCloud account.                                                                  |
| `account.sign_in`                                     | signed in to Apple again ([link.md](link.md))                                | {actor} signed in to Apple for an iCloud account.                                                   |
| `deletions.confirm`                                   | held deletions confirmed                                                     | {actor} let the photos held for an iCloud account go to the trash.                                  |
| `deletions.dismiss`                                   | held photos kept                                                             | {actor} kept the photos held for an iCloud account.                                                 |
| `deletions.confirm` (`detail.what: 'files'`)          | held files confirmed ([files.md](files.md))                                  | {actor} let the files held for an iCloud account go to the trash.                                   |
| `deletions.dismiss` (`detail.what: 'files'`)          | held files kept                                                              | {actor} kept the files held for an iCloud account.                                                  |
| `access.grant`                                        | a viewer added                                                               | {actor} gave {target} access to an iCloud account.                                                  |
| `access.grant` (`detail.role: 'owner'`)               | another owner                                                                | {actor} made {target} the owner of an iCloud account.                                               |
| `access.self_grant`                                   | an administrator added themself (older entries only)                         | {actor} gave themself access to an iCloud account.                                                  |
| `access.revoke`                                       | a viewer removed                                                             | {actor} removed the access of {target} to an iCloud account.                                        |
| `access.files_grant`                                  | a viewer may see the files too                                               | {actor} let {target} see the files of an iCloud account.                                            |
| `access.files_revoke`                                 | a viewer sees the photos only again                                          | {actor} stopped {target} seeing the files of an iCloud account.                                     |
| `access.revoke` (`detail.reason: 'self_grant'`)       | taken back by the update                                                     | The update removed the access {target} had given themself to an iCloud account.                     |
| `access.files_revoke` (`detail.reason: 'self_grant'`) | taken back by the update                                                     | The update stopped {target} seeing the files of an iCloud account, which they had let themself see. |
| `files.enable`, `files.disable`, `files.update`       | the backup of files ([files.md](files.md))                                   | see [files.md](files.md)                                                                            |

Starting, pausing and cancelling a sync and retrying failures are not
audited (the sync history records runs).
