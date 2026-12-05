# Albums, smart albums, search and the hidden photos

What the album list, an album, a smart album, the shared library, search
and the hidden photos read. Conventions, errors and events are in
[../api.md](../api.md); every grid lists its items through the list
endpoints of [library.md](library.md), with the parameters below. Types:
`src/api/model/albums.ts`; calls: `src/api/albums.ts`; mock:
`src/mocks/areas/albums.ts`.

The shapes follow the catalog's read API (`crates/icv-catalog/src/query.rs`:
`AlbumSummary`, `Reader::albums`, `Reader::album`, `Reader::album_assets`,
`Counts`, `SearchQuery`; `model.rs`: `SmartAlbum`). The server has all of them (the album API); the website's types are checked against its description (`src/api/generated/compat.ts`) and `fullstack/library.spec.ts` drives the pages against it with a synced library. Fields and parameters marked **server addition** are what was added beyond the catalog's first read API.

iCloud's Shared Albums (albums shared with other people, not the shared
library) are their own section of the album list: [shared-albums.md](shared-albums.md).

## Who sees what

Everything here is narrowed to the iCloud accounts whose photos the user
sees: the accounts they own and those shared with them (viewer).
Administrators, the super administrator included, see only the accounts
they were given (`access: 'none'` on the account list means none
of its photos, albums, names or counts).

- `accounts` (comma-separated ids; `account`, one id, is accepted too)
  narrows further; ids of accounts the user does not see are left out, never
  an error.
- An album, a folder or a shared library of an account the user does not
  see answers `404 not_found`, the same as one that does not exist, on
  every endpoint and as a list parameter.
- Suggestions, filter options and counts are computed over the visible
  accounts only: no name, label, camera or count comes from another
  account.
- Hidden items (the `hidden` area) never appear in albums, smart albums,
  shared libraries or search; they are listed only with `area=hidden`,
  which needs the password confirmed in the last 15 minutes (below).

Items that left iCloud stay in the vault and look like every other item
(`inIcloud: false`; no badge, no dimming).

## Albums and folders

`GET /albums?accounts=…` → `200 AlbumList`

```ts
AlbumList = {
  albums: AlbumSummary[],               // by account, then iCloud's order
  sharedLibraries: SharedLibrarySummary[]
}

AlbumSummary = {
  id: string,
  accountId: string,
  name: string | null,                  // as in iCloud
  kind: 'album' | 'folder',
  parentId: string | null,              // the folder it is in; null at the top
  position: number,                     // iCloud's order among its siblings
  count: number,                        // items the user sees; 0 for a folder
  covers: AlbumCover[],                 // server addition (below)
  firstDay: string | null,              // YYYY-MM-DD; server addition
  lastDay: string | null                // YYYY-MM-DD; server addition
}

AlbumCover = {
  id: string,                                        // the item
  thumb: { url: string, widths: number[] } | null,   // as on AssetSummary
  color: string                                      // the thumbnail's dominant colour
}
```

- The structure follows iCloud: albums are made, renamed and arranged in
  iCloud only; there is no endpoint to change them. The website shows the
  tree from `parentId` (folders may hold folders); the iCloud root folders
  the catalog marks `internal` are left out.
- `count` counts the album's items in the library area (not hidden, not
  in the vault's trash), as `Reader::albums` does.
- `covers`: an album's cover, iCloud's key photo when it has one in the
  library area, else its first item; empty for an empty album and for
  folders (the website shows a folder's first four albums' covers).
  **Server addition**: the catalog gives the cover's id; the server adds
  its thumbnail reference and colour.
- `firstDay`, `lastDay`: the capture days of the album's first and last
  items by date, for "14 Nov – 16 Nov". **Server addition**.
- **Albums keep their last known content.** An item deleted in iCloud
  stays in the albums it was in. An album deleted in iCloud stays in the
  list while it holds items kept only in the vault, and goes once they are
  gone (purged). It looks like any other album. **Server change**, which
  the backend will make: `Reader::album_assets` answers nothing for an
  album whose `icloud_state` is not 0 (deleted in iCloud); it must list
  such an album's items as well.

`GET /albums/{id}` → `200 AlbumSummary`, or `404 not_found` (also for an
album of an account the user does not see, and for an album deleted in
iCloud that holds nothing any more). The catalog's `Reader::album`.

### An album's items

