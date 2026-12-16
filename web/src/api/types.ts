/**
 * Request and response bodies of the website's API (`/api/v1`), in one place.
 * The contract, with methods, paths, status codes and error codes, is written
 * down in docs/api.md; keep the two in step.
 *
 * Conventions: JSON with camelCase keys; times are RFC 3339 strings in UTC;
 * ids are opaque strings; sizes are bytes as numbers.
 */

import type { Message, SyncMode, SyncProgress, SyncWait } from './model/accounts'
import type { AccountBackupHealth, BackupHealth } from './model/backup-health'
import type { AccountFiles, VaultFiles } from './model/files'
import type { DiskAttention, VaultSpace } from './model/overview'

export * from './model/accounts'
export * from './model/link'
export * from './model/users'
export * from './model/integrations'
export * from './model/audit'
export * from './model/system'
export * from './model/updates'
export * from './model/free-space'
export * from './model/overview'
export * from './model/library'
export * from './model/personal'
export * from './model/viewer'
export * from './model/trash'
export * from './model/albums'
export * from './model/passkeys'
export * from './model/files'
export * from './model/shared-albums'
export * from './model/backup-health'

/** A user's role on the website (the catalog's `role` column). */
export type Role = 'super_admin' | 'admin' | 'user'

/** The state of an iCloud account (the catalog's `AccountStatus`). */
export type AccountStatus = 'new' | 'ok' | 'syncing' | 'needs_reauth' | 'error' | 'disabled'

/** A language tag the website has a translation for (`en`, `zh-TW`). */
export type Language = string
export type ThemePreference = 'system' | 'light' | 'dark'

/** Index of one of the four avatar colours, fixed per user. */
export type AvatarColor = 0 | 1 | 2 | 3

export interface UserSummary {
  id: string
  username: string
  displayName: string
  avatarColor: AvatarColor
}

/** What a user wants to be told about (the channels are chosen separately). */
export interface NotificationPreferences {
  /** An iCloud account needs signing in again, or its syncs keep failing. */
  accountProblems: boolean
  /** Each finished sync. */
  syncReports: boolean
  /** Administrators: certificates, disk space, updates. */
  system: boolean
}

export interface Preferences {
  /** null: follow the browser. Otherwise a supported language tag. */
  language: Language | null
  theme: ThemePreference
  notifications: NotificationPreferences
}

export interface TotpStatus {
  enabled: boolean
  /** Unused recovery codes left; null while TOTP is off. */
  recoveryCodesRemaining: number | null
}

export interface CurrentUser extends UserSummary {
  role: Role
  totp: TotpStatus
  preferences: Preferences
  /** Set for accounts created with an initial password; the UI asks for a new one. */
  mustChangePassword: boolean
}

/** Who the super administrator is, as every signed-in user may learn it. */
export interface SuperAdministrator {
  id: string
  displayName: string
}

/**
 * - `setup_required`: no administrator exists yet; only first-run setup works.
 * - `anonymous`: signed out.
 * - `totp_required`: the password was right; the second step is pending.
 * - `authenticated`: signed in.
 */
export type SessionState = 'setup_required' | 'anonymous' | 'totp_required' | 'authenticated'

/**
 * What a signed-in user must do before anything else; until then every
 * endpoint but a few answers `403` with this code (see docs/api.md).
 * - `auth.password_change_required`: an administrator set the password.
 * - `auth.totp_enrollment_required`: the site requires two-step verification.
 */
export type Restriction = 'auth.password_change_required' | 'auth.totp_enrollment_required'

export interface Session {
  state: SessionState
  /** Send back as `X-CSRF-Token` on POST, PUT, PATCH and DELETE. Changes when the session does. */
  csrfToken: string
  /** Present when `authenticated`. */
  user: CurrentUser | null
  /** Present when `authenticated`. */
  superAdministrator: SuperAdministrator | null
  /** Present when `totp_required`: the name the authenticator app shows. */
  pendingUsername: string | null
  /** When `authenticated`: what must happen first, if anything. */
  restriction?: Restriction | null
  /** Until when hidden photos are open (the password was confirmed again). */
  elevatedUntil?: string | null
  /** When the session ends unless used. */
  expiresAt?: string | null
  /**
   * While the super administrator is signed in as someone else: the super
   * administrator (`user` is then the person). Null otherwise.
   */
  impersonator?: SuperAdministrator | null
  /** While signed in as someone else: since when. */
  actingSince?: string | null
}

