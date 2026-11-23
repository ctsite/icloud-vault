# The viewer: an item's detail, files and downloads

Conventions are in [../api.md](../api.md); the lists in
[library.md](library.md). Calls: `src/api/downloads.ts`; mock:
`src/mocks/areas/downloads.ts`. All of it is an addition.

## Originals

`GET /assets/{id}/original` → the original file as an attachment
(`Content-Disposition: attachment; filename="IMG_1234.HEIC"`), cached for
good. `404 not_found` for an item the user cannot see (hidden ones need the
password again, see library.md). The mock's originals are drawings (SVG)
named after the item.

## Archives

`POST /library/downloads` body `{ ids: string[] }` (1 to 5,000)
→ `201 { url, filename, expiresAt }`: a short-lived URL of a ZIP archive of
the originals; the website then navigates to it so the browser saves the
archive as it arrives. `GET {url}` → `200 application/zip` as an attachment;
`404 not_found` once expired. `404 not_found` when an id is unknown or not
visible; `422 validation.failed` for an empty or too long list.

<!-- The item's detail, renditions (previews, playable video, Live Photo
video), the download menu and its variants are written with the viewer. -->