`GET /library/assets?album={id}&…` and `GET /library/buckets?album={id}&granularity=none`
(the catalog's `Reader::album_assets`).

- Without `order`, the album lists in its own order (iCloud's: by date or
  arranged by hand), and `granularity=none` gives one bucket whose count is
  the album's `count`. Cursors are positions in the album's order.
- With `order=taken`, the album is a filter like the others, in capture
  order (search uses this).
- The list's other filters apply too (`kind`, `favorite`, …).
- Only the library area: hidden items and the trash are left out.
- `around={id}` pages around an item of the album (the viewer opened from
  an album); `404 not_found` when the album does not hold it.
- `404 not_found` for an album (or folder) the user does not see.

### The shared library

```ts
SharedLibrarySummary = {
  id: string,
  accountIds: string[],        // the accounts the user sees it through
  name: string | null,         // the website shows "iCloud Shared Library" when null
  count: number,
  lastAddedAt: string | null,  // when its newest item was added
  covers: AlbumCover[]         // its newest items, up to five
}
```

An iCloud Shared Library is a library of its own in the catalog
(`libraries.kind = 'shared'`), listed apart from the albums. Until the same
shared library seen by several accounts is stored once (to be checked
against real accounts), each account lists its own copy and `accountIds`
has one id. **Server addition**: the whole summary (the catalog has the
library, not its count, cover or last addition; `name` may stay null, as
iCloud gives none the catalog keeps).

Its items: `GET /library/assets?library={id}&…` and the buckets with the
same parameter, in capture order like the timeline (the catalog's
`Narrowing::libraries`). `404 not_found` for a library the user does not
see.

## Smart albums and counts

A smart album is a list with filters, on the list endpoints:

| `SmartAlbum`  | Website path                | List parameters    |
| ------------- | --------------------------- | ------------------ |
| `favorites`   | `/albums/smart/favorites`   | `favorite=true`    |
| `videos`      | `/albums/smart/videos`      | `kind=video`       |
| `live_photos` | `/albums/smart/live_photos` | `flag=live`        |
| `selfies`     | `/albums/smart/selfies`     | `flag=selfie`      |
| `portraits`   | `/albums/smart/portraits`   | `flag=portrait`    |
| `screenshots` | `/albums/smart/screenshots` | `flag=screenshot`  |
| `panoramas`   | `/albums/smart/panoramas`   | `flag=panorama`    |
| `slow_motion` | `/albums/smart/slow_motion` | `flag=slow_motion` |
| `time_lapse`  | `/albums/smart/time_lapse`  | `flag=time_lapse`  |
| `bursts`      | `/albums/smart/bursts`      | `flag=burst`       |
| `raw`         | `/albums/smart/raw`         | `flag=raw`         |

Smart albums hold only the library area, in capture order, grouped by day.

`GET /library/counts?accounts=…` → `200 LibraryCounts` (the catalog's
`Reader::counts`)

```ts
LibraryCounts = {
  library: number,
  hidden: number | null, // null unless the hidden photos are open (below)
  trash: number, // the vault's trash
  vaultOnly: number, // library and (when open) hidden items kept only in the vault
  smart: Record<SmartAlbum, number>,
}
```

Each smart album's count equals the `total` of its list's buckets. The
album list shows no count for "Recently deleted in iCloud" (that view is
for tidying up when there is time, never a to-do).

## Search

Search is the list endpoints with these parameters added (the catalog's
`SearchQuery`), together with the list's own filters (`accounts`, `favorite`,
`inIcloud`, `from`, `until`):

| Parameter          | Meaning                                                                                                                                                                                      |
| ------------------ | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `q`                | Words; each must match the start of a word in a title, description, keyword, file name, album name, place, person's name or annotation (the catalog's full-text index). Case does not matter |
| `media`            | Comma-separated media types, any of them: `photo`, `video`, `live` (Live Photos), `screenshot`. **Server addition** (the catalog filters one `media_kind`)                                   |
| `camera`           | A camera model, exactly, case not mattering                                                                                                                                                  |
| `place`            | Text one of the item's place names contains: in English or Traditional Chinese, case not mattering, Tai written either way. **Server addition**                                              |
| `hasLocation`      | `true` or `false`                                                                                                                                                                            |
| `album`            | An album's id. With `order=taken` the results stay in capture order; see "An album's items"                                                                                                  |
| `annotationSource` | An annotation namespace (`scene-tags`): only items annotated by it                                                                                                                           |
| `person`           | A person's id (see "People"): only items showing them (or anyone merged into them). **Server addition**                                                                                      |
| `library`          | A shared library's id                                                                                                                                                                        |

Results are newest first by capture time. The website's search page puts
its state in its address (`/search?q=…&from=…&to=…`, `to` inclusive) and
lists with `until` the day after `to`; the viewer gets the list as `?in=`
and pages around the item it shows (`around=`), so it moves within the
results.

`GET /library/facets?…` (the same parameters) → `200 ListFacets`

```ts
ListFacets = {
  total: number, // the list without its `media` parameter
  media: { photo, video, live, screenshot }, // how many of those are of each type
}
```