export interface SignInRequest {
  username: string
  password: string
}

/** Exactly one of the two. */
export type TotpRequest = { code: string } | { recoveryCode: string }

/** First-run setup: which step the setup session is on. */
export interface SetupStatus {
  step: 'code' | 'admin' | 'done'
}

export interface SetupCodeRequest {
  code: string
}

export interface CreateFirstAdminRequest {
  username: string
  displayName: string
  password: string
}

export interface ChangePasswordRequest {
  currentPassword: string
  newPassword: string
}

export interface TotpSetup {
  /** Base32 secret, for people who type it in. */
  secret: string
  /** otpauth:// URI the client renders as a QR code. */
  otpauthUri: string
}

export interface TotpEnableRequest {
  code: string
}

export interface PasswordConfirmation {
  password: string
}

export interface RecoveryCodes {
  /** Shown once; the server keeps only hashes. */
  recoveryCodes: string[]
}

export type ChannelKind = 'ntfy' | 'email' | 'telegram' | 'discord' | 'webhook'

/** An external notification channel the administrator set up, and whether this user gets it. */
export interface NotificationChannel {
  id: string
  kind: ChannelKind
  /** The administrator's name for it. */
  name: string
  /** This user's own address (ntfy topic, email address, Telegram chat); null: the shared one. */
  address: string | null
  /** The shared address (ntfy's topic, Telegram's chat), if the channel has one. */
  defaultAddress: string | null
  /** Whether the user may give an address of their own (not Discord or webhooks). */
  takesAddress: boolean
  /**
   * Whether this user gets it. Off until they turn it on (2026-11-27), also
   * for administrators; giving an address of their own turns it on.
   */
  enabled: boolean
}

/** `PATCH /me/notification-channels/{id}`. */
export interface NotificationChannelChange {
  enabled?: boolean
  /** null: back to the shared address. */
  address?: string | null
}

export interface NotificationChannelList {
  items: NotificationChannel[]
}

export type Severity = 'info' | 'success' | 'warning' | 'error'

/** Where a notification's action leads. */
export type NotificationLink =
  | { kind: 'account'; accountId: string }
  | { kind: 'system'; section: 'network' | 'security' | 'storage' | 'notifications' }
  | { kind: 'about' }
  /** The administration overview's storage (administrators' disk notices). */
  | { kind: 'overview'; section: 'storage' }
  /** The vault page (owners' disk notices). */
  | { kind: 'vault' }

/** Values for a message's {placeholders}. */
export type MessageArgs = Record<string, unknown>

/**
 * A notification. `title` and `body` are English messages with {placeholders}
 * filled from `args`; the website translates them and shows the English as it
 * is when there is no translation. `code` is for program logic (the icon).
 */
export interface Notification {
  id: string
  /** `account.needs_reauth`, `sync.failed`, `sync.completed`, `sync.started`, `tls.expiring`, … */
  code: string
  title: string
  body: string | null
  args: MessageArgs
  severity: Severity
  /** Needs a person to do something (counted on the bell). */
  needsAction: boolean
  createdAt: string
  readAt: string | null
  account: { id: string; name: string } | null
  link: NotificationLink | null
}

export interface NotificationList {
  items: Notification[]
  unreadCount: number
  needsActionCount: number
}

export type NotificationFilter = 'all' | 'needs_action'

/**
 * How the signed-in user relates to an account: `owner`, `viewer`, or `none`
 * (an administrator, the super administrator too, who manages it without
 * seeing its photos or files).
 */
export type AccountAccess = 'owner' | 'viewer' | 'none'

export interface AccountSummary {
  id: string
  /** The display name, e.g. "Meiling's iCloud". */
  name: string
  appleId: string
  /** Null when the account has no owner (the server allows it; an administrator gives it one). */
  owner: UserSummary | null
  viewers: UserSummary[]
  access: AccountAccess
  status: AccountStatus
  /** When the account entered its current status. */
  statusSince: string | null
  /** Why it needs someone (`needs_reauth`, `error`); null in any other state. */
  statusDetail: Message | null
  /** Apple asked to slow down and the last run stopped: manual syncs wait until then. */
  syncWait: SyncWait | null
  itemCount: number
  lastSuccessAt: string | null
  nextRunAt: string | null
  mode: SyncMode
  /**
   * When the account last completed verification with a code from a trusted
   * device; null when it never did here (a session imported from the
   * command line, for example).
   */
  lastVerifiedAt: string | null
  /** The run in progress, if any. */
  sync: SyncProgress | null
  /** Mirror mode: deletions waiting for a decision. */
  heldCount: number | null
  /** The backup of iCloud Drive; null for those who do not see its files (docs/api/files.md). */
  files: AccountFiles | null
  /** Ids of the viewers who see the files too (a part of `viewers`). */
  fileViewers: string[]
  /** The account's folders moving, in brief (docs/api/accounts.md, "The account folder"). */
  folderMove: FolderMoveBrief | null
  /** Its photos and videos: how recently confirmed, what is missing (docs/api/accounts.md, "Backup health"). */
  backupHealth: BackupHealth
}

