# The audit log

Administrative actions and sign-ins, newest first, for administrators. The
server implements `GET /audit` (`crates/icv-server`, `src/routes/activity.rs`);
this document follows it. Types:
`src/api/model/audit.ts` (checked against the server's in
`src/api/generated/compat.ts`); calls: `src/api/audit.ts`; mock:
`src/mocks/areas/audit.ts`; page: `/admin/audit`. Conventions and errors are
in [../api.md](../api.md).

## Listing

`GET /audit?account=&action=&actor=&actingAs=&person=&acting=&since=&before=&limit=` → `200 AuditPage`

```ts
AuditPage = { items: AuditEntry[], nextBefore: string | null }   // pass nextBefore as `before`; null at the end
AuditEntry = {
  id, at,
  actorUserId: string | null,     // the user who did it
  actorTokenId: string | null,    // or the API token
  actorName: string | null,       // the user name when it was written; `system` for the service, `token:<name>` for a token
  actingAsUserId: string | null,  // addition: the user it was done as, while the super administrator (the actor) was signed in as them
  actingAsName: string | null,    // their user name when it was written
  action: string,                 // what happened: `user.create`, `auth.sign_in`, …
  targetType: string | null,      // `user`, `token`, `integration`…
  targetId: string | null,
  accountId: string | null,       // the iCloud account it concerns
  ip: string | null,              // the client's address
  detail: object,                 // what the action recorded besides (names, roles, ports)
  message: string,                // the summary: an English message key with {placeholders}
  args: object                    // fills the placeholders: `actor` and `target` are user names, `previous` (an owner change) the owner before by display name, `setting` a settings key, `action` the action
}
```

| Parameter  | Meaning                                                                                                                                                                                                                                                                                                                                                                                   |
| ---------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `account`  | Only entries about this iCloud account.                                                                                                                                                                                                                                                                                                                                                   |
| `action`   | Only these actions: up to 50, comma-separated, each exact (`user.create`) or a prefix ending in `.*` (`token.*,integration.*`), for the kind filters. `auth.*` keeps `auth.sign_in`, not `authx.sign_in`.                                                                                                                                                                                 |
| `actor`    | Only what this user did (for the super administrator, also what they did signed in as someone else).                                                                                                                                                                                                                                                                                      |
| `actingAs` | **Addition**: only what the super administrator did signed in as this user.                                                                                                                                                                                                                                                                                                               |
| `person`   | **Addition** 2026-12-04, for the "who" filter: only entries about what this user did or what was done as them: what `actor` and `actingAs` give together, and the beginning and end of each time the super administrator signed in as them (`auth.impersonation_start`, `auth.impersonation_end` about them). For the super administrator: what they did, also signed in as someone else. |
| `acting`   | **Addition** 2026-12-04, for the "signing in as someone" kind: `true` keeps only what was done while signed in as someone (`actingAsName` set, which stays when the person is deleted) and the beginnings and ends (`auth.impersonation_start`, `auth.impersonation_end`); `false` only the rest.                                                                                         |
| `since`    | Only entries at or after this time (RFC 3339), for the time filter.                                                                                                                                                                                                                                                                                                                       |
| `before`   | Entries older than this id: the `nextBefore` of the previous page.                                                                                                                                                                                                                                                                                                                        |
| `limit`    | 1 to 500, default 100.                                                                                                                                                                                                                                                                                                                                                                    |

Errors: `401 auth.unauthenticated`, `403 auth.forbidden` (not an
administrator), `422 validation.failed` with `value.invalid` on `action` (an
empty item, a `*` anywhere but in a `.*` end, more than 50) or on `since` (not
RFC 3339), and `422 validation.failed` (no field) when `acting` is neither
`true` nor `false`. The server refuses unknown parameters. The filters
combine (each narrows the list), so `person` with `acting=true` is the times
someone was signed in as this person (or, for the super administrator, the
times they signed in as someone).

## Signing in as someone else

**Addition**. While the super administrator is signed in as someone else
([../api.md](../api.md), Session), every entry names both: the super
administrator as the actor (`actorUserId`, `actorName`, and `actor` in `args`)
and the person in `actingAsUserId` and `actingAsName`. The page shows such
entries as the super administrator's, "as" the person. Where it begins and
where it ends are entries of their own, by the super administrator, about the
person (`targetType` `user`), without `actingAs*`:

