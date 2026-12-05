# The viewer: an item's detail, renditions and downloads

Conventions are in [../api.md](../api.md); the lists the viewer moves
through in [library.md](library.md). Types: `src/api/model/viewer.ts`;
calls: `src/api/viewer.ts` and `src/api/downloads.ts`; mock:
`src/mocks/areas/viewer.ts` and `src/mocks/areas/downloads.ts`. The server has all of them (the album API); the website's types are checked against its description (`src/api/generated/compat.ts`) and `fullstack/library.spec.ts` drives the pages against it with a synced library. The **addition** marks below record what was added beyond the catalog's first read API.

## Who sees what

The same rule as every list (library.md, "Who sees what"): an item of an
account the user does not see, an item that does not exist or was purged,
and a hidden item without the password confirmed in the last 15 minutes all
answer `404 not_found`, the same way, on every endpoint below (detail,
renditions, files, archives). An item in the vault's trash is still shown
to those who see its account (the trash lists it).

The viewer opens an item from a link (`/photo/{id}?in=<list>`, where `in`
names the list by its parameters, library.md). It reads the item's detail,
and the list around it with `GET /library/assets?…&around={id}`, then
`after` and `before` as the person moves. The two fail independently: an
item that is not in the named list (its `around` answers `404`) is shown
without neighbours.

## The detail

`GET /assets/{id}` → `200 AssetDetail`

The catalog's `AssetDetail` (`crates/icv-catalog/src/query.rs`) in camelCase,
times as RFC 3339 strings. Not sent: `recordName`, `orientation` (sizes are
as shown), `burstId`, `subtype`, `subtypeV2`, `hdrType`, `adjustment`,
`contributors`, `firstSeenAt`, `updatedAt` (the website does not use them).

```ts
AssetDetail = {
  summary: AssetSummary,              // as in lists (library.md)
  addedAt: string | null,
  tzOffset: number | null,            // the capture time's offset from UTC, seconds
  tzName: string | null,              // IANA zone, when iCloud names it
  title: string | null,
  description: string | null,
  keywords: string[],
  location: { latitude, longitude, altitude: number | null } | null,
  place: string | null,               // where it was taken, in English, with the country (addition)
  placeName: PlaceName | null,        // the same in every language (library.md, "Places")
  edited: boolean,                    // renditions show the edited version
  icloudState: 'present' | 'recently_deleted' | 'gone',
  leftIcloudAt: string | null,
  trashedAt: string | null,
  master: { filename, itemType, width, height } | null,
  files: AssetFile[],
  derivatives: Derivative[],
  exif: Exif | null,
  albums: AlbumRef[],
  annotations: Annotation[],
  people: PhotoPerson[],              // server addition: the named people in it, from iCloud
  sharedAlbum: SharedAlbumItem | null,  // addition: the shared album it is in (shared-albums.md, "In the viewer"); null otherwise
  renditions: Renditions,             // server addition
  downloads: DownloadOption[],        // server addition
  archive: { url: string, name: string }  // server addition
}
```

Where it is stored is `summary.inIcloud`: the info says "In the vault and
iCloud" or "Only in the vault" as a plain fact, like the date (never a
warning, never "deleted").

### People

**Server addition.** The named people in the photo, from iCloud, in the
order of their faces (albums.md, "People"); the website does not recognise
faces itself.

```ts
PhotoPerson = {
  id: string, // the person (albums.md, "People")
  name: string,
  box: { x, y, width, height } | null, // their face on the photo as shown, fractions from its top-left corner
  avatar: string | null,
}
```

iCloud gives each face as a centre and a size, as fractions of the version
of the picture the faces were found on (upright, from its bottom-left
corner; the size is the side of a square, a fraction of the longer side);
the server turns them into the same boxes as annotations' and cuts them to
the picture. `box` is null when iCloud gives no position, or when the faces
were found on another version of the photo than the one shown: on the
original of a photo edited since, or on an earlier edit. The viewer's info
names the people, and its "Show their faces on the photo" switch draws
their boxes, labelled with their names.

### Files

