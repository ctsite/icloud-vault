# Removing from the vault, the trash, and what left iCloud

Conventions are in [../api.md](../api.md); the lists in
[library.md](library.md). Types: `src/api/model/library.ts` and
`src/api/model/trash.ts`; calls: `src/api/trash.ts`; mock:
`src/mocks/areas/trash.ts`; pages: `/trash` and `/left-icloud`. The server has all of them (the album API); the website's types are checked against its description (`src/api/generated/compat.ts`) and `fullstack/library.spec.ts` drives the pages against it with a synced library. The **addition** marks below record what was added beyond the catalog's first read API. They follow the
catalog's vault (`crates/icv-catalog/src/vault.rs`: `trash_assets`,
`restore_assets`, `purge_assets`, `trash_due`, `left_icloud`).

Removing from the vault puts items in the vault's trash. Nothing changes in
iCloud. Items stay in the trash for the trash period (`trashDays`, 30 by
default), can be restored meanwhile, and are then deleted from the NAS
("purged": their files, never a file another item still uses, and their
rows; a tombstone keeps later syncs from bringing them back). Items can also
be cleared from the trash at once, a few or all of them.

A photo that only left iCloud is not in the trash and is never called
deleted: it stays in the timeline, its albums and search, looking like any
other photo. The trash holds only what a person (or an account's mirror
mode) took out of the vault.

## Who may do what

Removing, restoring and clearing (now, or emptying the trash) are for the
owner of the item's account only (the catalog's `require_owner`; **changed**
2026-12-04, the super administrator no longer may, also not as a viewer). Viewers of a shared account see the trash of that account (who
removed what, and when) but cannot change it; the website shows the
actions disabled with the reason. A request naming any item the user may
not change is refused as a whole, and nothing changes.

Everyone sees the trash of the accounts whose photos they see (owned or
shared with them), as every list: [library.md](library.md), "Who sees what". Hidden items stay hidden in
the trash: they are listed, counted (`trashCount`) and shown only with the
password confirmed in the last 15 minutes; otherwise they answer `404
not_found` like any hidden item.

## The trash period

`GET /vault/summary` (see [../api.md](../api.md)) carries **`trashDays`**,
the instance's trash period in days (addition). The website says it before
removing ("they can be restored for 30 days") and on the trash page. The
catalog keeps the period per account (`accounts.trash_days`, set with the
sync mode: `policy.trashDays`, [accounts.md](accounts.md)); every item in the
trash carries its own `purgeAt`, so the days left are right whatever its
account's period.

## Listing the trash

The trash is a list like any other ([library.md](library.md)):
`GET /library/buckets?area=trash&order=removed&granularity=day` and
`GET /library/assets?area=trash&order=removed`, newest removal first,
grouped by the local day of removal: the website sends its offset from UTC
as `utcOffset` (minutes east, [library.md](library.md)) with both, so the
days are the browser's; without it they are the server's. `accounts` (or `account`) narrows it to
some accounts; the page takes `?account=<id>` in its own address for that.

The trash holds the items of shared albums too
([shared-albums.md](shared-albums.md)), every copy of the user's: removed
from the vault, or following iCloud's deletions (`trashedBy: null`, like
mirror mode). They are restored, cleared and purged like the others.

Items in the trash carry, besides `trashedAt` (server additions):

```ts
trashedBy: UserSummary | null // who removed it; null when following iCloud's deletions put it there
purgeAt: string // when it will be deleted from the NAS: trashedAt + the account's trashDays
```

The page groups by the day of `trashedAt`, names who removed the day's
items and from which accounts ("Ming Wang, Ming's iCloud"; "Followed
iCloud" for `trashedBy: null`, as mirror mode and a shared album's
following both put items there), and labels each item with the whole calendar days
until the day of `purgeAt` ("17 days left"; "Last day" on that day).

## Remove

`POST /library/remove` body `{ ids: string[] }` (1 to 10,000)

- `200 { removed, vaultOnly }`: how many went to the trash, and how many of
  those were kept only in the vault. Items already in the trash are left as
  they are.
- `403 library.remove_forbidden` "Only the account's owner can remove its
  photos from the vault." when any item's
  account is one the user may not change (nothing is removed).
- `404 not_found` when any id is unknown or not visible to the user (a
  hidden item without the password confirmed, an item already purged).
- `422 validation.failed` for an empty or too long list.

Event: `library.changed` `{ reason: 'removed' }`. Audit: `assets.trash`.

## Restore

`POST /library/restore` body `{ ids: string[] }` (1 to 10,000)

- `200 { restored }`: how many came back to where they were (the library,
  or the hidden photos for hidden items). Items not in the trash are left as
  they are (not counted).
