# API tokens and webhooks

Integrations let analysis services read the vault and write results back (API
tokens), and hear about new photos and finished syncs (webhooks). The server
has no routes for them yet: **every endpoint here is an addition**, shaped
after the catalog (`crates/icv-catalog`: `src/tokens.rs` for `api_tokens`,
`src/events.rs` for `integrations`, `deliveries` and the event kinds). What
the catalog cannot supply is marked **server addition**. Types:
`src/api/model/integrations.ts`; calls: `src/api/integrations.ts`; mock:
`src/mocks/areas/integrations.ts`; page: `/admin/integrations`. Conventions
and errors are in [../api.md](../api.md).

## Who may do what

- Administrators only (the catalog's `require_admin`): others get `403
auth.forbidden`.
- A token or webhook reaches only iCloud accounts its creator can see (owner,
  viewer, or every account for the super administrator): another account is
  `403 integration.account_not_visible`. An administrator who needs one adds
  themself as its viewer first (audited, see [users.md](users.md)). At use,
  the catalog narrows the accounts again to what the creator can see then.

## API tokens

```ts
ApiToken = {
  id, name,
  hint: string | null,        // the first characters of the token (`icv_7Kq2`), to recognise it
  scopes: ('catalog:read' | 'files:read' | 'annotations:write')[],
  accounts: string[],         // account ids
  namespace: string | null,   // where it writes annotations; set with annotations:write
  createdBy: string | null,   // user id
  createdAt, expiresAt: string | null,   // null: does not expire
  lastUsedAt: string | null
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
- Scopes: `catalog:read` (search, metadata and events), `files:read`
  (originals and derivatives), `annotations:write` (annotations in the token's
  namespace).
- Errors: `422 validation.failed` with `name.required` (1 to 100 characters),
  `token.scopes_required`, `integration.accounts_required`,
  `token.namespace_required` (with `annotations:write`),
  `token.namespace_invalid`, `token.expiry_past`; then `404 not_found` for an
  unknown account and `403 integration.account_not_visible`. Revoking an
  unknown or revoked token is `404 not_found`.
- Audit: `token.create` "{actor} created an API token." (detail: name, scopes,
  accounts, namespace) and `token.revoke` "{actor} revoked an API token.".

## Webhooks

```ts
Webhook = {
  id, name, url,
  events: EventKind[],            // the kinds delivered (the catalog's empty list, all, is sent as every kind)
  accounts: string[],
  mediaKinds: ('photo' | 'video')[],  // the catalog's filter.media_kinds; empty: both
  batch: boolean,                 // only run and account events, not one per photo
  enabled: boolean,
  createdBy: string | null, createdAt,
  status: 'ok' | 'failing' | 'idle' | 'disabled'   // server addition, from the latest delivery
}
EventKind = 'asset.added' | 'asset.updated' | 'asset.deleted_in_icloud' | 'annotation.changed'
          | 'sync.completed' | 'sync.failed' | 'account.needs_reauth'
```

`status`: `disabled` when turned off; else from the latest delivery that was
tried: `ok` if it was delivered, `failing` if it failed or waits for a retry,
`idle` when nothing was tried yet.

| Request                                              | Body                                                                 | Answer                                          |
| ---------------------------------------------------- | -------------------------------------------------------------------- | ----------------------------------------------- |
| `GET /webhooks`                                      |                                                                      | `200 { items: Webhook[] }`                      |
| `POST /webhooks`                                     | `{ name, url, events, accounts, mediaKinds, batch }`                 | `201 { webhook: Webhook, secret: string }`      |
| `PATCH /webhooks/{id}`                               | any of `{ name, url, events, accounts, mediaKinds, batch, enabled }` | `200 Webhook`                                   |
| `DELETE /webhooks/{id}`                              |                                                                      | `204`, with its delivery log                    |
| `POST /webhooks/{id}/test`                           |                                                                      | `202 Delivery` (server addition)                |
| `GET /webhooks/{id}/deliveries?before=&limit=`       |                                                                      | `200 { items: Delivery[], next }`, newest first |
| `POST /webhooks/{id}/deliveries/{deliveryId}/resend` |                                                                      | `202 Delivery` (server addition)                |

- `secret` is the signing secret (`whsec_…`), shown only in this answer; the
  catalog keeps it sealed with its key id. Each request carries a signature
  made with it.
- `PATCH` with fields other than `enabled` is a server addition (the catalog
  can only turn a webhook on or off).
- A new webhook starts after the newest event (the catalog's cursor).
- `POST …/test` queues an event of kind `webhook.test` for this webhook only;
  `…/resend` queues the delivery's event again as a new delivery. Both are
  sent like any other: the answer is the queued delivery.
- Errors: `422 validation.failed` with `name.required`, `webhook.url_invalid`
  (http or https), `webhook.events_required`, `integration.accounts_required`;
  `403 integration.account_not_visible`; `404 not_found`.
- Audit (the server has no sentences for these yet; it sends "{actor}:
  {action}.", and the page words them, see [audit.md](audit.md)):
  `integration.create`, `integration.update` (server addition),
  `integration.enable`, `integration.disable`, `integration.delete`.

### Deliveries

```ts
Delivery = {
  id,
  eventId,
  eventKind: string, // an EventKind, or `webhook.test`
  state: 'pending' | 'delivering' | 'delivered' | 'failed',
  attempts: number, // tries so far; 0 before the first
  nextAttemptAt: string | null, // while pending after a failure
  lastStatus: number | null, // the HTTP status of the latest try
  lastError: string | null, // no answer: `timeout`, `connect`, `tls`, or other text
  responseExcerpt: string | null, // the first characters of the latest answer
  durationMs: number | null,
  createdAt,
  deliveredAt: string | null,
}
```

The catalog keeps one row per delivery with its latest try: a delivery that
failed once and then went through shows as delivered, with `attempts` 2.
Failures are retried with backoff until the retry policy gives up
(`failed`). The page reloads the log every second while a delivery waits for
its first try, so a test event's result shows by itself.

## Errors

| Code                              | Status | Message                                                                          |
| --------------------------------- | ------ | -------------------------------------------------------------------------------- |
| `integration.account_not_visible` | 403    | You can only choose iCloud accounts you can see. Add yourself as a viewer first. |
| `name.required`                   | field  | Enter a name.                                                                    |
| `token.scopes_required`           | field  | Choose at least one permission.                                                  |
| `integration.accounts_required`   | field  | Choose at least one iCloud account.                                              |
| `token.namespace_required`        | field  | Writing annotations needs a namespace.                                           |
| `token.namespace_invalid`         | field  | Use 1 to 64 letters, digits, dots, dashes or underscores.                        |
| `token.expiry_past`               | field  | Choose a date in the future.                                                     |
| `webhook.url_invalid`             | field  | Enter a web address that starts with https:// or http://.                        |
| `webhook.events_required`         | field  | Choose at least one event.                                                       |

## Events

None yet: the page reloads after its own changes and polls the delivery log
while a delivery waits.