```ts
AssetFile = {
  // the catalog's FileSummary
  id,
  kind,
  ofMaster: boolean,
  destination: 'backup' | 'cache',
  uti: string | null,
  width,
  height,
  size: number | null,
  state: 'pending' | 'downloading' | 'downloaded' | 'verified' | 'failed' | 'skipped' | 'removed',
  checksumOk: boolean | null, // matched iCloud's checksum; null until checked
  downloadedAt,
  verifiedAt: string | null,
  removedFromIcloud: boolean,
  name: string | null, // server addition: the file's name as saved
  path: string | null, // server addition: relative to the account's backup folder
  url: string | null, // server addition: GET it to download; null while not on the NAS
}
```

`kind` is the catalog's `FileKind`: `original`, `original_alt` (the other
half of a RAW + JPEG pair), `live_video`, `full` (on the item: the edited
version), `large`, `medium`, `thumb`, `video_full` (on the item: the edited
video), `video_medium`, `video_small`, `live_video_edited`, `sidecar`. The
info lists the backup files (originals, edited versions, Live Photo videos)
with their state: `verified` "Verified", `downloaded` "Not verified yet",
`pending`/`downloading` "Waiting to download", `failed` "Download failed",
`skipped` "Not backed up", `removed` "Left iCloud before it was
downloaded", and "Checksum mismatch" whatever the state when `checksumOk`
is false. It shows the original's `path` as "Location in the backup folder".

### Derivatives, EXIF, albums

```ts
Derivative = {                        // the catalog's DerivativeSummary
  id, purpose: 'thumb' | 'preview' | 'video' | 'poster', source: 'apple' | 'local',
  format, width, height, size, contentHash, ready: boolean
}
Exif = {                              // the catalog's Exif, without file, takenAt, position and extra
  cameraMake, cameraModel, lens: string | null,
  focalLength, focalLength35mm, fNumber, exposureTime /* s */: number | null,
  iso, width, height, durationMs: number | null,
  videoCodec: string | null, frameRate: number | null
}
AlbumRef = {                          // the catalog's AlbumRef
  id, name: string | null,
  folders: string[],                  // server addition: the folders it is in, outermost first
  cover: { url, widths: number[] } | null   // server addition: the album's cover thumbnail
}
```

`albums` are the albums and folders of iCloud the item is in (not smart
albums); each links to `/albums/{id}`.

### Annotations

```ts
Annotation = {
  // the catalog's Annotation (without asset and token)
  id,
  namespace: string,
  body: any /* JSON as written */,
  createdAt,
  updatedAt: string,
  source: string, // server addition: the writing token's name
}
```

Integrations write annotations with their token
(`PUT /assets/{id}/annotations/{namespace}`, integrations.md). The info
groups them by source and shows the shapes below; whatever else a body
holds is shown as JSON under "Other data".

| Key           | Shape                                                | Shown as                                   |
| ------------- | ---------------------------------------------------- | ------------------------------------------ |
| `labels`      | `string[]`                                           | labels                                     |
| `description` | `string`                                             | text                                       |
| `faces`       | `{ box: Box, name?: string }[]`                      | a count, and boxes drawn on the photo      |
| `objects`     | `{ label: string, box: Box, confidence?: number }[]` | their labels, and boxes drawn on the photo |

`Box` is `{ x, y, width, height }`, fractions (0 to 1) of the photo as
shown (orientation applied), from its top left. The server refuses to store
these keys in another shape ([integrations.md](integrations.md),
"Annotations"); a box with a value out of range (from before) makes its
list count as "other data".

### Renditions

What a browser can show. Each URL carries the content's hash (`v`), so it
changes when the content does and is cached for good. Server addition (the
catalog lists derivatives without where they are).

```ts
Renditions = {
  preview: { url, widths: number[] } | null,  // photos and Live Photos: url + `&w=<one of widths>`
  video: { url, type } | null,                // videos: playable (MP4, H.264), Range supported
  liveVideo: { url, type } | null,            // Live Photos: the moving part, playable
  poster: { url } | null                      // videos: a still of the first frame
}
```

| Endpoint                           | Answer                                                            |
| ---------------------------------- | ----------------------------------------------------------------- |
| `GET /assets/{id}/preview?v=…&w=…` | the still at that width (the edited version when there is one)    |
| `GET /assets/{id}/video?v=…`       | the playable video; `Range: bytes=…` → `206` with `Content-Range` |
| `GET /assets/{id}/live-video?v=…`  | the Live Photo's playable video, same Range support               |
| `GET /assets/{id}/poster?v=…`      | the video's still                                                 |

