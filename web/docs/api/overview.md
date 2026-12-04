# The administration overview

What `/admin` shows, for administrators and the super administrator. Most of
it comes from endpoints described elsewhere:

| Part                                  | Source                                                                                                                                                                     |
| ------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| The summary line and the backup cards | `GET /accounts?scope=manage` ([../api.md](../api.md)), live through `sync.progress`                                                                                        |
| Needs attention                       | `GET /notifications?filter=needs_action`: the items that need action, with their title, body and link; and every account `GET /attention` lists that none of them is about |
| Retry (an account that stopped)       | `POST /accounts/{id}/sync` ([accounts.md](accounts.md))                                                                                                                    |
| Vault                                 | `GET /vault/summary` (the signed-in user's own accounts)                                                                                                                   |
| New version                           | `GET /attention` (`update`), and the updates endpoints ([updates.md](updates.md))                                                                                          |
| Storage                               | `GET /storage` (below)                                                                                                                                                     |
| Recent activity                       | `GET /activity` (below)                                                                                                                                                    |

Both endpoints below are the server's, for administrators; others get `403
auth.forbidden`. Types: `src/api/model/overview.ts`; mock:
`src/mocks/areas/overview.ts`.

**Needs attention.** An account can need sign-in or have stopped without a
notification that asks for action: one that stopped before any
administrator existed, or one whose notice was read. `GET /attention` still
lists it, so the overview adds each such account, worded as its
notification would be ("{account} needs sign-in", "{account} stopped after
repeated failures") and leading to the account.

## Storage

`GET /storage` → `200 StorageSummary`

```ts
StorageSummary = {
  roots: {
    path: string,            // an allowed backup root
    totalBytes: number,      // its disk
    freeBytes: number,
    accounts: { id, name, usedBytes, photosBytes, filesBytes, disabled: boolean }[]   // accounts with folders under it
  }[],
  cache: { path: string, usedBytes: number },  // thumbnails and previews
  totals: { photosBytes: number, filesBytes: number, cacheBytes: number }   // addition
}
```

An account's `usedBytes` under a root is `photosBytes` (its photos folder:
the account folder's `photos/`, [accounts.md](accounts.md), "The account
folder") plus `filesBytes` (its files folder, `files/`,
[files.md](files.md)), each counted under the root it lies in. `totals` (addition) splits everything in three
for the overview's bar: photos, files, and the cache's thumbnails and
previews.

The website marks a root whose disk has less than 5 % free. A disk the
server cannot read has `totalBytes` and `freeBytes` 0: the website then says
its free space can't be read and draws no bar.

## Recent activity

`GET /activity?limit=10` → `200 { items: ActivityItem[] }` (1 to 50), newest
first: what happened to the backups and changes people made to access. The
audit log ([audit.md](audit.md)) keeps the full record; this is the short
version for the overview. As the server lists it:

- each account's recent runs that succeeded or failed (not dry runs, not
  cancelled or interrupted ones);
- "started its first sync" only while that first sync runs;
- viewers added by someone (`access.grant` with the viewer role, not
  another owner; older logs also hold administrators adding themselves,
  `access.self_grant`, which are left out).

People are named by their **user names** (`ming`, not "Ming Wang"), as the
server writes them; accounts by their names.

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
