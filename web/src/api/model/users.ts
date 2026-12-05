/**
 * Users and access, for administrators (docs/api/users.md). The server
 * implements these endpoints; the types follow its OpenAPI description
 * (src/api/generated/server.ts, checked in compat.ts) with the word enums
 * narrowed. The one addition is marked.
 */
import type { AvatarColor, Role } from '../types'

import { msg } from '@/i18n/server-messages'

/** A user, as administrators see them (the server's `UserView`). */
export interface UserView {
  id: string
  username: string
  displayName: string
  avatarColor: AvatarColor
  role: Role
  /** `zh-TW`, `en`, or null to follow the browser. */
  language: string | null
  /** The user has to choose a new password before anything else. */
  mustChangePassword: boolean
  /** A disabled user cannot sign in. */
  disabled: boolean
  totpEnabled: boolean
  lastLoginAt: string | null
  /**
   * When the user last used the website signed in as themself (recorded at
   * most once a minute); API tokens and the super administrator signed in
   * as them do not count.
   */
  lastActiveAt: string | null
  createdAt: string
}

/** A row of the users list (the server's `UserListItem`). */
export interface UserListItem extends UserView {
  /** iCloud accounts the user owns. */
  ownedAccounts: number
  /** iCloud accounts the user may view, owned ones not counted. */
  viewableAccounts: number
}

export interface UserList {
  items: UserListItem[]
}

/** One user's access to one iCloud account (the server's `GrantView`). */
export interface GrantView {
  accountId: string
  role: 'owner' | 'viewer'
  /** The id of the user who gave it, when known. */
  grantedBy: string | null
  grantedAt: string
}

/** A user with their access (the server's `UserDetail`). */
export interface UserDetail extends UserView {
  grants: GrantView[]
  /** Browsers signed in as this user now. */
  sessions: number
}

/** The server's `NewUserRequest`. */
export interface NewUserRequest {
  username: string
  displayName: string
  /** `admin` or `user`: the super administrator is made at setup and moves by a transfer. */
  role: Role
  /** Leave out to have one made (shown once). */
  password?: string | null
  /** Default: yes. Always yes for a made password. */
  mustChangePassword?: boolean
  /** `zh-TW` or `en`; leave out to follow the browser. */
  language?: string | null
}

/** The server's `CreatedUser`. */
export interface CreatedUser {
  user: UserView
  /** The password that was made, when none was given. Shown only now. */
  generatedPassword: string | null
}

/** Changes to a user; missing fields stay (the server's `UserUpdate`). */
export interface UserUpdate {
  displayName?: string | null
  role?: Role | null
  disabled?: boolean | null
}

/** The server's `PasswordReset`. */
export interface PasswordReset {
  /** Leave out to have one made (shown once). */
  password?: string | null
  /** Default: yes. */
  mustChangePassword?: boolean
}

export interface PasswordResetResult {
  generatedPassword: string | null
  /**
   * Passkeys that still sign in as the user: a new password does not remove
   * them. The user is told when there are any.
   */
  passkeys: number
}

/** `POST /me/password`: the passkeys that still sign in as this user. */
export interface PasswordChanged {
  passkeys: number
}

/** How many things changed (signed-out browsers). */
export interface Count {
  count: number
}

/** Who the super administrator is (`GET /super-admin`). */
export interface SuperAdminView {
  id: string
  username: string
  displayName: string
}

/** The server's `TransferRequest`. */
export interface TransferRequest {
  /** The new super administrator: another enabled user. */
  userId: string
  /** The caller's password. */
  password: string
}

/** The transfer with the password or, as an addition, a passkey in its place (docs/api/passkeys.md). */
export type TransferWith = TransferRequest | { userId: string; passkey: AuthenticationResponseJSON }

/**
 * The two instance settings this page shows, read from `GET /settings` (the
 * server's `InstanceSettings`; System settings changes them).
 */
export interface SiteRules {
  requireTotp: boolean
  usersMayLinkAccounts: boolean
}

/** Messages the server sends about users (codes in docs/api/users.md). */
export const userMessages = {
  superAdminProtected: msg('Only the super administrator can do this to their own user.'),
  lastAdmin: msg('At least one administrator must remain.'),
  cannotChangeSelf: msg('You cannot do this to your own user. Ask another administrator.'),
  roleInvalid: msg(
    'Choose administrator or user. The super administrator role moves only by a transfer.',
  ),
  sameUser: msg('You already hold this role.'),
  accountDisabled: msg('This user is disabled. Ask an administrator to enable it.'),
  languageInvalid: msg('Use a language tag such as en or zh-TW.'),
  /** `user.owns_accounts` (args `count`): deleting an owner would leave accounts without one. */
  ownsAccount: msg(
    'This user owns {count} iCloud account. Give it another owner or remove it first, or disable the user instead.',
  ),
  ownsAccounts: msg(
    'This user owns {count} iCloud accounts. Give them another owner or remove them first, or disable the user instead.',
  ),
  /** `user.impersonate_self` */
  impersonateSelf: msg("You can't sign in as yourself."),
  /** `user.impersonate_disabled` */
  impersonateDisabled: msg("You can't sign in as a disabled user. Enable it first."),
  /** `403 auth.impersonating` (args `name`): unavailable while signed in as someone else. */
  impersonating: msg(
    "You're signed in as {name}, so this isn't available. Return to your account to do it.",
  ),
  /** `409 auth.user_changed` (args `name`, `reason`): the session is someone else by now. */
  userChanged: msg('This browser is now signed in as {name}. Reload the page to continue.'),
  /** `403 access.self_grant_forbidden` */
  selfGrantForbidden: msg(
    "You can't give yourself access to an iCloud account. Its owner can share it with you.",
  ),
} as const

/** Why signing in as someone else ended (`auth.user_changed` `args.reason`, the audit log's `detail.reason`). */
export type ActingEndReason =
  | 'stopped'
  | 'idle'
  | 'signed_out'
  | 'session_expired'
  | 'role_transferred'
  | 'user_disabled'
  | 'user_deleted'

/** The audit log's sentences for the beginning and end of signing in as someone else. */
export const actingAuditMessages = {
  started: msg('{actor} signed in as {target}.'),
  stopped: msg('{actor} stopped signing in as {target}.'),
  idle: msg('{actor} stopped signing in as {target} after {minutes} minutes without activity.'),
  signed_out: msg('{actor} stopped signing in as {target} by signing out.'),
  session_expired: msg('{actor} stopped signing in as {target}: the session expired.'),
  role_transferred: msg(
    '{actor} stopped signing in as {target}: the super administrator role moved to someone else.',
  ),
  user_disabled: msg('{actor} stopped signing in as {target}: the user was disabled.'),
  user_deleted: msg('{actor} stopped signing in as {target}: the user was deleted.'),
} as const
