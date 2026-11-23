# The administration overview

What `/admin` shows, for administrators and the super administrator. Most of
it comes from endpoints described elsewhere:

| Part                                  | Source                                                                                                |
| ------------------------------------- | ----------------------------------------------------------------------------------------------------- |
| The summary line and the backup cards | `GET /accounts?scope=manage` ([../api.md](../api.md)), live through `sync.progress`                   |
| Needs attention                       | `GET /notifications?filter=needs_action`: the items that need action, with their title, body and link |
| Retry (an account that stopped)       | `POST /accounts/{id}/sync` ([accounts.md](accounts.md))                                               |
| Vault                                 | `GET /vault/summary` (the signed-in user's own accounts)                                              |
| New version                           | `GET /attention` (`update`), and the updates endpoints ([updates.md](updates.md))                     |
| Storage                               | `GET /storage` (below)                                                                                |
| Recent activity                       | `GET /activity` (below)                                                                               |

Both endpoints below are server additions. Others get `403 auth.forbidden`.
Types: `src/api/model/overview.ts`; mock: `src/mocks/areas/overview.ts`.

## Storage

`GET /storage` → `200 StorageSummary`

```ts
StorageSummary = {
  roots: {
    path: string,            // an allowed backup root
    totalBytes: number,      // its disk
    freeBytes: number,
    accounts: { id, name, usedBytes, disabled: boolean }[]   // backup folders under it
  }[],
  cache: { path: string, usedBytes: number }   // thumbnails and previews
}
```

The website marks a root whose disk has less than 5 % free.

## Recent activity

`GET /activity?limit=10` → `200 { items: ActivityItem[] }`, newest first: what
happened to the backups (syncs finished, started, failed) and changes people
made to access. The audit log ([audit.md](audit.md)) keeps the full record;
this is the short version for the overview.

```ts
ActivityItem = {
  id,
  at: string,
  tone: 'ok' | 'sync' | 'neutral' | 'err', // the dot beside it
  message: string, // English message key
  args: Record<string, unknown>,
  accountId: string | null,
}
```

| Message                                                      | `args`                        |
| ------------------------------------------------------------ | ----------------------------- |
| {account} finished syncing: {added} added, {updated} updated | `account`, `added`, `updated` |
| {account} started its first sync                             | `account`                     |
| {account} failed to sync: not enough disk space              | `account`                     |
| {account} failed to sync                                     | `account`                     |
| {actor} made {target} a viewer of {account}                  | `actor`, `target`, `account`  |
