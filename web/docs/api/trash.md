# Removing from the vault, the trash, and what left iCloud

Conventions are in [../api.md](../api.md); the lists in
[library.md](library.md). Types: `src/api/model/library.ts`; calls:
`src/api/trash.ts`; mock: `src/mocks/areas/trash.ts`. All of it is an
addition.

Removing from the vault puts items in the vault's trash. Nothing changes in
iCloud. Items stay in the trash for the instance's `trashDays` (30 by
default), then are deleted from the NAS.

## Who may remove

The owner of the item's account and the super administrator. Viewers of a
shared account cannot (the account list's `access` is `viewer`); the website
shows the action disabled with the reason.

## Remove

`POST /library/remove` body `{ ids: string[] }` (1 to 10,000)

- `200 { removed, vaultOnly }`: how many went to the trash, and how many of
  those were kept only in the vault. Items already in the trash are left as
  they are.
- `403 library.remove_forbidden` "Only the account's owner or the super
  administrator can remove its photos from the vault." when any item's
  account is not the user's own (nothing is removed).
- `404 not_found` when any id is unknown or not visible to the user.
- `422 validation.failed` for an empty or too long list.

Event: `library.changed` `{ reason: 'removed' }`.

<!-- The trash (restore, purge, empty), the review of what left iCloud and
the audit entries are written with the trash pages. -->
