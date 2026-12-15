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
  - `GET /accounts/{id}/backup-health/unrecoverable` (addition 2026-12-15):
    the counts by kind of problem only (`contentHidden: true`, no items),
    see "Backup health".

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
- **Check again the files that can no longer be retrieved from iCloud**
  (`POST /accounts/{id}/backup-health/recheck`, addition 2026-12-15):
  administrators and the owner; viewers get `403 auth.forbidden`.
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
  // path: the photos folder (`folder.photos`).
  folder: AccountFolder,               // (addition 2026-12-04) see "The account folder"
  folderMove: FolderMove | null,       // (addition 2026-12-04) see "The account folder"
  vault: { freedBytes, onlyInVaultCount, trashCount },       // this account's share
  freeSpace: { allowed: boolean, reason: Message | null },
  sync: SyncProgress | null,
  held: HeldDeletions | null,
  sharedAlbums: SharedAlbumsSettings,  // (addition) the switch, following deletions, figures (shared-albums.md)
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

## Backup health

(Addition 2026-12-15.) How much of what the vault holds of an account was
confirmed recently, and what checks found missing or damaged. The server
sums up what checking the files recorded: when a file is written, the
checks at the end of each sync (files confirmed longer ago than the recheck
period, oldest first, within a budget; not those that can no longer be
retrieved, which are checked again on request), `icloud-vault verify`, and
the check below. Nothing is read from the disk to answer.

Each account has two groups, never mixed: its **photos and videos** (the
photos folder) and its **shared albums** (the `shared-albums/` folder). The
thumbnails and previews (`/cache`) are in neither. **The backup of iCloud
Drive is not covered**: its files are verified when they are downloaded
and not checked again, so `coversDriveFiles` is always false.

```ts
BackupHealth = {
  state: 'ok' | 'checking' | 'lost' | 'first_sync' | 'disabled',
  recheckDays: number, // the recheck period (30)
  files: number, // = recentlyConfirmed + notRecentlyConfirmed + awaitingDownload + unrecoverable
  fullyConfirmedAt: string | null, // every file without a problem was confirmed at least once since then
  recentlyConfirmed: number, // confirmed within recheckDays
  notRecentlyConfirmed: number, // not within recheckDays (or never): the next syncs check them
  sizeOnly: number, // downloaded without iCloud's checksum: compared with the size only
  awaitingDownload: number, // missing or damaged, still in iCloud: the next sync downloads them again
  unrecoverable: number, // missing or damaged, no longer in iCloud
  lastFoundAt: string | null, // when the newest problem still there was found
  coversDriveFiles: false,
}
```

- **The files counted**: every written file of the group (in the vault's
  trash too, until it is purged), and every file a check found missing,
  of the wrong size or of other content, until it is confirmed again or
  downloaded anew. A file with a problem whose item is in the vault's trash
  is left out (it was removed from the vault), as is one the account's
  filters no longer want while its item is in iCloud (once the item is
  deleted there, nothing of it is wanted, and the file counts as lost).
- **`sizeOnly`** counts the files without a problem whose download could
  not be compared with iCloud's checksum (iCloud gave none of a known
  kind), only with the size iCloud gave. Checking them again compares them
  with the SHA-256 recorded when they were written: that shows they did
  not change since, not that they matched iCloud, so they stay counted.
- **`fullyConfirmedAt`** is the oldest last confirmation among the files
  without a problem: since then, each was found there and as written at
  least once. It is null while some file was never confirmed (written
  before checks recorded a time), or the group has no file. The website
  writes it as "N days ago" from its own clock.
- **`awaitingDownload` and `unrecoverable`** both count files a check found
  missing (`missing`), not the size they were written with (`size`) or not
  the content (`hash`). The first are still in iCloud (also in Recently
  Deleted) and are queued for download; the second are not (deleted in
  iCloud, or in a shared album no longer shared with the account): only a
  backup of the NAS can bring them back.
