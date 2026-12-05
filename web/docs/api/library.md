# The photo library: lists and thumbnails

What every grid of the album site reads: the timeline, albums, search, the
hidden photos, the trash and the review of what left iCloud. Conventions,
errors and the event stream are in [../api.md](../api.md). Types:
`src/api/model/library.ts`; calls: `src/api/library.ts`; mock:
`src/mocks/areas/library.ts` (items are generated:
`src/mocks/library/generate.ts`).

The other parts of the album site have their own documents:

- [viewer.md](viewer.md): one item's detail, its files and renditions, downloads.
- [albums.md](albums.md): albums, folders, smart albums, search, the hidden photos.
- [trash.md](trash.md): removing from the vault, the trash, the review of what left iCloud.
- [shared-albums.md](shared-albums.md): iCloud's shared albums, listed
  apart: `sharedAlbum=<id>` lists one (newest addition first, `order=added`),
  `sharedAlbums=true` is the search's part for them. Without these, lists
  hold the photo libraries only (the trash holds both).

The shapes follow the catalog's read API (`crates/icv-catalog/src/query.rs`:
`AssetSummary`, `Bucket`, `Cursor`, `AssetFilter`, `SearchQuery`) and model
(`model.rs`: `Area`, `IcloudState`, `MediaKind`, `MediaFlags`,
`SmartAlbum`). Ids and cursors are opaque strings. The server has all of them (the album API); the website's types are checked against its description (`src/api/generated/compat.ts`) and `fullstack/library.spec.ts` drives the pages against it with a synced library. The **addition** marks below record what was added beyond the catalog's first read API.

**What the server adds beyond the catalog.** The catalog pages
**forward only** (from the newest item, `after` a cursor) and **sorts by
capture time** only. So these are server additions, settled with the
backend, which the website relies on (the server has them):

- paging backwards (`before=<cursor>`) and around an item (`around=<id>`,
  with its `offset`);
- lists in other orders: by when items went to the trash (`order=removed`)
  and by when they left iCloud (`order=left`);
