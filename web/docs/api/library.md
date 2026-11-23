# The photo library (album site)

What the timeline, albums, search, the hidden photos, the trash and the
"recently deleted in iCloud" review read and change. Conventions, errors and
the event stream are in [../api.md](../api.md). Types:
`src/api/model/library.ts`; mock: `src/mocks/areas/library.ts` (items are
generated: `src/mocks/library/generate.ts`).

The shapes follow the catalog's read API (`crates/icv-catalog/src/query.rs`:
`AssetSummary`, `Bucket`, `Cursor`, `AssetFilter`, `SearchQuery`) and model
(`model.rs`: `Area`, `IcloudState`, `MediaKind`, `MediaFlags`,
`SmartAlbum`). Ids and cursors are opaque strings. None of these endpoints
is on the server yet: all are additions written for the album package.

## Who sees what

A user sees the items of the iCloud accounts they own, those shared with them
(viewer), and every account if they are the super administrator. Other
administrators see no photos of accounts they were not given (the account
list says `access: 'none'`). A request naming an account the user cannot see
leaves it out; an item of such an account answers `404 not_found`.

The vault keeps what left iCloud: such items look exactly like the others in
every list (`inIcloud` is false; no badge, no dimming). Only the viewer's info
names where an item is stored.

## Lists: buckets and pages

Every grid lists through the same two endpoints, with the same filters:

| Parameter       | Meaning                                                                      |
| --------------- | ---------------------------------------------------------------------------- |
| `accounts`      | Comma-separated account ids; default every account the user sees             |
| `area`          | `library` (default), `hidden` (needs the password again, see below), `trash` |
| `kind`          | `photo` or `video`                                                           |
| `flag`          | One of the `MediaFlag` names (`live`, `screenshot`, `panorama`, `burst`, …)  |
| `favorite`      | `true` or `false`                                                            |
| `inIcloud`      | `true` or `false` (only the review of what left iCloud uses it)              |
| `from`, `until` | Local days `YYYY-MM-DD`, inclusive and exclusive                             |

Other areas add their own parameters to the same endpoints (an album, a
search's words); see their sections.

`GET /library/buckets?granularity=month|day&…` → `200 BucketList`

```ts
BucketList = {
  granularity: 'day' | 'month',
  buckets: { key: 'YYYY-MM' | 'YYYY-MM-DD', count: number, start: string }[],  // newest first
  total: number
}
```

The website draws the whole list's height from the counts and the items'
sizes before loading any page, and a scrubber jumps to any month with its
`start` cursor.

`GET /library/assets?after=<cursor>&limit=120&…` → `200 AssetPage`, items older
than the cursor (from the newest without one); `GET /library/assets?before=<cursor>`
→ the items just newer than the cursor. `limit` is at most 500.

```ts
AssetPage = { items: AssetSummary[], next: string | null, prev: string | null }

AssetSummary = {
  id, accountId,
  localTime: 'YYYY-MM-DDTHH:mm:ss',   // local capture time, no zone: the sort key
  day: 'YYYY-MM-DD',
  kind: 'photo' | 'video',
  flags: MediaFlag[],
  favorite: boolean,
  area: 'library' | 'hidden' | 'trash',
  inIcloud: boolean,
  width: number, height: number,      // as shown (orientation applied)
  durationMs: number | null,
  thumb: { url: string, widths: number[] } | null,
  color: string                       // the thumbnail's dominant colour; server addition
}
```

Cursors are the catalog's keyset cursors (local time and id), so pages stay
stable while items are added or removed elsewhere in the list.

## Thumbnails

`GET {thumb.url}?w=<one of thumb.widths>` → the image at that width (the
height follows the aspect ratio). The URL does not change while the image
stays the same, so it is sent with `Cache-Control: private, max-age=31536000,
immutable`. The website picks the width by the tile's size and the device
pixel ratio (`srcset`). The mock draws each one as an SVG from the item's id.

<!-- The areas below add their sections: the viewer (asset detail, renditions,
downloads), albums and smart albums, search, the hidden photos, the trash,
the review of what left iCloud, and removal from the vault. -->
