# The administration overview

What `/admin` shows, for administrators and the super administrator. Most of
it comes from endpoints described elsewhere:

| Part                                  | Source                                                                                                                                                                     |
| ------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| The summary line and the backup cards | `GET /accounts?scope=manage` ([../api.md](../api.md)), live through `sync.progress`; each account's backup health is its `backupHealth` ([accounts.md](accounts.md))       |
| Needs attention                       | `GET /notifications?filter=needs_action`: the items that need action, with their title, body and link; and every account `GET /attention` lists that none of them is about |
| Retry (an account that stopped)       | `POST /accounts/{id}/sync` ([accounts.md](accounts.md))                                                                                                                    |
| Vault                                 | `GET /vault/summary` (the signed-in user's own accounts)                                                                                                                   |
| New version                           | `GET /attention` (`update`), and the updates endpoints ([updates.md](updates.md))                                                                                          |
| Storage                               | `GET /storage` (below)                                                                                                                                                     |
| Recent activity                       | `GET /activity` (below)                                                                                                                                                    |

Both endpoints below are the server's, for administrators; others get `403
auth.forbidden`. Types: `src/api/model/overview.ts`; mock:
`src/mocks/areas/overview.ts`.

**Needs attention.** An account can need sign-in or have stopped without a
notification that asks for action: one that stopped before any
administrator existed, or one whose notice was read. `GET /attention` still
lists it, so the overview adds each such account, worded as its
notification would be ("{account} needs sign-in", "{account} stopped after
repeated failures") and leading to the account. Likewise `GET /attention`
lists in `storage` (addition 2026-12-16) each disk expected to be full
within 7 days, for administrators, also once its `storage.running_low`
notification was read.

## Storage

`GET /storage` → `200 StorageSummary`

```ts
StorageSummary = {
  roots: {
    path: string,            // an allowed backup root
    totalBytes: number,      // its disk
    freeBytes: number,
    accounts: { id, name, usedBytes, photosBytes, filesBytes, disabled: boolean }[]   // accounts with folders under it
  }[],
  cache: { path: string, usedBytes: number },  // thumbnails and previews
  totals: { photosBytes: number, filesBytes: number, cacheBytes: number },  // addition
  disks: StorageDisk[]       // (addition 2026-12-16) every disk, with the capacity forecast
}

StorageDisk = {
  paths: { path: string, role: 'root' | 'account_folder' | 'cache' | 'data' }[],
  totalBytes: number, freeBytes: number, usedBytes: number,   // the disk's own figures
  photosBytes: number,        // photos folders on it
  sharedAlbumsBytes: number,  // shared-albums folders on it
  filesBytes: number,         // files folders (iCloud Drive) on it
  cacheBytes: number,         // thumbnails and previews, when the cache is on it
  otherBytes: number,         // usedBytes less the four above, never below 0
  trashBytes: number,         // of the four: what emptying the trash would free here
  forecast: StorageForecast,
  state: 'full' | 'urgent' | 'low' | 'ok',
  fullAccounts: { id, name }[],   // accounts whose sync stopped because a disk was full
  accounts: StorageDiskAccount[]  // accounts with a folder or cached files on it
}

StorageForecast = {
  state: 'estimate' | 'insufficient' | 'no_growth',
  days: number | null,              // estimate: whole days until full
  daysUntilEstimate: number | null, // insufficient: days until there is one
  dailyBytes: number | null,        // the average daily growth; zero or less with no_growth; null while insufficient
  basisDays: number                 // the days averaged over, 1 to 30
}

StorageDiskAccount = {
  id, name, disabled: boolean,
  photosBytes: number, sharedAlbumsBytes: number, filesBytes: number, cacheBytes: number,  // on this disk
  usedBytes: number,     // the four together
  growthBytes: number,   // added less removed over the last 30 days
  growth: number[]       // 30 values, oldest first: the growth up to the end of each day (the last is growthBytes)
}
```

An account's `usedBytes` under a root is `photosBytes` (its photos folder:
the account folder's `photos/`, [accounts.md](accounts.md), "The account
folder") plus `filesBytes` (its files folder, `files/`,
[files.md](files.md)), each counted under the root it lies in. `totals` (addition) splits everything in three
for the overview's bar: photos, files, and the cache's thumbnails and
previews.

**Where the figures come from.** Every figure of the vault's files (the
accounts', `cache.usedBytes`, `totals` and the disks' kinds) is the sum of
the sizes the catalog records for the files it wrote, not a walk of the
folders; **changed** 2026-12-16 for `cache.usedBytes`, which was the size of
the cache folder. Face crops and the renditions of iCloud Drive files are
not recorded, so they count as other data. Hidden photos count like any
other. A file removed behind the server's back still counts, also once a
check finds it missing, until it is written again or removed from the
vault.

**Disks** (addition 2026-12-16). The backup roots, the accounts' folders
outside the roots or on a disk of their own below one (by the account
folder, or the folder itself in the older layout), the cache and the data
folder are grouped by the disk they are on. A folder that does not exist
yet counts on the disk of its nearest existing parent. Each kind is counted on the disk of its folder: the photos in the
photos folder, the shared albums in the shared-albums folder, the files in
the files folder; an account without a folder of its own for shared albums
or files (the older layout) has them counted with its photos. Thumbnails and
previews are counted where the cache is. The trash is counted the same way,
by kind; it is part of the four kinds, not added to them. `state` is `full`
while an account's last sync stopped because a disk was full (the server
does not know which, so it is the disk with the least free of those the
account writes to), `urgent` under 7 days, `low` under 30 days or 5 % free,
else `ok`. The vault summary's disks (`GET /vault/summary` → `space`,
[../api.md](../api.md)) carry the same `state` for everyone who sees an
account on the disk, without the share free, as the owners' notice of a
disk running low. The disks come in the order of their first path: roots,
account folders, the cache, the data folder.

**Forecast.** Every day the server records, per account and kind, the bytes
its files added and removed (files written, written again, removed from the
vault, emptied from the trash, deleted along with iCloud, Drive files
replaced or removed, thumbnails made and dropped). The forecast averages
the last 30 days of a disk's net growth and divides its free space by it,
rounded down. It needs 7 days of records: before that it is `insufficient`,
counted from the day the server started recording (when it was upgraded:
the files written in the 30 days before count from the day they were
written, so an estimate can come at once) or from the day the disk's oldest
account was linked, whichever is later. If the average is zero or less it
is `no_growth`. The days are a figure, not a sentence; the website words
them. A large first sync is part of the average, so a new account makes the
estimate short for up to 30 days; that is intended, as that is how fast
the disk was filling. Records older than 400 days are dropped once a day.

**Running low.** After each sync and every 15 minutes the server looks at
every disk and sends `storage.running_low` ([../api.md](../api.md),
"Notifications") the first time a disk is expected to be full within 30
days or has less than 5 % free, and again within 7 days; each threshold
once per disk until the disk is clearly back above it (36 days and 6 % free;
9 days), as the disk's paths are remembered across restarts. Administrators
receive the full figures; each owner of an account with a folder on the
disk who is not an administrator receives one notice with only their
accounts and the paths they are shown on the vault page, and without the
share free (change 2026-12-16), which with the free bytes would give the
disk's size and how much is used on it. The one for 7
days asks for action; it is marked read when the disk has room again.

The website marks a root whose disk has less than 5 % free. A disk the
server cannot read has `totalBytes` and `freeBytes` 0: the website then says
its free space can't be read and draws no bar; it is left out of `disks`.

## Recent activity

`GET /activity?limit=10` → `200 { items: ActivityItem[] }` (1 to 50), newest
first: what happened to the backups and changes people made to access. The
audit log ([audit.md](audit.md)) keeps the full record; this is the short
version for the overview. As the server lists it:

- each account's recent runs that succeeded or failed (not dry runs, not
  cancelled or interrupted ones);
- "started its first sync" only while that first sync runs;
- viewers added by someone (`access.grant` with the viewer role, not
  another owner; older logs also hold administrators adding themselves,
  `access.self_grant`, which are left out).

People are named by their **user names** (`ming`, not "Ming Wang"), as the
server writes them; accounts by their names.

```ts
ActivityItem = {
  id,
  at: string,
  tone: 'ok' | 'sync' | 'neutral' | 'err', // the dot beside it
  message: string, // English message key
  args: Record<string, unknown>,
  accountId: string | null,
}
```

| Message                                                      | `args`                        |
| ------------------------------------------------------------ | ----------------------------- |
| {account} finished syncing: {added} added, {updated} updated | `account`, `added`, `updated` |
| {account} started its first sync                             | `account`                     |
| {account} failed to sync: not enough disk space              | `account`                     |
| {account} failed to sync                                     | `account`                     |
| {actor} made {target} a viewer of {account}                  | `actor`, `target`, `account`  |