- **`state`**, the first that applies: `lost` (`unrecoverable > 0`),
  `disabled` (the account is turned off: nothing is checked; show
  `fullyConfirmedAt` as the last full confirmation), `first_sync` (no sync
  finished yet: what was downloaded was confirmed when written),
  `checking` (`notRecentlyConfirmed > 0`), `ok`. Files waiting for a
  download do not change it.
- No figure names a file, so everyone who may open the account gets them,
  administrators who do not see its photos included.

Where it is:

- `backupHealth` on the summary (so `GET /accounts`, also with
  `?scope=manage` for the overview, and the detail): the photos and videos.
- `sharedAlbums.health` in the detail: the shared albums
  ([shared-albums.md](shared-albums.md)); their figures appear only there.
- `backupHealth` in `GET /vault/summary` ([../api.md](../api.md)): one row
  per account.
- `health` in `GET /accounts/{id}/free-space/candidates`
  ([free-space.md](free-space.md)): shown before choosing; it does not
  replace the checks of each item.

### Files that can no longer be retrieved

`GET /accounts/{id}/backup-health/unrecoverable?group=photos&cursor=&limit=100`
→ `200 UnrecoverableList`. `group` is `photos` (default) or
`shared_albums`; `limit` 1–200 (default 100); `cursor` is the `next` of the
page before. Anyone who may open the account (else `404`); API tokens get
`403 auth.token_not_accepted`.

```ts
UnrecoverableList = {
  group: 'photos' | 'shared_albums',
  folder: string,                    // the account folder (the photos folder with the older layout)
  kinds: {                           // always the three, also at 0
    kind: 'missing' | 'size' | 'hash',
    count: number,
    photos: number, videos: number,  // of those, files of photos and of videos
    lastFoundAt: string | null,
  }[],
  contentHidden: boolean,            // true: an administrator who does not see the photos; items is []
  items: {                           // the most recently found first
    fileId: string,
    assetId: string | null,
    kind: 'missing' | 'size' | 'hash',
    foundAt: string,                 // when the problem was first found
    bytes: number | null,            // the size it was written with
    mediaKind: 'photo' | 'video' | 'unknown',
    hidden: boolean,                 // in the hidden area, which is closed: assetId and the next four are null
    fileName: string | null,
    takenAt: string | null,
    path: string | null,             // relative to folder: 'photos/2023/…' or 'shared-albums/…'
    thumbnail: string | null,        // /api/v1/assets/{id}/thumb/{v}; null while there is none
  }[],
  next: string | null,
}
```

The items are read as the user sees the account: a hidden item keeps its
place and counts, with its id, name, path, date and thumbnail left out
until the password is entered again. Signed in as someone, the super administrator
gets what that person gets.

### Checking them again

`POST /accounts/{id}/backup-health/recheck` → `200`, for administrators and
the owner (viewers `403`). After the files were put back from a backup of
the NAS at the paths the list gives, it reads them again now (both groups,
the longest known first, up to 200 files or about 2 GiB per request): one
that is there and as it was written is confirmed and leaves the list,
whatever its state was; one whose item is in iCloud again is queued for
download. A copy older than the version iCloud last had (a sync saw a new
version before the vault downloaded it) stays on the list even as
written: what the vault lacks is the newer version.

```ts
{
  checked: number,
  confirmed: number,                 // there and as written: out of the list
  stillUnrecoverable: number,       // still missing or damaged, or older than iCloud's last version
  requeued: number,                  // in iCloud again: the next sync downloads them
  unreadable: number,                // no clear answer (left as they were)
  changed: number,                   // changed while being read (left as the change made them)
  remaining: number,                 // not checked this time: ask again
}
```

`409 sync.already_running` while a sync or other work holds the account
(a sync does not start while it runs either), `409 account.folder_moving`
while its folders move. It answers when done; the event stream then sends
`account.updated`.

## The account folder

