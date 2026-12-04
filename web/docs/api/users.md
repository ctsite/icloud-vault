# Users and access

Users, their roles, their access to iCloud accounts, and the super
administrator. The server implements every endpoint here
(`crates/icv-server`, `src/routes/users.rs`); this document follows it. Types: `src/api/model/users.ts` (checked against
the server's in `src/api/generated/compat.ts`); calls: `src/api/users.ts`;
mock: `src/mocks/areas/users.ts`; pages: `/admin/users` and
`/admin/users/{id}`. Conventions, errors and the event stream are in
[../api.md](../api.md).

## Who may do what

- Every endpoint but `GET /super-admin`, `POST /super-admin/transfer` and
  `POST /users/{id}/impersonate` is for administrators (the super
  administrator included). Others get `403
auth.forbidden`; nobody signed in gets `401 auth.unauthenticated`.
- **The super administrator is protected.** Nobody else may reset their
  password, remove their two-step verification, sign them out, change their
  role, disable or delete them: `403 user.super_admin_protected`. Their
  display name may be changed. The holder may reset their own password, remove
  their own two-step verification and sign out their other browsers here, but
  not change their own role, disable or delete themself (also `403
user.super_admin_protected`): the role moves only by a transfer.
- **Administrators cannot change themselves**: demoting, disabling or deleting
  their own user is `409 user.cannot_change_self`.
- **One administrator always remains**: a change that would leave no
  administrator who can sign in is `409 user.last_admin`. The super
  administrator counts and cannot be disabled, so in practice it never
  happens.
- Administrators may reset another administrator's password and remove their
  two-step verification (the server protects only the super administrator).
- Who sees an iCloud account's photos is changed on the account
  (`PUT`/`DELETE /accounts/{id}/viewers/{userId}`,
  [accounts.md](accounts.md)); `GET /users/{id}` shows the same relation from
  the user's side. A viewer sees the photos, or the photos and the files
  ([files.md](files.md)): the files are granted on their own, so a viewer
  of the photos does not see the files unless given them. Which viewers see
  the files is the account's `fileViewers` ([accounts.md](accounts.md));
  `GrantView` does not say it.

## Types

```ts
UserView = {
  id, username, displayName,
  avatarColor: 0 | 1 | 2 | 3,
  role: 'super_admin' | 'admin' | 'user',
  language: string | null,          // 'zh-TW', 'en', or null to follow the browser
  mustChangePassword: boolean,      // asked for a new password at the next sign-in
  disabled: boolean,                // cannot sign in
  totpEnabled: boolean,
  lastLoginAt: string | null,       // the last sign-in (password or passkey)
  lastActiveAt: string | null,      // addition: the last use of the website, see below
  createdAt: string
}
UserListItem = UserView & {
  ownedAccounts: number,            // iCloud accounts the user owns
  viewableAccounts: number          // accounts the user may view, owned ones not counted
}
GrantView = {
  accountId,
  role: 'owner' | 'viewer',
  grantedBy: string | null,         // the user id of who gave it
  grantedAt: string
}
UserDetail = UserView & { grants: GrantView[], sessions: number }   // sessions: browsers signed in now
```

`lastActiveAt` is the later of `lastLoginAt` and the last time one of the
user's own browsers used the site (a request with their session, counted at
most once a minute per browser), so someone who stays signed in shows when
they were last here. It is kept when the browser signs out. Using an API
token does not count, nor does the super administrator signed in as the user
(that counts as the super administrator's own use). The users page shows it
as the last activity. **Addition** (2026-12-04).

## Endpoints

| Request                        | Body                                                                         | Answer                                                        |
| ------------------------------ | ---------------------------------------------------------------------------- | ------------------------------------------------------------- |
| `GET /users`                   |                                                                              | `200 { items: UserListItem[] }`, by user name                 |
| `POST /users`                  | `{ username, displayName, role, password?, mustChangePassword?, language? }` | `201 { user: UserView, generatedPassword: string \| null }`   |
| `GET /users/{id}`              |                                                                              | `200 UserDetail`                                              |
| `PATCH /users/{id}`            | `{ displayName?, role?, disabled? }`                                         | `200 UserView`                                                |
| `DELETE /users/{id}`           |                                                                              | `204`                                                         |
| `POST /users/{id}/password`    | `{ password?, mustChangePassword? }`                                         | `200 { generatedPassword: string \| null, passkeys: number }` |
| `DELETE /users/{id}/totp`      |                                                                              | `204`                                                         |
| `DELETE /users/{id}/sessions`  |                                                                              | `200 { count }`                                               |
| `GET /super-admin`             |                                                                              | `200 { id, username, displayName } \| null`                   |
| `POST /super-admin/transfer`   | `{ userId, password }`                                                       | `200 Session`                                                 |
| `POST /users/{id}/impersonate` |                                                                              | `200 Session`                                                 |

An unknown `{id}` is `404 not_found`.

### Creating a user

`role` is `admin` or `user`; `super_admin` is `422` with `fields.role.code`
`role.invalid`. Without `password` the server makes one (4 groups of 4
characters, such as `K7QP-4XWM-9TDA-H2RC`) and returns it once as
`generatedPassword`; such a password is always temporary
(`mustChangePassword` true). With `password`, `mustChangePassword` defaults to
true. The new user then signs in with a restriction
(`auth.password_change_required`, see [../api.md](../api.md)).

Errors: `422 validation.failed` with, per field, `username.invalid`,
`username.taken`, `display_name.required`, `password.required` (empty;
**addition**, replacing `password.too_short`: there is no minimum length),
`password.too_long` (over 1024 bytes), `language.invalid`, `role.invalid`. User names are 2–32
characters of `a-z 0-9 . _ -` starting with a letter or digit, trimmed and
stored in lower case; display names are 1–100 characters.

### Changing a user

Missing fields stay. The checks, in the server's order: `role: super_admin` →
`422 role.invalid`; with `role` or `disabled` given, the target is the super
administrator → `403 user.super_admin_protected`; a different `role`, or
`disabled: true`, on the caller's own user → `409 user.cannot_change_self`; an
empty display name → `422 display_name.required`; then `409 user.last_admin`.
Disabling ends the user's sessions.

### Deleting a user

The super administrator → `403 user.super_admin_protected`; the caller →
`409 user.cannot_change_self`; a user who owns iCloud accounts → `409
user.owns_accounts` with `args.count`, the server choosing the sentence for
one account or more (the accounts would be left without an owner: give
them another one first, [accounts.md](accounts.md)); then `409
user.last_admin`. Deleting removes the user's sessions and access to
accounts; the vault keeps every photo. The website does not offer deleting
an owner and says why with the same sentence, counted from
`ownedAccounts`.

### Resetting a password

Without `password` one is made and returned once; `mustChangePassword`
defaults to true. The user is signed out everywhere (the caller's own session
stays when they reset their own) and a sign-in lock is lifted. Passkeys are
not removed: `passkeys` says how many still sign in as the user, so the page
can offer to remove them (`DELETE /users/{id}/passkeys`), and when there are
any the user is notified (`security.password_reset`,
[passkeys.md](passkeys.md)). Errors: `403 user.super_admin_protected`, `422`
with `fields.password` `password.required` or `password.too_long`.

### Two-step verification and sessions

`DELETE /users/{id}/totp` turns the user's two-step verification off and drops
their recovery codes (for a lost phone). `DELETE /users/{id}/sessions` signs
the user out of every browser (keeping the caller's own) and answers how many
were signed out. Both: `403 user.super_admin_protected`.

### Handing on the super administrator role

**Addition**: `{ userId, passkey }` confirms with a passkey instead of the
password ([passkeys.md](passkeys.md)), and `GET`/`DELETE /users/{id}/passkeys`
show and remove a user's passkeys with the protections of two-step
verification.

Only the holder (`403 auth.forbidden` for anyone else), with their password.
The checks, in the server's order: `userId` is the caller → `422` with
`fields.userId` `user.same`; a wrong password → `422` with `fields.password`
`auth.password_incorrect`; no such enabled user → `404 not_found`. The new
holder may sign in as anyone from then on (and the role sees no photos by
itself: like everyone, they see their own accounts and those shared with
them); the caller becomes an administrator. The answer is the caller's renewed `Session` (new cookie and
CSRF token), which the website applies at once.

### Signing in as someone else

**Addition**. `POST /users/{id}/impersonate` lets the super administrator sign
in as another user, an administrator or not: the answer is the browser's
`Session`, now with that user as `user` and the super administrator as
`impersonator` (the cookie and the CSRF token do not change). What the session
then may do and see, what is not available meanwhile, how it ends and what the
audit log says are in [../api.md](../api.md) (Session, "Signing in as someone
else"). The user is not told. It is the only way the super administrator
sees someone else's photos: like everyone, they see only their own accounts
and those shared with them (**changed** 2026-12-04, see
[accounts.md](accounts.md), "Who can see it").

Only the super administrator (`403 auth.forbidden` for anyone else, `403
auth.token_not_accepted` with an API token). The checks, in the server's
order: no such user → `404 not_found`; the caller → `409
user.impersonate_self`; a disabled user → `409 user.impersonate_disabled`;
already signed in as someone → `403 auth.impersonating` (go back first with
`DELETE /session/impersonation`; there is no switching from one person to
another directly). The page offers it on each user but the super
administrator's own, and not for a disabled one.

**Confirming it's them first** (**changed** 2026-12-04, the user's
decision). Beginning needs the super administrator to have confirmed it's
them within the last 15 minutes: a sign-in, `POST /session/elevate` (the
password, or a passkey answering `POST /session/elevate/options`), or an
earlier start that carried a confirmation. Otherwise the request carries
one: `{ password }` or `{ passkey }` (the `Confirmation` of
[passkeys.md](passkeys.md)), checked and then noted, so beginning again
within those 15 minutes asks for nothing new (as the same person or someone
else, also after going back). Without either → `403 auth.reauth_required`
("Enter your password again to continue."). A wrong password → `422`
`fields.password.code` `auth.password_incorrect`, counted towards the super
administrator's sign-in lock (`429 auth.locked`) and written to the audit
log as `auth.password_confirm_failed`, as for every confirmation; a passkey
that does not pass → `401 passkey.not_registered` or `passkey.invalid`, `409
passkey.challenge_expired`. A confirmation given here is written to the
audit log as `auth.elevate`; it does not open the hidden area. These checks
come after those above.

The window is kept apart from the hidden area: beginning and going back
close the hidden area (`elevatedUntil` null) but leave the window as it is,
and while signed in as someone the hidden area still takes the super
administrator's own password or passkey: the confirmation given to begin
does not open it. Going back never asks. `GET /session` says when and how
the last confirmation that still counts was given (`confirmedAt`,
`confirmedWith`; null when none counts any more), so the website's dialog
asks for the password or a passkey only when they are null, and says
otherwise that none is needed until 15 minutes after `confirmedAt`; a
`403 auth.reauth_required` (the window closed meanwhile) brings the field
back.

### The instance settings the page shows

The page shows whether the site requires two-step verification
(`requireTotp`) and whether users may link their own iCloud accounts
(`usersMayLinkAccounts`), read from `GET /settings` (the server's
`InstanceSettings`, see [system.md](system.md)). System settings changes them.

## Audit log

Each change is written to the audit log ([audit.md](audit.md)) with the
server's messages:

| Action                         | Message                                                                        |
| ------------------------------ | ------------------------------------------------------------------------------ |
| `user.create`                  | {actor} added the user {target}.                                               |
| `user.update`                  | {actor} changed the user {target}.                                             |
| `user.role`                    | {actor} changed the role of {target}.                                          |
| `user.disable`                 | {actor} disabled the user {target}.                                            |
| `user.enable`                  | {actor} enabled the user {target}.                                             |
| `user.delete`                  | {actor} deleted the user {target}.                                             |
| `user.password_reset`          | {actor} set a new password for {target}.                                       |
| `user.password_change`         | {actor} changed their password. (the caller's own)                             |
| `user.totp_remove`             | {actor} turned off two-step verification for {target}.                         |
| `auth.sessions_revoke`         | {actor} signed {target} out of every browser.                                  |
| `user.super_admin_transfer`    | {actor} made {target} the super administrator.                                 |
| `auth.password_confirm_failed` | {target} entered a wrong password to confirm an action.                        |
| `auth.sign_in_refused`         | {target} tried to sign in but is disabled.                                     |
| `auth.impersonation_start`     | {actor} signed in as {target}.                                                 |
| `auth.impersonation_end`       | {actor} stopped signing in as {target}. (and the reason, [audit.md](audit.md)) |

Signing in as a disabled user is refused with `403 auth.account_disabled`,
after the password was found right.

## Errors

| Code                         | Status | Message                                                                                                                                                                                                                                           |
| ---------------------------- | ------ | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `user.super_admin_protected` | 403    | Only the super administrator can do this to their own user.                                                                                                                                                                                       |
| `user.cannot_change_self`    | 409    | You cannot do this to your own user. Ask another administrator.                                                                                                                                                                                   |
| `user.last_admin`            | 409    | At least one administrator must remain.                                                                                                                                                                                                           |
| `user.owns_accounts`         | 409    | This user owns {count} iCloud account. Give it another owner or remove it first, or disable the user instead. / This user owns {count} iCloud accounts. Give them another owner or remove them first, or disable the user instead. (`args.count`) |
| `role.invalid`               | field  | Choose administrator or user. The super administrator role moves only by a transfer.                                                                                                                                                              |
| `user.same`                  | field  | You already hold this role.                                                                                                                                                                                                                       |
| `language.invalid`           | field  | Use a language tag such as en or zh-TW.                                                                                                                                                                                                           |
| `auth.account_disabled`      | 403    | This user is disabled. Ask an administrator to enable it. (`POST /session`)                                                                                                                                                                       |
| `user.impersonate_self`      | 409    | You can't sign in as yourself.                                                                                                                                                                                                                    |
| `user.impersonate_disabled`  | 409    | You can't sign in as a disabled user. Enable it first.                                                                                                                                                                                            |
| `auth.impersonating`         | 403    | You're signed in as {name}, so this isn't available. Return to your account to do it. (`args.name`)                                                                                                                                               |
| `auth.reauth_required`       | 403    | Enter your password again to continue. (`POST /users/{id}/impersonate` without a recent confirmation)                                                                                                                                             |

## Events

None: the page reloads what it shows after its own changes.
