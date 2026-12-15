# Shared albums

iCloud's Shared Albums (not the iCloud Shared Library, [albums.md](albums.md)):
albums an account shares with other people, and albums other people share
with it. The vault keeps both, apart from the photo library, as their own
section of the album list. Conventions, errors and events are in
[../api.md](../api.md); their items are listed through the list endpoints of
[library.md](library.md) with the parameters below, and an item opens in the
viewer ([viewer.md](viewer.md)) like any other.

The server has everything on this page (OpenAPI: the `library` tag); the
website's types and calls are in `src/api/shared-albums.ts`, its mock in
`src/mocks/areas/shared-albums.ts`.

## What is kept

- **Both kinds.** iCloud has two kinds of shared album. The newer kind keeps
  the originals, with their place and time zone; the older kind keeps only
  reduced copies (photos 2048 pixels on the long edge, videos at 720p), and
  its file links last a few hours. `reduced` tells which: the website says
  "Reduced copy" where it shows the file's size and kind.
- **Both sides.** Albums the account shares (`owned: true`) and albums it
  subscribed to (`owned: false`, with `ownerName`).
- **Where.** Each album's files are in the account folder's
  `shared-albums/<album name>/` ([accounts.md](accounts.md), "The account
  folder"); `folder` on an album and `path` on an item say where, from the
  account folder. An account still on the older layout (no account folder)
  does not sync its shared albums until its folders move into one (the
  account's `sharedAlbums.blocked`, below).
- **Nothing leaves by itself.** An item removed from the album in iCloud
  stays in the vault. An album that is no longer shared with the account
  (its owner stopped sharing it or deleted it, or the account left it) stays
  with every item it had, and is marked as not shared now
  (`notSharedSince`; the website shows the "not shared now" mark on its card
  and page). If it is shared again, the mark goes and new items come again.
  Only "Follow iCloud's deletions" (below) or removing it (below) takes
  items out, to the vault's trash.
- **One card per album.** The same album in several accounts a user sees is
  kept once per account (each in its own folder), and shown as one card:
  `copies` lists every copy the user sees, `id` is the one that opens (one
  still shared, else the owner's, else the account linked first).

## Who sees what

- The shared albums of the accounts the user sees: those they own and those
  shared with them (viewer). Administrators who do not see an account's
  photos see none of its shared albums, names included; they manage the
  account's switch and decide its held deletions (below) without names.
- **API tokens see no shared album.** The list is empty, an album, its items
  and their files answer `404 not_found`, `sharedAlbums=true` lists nothing,
  and no integration event or webhook is sent for them
  ([integrations.md](integrations.md)).
- Hidden items are never in a shared album's lists.
- An album the user does not see, or that does not exist, answers
  `404 not_found` everywhere, also as a list parameter.

## The list

`GET /shared-albums?accounts=…` → `200 { items: SharedAlbum[] }`, the album
with the newest addition first. `accounts` (or `account`) narrows as on the
album list.

```ts
SharedAlbum = {
  id: string,                  // the copy that opens (any copy's id opens the album)
  accountId: string,           // that copy's account
  copies: { id: string, accountId: string }[],   // every copy the user sees, the opening one first
  name: string | null,         // as in iCloud
  owned: boolean,              // the opening copy's account shares it; else it subscribed
  ownerName: string | null,    // who shares it, when known
  notSharedSince: string | null,   // no copy the user sees is shared now; null while one is
  count: number,               // items in the vault (not in the trash)
  videos: number,
  lastAddedAt: string | null,
  firstDay: string | null,     // YYYY-MM-DD, capture days of its first and last items
  lastDay: string | null,
  covers: AlbumCover[],        // the newest items, up to five (albums.md)
  reduced: boolean             // the older kind: reduced copies
}
```

## An album

`GET /shared-albums/{id}` → `200 SharedAlbumDetail` (the copy asked for),
or `404 not_found`.

```ts
SharedAlbumDetail = SharedAlbum & {
  members: { name: string | null, owner: boolean, accepted: boolean, isAccount: boolean }[],
  allowContributions: boolean | null,   // subscribers may add items
  public: boolean | null,               // it has a public website in iCloud
  createdAt: string | null,             // made in iCloud
  folder: string | null,                // from the account folder: 'shared-albums/<folder>'
  batches: SharedBatch[],               // items added together, newest first
  error: Message | null,                // the last sync could not read it
  held: { since: string, count: number, whole: boolean } | null   // following deletions: what waits (below)
}

SharedBatch = {
  addedBy: string | null,   // who added them, when known
  byAccount: boolean,       // the account itself added them
  addedAt: string | null,
  count: number,
  after: string             // the cursor of the page that begins with the batch
}
```

`error` is `shared_album.sync_failed` ("The last sync could not read this
shared album. The next one tries again."); the rest of the account's sync
goes on.

## Its items

`GET /library/assets?sharedAlbum={id}&…` and `GET /library/buckets?sharedAlbum={id}&…`:
the items of that copy.

- Without `order`, newest addition first (`order=added`, **addition**);
  `order=taken` lists them by capture time. `after` from a batch opens the
  page that begins with it.
- The other filters apply as on every list. `area=trash` lists the copy's
  items in the vault's trash.
- Not with `album` or `library`: `422 validation.failed` (field
  `sharedAlbum`); not with `sharedAlbums` (field `sharedAlbums`).
- `around={id}` pages around an item of the album (the viewer opened from
  it), as on every list.

Shared album items are never in the timeline, the albums, the shared
library or the smart albums of the photo library. The vault's trash
(`area=trash` without these parameters) lists them with the rest
([trash.md](trash.md)).

## Search

Search has a part for shared albums: the lists with `q`, the filters and
`sharedAlbums=true` give the items of every shared album the user sees (one
copy of each album), by capture time ([library.md](library.md), "Search
scope"). The search page shows them as their own group, after the photos.
`sharedAlbums=true` cannot be combined with `album`, `library` or
`sharedAlbum` (`422 validation.failed`, field `sharedAlbums`). Suggestions
do not name shared albums yet.

## In the viewer

An item of a shared album has `sharedAlbum` in its detail
([viewer.md](viewer.md)); it is null for every other item.

```ts
SharedAlbumItem = {
  id: string,                   // the album's copy the item is in
  name: string | null,
  owned: boolean,
  ownerName: string | null,
  addedBy: string | null,       // who added it, when known
  addedByAccount: boolean,      // the account itself added it
  addedAt: string | null,
  batchCount: number,           // items added with it, itself included
  index: number | null,         // its place in the album, from 1
  total: number,                // the album's size
  reduced: boolean,             // its file is a reduced copy
  notSharedSince: string | null,
  otherAccountIds: string[],    // the user's other accounts that have it too
  path: string | null           // from the account folder: 'shared-albums/<album>/<file>'; null until written
}
```

## The account's settings

`GET /accounts/{id}` has `sharedAlbums` (**addition**), also for
administrators who do not see the account's photos (figures only, no
names):

```ts
SharedAlbumsSettings = {
  enabled: boolean,              // the switch (default on)
  follow: boolean,               // follow iCloud's deletions (default off)
  followSince: string | null,    // since when; null while off
  blocked: Message | null,       // on but not synced: 'shared_albums.needs_account_folder'
  albums: number, owned: number, subscribed: number,
  notShared: number,             // no longer shared with the account (their items stay)
  items: number,                 // their items in the vault (not in the trash)
  bytes: number,                 // their files in the account's shared-albums/ folder
  failing: number,               // albums the last sync could not read
  held: { id: string, name: string | null, since: string, count: number, whole: boolean }[],
  // name: null for those who do not see the account's photos
  health: BackupHealth,          // (addition 2026-12-15) their files' backup health, apart from the photos (accounts.md, "Backup health")
}
```

`blocked`: "Shared albums are kept only in an account folder. Move this
account's folders into one to sync them."

`PATCH /accounts/{id}` takes `sharedAlbums: boolean` (the switch) and
`sharedAlbumsFollow: boolean` ([accounts.md](accounts.md), "Changing an
account"), audited as `account.update`. Linking takes `sharedAlbums` too
([link.md](link.md), "Creating the account"; default on).

- **Off**: the account's shared albums are no longer synced. What was
  synced stays and is shown as before; turning it on again picks up what
  changed.
- **Following iCloud's deletions**: from `followSince` on, an item removed
  from a shared album in iCloud goes to the vault's trash (restorable for
  the trash period, then purged). It is not retroactive: what left before
  stays. Two cases wait for a person instead: an album no longer shared with
  the account (`whole: true`), and many items leaving one album at once.
  Each album waits on its own; the rest of the account syncs on.

## Deciding what waits

`POST /shared-albums/{id}/held/confirm` → `200 { removed: number, kept: 0 }`:
what the album holds back goes to the vault's trash (for a whole album,
every item it kept).

`POST /shared-albums/{id}/held/keep` → `200 { removed: 0, kept: number }`:
it stays in the vault for good (a whole album then stays, marked as not
shared now).

Those who manage the album's account: its owner and administrators (also
administrators who do not see its photos). Errors: `409 account.nothing_held`
(nothing waits), `403 auth.forbidden` (viewers), `404 not_found`.

The notification `shared_album.deletions_held` goes to the owner and the
administrators when an album starts waiting (needs action; link: the
account). It names no album, as administrators may not see it:

| Case               | Title                | Body                                                                                                        |
| ------------------ | -------------------- | ----------------------------------------------------------------------------------------------------------- |
| items left at once | {account} is on hold | {count} items left a shared album in iCloud at once, so they stay in the vault until you decide.            |
| the whole album    | {account} is on hold | A shared album is no longer shared with this account. Its {count} items stay in the vault until you decide. |

Audit: `deletions.confirm` and `deletions.dismiss` with `detail.what:
'shared_album'` (and `shared_album`, `kept`, `whole`): "{actor} let the
items held in a shared album of an iCloud account go to the trash." and
"{actor} kept the items held in a shared album of an iCloud account."

## Removing an album from the vault

`POST /shared-albums/{id}/remove` → `200 { removed: number, copies: number }`:
the items of every copy the user sees go to the vault's trash (each
account's trash period; iCloud is not touched). While the album is shared,
new items still come. The owner of every copy's account; if the user does
not own one of them, nothing is removed and the answer is
`403 library.remove_forbidden`. `404 not_found` for an album the user does
not see. `409 sync.already_running` when one of the accounts syncs: the
copies are removed one account at a time, so those before it may be in the
trash already; the website loads the album again, and asking again
finishes it. Audited per account as removing items ([trash.md](trash.md)).

## Messages

| Code                                 | Message                                                                                              |
| ------------------------------------ | ---------------------------------------------------------------------------------------------------- |
| `shared_albums.needs_account_folder` | Shared albums are kept only in an account folder. Move this account's folders into one to sync them. |
| `shared_album.sync_failed`           | The last sync could not read this shared album. The next one tries again.                            |

## Events

Nothing new: a sync's end sends `sync.finished` and the switch
`account.updated` ([../api.md](../api.md)); the website reloads the list and
the album it shows.