(Addition 2026-12-04.) Each account keeps everything it backs up in one
**account folder**, by default `<root>/<owner's user name>/<Apple ID>`
(lower-cased; `-china` after it for the China realm, always: **changed**
2026-12-05, before only when the same Apple ID was linked in the other realm
too), with three fixed subfolders: `photos/`, `files/` and `shared-albums/`.
New accounts get it when linked ([link.md](link.md)). Accounts linked before this version have the **older
layout** (a photos folder and, once files were turned on, a files folder of
their own) until the service moves them, once, after the upgrade (below).

```ts
AccountFolder = {
  path: string | null,           // the account folder; null: the older layout
  layout: 'account' | 'older',
  custom: boolean,               // a person chose it (not the default): it stays when the owner changes
  photos: string,                // <path>/photos, or the older layout's photos folder
  files: string | null,          // <path>/files (also while files are off); the older layout's files folder, null before files were turned on
  sharedAlbums: string | null    // <path>/shared-albums; null with the older layout
}

FolderMove = {
  id: string,
  cause: 'upgrade' | 'owner' | 'choose' | 'restore',
  state: 'waiting' | 'moving' | 'done' | 'failed' | 'stuck',
  notBefore: string | null,      // waiting: not before this time
  waitsForUpgrade: boolean,      // waiting: an upgrade could still be rolled back, or one runs
  startedAt: string | null,
  finishedAt: string | null,
  durationMs: number | null,     // done
  rows: { what: 'photos' | 'files' | 'folder', from: string | null, to: string, entries: boolean }[],
  stays: string | null,          // in place: the old photos folder that stays (as the owner's folder)
  to: string | null,             // the new account folder (null: back to the older layout)
  reason: { code: string, args: Record<string, unknown> } | null,   // failed, stuck
  ownerBefore: UserSummary | null,   // cause owner
  ownerAfter: UserSummary | null
}
```

The summary (so the list) carries `folderMove: { cause, state, reason } |
null` in brief. `folderMove` is the account's last move while it is not
finished, and a finished one until someone puts its notice away; null
otherwise.

- `rows`: an account of the older layout lists `photos` (and `files` when it
  has a files folder); `entries: true` when the old photos folder becomes the
  owner's folder or the account folder itself ("in place"): its entries move
  into `photos/` and the folder stays (`stays`). An account folder moving
  whole (owner, choose) is one `folder` row.