| Action                     | `detail`                              | Message                                                                                     |
| -------------------------- | ------------------------------------- | ------------------------------------------------------------------------------------------- |
| `auth.impersonation_start` |                                       | {actor} signed in as {target}.                                                              |
| `auth.impersonation_end`   | `reason: 'stopped'`, `since`          | {actor} stopped signing in as {target}.                                                     |
|                            | `reason: 'idle'`, `minutes`, `since`  | {actor} stopped signing in as {target} after {minutes} minutes without activity.            |
|                            | `reason: 'signed_out'`, `since`       | {actor} stopped signing in as {target} by signing out.                                      |
|                            | `reason: 'session_expired'`, `since`  | {actor} stopped signing in as {target}: the session expired.                                |
|                            | `reason: 'role_transferred'`, `since` | {actor} stopped signing in as {target}: the super administrator role moved to someone else. |
|                            | `reason: 'user_disabled'`, `since`    | {actor} stopped signing in as {target}: the user was disabled.                              |
|                            | `reason: 'user_deleted'`, `since`     | {actor} stopped signing in as {target}: the user was deleted.                               |

`since` is when it began (milliseconds since the epoch, as written), so the
page can pair an end with its beginning. `signed_out` also covers the session
being removed otherwise (a new sign-in in the same browser, signing out every
browser). Confirming a password while signed in as someone
(`auth.elevate`, `auth.password_confirm_failed`) names the super
administrator as the target: it was their password.

## The page's filters

The page sends these `action` values for its kinds of action:

| Kind            | `action`                         |
| --------------- | -------------------------------- |
| Sign-ins        | `auth.*`                         |
| Users           | `user.*,setup.*`                 |
| Access          | `access.*`                       |
| iCloud accounts | `account.*,files.*`              |
| Settings        | `settings.*,network.*,channel.*` |
| Integrations    | `token.*,integration.*`          |

Time: the last 24 hours, 7 days or 30 days, as `since`.

## Messages

The page shows `message` translated and filled from `args`, with people's
display names in place of their user names where `actorUserId` and a `user`
target are known (the server already sends `previous` of an owner change as
the display name: the user's current one, or the one written with the entry
once the user is gone), and the settings keys (`instance`, `security`, `updates`,
`users_may_link_accounts`) by their names on the System settings page. Every
message the server can send is in `crates/icv-server/messages.json` and
translated. For actions the server words only as "{actor}: {action}." the
page has its own sentences, which the server could adopt as message keys:

| Action                | Sentence                      |
| --------------------- | ----------------------------- |
| `integration.create`  | {actor} added a webhook.      |
| `integration.update`  | {actor} changed a webhook.    |
| `integration.enable`  | {actor} turned on a webhook.  |
| `integration.disable` | {actor} turned off a webhook. |
| `integration.delete`  | {actor} removed a webhook.    |

Who writes which entries: [users.md](users.md) (users, passwords, two-step
verification, the super administrator), [accounts.md](accounts.md) (access:
`access.grant`, `access.self_grant`, `access.revoke`),
[integrations.md](integrations.md) (tokens and webhooks),
[trash.md](trash.md) (`assets.trash`, `assets.restore`, `assets.purge`:
removing photos from the vault, restoring and clearing them),
[files.md](files.md) (`files.enable`, `files.disable`, `files.update`,
`files.trash`, `files.restore`, `files.purge`: the backup of files and its
trash; `access.files_grant`, `access.files_revoke`: who sees the files),
[shared-albums.md](shared-albums.md) (`deletions.confirm`,
`deletions.dismiss` with `detail.what: 'shared_album'`: what a shared album
held back), the session
endpoints (`auth.sign_in`, `auth.sign_in_failed`, `auth.locked`, …) and
settings (`settings.update`, `network.apply`, …), the notification channels
(`channel.create`, `channel.update`, `channel.delete`, worded by the server
with the channel's name, [system.md](system.md)) and the backup roots
(`roots.add`, `roots.remove`).

## Events

None: the page reloads when it is opened and after the website's own changes.