- `403 library.trash_forbidden` "Only the account's owner can restore or
  clear its photos in the trash." when any
  item's account is one the user may not change (nothing changes).
- `404 not_found`, `422 validation.failed` as for removing.

Event: `library.changed` `{ reason: 'restored' }`. Audit: `assets.restore`.

## Clear now

`POST /library/purge` body `{ ids: string[] }` (1 to 10,000)

- `200 { purged }`: how many were deleted from the NAS. Items not in the
  trash are skipped (not counted): this never deletes a photo straight from
  the library.
- `403 library.trash_forbidden`, `404 not_found`, `422 validation.failed`
  as for restoring.

Event: `library.changed` `{ reason: 'purged' }`. Audit: `assets.purge` with
`detail.reason: 'now'`.

## Empty the trash

`POST /library/empty-trash` body `{ accounts?: string[] }`

- Without `accounts`: the trash of every account the user may clear (those
  they own). Items of accounts the user only views stay.
- With `accounts`: only those accounts' trash.
- `200 { purged }`.
- `403 library.trash_forbidden` when a named account is one the user may
  not change; `404 not_found` when a named account is not visible to the
  user; `422 validation.failed` for an empty `accounts` list.

Event: `library.changed` `{ reason: 'purged' }`. Audit: `assets.purge` with
`detail.reason: 'empty'`.

## The end of the trash period

Items whose `purgeAt` has passed are deleted from the NAS by the service:
the last step of each sync, and the scheduler once an hour for accounts that
do not sync (as the catalog's `trash_due`). So an item can stay up to about
an hour past its `purgeAt`; the website labels it "Last day" meanwhile.
Event: `library.changed` `{ reason: 'purged' }`. Audit: `assets.purge` by
the service, with `detail.reason: 'expired'`.

The mock does this before answering every request, once the library exists,
so `page.clock` and fake timers move items out of the trash on time.

## Mirror mode

An account in mirror mode sends photos that left iCloud to the trash on its
own (the catalog's `TrashReason::Mirror`): `trashedBy` is null. When it
holds unusually many back, `POST /accounts/{id}/held/confirm`
([accounts.md](accounts.md)) puts those photos in the trash; they wait out
the trash period like any other and can be restored.

## What left iCloud

`/left-icloud` lists the photos that left iCloud in the last 30 days and
are still in the vault (not in the trash), the last to leave first, grouped
by the local day they left, naming the iCloud account. It is the library's
list with `order=left&inIcloud=false&from=<29 days before today>&utcOffset=<the
browser's>` (and `accounts` for `?account=<id>`, which the account pages
link with); `from` and the day groups are then the browser's days. Hidden
photos are not listed there. Chosen photos are removed from the vault with
`POST /library/remove`; whatever is left stays for good. No count of these
photos is shown anywhere (navigation, albums, Me): it is for tidying up when
there is time, not a to-do list.

## The figures

What the other pages count follows the trash:

- An account's `itemCount` (library and hidden, not the trash) drops when its
  items go to the trash and rises when they are restored.
- An account's `vault.onlyInVaultCount` and the vault summary's
  `onlyInVaultCount` count the photos no longer in iCloud that are not in
  the trash (the catalog's `icloud_state <> 0 AND area <> 2`, hidden ones
  included): they drop when such photos are removed and rise when they are
  restored. Clearing changes neither (the items had already left them).
- The vault summary's `trashCount` is the trash of the accounts the user
  owns: what `area=trash&accounts=<owned>` lists.

## Audit entries

One entry per iCloud account and action, as the catalog writes them
(`target: account`, `detail: { count, reason?, assets }`, `assets` the first
100 ids). The server words them only as "{actor}: {action}." today;
**server addition**: these messages (args `actor`, `count`, `account`, and
`days` for the end of the trash period), singular and plural:

| Action           | `detail.reason`            | Message                                                                              |
| ---------------- | -------------------------- | ------------------------------------------------------------------------------------ |
| `assets.trash`   | `removed`                  | {actor} removed {count} items of {account} from the vault.                           |
| `assets.restore` |                            | {actor} restored {count} items of {account} from the trash.                          |
| `assets.purge`   | `now`, `empty`             | {actor} cleared {count} items of {account} from the trash.                           |
| `assets.purge`   | `expired` (by the service) | {count} items of {account} were deleted from the NAS after {days} days in the trash. |

The singular forms read "{count} item" (and "was deleted"). Mirror mode's
held photos are audited by the confirmation itself (`deletions.confirm`).

## Events

`library.changed` (`{ reason: 'removed' | 'restored' | 'purged' }`, to
everyone): every list reloads (`useLibraryEvents`). The website's own
changes also reload the vault summary and the accounts.
