# API tokens, webhooks, events and annotations

Integrations let analysis services read the vault and write results back
(API tokens and annotations), and hear about new photos and finished syncs
(webhooks, or events they pull). The server implements every endpoint here
(`crates/icv-server`: `src/routes/integrations.rs`, the delivery worker in
`src/webhooks.rs`; the catalog's `src/tokens.rs` and `src/events.rs`).
Types: `src/api/model/integrations.ts`; calls: `src/api/integrations.ts`;
mock: `src/mocks/areas/integrations.ts`; page: `/admin/integrations`.
Conventions and errors are in [../api.md](../api.md). A small working
analysis service is in the repository: `examples/webhook-tagger`.

## Who may do what

- Tokens and webhooks are set up by administrators only (the catalog's
  `require_admin`): others get `403 auth.forbidden`.
- A token or webhook reaches only iCloud accounts its creator can see (owner
  or viewer; the super administrator too, **changed** 2026-12-04): another
  account is `403 integration.account_not_visible`, an unknown one `404
not_found`. Nobody can give themself access, so an administrator who needs
  one asks its owner to share it. At use, the catalog narrows the accounts
  again to what the creator can see then: a creator who loses an account, is
  disabled or deleted takes it from their tokens and webhooks at once. (So
  tokens and webhooks the super administrator made earlier for accounts they
  neither own nor view stopped reaching those accounts with that change.)
- Changing a webhook's `url` or `accounts` needs every one of its accounts
  to be visible to the administrator who changes it (else `403
integration.account_not_visible`), who then becomes its `createdBy`: its
  reach is bound to theirs. Renaming it, choosing other events, turning it
  on or off is open to any administrator.
- **Not while signed in as someone else** (**addition**): creating or
  revoking a token, creating, changing, removing or testing a webhook and
  resending a delivery answer `403 auth.impersonating` while the super
  administrator is signed in as another user ([../api.md](../api.md),
  Session). Listing tokens, webhooks and deliveries works as for that user.
- API tokens never see hidden photos: a hidden item answers as a missing one
  (`404`), and events about hidden photos are neither delivered nor pulled.
- API tokens never see shared albums (**addition**,
  [shared-albums.md](shared-albums.md)): their list is empty, an album, its
  items and their files answer `404`, and no event is delivered or pulled
  for their items. Events and annotations are about the photo libraries
  only.

## API tokens

```ts
ApiToken = {
  id, name,
  hint: string | null,        // the first 8 characters of the token (`icv_7Kq2`), to recognise it
  scopes: ('catalog:read' | 'files:read' | 'drive:read' | 'annotations:write')[],   // in this order
  accounts: string[],         // account ids
  namespace: string | null,   // where it writes annotations; set with annotations:write
  createdBy: string | null,   // user id
  createdAt, expiresAt: string | null,   // null: does not expire
  lastUsedAt: string | null   // kept to within about a minute
}
```

| Request               | Body                                                 | Answer                                    |
| --------------------- | ---------------------------------------------------- | ----------------------------------------- |
| `GET /tokens`         |                                                      | `200 { items: ApiToken[] }`, oldest first |
| `POST /tokens`        | `{ name, scopes, accounts, namespace?, expiresAt? }` | `201 { token: ApiToken, secret: string }` |
| `DELETE /tokens/{id}` |                                                      | `204`                                     |

- `secret` is the token itself (`icv_` and 32 letters and digits), shown only
  in this answer; the catalog keeps its hash and `hint`.
- `GET /tokens` leaves out revoked tokens; the catalog keeps them (with
  `revoked_at`) for the audit log. Expired ones stay listed until revoked.
- Scopes: `catalog:read` (lists, search, item details, albums, events),
  `files:read` (originals and renditions), `drive:read` (addition: the
  backup of iCloud Drive, [files.md](files.md): its folders, items,
  contents, search and `file.*` events), `annotations:write` (annotations
  in the token's namespace). `files:read` is about the photos' files and
  reaches nothing of iCloud Drive; `drive:read` reaches no photo. A token
  with `drive:read` reaches the files of its accounts only while its
  creator sees those accounts' files (as owner or viewer with files). A `namespace` sent without `annotations:write`
  is ignored. Several tokens may share a namespace (a new token for the same
  service).
- Errors: `422 validation.failed` with `name.required` (1 to 100 characters),
  `token.scopes_required`, `value.invalid` (an unknown scope, or an
  `expiresAt` that is not RFC 3339), `integration.accounts_required`,
  `token.namespace_required` (with `annotations:write`),
  `token.namespace_invalid`, `token.expiry_past`; then `404 not_found` for an
  unknown account and `403 integration.account_not_visible`. Revoking an
  unknown or revoked token is `404 not_found`.
- Audit: `token.create` "{actor} created an API token." (detail: name, scopes,
  accounts, namespace) and `token.revoke` "{actor} revoked an API token.".

### Using a token

Services send `Authorization: Bearer icv_…` (no cookies, no CSRF token).
A token that is unknown, revoked or expired, or whose creator is disabled,
is `401 auth.token_invalid`; routes for web sessions only answer `403
auth.token_not_accepted`; a scope the token lacks is `403 auth.forbidden`
(writing annotations: `token.scope_missing`, below). `GET /whoami` says what
the token is and which accounts it reaches now. The library, search, album,
item and file endpoints ([library.md](library.md), [albums.md](albums.md),
[viewer.md](viewer.md)) answer tokens as they answer users, narrowed to the
token's accounts and without the hidden area.

## Webhooks

```ts
Webhook = {
  id, name, url,
  events: EventKind[],            // the kinds delivered, in the order of EventKind
  accounts: string[],
  mediaKinds: ('photo' | 'video')[],  // the catalog's filter.media_kinds; empty: both
  batch: boolean,                 // only run and account events, not one per photo
  enabled: boolean,
  createdBy: string | null,       // whose reach bounds it: who made it, or last changed its url or accounts
  createdAt,
  status: 'ok' | 'failing' | 'idle' | 'disabled'   // from the latest delivery
}
EventKind = 'asset.added' | 'asset.updated' | 'asset.deleted_in_icloud'
          | 'asset.trashed' | 'asset.restored' | 'asset.purged'
          | 'annotation.changed'
          | 'file.added' | 'file.updated' | 'file.moved' | 'file.deleted_in_icloud'
          | 'file.trashed' | 'file.restored' | 'file.purged'
          | 'sync.completed' | 'sync.failed'
          | 'account.needs_reauth' | 'account.deletions_held'
```

`status`: `disabled` when turned off; else from the latest delivery that was
tried: `ok` if it was delivered, `failing` if it failed or waits for a retry,
`idle` when nothing was tried yet.

| Request                                              | Body                                                                 | Answer                                          |
| ---------------------------------------------------- | -------------------------------------------------------------------- | ----------------------------------------------- |
| `GET /webhooks`                                      |                                                                      | `200 { items: Webhook[] }`                      |
| `POST /webhooks`                                     | `{ name, url, events, accounts, mediaKinds?, batch? }`               | `201 { webhook: Webhook, secret: string }`      |
| `PATCH /webhooks/{id}`                               | any of `{ name, url, events, accounts, mediaKinds, batch, enabled }` | `200 Webhook`                                   |
| `DELETE /webhooks/{id}`                              |                                                                      | `204`, with its delivery log                    |
| `POST /webhooks/{id}/test`                           |                                                                      | `202 Delivery`                                  |
| `GET /webhooks/{id}/deliveries?before=&limit=`       |                                                                      | `200 { items: Delivery[], next }`, newest first |
| `POST /webhooks/{id}/deliveries/{deliveryId}/resend` |                                                                      | `202 Delivery`                                  |

- `secret` is the signing secret (`whsec_` and the base64 of 32 random
  bytes), shown only in this answer; the catalog keeps it sealed. Every
  request carries a signature made with it (below).
- `url`: `http://` or `https://`, no user name or password in it, no
  fragment; addresses in the local network are fine (self-hosted analysis
  services live there). Redirects are not followed.
- `mediaKinds`: `[]` or both is every asset event; one of them only the
  `asset.*` events of items of that kind (`annotation.changed`, runs and
  accounts are not filtered).
- `file.*` (addition): delivered only while the webhook's `createdBy` sees
  the files of the event's account ([files.md](files.md)); otherwise
  withheld like events of hidden photos. `mediaKinds` does not filter them.
- `batch`: only `sync.completed`, `sync.failed` and the account events; each
  run's event lists the items it added (`addedAssets`), so a service that
  works in batches is not flooded during a large sync.
- A new webhook starts after the newest event; so does one turned on again
  (what happened while it was off is not sent; deliveries queued before it
  was turned off still go out). Its secret cannot be shown again or
  replaced: to change it, add a new webhook and remove the old one.
- `POST …/test` queues an event of kind `webhook.test` for this webhook
  only, also while it is turned off, and sends it at once; it is tried once.
  `…/resend` queues the delivery's event again as **the same delivery**: its
  `attempts` start again from 0, its last result stays until the next try,
  and it is sent at once (a delivery being sent right now is left alone).
  The answer of both is the queued delivery.
- `GET …/deliveries`: `limit` 1 to 200 (default 50); `next` is the `before`
  of the next page, null at the end.
- Errors: `422 validation.failed` with `name.required`, `webhook.url_invalid`,
  `webhook.events_required`, `value.invalid` (an unknown event kind or media
  kind), `integration.accounts_required`; `403
integration.account_not_visible`; `404 not_found`.
- Audit: `integration.create` "{actor} added a webhook.", `integration.update`
  "{actor} changed a webhook." (detail: the fields changed), `integration.enable`
  "{actor} turned on a webhook.", `integration.disable` "{actor} turned off a
  webhook.", `integration.delete` "{actor} removed a webhook.".

### Deliveries

```ts
Delivery = {
  id,
  eventId: string, // the event's id (`evt_…`), the webhook-id header
  eventKind: string, // an EventKind, or `webhook.test`
  state: 'pending' | 'delivering' | 'delivered' | 'failed',
  attempts: number, // tries so far; 0 before the first
  nextAttemptAt: string | null, // while pending after a failure
  lastStatus: number | null, // the HTTP status of the latest try
  lastError: string | null, // no answer: `timeout`, `connect`, `tls`, `request`; `withheld` (below)
  responseExcerpt: string | null, // the first 1000 characters of the latest answer
  durationMs: number | null,
  createdAt,
  deliveredAt: string | null,
}
```

The server's OpenAPI description names it `WebhookDeliveryView`, and the
page of `GET …/deliveries` `WebhookDeliveryList`; a notification channel's
deliveries are `ChannelDeliveryList` ([system.md](system.md)).

The catalog keeps one row per delivery with its latest try: a delivery that
failed once and then went through shows as delivered, with `attempts` 2.
An answer other than 2xx, or none within 10 seconds, is a failure, tried
again after 30 seconds, then twice as long each time up to 6 hours, 8 tries
in all (then `failed`). A delivery whose account the webhook may no longer
receive (taken from the webhook or from its creator), or whose photo was
hidden since, is not sent when its turn comes: it ends `failed` with
`lastError` `withheld`. The page reloads the log every second while a
delivery waits for its first try, so a test event's result shows by itself.

### Requests and signatures

Each delivery is a `POST` of the event (below) as JSON, signed the
[Standard Webhooks](https://www.standardwebhooks.com/) way, so their
libraries can check it:

| Header              | Value                                                                                                                                             |
| ------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------- |
| `webhook-id`        | The event's `id`: the same on every try and every resend, for receivers to drop repeats (deliveries are at least once)                            |
| `webhook-timestamp` | The time of this try, in Unix seconds                                                                                                             |
| `webhook-signature` | `v1,` and the base64 of HMAC-SHA256(key, `<webhook-id>.<webhook-timestamp>.<body>`), the key being the bytes the base64 after `whsec_` stands for |
| `content-type`      | `application/json`                                                                                                                                |

A receiver checks the signature against the raw body before reading it,
and refuses a timestamp more than 5 minutes from its own clock, so a
recorded request cannot be played again later.

## Events

What webhooks are sent and what services pull; the same form for both.

```ts
Event = {
  id: string,               // `evt_…`, unique
  type: EventKind | 'webhook.test',
  createdAt: string,
  cursor: string,           // its position, for pulling
  accountId: string | null,
  data: object              // by type, below
}

EventAsset = {
  id, accountId, libraryId, recordName,   // recordName: iCloud's record of the item
  kind: 'photo' | 'video' | 'unknown',
  flags: MediaFlag[],                     // as in lists (library.md)
  takenAt: string | null, tzOffset: number | null, localDate: 'YYYY-MM-DD',
  favorite: boolean, title: string | null, filename: string | null,
  icloudState: 'present' | 'recently_deleted' | 'gone',
  area: 'library' | 'hidden' | 'trash',
  files: { kind, path, size, sha256, state }[],   // path: relative to the account's backup folder
  url: string,              // GET it for the item's detail (catalog:read)
  originalUrl: string       // GET it for the original (files:read)
}
```

| `type`                            | When                                                                                | `data`                                                                                      |
| --------------------------------- | ----------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------- |
| `asset.added`                     | A new item's backup files are written and checked                                   | `{ asset: EventAsset }`                                                                     |
| `asset.updated`                   | iCloud changed what it says about an item announced before (a favourite, a title)   | `{ asset }`                                                                                 |
| `asset.deleted_in_icloud`         | An announced item left iCloud (its `icloudState` says where); it stays in the vault | `{ asset }`                                                                                 |
| `asset.trashed`, `asset.restored` | An item went to the vault's trash (removed by someone, or mirror mode), came back   | `{ asset, reason? }` (`removed`, `mirror`)                                                  |
| `asset.purged`                    | An item was cleared from the vault's trash; its files are gone                      | `{ asset, reason }`                                                                         |
| `annotation.changed`              | An annotation was written or deleted                                                | `{ assetId, namespace, deleted: boolean, url }` (url: the annotation)                       |
| `sync.completed`, `sync.failed`   | A sync ended                                                                        | `{ runId, status, counts, error, addedAssets: string[] }` (counts: the engine's, camelCase) |
| `account.needs_reauth`            | The account must sign in to Apple again                                             | `{ code }`                                                                                  |
| `account.deletions_held`          | Mirror mode held an unusually large deletion for a decision                         | `{ due, libraryItems, what? }` (`what: 'files'` for files; left out for photos)             |
| `webhook.test`                    | `POST /webhooks/{id}/test` (this webhook only, never pulled)                        | `{ webhookId, message }`                                                                    |
| `file.added`                      | A new file of iCloud Drive is on the NAS and checked (addition)                     | `{ file: EventFile }`                                                                       |
| `file.updated`                    | A file's content changed in iCloud and the new content is on the NAS                | `{ file, previousSha256 }`                                                                  |
| `file.moved`                      | A file or folder was renamed or moved in iCloud (and on the NAS)                    | `{ file, previousPath }`                                                                    |
| `file.deleted_in_icloud`          | An announced file or folder left iCloud; it stays in the vault                      | `{ file }`                                                                                  |
| `file.trashed`, `file.restored`   | A file or folder went to the files' trash (removed, or mirror mode), came back      | `{ file, reason? }` (`removed`, `mirror`)                                                   |
| `file.purged`                     | A file or folder was cleared from the trash; its files are gone from the NAS        | `{ file, reason }`                                                                          |

```ts
EventFile = {
  id,
  accountId,
  kind: 'folder' | 'file',
  name: string,
  path: string, // relative to the account's files folder, as on the NAS
  size: number | null,
  modifiedAt: string | null,
  sha256: string | null, // hex, files on the NAS
  icloudState: 'present' | 'recently_deleted' | 'gone',
  url: string, // GET it for the item's details (drive:read)
  contentUrl: string | null, // GET it for the content (drive:read)
}
```

The events are written in the same transaction as the change they report
(an outbox), so a change that happened always has its event. They are kept
30 days (longer while a webhook still has to deliver one). A service that
writes annotations hears of its own writes as `annotation.changed`; it can
ignore the events of its own `namespace`.

### Pulling events

For services that cannot receive webhooks.

`GET /integrations/events?after=<cursor>&limit=<n>` → `200 { items: Event[], next: string }`

- The events of the caller's accounts after `after`, oldest first
  (`catalog:read`; a web session reads its own accounts' events). `file.*`
  events come only with `drive:read` (a web session: for the accounts whose
  files it sees); a token with `drive:read` alone pulls only those. Without
  `after`: from the oldest event kept. `after=now`: no items, only the
  cursor of the newest event, to start from now.
- `next` is what to pass as `after` next time. When fewer than `limit`
  (1 to 1000, default 100) items came, there is nothing newer yet; `next`
  may then be past events the caller does not see.
- Errors: `422 validation.failed` (`after` not a cursor), `403
auth.forbidden` (a token with neither `catalog:read` nor `drive:read`).

`GET /events` is the website's live stream ([../api.md](../api.md)), not
this.

## Annotations

What integrations write back about an item: one JSON object per item and
namespace.

| Request                                       | Who                                          | Answer                                     |
| --------------------------------------------- | -------------------------------------------- | ------------------------------------------ |
| `PUT /assets/{id}/annotations/{namespace}`    | a token with `annotations:write`, its own ns | `200 Annotation`: written or replaced      |
| `GET /assets/{id}/annotations/{namespace}`    | sessions and tokens (`catalog:read`)         | `200 Annotation`, `404` when there is none |
| `DELETE /assets/{id}/annotations/{namespace}` | as `PUT`                                     | `204`, `404` when there is none            |

```ts
Annotation = {
  id,
  assetId,
  namespace,
  body: object, // as written
  createdAt,
  updatedAt,
  source: string, // the writing token's name (the namespace when unknown)
}
```

The body of `PUT` is the annotation itself, a JSON object of at most 256 KiB.
These keys are agreed, and must have their shape when present; the website
shows them as described in [viewer.md](viewer.md); anything else is kept as
written and shown as JSON:

| Key           | Shape                                                                                 |
| ------------- | ------------------------------------------------------------------------------------- |
| `labels`      | `string[]`: at most 1000, each 1 to 200 characters                                    |
| `description` | `string`: at most 20,000 characters                                                   |
| `faces`       | `{ box: Box, name?: string \| null }[]`: at most 1000                                 |
| `objects`     | `{ label: string, box: Box, confidence?: number }[]`: at most 1000; confidence 0 to 1 |

`Box` is `{ x, y, width, height }`, fractions (0 to 1) of the photo as shown
(orientation applied), from its top left, inside the photo (`x + width` and
`y + height` at most 1, `width` and `height` above 0).

- Every text in the body (labels, the description, face names, object
  labels, and the texts of other keys) goes into the search index, so the
  album site's search finds the item (`q`); `annotationSource=<namespace>`
  lists the items a namespace annotated, and the search suggestions offer the
  `labels` ([albums.md](albums.md)).
- Each write or delete sends `annotation.changed`.
- Errors, in this order: `403 annotation.token_required` (a web session),
  `403 token.scope_missing` (`args.scope` `annotations:write`), `403
annotation.namespace_forbidden` (another namespace; `args.namespace` is the
  token's), `404 not_found` (an item the token cannot see, hidden ones
  included, answers as a missing one), `422 validation.failed` with
  `fields.body` `annotation.not_object` or `annotation.too_large` (`args.max`),
  or `annotation.shape_invalid` on the key (`args.key`; `detail` says what
  is wrong).

## Errors

| Code                              | Status | Message                                                                   |
| --------------------------------- | ------ | ------------------------------------------------------------------------- |
| `integration.account_not_visible` | 403    | You can only choose iCloud accounts you can see.                          |
| `token.scope_missing`             | 403    | This API token lacks the permission {scope}.                              |
| `annotation.token_required`       | 403    | Annotations are written by integrations, with an API token.               |
| `annotation.namespace_forbidden`  | 403    | This API token writes annotations only in its own namespace, {namespace}. |
| `name.required`                   | field  | Enter a name.                                                             |
| `token.scopes_required`           | field  | Choose at least one permission.                                           |
| `integration.accounts_required`   | field  | Choose at least one iCloud account.                                       |
| `token.namespace_required`        | field  | Writing annotations needs a namespace.                                    |
| `token.namespace_invalid`         | field  | Use 1 to 64 letters, digits, dots, dashes or underscores.                 |
| `token.expiry_past`               | field  | Choose a date in the future.                                              |
| `webhook.url_invalid`             | field  | Enter a web address that starts with https:// or http://.                 |
| `webhook.events_required`         | field  | Choose at least one event.                                                |
| `annotation.not_object`           | field  | An annotation must be a JSON object.                                      |
| `annotation.too_large`            | field  | An annotation can be at most {max} bytes of JSON.                         |
| `annotation.shape_invalid`        | field  | {key} does not have the agreed shape; see the details.                    |

## Events of the website's stream

None: the page reloads after its own changes and polls the delivery log
while a delivery waits.
