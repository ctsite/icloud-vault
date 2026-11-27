# Integrations

Analysis services (face recognition, object labels, captions, anything
else) can work with Vault for iCloud without touching its files:

1. they **hear about new photos**, by webhooks or by pulling events;
2. they **read** the photo and its details with an **API token**;
3. they **write back** what they found as an **annotation**, which the
   website shows and the search finds.

Administrators set this up on **Integrations**. This page is an overview;
the complete contract (every field, error and limit) is
[web/docs/api/integrations.md](../web/docs/api/integrations.md), and
`docker exec icloud-vault icloud-vault openapi` prints the OpenAPI
description of the whole API (`/api/v1`).

A working example is [`examples/webhook-tagger`](../examples/webhook-tagger):
a small Rust service that checks each webhook's signature, reads the new
photo with its token and writes labels back.

## API tokens

Create one on **Integrations** with

- the **accounts** it may read (only accounts you can see yourself; it
  loses any you lose);
- its **permissions**: `catalog:read` (lists, search, details, albums,
  events), `files:read` (originals and renditions), `drive:read` (the
  backed-up iCloud Drive files: folders, details, contents, search and the
  `file.*` events; [files.md](files.md)), `annotations:write` (annotations
  in its own namespace);
- with `annotations:write`, a **namespace** (`example-tagger`): the name
  under which it writes, 1 to 64 letters, digits, dots, dashes or
  underscores;
- optionally an expiry date.

The token (`icv_…`) is shown once. Send it as `Authorization: Bearer
icv_…`; `GET /api/v1/whoami` says what it reaches. Tokens never see hidden
photos: a hidden photo answers like a missing one. Revoking a token takes
effect at once.

## Webhooks

A webhook sends events to your service as they happen: `POST` requests
with a JSON body, to an `http://` or `https://` address (local addresses are
fine). Choose the events and accounts, and optionally only photos or only
videos, or **batch** (only the end of each sync, with the list of new items,
instead of one request per photo).

| Event | When |
| --- | --- |
| `asset.added` | A new item's files are written and checked |
| `asset.updated` | iCloud changed what it says about an item (a favourite, a title) |
| `asset.deleted_in_icloud` | An item left iCloud; it stays in the vault |
| `asset.trashed`, `asset.restored`, `asset.purged` | An item went to the vault's trash, came back, or was deleted for good |
| `annotation.changed` | An annotation was written or deleted |
| `sync.completed`, `sync.failed` | A sync ended |
| `account.needs_reauth` | The account must sign in to Apple again |
| `account.deletions_held` | Mirror mode is holding an unusually large deletion (of photos, or of files) |
| `file.added`, `file.updated`, `file.moved`, `file.deleted_in_icloud`, `file.trashed`, `file.restored`, `file.purged` | The same for the files of iCloud Drive; sent only when chosen, and only while the webhook's creator sees the account's files |

Each event carries the item (`data.asset`, with its id, dates, files and
`url`/`originalUrl` to fetch it with a token).

### Checking the signature

Requests are signed the [Standard Webhooks](https://www.standardwebhooks.com/)
way, so its libraries can check them. With the secret (`whsec_…`, shown
once when the webhook is made):

- headers `webhook-id` (the event's id, the same on every retry),
  `webhook-timestamp` (Unix seconds) and `webhook-signature` (`v1,` and the
  base64 of HMAC-SHA256 over `<id>.<timestamp>.<body>`, keyed with the bytes
  the base64 after `whsec_` stands for);
- check the signature against the raw body before parsing it, and refuse a
  timestamp more than five minutes away from your clock.

### Delivery

Answer with any 2xx status within 10 seconds. Anything else is retried
after 30 seconds, then twice as long each time up to 6 hours, 8 tries in
all. Deliveries are at least once: drop repeats by `webhook-id`. The
webhook's page shows every delivery, its answer, and can send one again or
a test event. Redirects are not followed.

## Pulling events

For services that cannot receive requests:
`GET /api/v1/integrations/events?after=<cursor>&limit=<n>` with a
`catalog:read` token returns the same events, oldest first, and `next`, the
cursor to pass next time (`after=now` starts from the newest). Events are
kept 30 days.

## Annotations

`PUT /api/v1/assets/{id}/annotations/{namespace}` with a token that has
`annotations:write` stores one JSON object (at most 256 KiB) for the item,
in the token's namespace; `GET` reads it and `DELETE` removes it. These keys
have an agreed shape and are shown by the website:

| Key | Shape |
| --- | --- |
| `labels` | `["beach", "sunset"]`: up to 1,000 strings |
| `description` | A text, up to 20,000 characters |
| `faces` | `[{ "box": {...}, "name": "Anna" }]` |
| `objects` | `[{ "label": "dog", "box": {...}, "confidence": 0.93 }]` |

A `box` is `{ "x", "y", "width", "height" }` as fractions (0 to 1) of the
photo as shown, from its top left. Other keys are kept and shown as JSON.
Every text in an annotation goes into the search index, so the website's
search finds the photo by it; the search can also list what one namespace
annotated.

## Annotations never reach iCloud

Integrations change only the vault's own catalog. Nothing is ever written
back to iCloud or to the photo files.