The viewer picks the preview width from the shown size and the device
pixel ratio (larger once zoomed), and preloads the previews of the items
on either side. The mock draws previews and posters (SVG) and makes its
videos in the page (VP8 in WebM, `type` says so); the server sends what
`icv-media` chose (Apple's renditions, or ones made on the NAS).

## Downloads

`downloads` lists what the download menu offers, in this order, each only
when it exists and is on the NAS (server addition):

```ts
DownloadOption = {
  variant: 'web' | 'original' | 'alternate' | 'edited' | 'live_video' | 'edited_live_video',
  name: string, // the file's name as it will be saved
  type: string, // media type
  size: number | null,
  url: string, // an attachment
}
```

`web` is what the browser shows (JPEG for photos, the playable MP4 for
videos); `original` the file as imported (HEIC, JPEG, PNG, RAW, MOV);
`alternate` the other half of a RAW + JPEG pair; `edited` the edited
version; `live_video` and `edited_live_video` a Live Photo's video. The
menu ends with "All of them (ZIP)", the item's `archive`.

| Endpoint                          | Answer                                                                                     |
| --------------------------------- | ------------------------------------------------------------------------------------------ |
| `GET /assets/{id}/web`            | the web version as an attachment (`IMG_4821.jpg`)                                          |
| `GET /assets/{id}/files/{fileId}` | one file as saved in the backup folder, as an attachment; `404` while it is not on the NAS |
| `GET /assets/{id}/original`       | the original, as an attachment (the same as its `files/{fileId}`)                          |
| `GET /assets/{id}/archive`        | `application/zip`: every backup file of the item, streamed as it is made (`IMG_4821.zip`)  |

Attachments carry `Content-Disposition: attachment; filename="…"`; the
website saves them with a link, so the browser stores them as they arrive.
The mock's files are stand-ins (drawings and clips) named after the real
file with the stand-in's extension added (`IMG_4821.HEIC.svg`); because the
mock answers in the page through a service worker, which does not see
downloads started by a link, the website fetches the file first when the
mock runs (`saveFrom` in `src/api/downloads.ts`).

### Archives of several items

The selection bar's Download offers two kinds of archive, as designed: the web versions (JPEG and MP4, which any device
opens) or the originals (as in iCloud: HEIC, RAW, MOV), each with or
without the Live Photo videos, and the size of each before choosing.

`POST /library/downloads/estimate` body `{ ids: string[] }` (1 to 5,000)
→ `200 { count, web, original, liveVideos }`: the bytes of each kind (an
estimate for the web versions, which are made as the archive is written;
`liveVideos` is what including the Live Photo videos adds). Errors as below.
Addition.

`POST /library/downloads` body `{ ids: string[], variant?: 'original' | 'web',
liveVideos?: boolean }` (1 to 5,000 ids; `original` and `true` by default)
→ `201 { url, filename, expiresAt }`: a short-lived URL of a ZIP archive of
the chosen kind (a RAW original comes with its paired JPEG); the website
then navigates to it so the browser saves the archive as it arrives. `GET {url}` → `200 application/zip` as an attachment;
`404 not_found` once expired. `404 not_found` when an id is unknown or not
visible; `422 validation.failed` for an empty or too long list.

## Caching

| What                                   | `Cache-Control`                                                                            |
| -------------------------------------- | ------------------------------------------------------------------------------------------ |
| `GET /assets/{id}`                     | `private, no-cache` with an `ETag`; `If-None-Match` → `304`                                |
| renditions (URLs with `v`), thumbnails | `private, max-age=31536000, immutable`                                                     |
| `files/{fileId}`, `original`, `web`    | `private, max-age=31536000, immutable` (a file never changes; a new version is a new file) |
| `archive`, `/downloads/{token}`        | `private, no-store`                                                                        |

## Removing from the vault

The viewer's "More actions" offers "Remove from the vault" with its note
("Goes to the trash for 30 days first; iCloud is not affected") and opens
the confirmation of trash.md (`POST /library/remove`). It is offered for
items not already in the trash, and enabled for the account's owner and
the super administrator (`access` `owner` or `all` in the account list);
for anyone else it stays in the menu, disabled, with the reason ("Only the
account's owner or the super administrator can remove its photos from the
vault.", the server's `library.remove_forbidden` message). After a removal
the viewer shows the next item, else the previous one, else goes back to
the list.

## Events

None of its own. `library.changed` reloads the detail and the list around
the item along with every list (library.md).