/** Why an account's folders did not move: `target_exists`, `cross_device`, `symlink`, `name_taken`, `source_missing`, `target_in_use`, `io`, `undo_failed`. */
export type FolderMoveReasonCode =
  | 'target_exists'
  | 'cross_device'
  | 'symlink'
  | 'name_taken'
  | 'source_missing'
  | 'target_in_use'
  | 'io'
  | 'undo_failed'

/** Why the folders move: after an upgrade, to a new owner's folder, to a folder a person chose, or back to the older layout. */
export type FolderMoveCause = 'upgrade' | 'owner' | 'choose' | 'restore'

/**
 * `waiting` (it syncs as before), `moving` (it does not sync), `done`,
 * `failed` (nothing changed; it syncs as before), `stuck` (undoing failed:
 * it does not sync until a person puts the folders right).
 */
export type FolderMoveState = 'waiting' | 'moving' | 'done' | 'failed' | 'stuck'

export interface FolderMoveBrief {
  cause: FolderMoveCause
  state: FolderMoveState
  /** Why it did not move (`failed`, `stuck`). */
  reason: FolderMoveReasonCode | null
}

export interface AccountList {
  items: AccountSummary[]
}

/** The vault in numbers, for the accounts the user owns. */
export interface VaultSummary {
  /** Space given back to iCloud by freeing iCloud storage. */
  freedBytes: number
  /** Photos no longer in iCloud that the vault keeps. */
  onlyInVaultCount: number
  /** Items in the vault's trash. */
  trashCount: number
  /**
   * Days an item stays in the vault's trash before it is deleted from the
   * NAS: the instance's trash period (addition).
   */
  trashDays: number
  /** The files of the user's own accounts (addition, docs/api/files.md). */
  files: VaultFiles
  /**
   * The backup health of every account whose photos the user sees, and for
   * administrators of every account (`access: 'none'` where they do not see
   * its photos): figures only.
   */
  backupHealth: AccountBackupHealth[]
  /**
   * The disks the accounts the user sees are on: their free space and
   * forecast, and what those accounts take there (docs/api.md, the vault
   * summary). Absent from servers before 0.2.1.
   */
  space?: VaultSpace
}

/** What needs the signed-in user's attention, for badges in the navigation. */
export interface Attention {
  /** Accounts the user may act on that need sign-in again or stopped after errors. */
  accounts: { id: string; name: string; status: 'needs_reauth' | 'error' }[]
  /** Administrators: system warnings (a certificate about to expire, low disk). */
  systemWarnings: number
  /** Administrators: a newer release, if any. */
  update: { version: string } | null
  /** Accounts the user may act on whose deletions are held in mirror mode. */
  held: { id: string; name: string }[]
  /** Accounts the user may act on whose folders did not move (until the notice is put away) or stopped half way. */
  folders: {
    id: string
    name: string
    state: 'failed' | 'stuck'
    reason: FolderMoveReasonCode | null
  }[]
  /**
   * Administrators: disks expected to be full within 7 days, also once their
   * notice was read (docs/api/overview.md). Absent from servers before 0.2.1.
   */
  storage?: DiskAttention[]
}

/** A message about one field of a request. */
export interface FieldProblem {
  code: string
  message: string
  args?: MessageArgs
}

/**
 * Body of every error response (`application/problem+json`, RFC 9457).
 * `code` is for program logic; `message` is English text with {placeholders}
 * filled from `args`, which the website translates.
 */
export interface Problem {
  type: string
  title: string
  status: number
  detail?: string | null
  code: string
  message: string
  args?: MessageArgs
  /** Validation: field name → what is wrong with it. */
  fields?: Record<string, FieldProblem> | null
  /** The request's id (also in the `X-Request-Id` header), for the log. */
  requestId?: string | null
}
