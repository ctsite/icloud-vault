# Files: the backup of iCloud Drive

What the "Files" pages read and do: the drives people may see, browsing
their folders, an item's details, previews and downloads, ZIP archives of
a selection, removing from the vault, the files' own trash and review of
what left iCloud, and each account's files settings. Conventions, errors
and the event stream are in [../api.md](../api.md). Types:
`src/api/model/files.ts`; calls: `src/api/files.ts`; mock:
`src/mocks/areas/files.ts`.

The vault works for files as it does for photos ([trash.md](trash.md)):

- Sync only reads iCloud Drive. The website never uploads, renames, moves,
  creates or shares anything there.
- A file the vault backed up stays in the vault when it is deleted in
  iCloud: in its folder, at its last known path, looking like any other
  file. Only its details say where it is stored ("In the vault and iCloud",
  "Only in the vault"). It is never called deleted.
- What people do not want any more they remove from the vault: it goes to
  the files' own trash for the trash period (`trashDays`, the account's,
  30 by default), can be restored meanwhile, and is then deleted from the
  NAS.
- When a file's content changes in iCloud, the vault downloads the new one
  and keeps the one before for 30 days (`versions` in the details).
- An account in mirror mode ([accounts.md](accounts.md), `policy.mode`)
  follows iCloud for files as for photos: what left iCloud after mirror mode
  was turned on goes to the trash `mirrorAfterDays` later. When unusually
  many files would go at once (the photos' rule), it waits for a decision
  instead ("Mirror mode: held files", below).
- Freeing iCloud space ([free-space.md](free-space.md)) is for photos only.

Files have a trash and a review of what left iCloud of their own, separate
from the photos'; each covers every drive the user sees, every row naming
its account.

## Who sees what

Files are shared per iCloud account, like photos, but on their own: a
user sees an account's files when they

- own the account, or
- are a viewer of the account **with files** (`files: true`, see
  [accounts.md](accounts.md), "Who can see it").

A viewer who sees only the photos does not see the files, also once the
owner turns the backup of files on. Administrators, the super administrator
included (**changed** 2026-12-04), see no files of accounts they were not
given, and cannot give themselves access.

Everything below answers as if the item did not exist (`404 not_found`)
for an account whose files the user does not see: folders, items, their
content, previews, ZIP archives and their estimates, removing, the trash,
what left iCloud, search and its suggestions. A list naming such an account
leaves it out. The same holds for what reaches people elsewhere:

- the stream's `files.changed` goes only to those who see the account's
  files;
- a sync failure of a file has an empty `fileName` and a null `detail` for
  anyone else ([accounts.md](accounts.md));
- `sync.progress` carries `files` (below) only to those who see the files,
  and its `currentFile` never names a file of the drive;
- integrations: API tokens need the scope `drive:read`, and `file.*` events
  reach a webhook or a pull only while its creator sees the account's files
  ([integrations.md](integrations.md)).

API tokens with `drive:read` may call every `GET` below and the archive
routes; removing, restoring, clearing and the settings are for web
sessions (`403 auth.token_not_accepted` for tokens).

## Items

Ids are opaque strings. An item's id stays the same while iCloud keeps the
item (renamed or moved within the same app's folder or the user's own
drive); an item moved to another app's folder may come back with a new id.

An item in iCloud Drive's Recently Deleted stays where it was here, with
`inIcloud: false` (`icloudState: 'recently_deleted'` in its details); what a
folder in Recently Deleted holds is taken to be there with it. Put back in
iCloud, it is in iCloud again; deleted from Recently Deleted for good, it
is `gone` and still in the vault.

```ts
FileItem = {
  id: string,
  accountId: string,
  kind: 'folder' | 'file',
  name: string,                    // as iCloud Drive shows it, with its extension
  extension: string | null,        // lower case, without the dot
  contentType: string | null,      // files: the media type the name suggests ('application/pdf'); folders: null
  appFolder: boolean,              // an app's own folder (Pages, Numbers, …), shown in the drive's top level
  size: number | null,             // files: bytes; folders: null
  itemCount: number | null,        // folders: items directly in it (not in the trash); files: null
  modifiedAt: string | null,
  createdAt: string | null,
  inIcloud: boolean,               // false: only in the vault (left iCloud)
  state: FileState,                // files: how far the backup is; folders: 'ready'
  preview: 'image' | 'pdf' | 'video' | 'audio' | 'text' | 'none',
  thumb: { url: string } | null    // a small image for the grid, when there is one
}

FileState =
  | 'ready'         // folders
  | 'pending'       // not downloaded yet (the first sync, a new file)
  | 'downloading'
  | 'verified'      // on the NAS, matched iCloud's checksum
  | 'downloaded'    // on the NAS, not checked against iCloud
  | 'failed'        // gave up after the retries (a sync failure says why)
  | 'skipped'       // left out by the account's rules (excluded name, over the size limit)
```

While a file is `pending` or `downloading` the website dims its icon and
shows its name and details as usual; it cannot be opened or downloaded
yet. An empty file (0 bytes) is `verified` without a download.

`preview` says what the preview shows:

| `preview` | Shown with                                                                        |
| --------- | --------------------------------------------------------------------------------- |
| `image`   | `GET …/view` (an image the browser can show; for HEIC and the like, a JPEG of it) |
| `pdf`     | `GET …/view` (the PDF; the website draws its pages, with page and zoom controls)  |
| `video`   | `GET …/view` (Range supported); the browser may still not play every codec        |
| `audio`   | `GET …/view` (Range supported)                                                    |
| `text`    | `GET …/text` (the first 1 MiB)                                                    |
| `none`    | nothing: the icon, name, kind and size, "Download" and "Info"                     |

A file not on the NAS yet has `preview: 'none'` until it is.

`thumb` is set for a file on the NAS that has Apple's preview image, and
for images and videos on the NAS when the service has its media tools (the
image is then made on the NAS the first time it is asked for); null
otherwise, and the website shows the kind's icon. A thumbnail that cannot
be made answers `404 not_found`, and the website falls back to the icon.
Its URL changes when the image does and is cached for good.

## Locations

`GET /files/locations` → `200 Locations`

```ts
Locations = {
  drives: DriveLocation[],         // by account name
  leftIcloud: { count: number },   // what "Recently deleted in iCloud" lists
  trash: { count: number }         // what the trash lists
}

DriveLocation = {
  accountId: string,
  name: string,                     // the account's name
  owner: UserSummary | null,
  state: DriveState,
  rootId: string | null,            // browse it with GET /files/folders/{rootId}; null while off or before the first listing
  fileCount: number,                // files in the vault (not in the trash)
  bytes: number,                    // their bytes on the NAS
  canManage: boolean                // may change the account's files settings (owner, administrators)
}

DriveState =
  | 'off'           // the backup of files is not turned on
  | 'first_sync'    // turned on, the first sync has not finished
  | 'ok'
  | 'needs_reauth'  // the account must sign in to Apple again; what was backed up stays browsable
  | 'unavailable'   // iCloud Drive cannot be read on the web for this account (Advanced Data Protection)
```

Lists the drives of the accounts whose files the user sees ("Who sees
what"), also those still `off` (the website shows them as not turned on,
not clickable; the owner and administrators get a way to the account's
"Files" tab). An account the user sees only the photos of is not listed.
The counts of `leftIcloud` and `trash` are over every listed drive.

## Browsing a folder

`GET /files/folders/{id}?sort=&order=&after=&limit=` → `200 FolderPage`

| Parameter | Meaning                                                                          |
| --------- | -------------------------------------------------------------------------------- |
| `sort`    | `name` (default), `modified`, `size`, `kind` (the extension, then the name)      |
| `order`   | `asc` (default for `name` and `kind`) or `desc` (default for `modified`, `size`) |
| `after`   | The `next` of the previous page                                                  |
| `limit`   | 1 to 500, default 200                                                            |

```ts
FolderPage = {
  folder: FileItem & { path: Crumb[] },   // path: from the drive's top level to the folder's parent
  items: FileItem[],
  next: string | null,
  total: number                            // items in the folder (not in the trash)
}
Crumb = { id: string, name: string }      // the top level's name is the account's name
```

Folders come before files, each in the chosen order; names compare the way
the Finder does (case and accents aside, numbers by value). The drive's top
level holds the user's own folders and files of iCloud Drive and each app's
folder (`appFolder: true`). Items in the trash are not listed; items that
left iCloud are, like any other. A file id, or a folder the user does not
see, is `404 not_found`; so is an unknown `after`.

An empty folder answers `items: []`; the website says that the folder's
content follows iCloud Drive and is changed in the Files app on a device.

## An item's details

`GET /files/items/{id}` → `200 FileDetail`

```ts
FileDetail = FileItem & {
  path: Crumb[],                    // from the top level to its parent
  account: { id, name },
  backupPath: string | null,        // where it is on the NAS: the files folder and the path in it
  icloudState: 'present' | 'recently_deleted' | 'gone',
  leftIcloudAt: string | null,
  icloudExpiresAt: string | null,   // in iCloud's Recently Deleted: when iCloud empties it from there
  checksum: 'matched' | 'unchecked' | null,   // files on the NAS: whether iCloud's checksum matched
  sha256: string | null,            // hex, of the file on the NAS
  trashedAt: string | null,         // in the trash (also when a folder above it was removed)
  trashedBy: UserSummary | null,    // null for mirror mode
  purgeAt: string | null,
  versions: FileVersion[],          // earlier contents kept after a change in iCloud, newest first
  contentUrl: string | null,        // GET it to download (null while not on the NAS)
  viewUrl: string | null,           // for `preview` image, pdf, video, audio
  textUrl: string | null,           // for `preview` text
  canRemove: boolean                // the account's owner (only)
}

FileVersion = {
  id: string,
  size: number,
  modifiedAt: string | null,        // as iCloud said for that content
  replacedAt: string,               // when the newer content arrived
  purgeAt: string,                  // replacedAt + 30 days
  url: string                       // GET it to download that content
}
```

The info panel shows the location (`path`), modified and created times,
the iCloud account, where it is stored (`inIcloud`: "In the vault and
iCloud" or "Only in the vault", a plain fact), the checksum and
`backupPath` ("Location in the backup folder").

## Content, previews, text

| Endpoint                                     | Answer                                                                                                                                    |
| -------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------- |
| `GET /files/items/{id}/content`              | The file as an attachment (`Content-Disposition: attachment`), `Range` supported                                                          |
| `GET /files/items/{id}/versions/{versionId}` | An earlier content, as an attachment named like the file                                                                                  |
| `GET /files/items/{id}/view?v=`              | Inline, for `preview` `image`, `pdf`, `video`, `audio`: the file itself, or a JPEG of an image the browser cannot show; `Range` supported |
| `GET /files/items/{id}/thumb?v=`             | The `thumb` image                                                                                                                         |
| `GET /files/items/{id}/text`                 | `200 { text: string, truncated: boolean, size: number }`: the first 1 MiB as UTF-8 (invalid bytes replaced)                               |

- Every answer carries `X-Content-Type-Options: nosniff`. `view` only ever
  sends PDF, images (JPEG, PNG, GIF, WebP), video and audio types, under
  their own media type; HTML, SVG, XML and anything else are never sent
  inline. `content` is always an attachment.
- `view` and `text` of a file whose `preview` does not fit answer `409
files.no_preview`; a file not on the NAS (yet) answers `404 not_found`.
- `content`, `view`, and the versions are cached `private,
max-age=31536000, immutable` (their URLs carry the content's version);
  `text` `private, no-cache`.
- Like every answer, `view` carries `X-Frame-Options: DENY` and
  `frame-ancestors 'none'`, and the website's policy has `object-src
'none'`: a PDF is never shown in a frame or an object. The website
  fetches it and draws its pages itself (PDF.js, loaded only for PDFs).

## Archives (ZIP)

Selected items, or a whole folder ("Download this folder (ZIP)"), as one
ZIP streamed as it is made, keeping the folder structure.

`POST /files/zip/estimate` body `{ ids: string[] }` (1 to 1,000) →
`200 ZipEstimate`

```ts
ZipEstimate = {
  files: number, // files the archive will hold (inside folders too)
  folders: number, // folders among the chosen items, and inside them
  bytes: number,
  missing: number, // files not on the NAS yet: left out
  confirmRequired: boolean, // over 2 GB or 1,000 files: ask first
}
```

`POST /files/zip` body `{ ids: string[], confirm?: boolean }` →
`201 { url, filename, expiresAt }`: a URL valid for 10 minutes, for the
user (or token) who asked only; the website navigates to it and the
browser saves the archive as it arrives. `GET {url}` → `200
application/zip` as an attachment, `404 not_found` once expired.

- Over 2 GB or 1,000 files without `confirm: true`: `409 files.zip_large`
  with `args` `{ count, sizeBytes }`. The website then asks as designed
  (streamed while it is made, an interruption means starting over, the
  folders are kept) and sends `confirm: true`; "Download only the chosen
  items" goes back to choosing.
- The archive's paths are relative to the folder the chosen items are in
  (a chosen folder is its top folder). Names repeated case aside get " (2)".
  Files not on the NAS are left out, as are items the user no longer sees
  when the archive is written. Items in the trash are never included.
- The filename: the folder's name for one chosen folder, else the name of
  the folder the items are in, with `.zip`.
- `404 not_found` when an id is unknown or not visible; `422
validation.failed` for an empty or too long list. The same limits on
  archives running at once apply as for photos (`429`).

## Removing from the vault

The confirmation shows how many items go, with what is inside folders, and
which of them are only in the vault:

`POST /files/remove/preview` body `{ ids: string[] }` (1 to 10,000) →
`200 RemovePreview`

```ts
RemovePreview = {
  items: number,            // the chosen items
  folders: number,          // of those, folders
  nested: number,           // items inside the chosen folders
  bytes: number,            // on the NAS, everything included
  vaultOnly: number,        // files among all of them that are only in the vault
  vaultOnlyNames: string[]  // up to 3 of their names
}
```

`POST /files/remove` body `{ ids: string[] }` (1 to 10,000) → `200 {
removed, nested, vaultOnly }`

- Each chosen item goes to the trash as one row; a folder takes everything
  in it along (one row, restored as a whole). Items already in the trash
  stay as they are. Nothing changes in iCloud; the files stay on the NAS
  until they are cleared.
- `403 files.remove_forbidden` when any item's account is one the user may
  not change (only its owner may); nothing is
  removed. `404 not_found` and `422 validation.failed` as for archives.

Event: `files.changed` `{ reason: 'removed' }`. Audit: `files.trash`.

## The trash

`GET /files/trash?accounts=&after=&limit=` → `200 TrashPage`, the most
recently removed first:

```ts
TrashPage = {
  items: TrashRow[],
  next: string | null,
  total: number,
  trashDays: number            // as the vault summary's: the shortest period of the user's own accounts
}

TrashRow = FileItem & {
  originalPath: Crumb[],       // where it was, from the top level to its parent
  trashedAt: string,
  trashedBy: UserSummary | null,   // null: the account's mirror mode
  purgeAt: string,
  nested: number,              // folders: items inside
  bytes: number                // everything included
}
```

`accounts` (comma-separated) narrows it; the page takes `?account=<id>` for
that and offers an account filter when the user sees two drives or more.
Rows are what was removed (a folder is one row); its days left are the
whole calendar days until the day of `purgeAt` (7 or fewer: a warning
label).

| Request                     | Body                      | Answer             |
| --------------------------- | ------------------------- | ------------------ |
| `POST /files/trash/restore` | `{ ids }` (1 to 10,000)   | `200 { restored }` |
| `POST /files/trash/purge`   | `{ ids }` (1 to 10,000)   | `200 { purged }`   |
| `POST /files/trash/empty`   | `{ accounts?: string[] }` | `200 { purged }`   |

- **Restore** puts each row back where it was, a folder with everything in
  it. When its folder is no longer there in the vault, it comes back too.
  Rows not in the trash are skipped.
- **Clear now** and **empty** delete the files from the NAS (and their
  kept versions); `purged` counts rows. An account that is syncing answers
  `409 sync.already_running`. Without `accounts`, empty covers every
  account the user may clear.
- `403 files.trash_forbidden` (only the account's owner and the super
  administrator), `404 not_found`, `422 validation.failed`.
- Items whose `purgeAt` passed are deleted by the service (the last step of
  a sync, or within the hour), also while the backup of files is turned off.
- What was cleared stays out of the vault, also while it is still in
  iCloud. A folder cleared while still in iCloud comes back when iCloud
  adds something to it, holding only what is new (made again on the NAS).

Events: `files.changed` `{ reason: 'restored' | 'purged' }`. Audit:
`files.restore`, `files.purge` (`detail.reason`: `now`, `empty`,
`expired`).

## Recently deleted in iCloud

`GET /files/left-icloud?accounts=&days=&after=&limit=` → `200 { items:
LeftRow[], next: string | null }`, the most recent departures first.

```ts
LeftRow = FileItem & {
  path: Crumb[],          // where it is (its last known place in iCloud Drive)
  leftIcloudAt: string,
  nested: number          // folders: items inside that left with it
}
```

The files and folders that left iCloud in the last `days` (1 to 90,
default 30) and are still in the vault (not in the trash). A folder that
left iCloud with its content is one row. The page says that only the last
30 days are listed and that older ones stay in the vault in their folders.
Chosen rows are removed with `POST /files/remove`; whatever is left stays
for good. No count of these is shown anywhere but the location menu.

## Search

`GET /files/search?q=&accounts=&after=&limit=` → `200 { items: SearchRow[],
total: number, next: string | null }`

```ts
SearchRow = FileItem & { path: Crumb[] }
```

Each word of `q` must match the start of a word of an item's name or of
the names of the folders it is in (case and accents aside). Files and
folders, not in the trash, of the drives the user sees; most recently
modified first. `limit` 1 to 200, default 50. Photos keep their own search
([library.md](library.md), "Search scope").

## An account's files settings

The "Files" tab of an account and the four steps that turn the backup on.
The account's owner and administrators (`canManage`); viewers with files
read it, others get `404 not_found`.

`GET /accounts/{id}/files` → `200 FilesSettings`

```ts
FilesSettings = {
  enabled: boolean,
  state: DriveState,
  folder: string | null,          // the files folder: the account folder's files/ (also while off); null: the older layout, never turned on
  defaultFolder: string,          // the account folder's files/; the older layout: `<photos folder>-files` beside the photos folder
  folderFixed: boolean,           // (addition 2026-12-04) the account folder's: nothing to choose
  selection: FilesSelection,
  figures: {
    files: number, bytes: number,          // in the vault, not in the trash
    onlyInVault: number, onlyInVaultBytes: number,
    trash: number
  },
  lastSyncAt: string | null,      // the last sync that read the drive
  firstSyncAt: string | null,     // when the first sync finished
  canManage: boolean,
  held: { count: number, heldAt: string } | null   // mirror mode: files waiting for a decision
}

FilesSelection = {
  folders: string[] | null,       // keys of the top-level folders to back up; null: every one
  newFolders: boolean,            // top-level folders iCloud makes after this choice are backed up too
  exclude: string[],              // name patterns (`*` any text), case aside; matching items are skipped
  maxFileBytes: number | null     // files larger are skipped; null: no limit
}
```

`PUT /accounts/{id}/files` body `FilesUpdate` → `200 FilesSettings`

```ts
FilesUpdate = {
  enabled: boolean,
  folder?: string,                // left out: defaultFolder (changed 2026-12-04: no longer required); another than `folder` is refused
  selection?: FilesSelectionUpdate,
  startSync?: boolean             // with enabled: start a sync now (the last step's "Start the first sync")
}

FilesSelectionUpdate = FilesSelection, except `folders?: string[] | null`   // left out: the folders stay as they are
```

- Nothing is downloaded before the backup is turned on. Turning it on
  with `startSync: true` starts a sync of the account (`sync.progress` as
  usual), which reads the drive after the photos; otherwise the next
  scheduled sync does. Later syncs follow the account's schedule.
- The folder (**changed** 2026-12-04): an account with an account folder
  ([accounts.md](accounts.md), "The account folder") keeps its files in the
  account folder's `files/`; there is nothing to choose, and turning the
  backup on needs no `folder` (the first-time flow has no folder step). An
  account of the older layout, until its folders move, gets
  `<photos folder>-files` when none is sent, or the folder sent: an absolute
  path inside an allowed backup root, not overlapping another account's
  folders. Either way it cannot change once set (`422` `fields.folder.code`
  `files.folder_fixed`); moving it means moving the account folder
  (`PUT /accounts/{id}/folder`). While the account's folders move, the
  answer is `409 account.folder_moving`.
- Turning it off stops reading the drive; what the vault holds stays,
  browsable, and is still cleared from the trash on time.
- Changing the folders (`selection.folders` other than they are) is for
  those who see the account's files: an administrator who doesn't (neither
  the owner nor a viewer of the files) gets `403 auth.forbidden`. Nobody
  gives themself access ([accounts.md](accounts.md), "Nobody gives themself
  access"): the owner, or another administrator, makes them a viewer with
  the files first (`PUT /accounts/{id}/viewers/{userId}` with
  `files: true`). They may change the rest of the selection: the folders
  left out, or sent as they are, stay (the website leaves them out unless
  they changed).
- Errors: `422 validation.failed` with `folder`: a `backup.*` code of the
  folder check, as for the photos folder ([link.md](link.md); `backup.in_use`
  when it overlaps another backup), or `files.folder_fixed`;
  `selection.exclude`: `value.invalid` (over 100 patterns or one over 200
  characters); `selection.maxFileBytes`: `range.invalid`. `403
auth.forbidden` (viewers), `404 not_found`.
- Audit: `files.enable`, `files.disable`, `files.update` (detail: what
  changed). Event: `account.updated`.

`GET /accounts/{id}/files/estimate` → `200 FilesEstimate`: the drive's top
level as iCloud has it now, for choosing the folders (the third step) and
the figures of the last step. It asks iCloud, so it takes a few seconds.

```ts
FilesEstimate = {
  foldersHidden: boolean,         // true for an administrator who does not see the account's files: `folders` is empty, the totals stay
  folders: {
    key: string,                  // what FilesSelection.folders takes
    name: string,
    appFolder: boolean,           // an app's own folder
    items: number | null,         // files inside, when iCloud says
    bytes: number | null
  }[],                            // by name
  looseFiles: { count: number, bytes: number },   // files directly in the top level (always backed up)
  total: { items: number | null, bytes: number | null },
  approximate: true,              // iCloud's sizes include its previews
  freeBytes: number | null        // free on the disk of the folder (or the default folder)
}
```

The names of the top-level folders are the account's files: an
administrator who manages the account without seeing its files gets the
totals only (`foldersHidden: true`). An app's folder's figures leave out
what is in iCloud's Recently Deleted.

Errors: `409 sync.already_running` (a sync of the account is using its
Apple session; try once it ends), `409 account.needs_reauth`, `409
files.unavailable` (iCloud Drive cannot be read on the web: Advanced Data
Protection), `503 files.icloud_busy` with `args.retryAfterSeconds` (iCloud
throttled the request), `403 auth.forbidden` (viewers), `404 not_found`.

### Mirror mode: held files

When a sync in mirror mode finds unusually many files due to go to the
trash at once (the photos' rule, the account's `options.mass_deletion`),
nothing goes. `held` says how many and since when; the owner and the
administrators get the notification `files.deletions_held` ("{account} is
on hold", "{count} files were deleted in iCloud at once, so mirror mode
paused until you decide."); the event `account.deletions_held` carries
`what: 'files'` ([integrations.md](integrations.md)); `GET /attention`
lists the account among the held ones.

| Request                                  | Answer                                                                        |
| ---------------------------------------- | ----------------------------------------------------------------------------- |
| `POST /accounts/{id}/files/held/confirm` | `200 FilesSettings`: the held files go to the files' trash                    |
| `POST /accounts/{id}/files/held/keep`    | `200 FilesSettings`: they stay for good (until back in iCloud and gone again) |

Administrators and the owner. Errors: `409 account.nothing_held`, `403
auth.forbidden` (viewers), `404 not_found`. Audited as `deletions.confirm`
("{actor} let the files held for an iCloud account go to the trash.") or
`deletions.dismiss` ("{actor} kept the files held for an iCloud account.")
with `detail.what: 'files'`. The hold also ends by
itself when nothing is due any more, and when the account goes back to
vault mode.

## What other pages carry

- `GET /accounts` and `GET /accounts/{id}`: `files`, and `fileViewers`
  ([accounts.md](accounts.md)).
- `GET /vault/summary`: `files: { onlyInVaultCount, onlyInVaultBytes,
trashCount }` over the user's own accounts ([../api.md](../api.md)).
- `GET /storage`: the photos, files and cache bytes apart
  ([overview.md](overview.md)).
- `SyncProgress.files` and `SyncRun.counts.files`
  ([accounts.md](accounts.md)).

## Errors

| Code                     | Status | Message                                                                                     | `args`               |
| ------------------------ | ------ | ------------------------------------------------------------------------------------------- | -------------------- |
| `files.remove_forbidden` | 403    | Only the account's owner can remove its files from the vault.                               |                      |
| `files.trash_forbidden`  | 403    | Only the account's owner can restore or clear its files in the trash.                       |                      |
| `files.zip_large`        | 409    | This archive holds {count} files, {sizeBytes} in all. Confirm to download it.               | `count`, `sizeBytes` |
| `files.no_preview`       | 409    | This kind of file can't be previewed on the website.                                        |                      |
| `files.unavailable`      | 409    | iCloud Drive can't be read on the web for this account. Advanced Data Protection may be on. |                      |
| `files.icloud_busy`      | 503    | iCloud is busy. Try again in a few minutes.                                                 | `retryAfterSeconds`  |
| `files.folder_fixed`     | field  | The files folder can't be changed once it is set.                                           |                      |

## Events

`files.changed` `{ accountId, reason: 'synced' | 'removed' | 'restored' |
'purged' }`, to those who see the account's files: a sync changed the
drive's content, or someone removed, restored or cleared files. The files
pages reload what they show (the folder, the trash, the locations).

## Audit log

One entry per account and action (`target: account`; `detail: { count,
reason?, items }`, `items` the first 100 ids).

| Action          | `detail.reason`         | Message                                                                              |
| --------------- | ----------------------- | ------------------------------------------------------------------------------------ |
| `files.enable`  |                         | {actor} turned on the backup of files for an iCloud account.                         |
| `files.disable` |                         | {actor} turned off the backup of files for an iCloud account.                        |
| `files.update`  |                         | {actor} changed the files settings of an iCloud account.                             |
| `files.trash`   | `removed`               | {actor} removed {count} files of {account} from the vault.                           |
| `files.restore` |                         | {actor} restored {count} files of {account} from the trash.                          |
| `files.purge`   | `now`, `empty`          | {actor} cleared {count} files of {account} from the trash.                           |
| `files.purge`   | `expired` (the service) | {count} files of {account} were deleted from the NAS after {days} days in the trash. |

The singular forms read "{count} file" (and "was deleted"). Mirror mode's
moves to the trash are not audited one by one (as for photos).