- grouping those orders by local day (buckets of the viewer's day for
  removal and leaving iCloud, given as `utcOffset`, or the server's local
  day without it; capture days are the items' own local days);
- the summary's `color`, `trashedAt`, `trashedBy`, `purgeAt` and
  `leftIcloudAt`, and the day buckets' `place`.

The mock does all of it, so the grids work today; the details are below.

## Who sees what

A user sees the items of the iCloud accounts they own and of those shared
with them (viewer). Administrators, the super administrator included, see no
photos of accounts they were not given (the account list says `access:
'none'`), and cannot give themselves access (**changed** 2026-12-04; the
super administrator sees someone else's photos only by signing in as them,
[users.md](users.md)). A list naming an account the user
cannot see leaves it out; an item of such an account answers
`404 not_found`, as does an item that does not exist.

The vault keeps what left iCloud: such items look exactly like the others in
every list (`inIcloud` is false; no badge, no dimming). Only the viewer's info
names where an item is stored.

Hidden items (the `hidden` area) need the password confirmed in the last
15 minutes (`POST /session/elevate`, the session's `elevatedUntil`). Without
it, a list of the hidden area answers `403 auth.reauth_required`, and a hidden
item's thumbnail, detail or files answer `404 not_found`.

## Lists: buckets and pages

Every grid lists through the same two endpoints with the same parameters:

| Parameter       | Meaning                                                                                                                                      |
| --------------- | -------------------------------------------------------------------------------------------------------------------------------------------- |
| `accounts`      | Comma-separated account ids; default every account the user sees. `account` (one id) is accepted too, for links from the account pages       |
| `area`          | `library` (default), `hidden`, `trash`                                                                                                       |
| `order`         | `taken` (capture time, the default), `removed` (when it went to the trash; the default of the trash), `left` (when it left iCloud). Addition |
| `kind`          | `photo` or `video`                                                                                                                           |
| `flag`          | One of the `MediaFlag` names (`live`, `screenshot`, `panorama`, `burst`, …)                                                                  |
| `favorite`      | `true` or `false`                                                                                                                            |
| `inIcloud`      | `true` or `false`                                                                                                                            |
| `from`, `until` | Local days `YYYY-MM-DD` of the order's date, inclusive and exclusive                                                                         |
| `utcOffset`     | Minutes east of UTC, -1080 to 1080 (`-new Date().getTimezoneOffset()`): where the days of `removed` and `left` begin. Server addition        |

Albums and search add their own parameters to the same endpoints
([albums.md](albums.md)): `album` (an album, in its order), `library` (a
shared library), and for search `q`, `media`, `camera`, `place`,
`hasLocation` and `annotationSource`. An unknown `area` or `order` answers
`422 validation.failed`.

The website names a list by these parameters (sorted, as a query string):
the viewer gets it as `?in=` and pages around the item it shows
(`src/features/library/list-source.ts`).

### Buckets

`GET /library/buckets?granularity=month|day|none&…` → `200 BucketList`

```ts
BucketList = {
  granularity: 'day' | 'month' | 'none',
  buckets: {
    key: 'YYYY-MM' | 'YYYY-MM-DD' | '',
    count: number,
    start: string,
    place?: string | null,          // day buckets of the capture order: where the day was spent, in English (addition)
    placeName?: PlaceName | null,   // the same in every language (addition)
  }[],  // newest first
  total: number
}
```

Buckets group by the day of the list's order (capture, removal, leaving
iCloud). Capture days are the items' own local days; removal and leaving
iCloud are moments, grouped by the day they fall on at `utcOffset` (the
browser's offset from UTC now; the mock uses the browser's time zone), so
an item's `trashedAt` or `leftIcloudAt` falls on its bucket's day in the
browser. `from` and `until` of these orders are days at the same offset.
Without `utcOffset` the server uses its own time zone (the container's
`TZ`), and a browser elsewhere can see a day that has not begun for it.
The offset is fixed: a moment from before a daylight-saving change is
placed by today's offset, so within an hour of midnight it can land on
the next or the previous day. An offset outside -1080 to 1080 or not a
whole number answers `422 validation.failed` (`fields.utcOffset.code`
`value.invalid`). `none` gives one bucket (an album
in its own order). A bucket's `start` is a cursor: `after=<start>` lists
the bucket from its newest item, and `before=<start>` lists the items just
newer than it, so the next bucket's `start` also ends a bucket. The counts
add up to the list's length.

`place` and `placeName` (additions): for day buckets of a list in capture
order, the place most of the day's items were taken at, or none; the grid's
day headings show it in the page's language. The mock takes the place of
the account with the most items that day.

### Places

The server names the place of every item with a location from the
location itself, with place data built into the program (GeoNames; nothing
is sent anywhere): its country, its region (a county or city of Taiwan, a
prefecture of Japan, a state) and its city, town or district.

```ts
PlaceName = {
  short: { en: string, zhHant: string }, // the two most specific names: "Xinyi District, Taipei City"
  full: { en: string, zhHant: string }, // all of them with the country
  country: string, // ISO 3166-1 alpha-2
}
```

`zhHant` is Traditional Chinese, the English name standing in for a part
without a Chinese one. The website shows `zhHant` when its language is
Chinese and `en` otherwise. Searching (`q`), the `place` filter and the
suggestions find a place by any of its names, in either language, and in
Chinese with Tai written either way. Items brought by a sync are named as
they are written; the items of a catalog from a version without places,
and every item again with new place data, are named in the background
after the server starts (`library.changed` with reason `places` tells the
website).

Buckets carry counts, not sizes, so the grid estimates the height of a
bucket it has not loaded from its count (an average aspect ratio and the
row height) and corrects it when the bucket's items arrive, keeping the item
at the top of the viewport where it was. A scrubber jumps to a bucket by its
`start`.

### How the grid reads a list

- It asks for `granularity=day` buckets (or `none` for an album in its own
  order) once, and derives months for zoomed-out headings and the scrubber.
- It fetches items in blocks of whole days near the window: small days
  together (one `after=<first day's start>&limit=<their count>`), a day over
  500 items from both ends at once (`after=<its start>` and
  `before=<the next day's start>`), and the middle after the head's `next`.
  An ungrouped list is fetched in runs of 300, each after the previous
  run's `next`.
- A block that scrolls away before it arrives is cancelled; nothing is
  fetched while a fling is fast.
- From the viewer, the grid finds the item it showed last with
  `around=<id>&limit=1`: `offset` places it, then the grid loads its block.

### Pages

`GET /library/assets?limit=120&…` and one of:

- nothing: from the newest item;
- `after=<cursor>`: items older than the cursor;
- `before=<cursor>`: the items just newer than the cursor (newest first, like every page);
- `around=<id>`: a page holding the item, about half newer and half older
  (the viewer, opened from a link). `404 not_found` when the list does not
  hold the item. Its `offset` (addition) is the index in the list of the
  page's first item, 0 being the newest, so the viewer can say "item N of
  M" (M is the buckets' `total`) and the grid can place the item without
  walking the list.

→ `200 AssetPage`. `limit` is at most 500.

```ts
AssetPage = {
  items: AssetSummary[],
  next: string | null,
  prev: string | null,
  offset?: number,   // around pages: the list index of the first item (addition); left out otherwise
}

AssetSummary = {
  id, accountId,
  localTime: 'YYYY-MM-DDTHH:mm:ss',   // local capture time, no zone
  day: 'YYYY-MM-DD',
  kind: 'photo' | 'video',
  flags: MediaFlag[],
  favorite: boolean,
  area: 'library' | 'hidden' | 'trash',
  inIcloud: boolean,
  width: number, height: number,      // as shown (orientation applied)
  durationMs: number | null,
  thumb: { url: string, widths: number[] } | null,
  color: string,                      // the thumbnail's dominant colour (addition)
  trashedAt?: string,                 // in the trash (addition)
  trashedBy?: UserSummary | null,     // in the trash: who removed it; null for mirror mode (addition, trash.md)
  purgeAt?: string,                   // in the trash: when it is deleted from the NAS (addition, trash.md)
  leftIcloudAt?: string               // when it left iCloud (addition)
}
```

`next` continues with older items (`after`), `prev` with newer ones
(`before`); each is null at its end of the list. Cursors are keyset
positions (the order's key and the id), so pages stay stable while items
are added or removed elsewhere in the list.

Server additions: `before` and `around` (the catalog pages forward only),
`order=removed|left` (the catalog sorts by capture time), `color`,
`trashedAt` and `leftIcloudAt` on the summary (the catalog has the last two
on the detail), and `trashedBy` and `purgeAt` on items in the trash.

## Search scope

Search covers photos and files ([files.md](files.md)) through one entry,
with the results in two parts. The search page has three tabs, all, photos
and files (`?scope=all|photos|files` in its own address, `all` by
default), and asks:

| Part                     | Request                                                                            | Count for the tab    |
| ------------------------ | ---------------------------------------------------------------------------------- | -------------------- |
| Photos and videos        | the lists above with `q` and the filters ([albums.md](albums.md), "Search")        | the buckets' `total` |
| Shared albums (addition) | the same with `sharedAlbums=true` ([shared-albums.md](shared-albums.md), "Search") | its buckets' `total` |
| Files and folders        | `GET /files/search?q=&accounts=` ([files.md](files.md), "Search")                  | its `total`          |
| Suggestions              | `GET /search/suggestions?q=&scope=` ([albums.md](albums.md), "Suggestions")        |                      |

- `scope=photos` asks only for photos, `files` only for files, `all` both.
  The photo lists stay photo lists (their cursors and buckets are by
  capture time); files never appear in them.
- The photo filters (camera, location, favourites, integration sources)
  apply to photos only: choosing one moves the page to the photos tab.
  The date range applies to both (files by their modified time, on the
  website's side).
- A user who sees no account's files gets no files part (the files search
  answers no items), and the page shows no tabs.
- Hidden photos and items in either trash are never in the results.

## Thumbnails

The mock's thumbnail URLs are `/api/v1/assets/{id}/thumb`; the website takes
whatever `thumb.url` says.

`GET {thumb.url}?w=<one of thumb.widths>` → the image at that width (the
height follows the aspect ratio). The URL does not change while the image
stays the same, so it is sent with `Cache-Control: private, max-age=31536000,
immutable`. The grid picks the width by the tile's size and the device pixel
ratio (`srcset`). The mock draws each one as an SVG from the item's id.

## Mock tweaks

- `library-150k`: 150,000 items over three accounts (performance work).
- `library-empty`: accounts linked, nothing synced yet (no items).
- `library-no-thumbs`: items without thumbnails (`thumb: null`), so the
  performance harness can measure the grid without the drawn images.

## Events

`library.changed` (`{ reason }`): items were removed, restored, purged, or
a sync changed the library (`reason`: `removed`, `restored`, `purged`, …;
see [trash.md](trash.md)). Lists reload (`useLibraryEvents`).