The counts beside the media type filter. **Server addition**.

### Suggestions

`GET /search/suggestions?q={text}&accounts=…&scope=…` → `200 SearchSuggestions`, up to
five of each, those with the most items first. `scope` (addition) is `all`
(the default), `photos` or `files` ([library.md](library.md), "Search
scope"): `files` leaves out the photo suggestions (their lists are empty),
`photos` the files.

```ts
SearchSuggestions = {
  albums:   { id, accountId, name: string | null, count, cover: AlbumCover | null }[],   // name: null when iCloud gave none
  keywords: { text, count }[],
  places:   { name, count, placeName: PlaceName }[],   // name: the short name in English (library.md, "Places")
  cameras:  { model, count }[],
  labels:   { name, source: { namespace, name }, count }[],  // annotation labels
  people:   Person[],   // addition: named people (see "People")
  files:    { id, accountId, name, kind: 'folder' | 'file', path: string[], size: number | null }[]   // addition: files and folders (files.md)
}
```

Every word of `q` must match the start of a word of the suggestion.
`count` is the number of items with that album, keyword, place, camera or
label (the library area of the visible accounts). A label's `source.name`
is the name of the token that wrote it. **Server addition**: suggestions
(the catalog's full-text index finds items, not these values; the server
keeps the distinct values with their counts).

What the website does with a choice: an album, a person, a place or a
camera becomes that filter (a place's by its short name in the page's
language, which the filter finds in any language); a keyword or a label
becomes the search text; a file opens its preview and a folder opens it in
Files.

`files` (addition): files and folders whose name (or a folder above them)
matches every word of `q`, of the drives the user sees ([files.md](files.md),
"Search"), most recently modified first; `path` names the folders from the
drive's top level (its first part is the account's name). Empty for those
who see no files.

### People

**Server addition.** Who is in a photo comes from iCloud: the owner's
Apple devices find faces, and the faces the owner confirmed or named are
kept in iCloud with the photo. The website does not recognise faces itself.
A person belongs to an account's library, so whoever sees the account sees
its people and their names, and nobody else; a person merged into another
in Photos stands for that one.

```ts
Person = {
  id: string,
  accountId: string,
  name: string, // the full name, else the name Photos shows
  count: number, // items of the library area showing them
  avatar: string | null, // their face from iCloud (a JPEG of about 256 px), once a sync fetched it
}
```

- `GET /people?accounts=…` → `200 { people: Person[] }`: the named people,
  the most shown first. People nobody named, and people only in hidden
  photos, are not listed.
- `GET /people/{id}` → `200 Person`; `404` for a person of an account the
  caller does not see.
- `GET /people/{id}/avatar?v=…` → the image; cached for good when `v` is the
  current version. `404` without one.

Their photos are the lists with `person={id}`, and `q` finds them by a word
of their name (any part of a Chinese one). The viewer's detail lists the
named people in a photo with where their faces are ([viewer.md](viewer.md)).
After an upgrade from a version without people, the server reads the
records it keeps again in the background, without asking iCloud
(`library.changed` with reason `people`); avatars come with the next sync.

`GET /search/options?accounts=…` → `200 SearchOptions`, the values the
filters offer:

```ts
SearchOptions = {
  cameras: { model, count }[],                 // every camera model, by name
  sources: { namespace, name, count }[]        // annotation sources with items
}
```

**Server addition**.

### Recent searches

Kept by the browser, not the server: the last eight searches the user
made (the text and the filters, as the search page's address), in
`localStorage` under the user's id, so two people sharing a browser do
not see each other's, with "Clear" to forget them. Search words can be
personal, they are useful on the device they were typed on, and the
server stays out of it. A search is remembered when it is submitted or a
suggestion is chosen.

## The hidden photos

The hidden area opens with the website's password (not the Apple ID's),
confirmed again: `POST /session/elevate` `{ password }` → `200 Session`
with `elevatedUntil` 15 minutes ahead (the session cookie and CSRF token
are renewed; see [../api.md](../api.md)). Errors: `422` with
`fields.password.code` `auth.password_incorrect`, `429 auth.locked`. There
is no two-step verification code here.

Until `elevatedUntil`, `GET /library/assets?area=hidden` and its buckets
list the hidden items (newest first, grouped by day), and the viewer opens
them. After it, or without it, the hidden list answers `403
auth.reauth_required` and a hidden item's thumbnail, detail or files
answer `404 not_found`; the website shows the password step again (also
when the time runs out while the page is open). `LibraryCounts.hidden`
is null while the area is closed.

## Events

None of their own: `library.changed` (library.md) reloads the album list,
counts and every list.