- `waiting`: the account syncs as before. `moving`: it does not sync (a sync
  that runs ends first; `POST …/sync`, `PUT …/files` and `PUT …/folder`
  answer `409 account.folder_moving`, "This account's folders are moving. It
  syncs again when they are in their new place."). A move that failed half
  way and is being undone reads `moving` too: the server keeps that state
  for itself and never sends `undoing`. `done`: it syncs in the new place.
  `failed`: nothing changed, it syncs in the old place. `stuck`: undoing a
  move that failed half way failed too; it does not sync until a person
  puts the folders right (the command line's `account folders list` shows
  the paths).
- `reason.code`: `target_exists` (the new folder exists and is not this
  account's; `path`), `cross_device` (another volume: renaming cannot move
  it; `path`), `symlink` (a symbolic link on the way; `path`), `name_taken`
  (in place: the old folder already holds an entry with the name the move
  needs, `photos` or the Apple ID; `name`, `path`), `source_missing` (the old
  folder is not there, e.g. its volume is not mounted; `path`),
  `target_in_use` (another account's folders are there; `path`), `io` (the
  file system refused a step; `path`, `error`), `undo_failed` (stuck).

**How the folders move.** Only by renaming on the same volume, never by
copying; never into something that exists and is not this account's, never
through a symbolic link. The steps are written down before the first runs,
each is marked before and after, and a move that stops (the service stopped)
goes on where it was when the service starts again; a step that fails undoes
the ones done, so an account is in its old place or its new one, never
between. In place, the entries of the old folder taken when the move starts
go into `photos/`; anything that arrives later is not swept in. The
service's `.icloud-vault/` folder (partial downloads, file versions) moves
with the folder it belongs to.

**After an upgrade** the service plans every account of the older layout
once (an account without an owner when it has one), in an order that lets
each new folder be free: first the accounts whose old folder lies where
another account's new folder goes, then the in-place moves, then the rest.
A move after an upgrade starts only when the service has run for ten minutes
and the upgrade can no longer be rolled back: no upgrade is being prepared or
runs, and an upgrade to this version recorded by the website's upgrade has
finished. Moves people ask for (an owner change, another folder) wait only
for the same upgrade check (and the first minutes after a start). An upgrade
does not start while a move runs (`409 upgrade.folders_moving`, "An iCloud
account's folders are moving. Try again in a minute."). The website shows a
waiting move with `notBefore` and offers no "Move now".

Each move that ends is audited (`account.folder_move`, "{actor} moved the
folders of {target} to {folder}.", actor the system; or
`account.folder_move_failed`, "The folders of {target} did not move to
{folder}.", with the reason in `detail`) and notifies the owner and the
administrators: `account.folder_moved` (success; "The folders of {account}
moved", "They are now in {folder}. Update backup jobs or other programs
that used the old place.") or `account.folder_move_failed` (warning,
error when stuck; needs action; "The folders of {account} did not move" and
a sentence by reason, see Messages). `GET /attention` lists the accounts the
user may act on whose move failed (until put away) or is stuck under
`folders: { id, name, state, reason }[]`.

| Method and path                            | Body         | Answer              | Who                          |
| ------------------------------------------ | ------------ | ------------------- | ---------------------------- |
| `PUT /accounts/{id}/folder`                | `{ folder }` | `200 AccountDetail` | administrators and the owner |
| `POST /accounts/{id}/folder/retry`         |              | `200 AccountDetail` | administrators and the owner |
| `POST /accounts/{id}/folder/dismiss`       |              | `204`               | administrators and the owner |
| `GET /accounts/{id}/owner/preview?userId=` |              | `200 OwnerPreview`  | administrators               |

- **Another folder** (`PUT …/folder`): the whole account folder moves there
  (an account of the older layout moves into it). Checked as when linking:
  inside an allowed root (`422` `fields.folder` `folder.outside_roots`),
  `folder.name_invalid`, new or empty (`folder.not_empty`), not another
  account's (`folder.in_use`); the same folder is `folder.unchanged` ("The
  account already uses this folder."). It answers at once with `folderMove`
  waiting or moving; the move runs in the background. It is `custom` unless
  it is the owner's default.
- **Try again** (`POST …/folder/retry`) after a failed move: the same
  target; a default target (after an upgrade or an owner change) is worked
  out again for the owner now. `409 folder.nothing_to_retry` when the last
  move did not fail.
- **Put away** (`POST …/folder/dismiss`): the notice of the last finished
  move (`done`, `failed`) goes; `folderMove` reads null. A stuck move stays.
- **Owner preview**: what giving the account to `userId` would do to its
  folder,
  `OwnerPreview = { moves: boolean, custom: boolean, older: boolean, from: string | null, to: string | null }`
  (`to`: the new owner's default; null when `custom`, also when a planned
  move goes to a folder a person chose). `422` `fields.userId`
  `owner.required` for no such or a disabled user.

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
  savePassword?: boolean,        // false forgets the stored password; true only while one is kept
  sharedAlbums?: boolean,        // (addition) the switch for its shared albums (shared-albums.md)
  sharedAlbumsFollow?: boolean   // (addition) shared albums follow iCloud's deletions, from now on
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

`GET /accounts/{id}/removal` → `200 { name, accountFolder, backupFolder,
items, files, backupBytes, filesFolder, driveFiles, driveBytes }`: what
removing would take away (`accountFolder`: the account folder, null with the
older layout, addition; `backupFolder`: the photos folder; `files`: the files
this service wrote into the photos folder;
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

| Request                                  | Body                  | Answer              | Errors                                                                                                               |
| ---------------------------------------- | --------------------- | ------------------- | -------------------------------------------------------------------------------------------------------------------- |
| `PUT /accounts/{id}/viewers/{userId}`    | `{ files?: boolean }` | `200 AccountDetail` | `404` (also a disabled user), `409 account.owner_is_not_viewer`, `403 access.self_grant_forbidden`, `403`            |
| `DELETE /accounts/{id}/viewers/{userId}` |                       | `200 AccountDetail` | `404`, `403`                                                                                                         |
| `PUT /accounts/{id}/owner`               | `{ userId }`          | `200 AccountDetail` | `422` `fields.userId` `owner.required`, `403 access.self_grant_forbidden`, `409 account.folder_moving`, `403`, `404` |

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

The account folder follows the new owner (**changed** 2026-12-04): an account
folder in the default place moves to `<root>/<new owner's user name>/<Apple
ID>` (a move with `cause: 'owner'`, see "The account folder"); one a person
chose (`folder.custom`) stays. An account of the older layout whose move
after the upgrade still waits will move to the new owner's folder instead,
and so does a waiting move to the previous owner's folder. While the
account's folders move or are stuck (`moving`, which includes undoing a
failed move, and `stuck`) the owner stays:
`409 account.folder_moving`. The dialog asks `GET …/owner/preview` first to
say which.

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

| Code                                 | Message                                                                                                                                                             |
| ------------------------------------ | ------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `account.session_expired`            | Apple's sign-in expired on {expiredAt} and syncing is paused. The code will go to {owner}'s trusted devices.                                                        |
| `sync.disk_full`                     | Only {freeBytes} is left on the backup folder's disk; {failures} writes in a row failed. Free up space or choose another backup folder, then retry.                 |
| `sync.download_timeout`              | Download: the connection timed out, retried {attempts} times.                                                                                                       |
| `sync.size_mismatch`                 | Verify: the size differs from iCloud's, so the file was not written.                                                                                                |
| `sync.already_running`               | A sync is already running for this account.                                                                                                                         |
| `sync.not_running`                   | No sync is running for this account.                                                                                                                                |
| `sync.too_soon`                      | Apple asked to slow down. Wait {minutes} minutes before syncing this account again; trying sooner only makes the wait longer.                                       |
| `account.needs_reauth`               | Sign in to Apple again before this account can sync.                                                                                                                |
| `account.disabled`                   | This account is turned off. Turn it on first.                                                                                                                       |
| `free_space.not_owner`               | Only the owner, {owner}, can free iCloud space; the photos stay in the vault.                                                                                       |
| `free_space.mirror_mode`             | Not in mirror mode: photos taken out of iCloud would be deleted from the vault too.                                                                                 |
| `account.no_session`                 | No Apple sign-in is kept for this account. Sign in to Apple again.                                                                                                  |
| `account.remove_confirmation`        | Type the account's name to confirm.                                                                                                                                 |
| `account.owner_is_not_viewer`        | The owner sees the account already.                                                                                                                                 |
| `access.self_grant_forbidden`        | You can't give yourself access to an iCloud account. Its owner can share it with you.                                                                               |
| `account.mirror_unconfirmed`         | Confirm turning on mirror mode: photos deleted in iCloud will then be deleted here too.                                                                             |
| `account.freeing_space`              | This account is freeing up iCloud storage. Turn on mirror mode once that has finished.                                                                              |
| `account.nothing_held`               | Nothing is waiting for a decision on this account.                                                                                                                  |
| `account.folder_moving`              | This account's folders are moving. It syncs again when they are in their new place.                                                                                 |
| `folder.not_empty`                   | This folder already exists and is not empty. Choose a new or empty folder.                                                                                          |
| `folder.unchanged`                   | The account already uses this folder.                                                                                                                               |
| `folder.nothing_to_retry`            | No move of this account's folders failed, so there is nothing to try again.                                                                                         |
| `upgrade.folders_moving`             | An iCloud account's folders are moving. Try again in a minute.                                                                                                      |
| `shared_albums.needs_account_folder` | Shared albums are kept only in an account folder. Move this account's folders into one to sync them. (`sharedAlbums.blocked`, [shared-albums.md](shared-albums.md)) |
| `shared_album.sync_failed`           | The last sync could not read this shared album. The next one tries again. (a shared album's `error`)                                                                |

Every one is the server's.

The bodies of the notification `account.folder_move_failed`, by
`reason.code` (args `path`, `name`): `target_exists` "{path} already exists
and is not this account's folder, so nothing moved. The account syncs in its
old place. Rename or move that folder, or choose another account folder.";
`cross_device` "The folders are not on the same volume, so they cannot just
be renamed. Nothing moved; the account syncs in its old place. Choose an
account folder on the same volume as the photos."; `symlink` "There is a
symbolic link on the path ({path}), so the real place is not certain. Nothing
moved; the account syncs in its old place. Use the real path for the account
folder."; `name_taken` "The old folder already holds {name}, the name the
move needs, so nothing moved. The account syncs in its old place. Rename that
entry, or choose another account folder."; `source_missing` "{path} is not
there, so nothing moved. Check that its volume is mounted, then try again.";
`target_in_use` "{path} overlaps another account's folders, so nothing moved.
The account syncs in its old place. Choose another account folder."; `io`
(and any other) "The file system refused a step of the move, so nothing moved. The
account syncs in its old place. Try again, or choose another account
folder."; stuck "Moving the folders stopped half way and could not be undone.
The account does not sync until its folders are put right; see the account's
page."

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
| `deletions.confirm` (`detail.what: 'shared_album'`)   | a shared album's held items confirmed ([shared-albums.md](shared-albums.md)) | {actor} let the items held in a shared album of an iCloud account go to the trash.                  |
| `deletions.dismiss` (`detail.what: 'shared_album'`)   | a shared album's held items kept                                             | {actor} kept the items held in a shared album of an iCloud account.                                 |
| `access.grant`                                        | a viewer added                                                               | {actor} gave {target} access to an iCloud account.                                                  |
| `access.grant` (`detail.role: 'owner'`)               | another owner                                                                | {actor} made {target} the owner of an iCloud account.                                               |
| `access.self_grant`                                   | an administrator added themself (older entries only)                         | {actor} gave themself access to an iCloud account.                                                  |
| `access.revoke`                                       | a viewer removed                                                             | {actor} removed the access of {target} to an iCloud account.                                        |
| `access.files_grant`                                  | a viewer may see the files too                                               | {actor} let {target} see the files of an iCloud account.                                            |
| `access.files_revoke`                                 | a viewer sees the photos only again                                          | {actor} stopped {target} seeing the files of an iCloud account.                                     |
| `access.revoke` (`detail.reason: 'self_grant'`)       | taken back by the update                                                     | The update removed the access {target} had given themself to an iCloud account.                     |
| `access.files_revoke` (`detail.reason: 'self_grant'`) | taken back by the update                                                     | The update stopped {target} seeing the files of an iCloud account, which they had let themself see. |
| `files.enable`, `files.disable`, `files.update`       | the backup of files ([files.md](files.md))                                   | see [files.md](files.md)                                                                            |
| `account.folder_move`                                 | the account's folders moved (actor: the system)                              | {actor} moved the folders of {target} to {folder}.                                                  |
| `account.folder_move_failed`                          | they did not move, or stopped half way (`detail.reason`, `detail.stuck`)     | The folders of {target} did not move to {folder}.                                                   |

Starting, pausing and cancelling a sync and retrying failures are not
audited (the sync history records runs).
