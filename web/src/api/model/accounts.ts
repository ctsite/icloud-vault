/**
 * iCloud accounts: the detail page, the current sync and its history, the
 * schedule, the sync mode, the backup folder and who can see an account.
 * The contract is docs/api/accounts.md. Shapes follow what the catalog
 * (`accounts`, `sync_runs`, `sync_failures`) and the engine (`AccountOptions`,
 * `Schedule`, `Counters`, `Phase`) hold; fields the engine cannot supply yet
 * are marked "server addition" there.
 */
import type {
  AccountAccess,
  FolderMoveCause,
  FolderMoveReasonCode,
  FolderMoveState,
  MessageArgs,
  UserSummary,
} from '../types'

import type { AccountFiles, FileCounts, FilesProgress } from './files'

import { msg } from '@/i18n/server-messages'

/** `vault`: iCloud deletions stay here (default). `mirror`: they follow iCloud. */
export type SyncMode = 'vault' | 'mirror'

/** Apple's sign-in region (the catalog's `Realm`). */
export type Realm = 'global' | 'china'

/** A message for people: an English key with its arguments, and a code for programs. */
export interface Message {
  code: string
  message: string
  args: MessageArgs
}

/**
 * How long manual syncs wait after a run stopped because Apple asked to slow
 * down (`statusDetail` `sync.throttled`). While it lasts, starting a sync and
 * retrying failures answer `429 sync.too_soon`; scheduled runs go on.
 */
export interface SyncWait {
  /** Manual syncs are refused until then. */
  until: string
  /** Apple said how long; false: it did not, and the service waits 15 minutes. */
  fromApple: boolean
}

/** What the sync mode does with iCloud deletions (the catalog's `VaultPolicy`). */
export interface VaultPolicy {
  mode: SyncMode
  /** Mirror mode: days after a photo left iCloud before it goes to the trash (0: at once). */
  mirrorAfterDays: number
  /** Days a photo stays in the vault's trash before it is purged. */
  trashDays: number
  /**
   * When mirror mode was turned on (the catalog's `mirror_since`); null in
   * vault mode. Only photos that leave iCloud after this follow; those that
   * left before stay in the vault.
   */
  mirrorSince: string | null
}

/** When an account syncs (the engine's `Schedule`). */
export interface Schedule {
  enabled: boolean
  /** Every so many minutes (1440: once a day); null with `cron`. */
  everyMinutes: number | null
  cron: string | null
  /** Local times the runs must start within, `HH:MM`. Empty: any time. */
  windows: { start: string; end: string }[]
}

/** Which files of each item the account keeps (the engine's `Versions`). */
export interface Versions {
  originals: boolean
  edited: boolean
  liveVideos: boolean
  rawPairs: boolean
  /** Apple's smaller renditions, into the cache, for the website. */
  renditions: boolean
  /** Items already in Recently Deleted when first seen. */
  recentlyDeleted: boolean
}

/** What to sync (the engine's `Filters`); empty means everything. */
export interface Filters {
  albums: string[]
  /** `YYYY-MM-DD`, inclusive. */
  from: string | null
  to: string | null
  /** `photo`, `video`, `live`; empty: all. */
  media: string[]
  /** Only the most recent so many items; null: all. */
  recent: number | null
}

/**
 * The run in progress. Stages as people see them: `listing` (the engine's
 * `connecting` and `listing`), `downloading`, `organizing` (`deletions`),
 * `previews` (`media`); `files`: reading and downloading iCloud Drive,
 * after the photos (docs/api/files.md).
 */
export type SyncStage = 'listing' | 'downloading' | 'organizing' | 'previews' | 'files'

export interface SyncProgress {
  runId: string
  stage: SyncStage
  /** `running`, or `paused` by a person (server addition). */
  state: 'running' | 'paused'
  cause: RunCause
  startedAt: string
  /** Who started a manual run. */
  startedBy: UserSummary | null
  /** Files downloaded so far in this run. */
  done: number
  /** Files this run will download, once listing has counted them; null before. Server addition. */
  total: number | null
  bytesDownloaded: number
  /** Over the last seconds; null when not downloading. Server addition (the website can derive it). */
  bytesPerSecond: number | null
  /** Seconds left, when known. Server addition. */
  secondsLeft: number | null
  /** The file being written, relative to the backup folder; photos only. Server addition. */
  currentFile: string | null
  /** The backup of files in this run; null for those who do not see the account's files. */
  files: FilesProgress | null
  /**
   * Apple asked to slow down: no request goes out before then, and the run
   * goes on by itself (it stays `running`). Null otherwise; a time that has
   * passed counts as null too (no event says the wait is over).
   */
  waitingUntil: string | null
}

/** The catalog's `RunKind` and `RunCause`. */
export type RunKind = 'full' | 'incremental' | 'dry_run'
export type RunCause = 'schedule' | 'manual' | 'startup' | 'retry'

/**
 * How a run ended. `succeeded` with `failed > 0` is shown as partly failed.
 * `interrupted`: the service stopped while it ran.
 */
export type RunStatus = 'running' | 'succeeded' | 'failed' | 'cancelled' | 'interrupted'

export interface SyncRun {
  id: string
  kind: RunKind
  cause: RunCause
  status: RunStatus
  startedAt: string
  finishedAt: string | null
  startedBy: UserSummary | null
  counts: {
    added: number
    updated: number
    /** Photos found gone from iCloud; they stay in the vault ("now only in the vault"). */
    leftIcloud: number
    failed: number
    /** The backup of files' part; null when the run did not read the drive or the caller does not see its files. */
    files: FileCounts | null
  }
  /** Why it failed, when it did. */
  error: Message | null
}

/** One item a run could not back up (the catalog's `sync_failures`). */
export interface SyncFailure {
  id: string
  runId: string | null
  /** The file name, as people know it. */
  fileName: string
  /** `download`, `verify`, `write`… */
  stage: string
  reason: Message
  retryable: boolean
  createdAt: string
}

/** Apple's sign-in for the account. */
export interface AppleSignIn {
  /** `valid`, or `expired` (the account then needs sign-in again). */
  state: 'valid' | 'expired'
  /** Whether the Apple ID password is stored (encrypted). */
  passwordStored: boolean
  realm: Realm
}

export interface BackupFolder {
  path: string
  usedBytes: number
  /**
   * Free space on the disk that holds it; null when unknown. (The server
   * sends 0 when it cannot read the disk.)
   */
  freeBytes: number | null
  /** The file layout template, e.g. `{yyyy}/{mm}/{dd}/{filename}`. */
  template: string
}

/**
 * Whether this user may free iCloud space for the account, and why not.
 * Only the owner may; never in mirror mode.
 */
export interface FreeSpaceAllowance {
  allowed: boolean
  /** `free_space.not_owner`, `free_space.mirror_mode`, `free_space.account_disabled`, `free_space.needs_reauth`. */
  reason: Message | null
}

/** Mirror mode held a large deletion back until someone decides. */
export interface HeldDeletions {
  count: number
  /** When the sync found them. */
  heldAt: string
  /** A typical day's deletions, for the explanation. */
  usualPerDay: number
  /** Who was told. */
  notified: UserSummary[]
}

/**
 * Where an account keeps what it backs up (docs/api/accounts.md, "The
 * account folder"): one account folder with `photos/`, `files/` and
 * `shared-albums/`, or the older layout (a photos folder and a files folder
 * of its own) until it moves after an upgrade.
 */
export interface AccountFolder {
  /** The account folder; null with the older layout. */
  path: string | null
  layout: 'account' | 'older'
  /** A person chose it (not the owner's default): it stays where it is when the owner changes. */
  custom: boolean
  photos: string
  /** Also while files are off; the older layout's files folder, null before files were turned on. */
  files: string | null
  /** Null with the older layout. */
  sharedAlbums: string | null
}

/** One folder a move takes: `folder` is the whole account folder. */
export interface FolderMoveRow {
  what: 'photos' | 'files' | 'folder'
  /** Null: nothing to move (it is made new). */
  from: string | null
  to: string
  /** The entries of `from` move, not the folder itself (`from/*`): the old folder stays. */
  entries: boolean
}

/** The account's folders moving: the last move while it is not finished, or a finished one until its notice is put away. */
export interface FolderMove {
  id: string
  cause: FolderMoveCause
  state: FolderMoveState
  /** Waiting: not before this time. */
  notBefore: string | null
  /** Waiting: an upgrade could still be rolled back, or one is under way. */
  waitsForUpgrade: boolean
  startedAt: string | null
  finishedAt: string | null
  /** Done: how long it took. */
  durationMs: number | null
  rows: FolderMoveRow[]
  /** In place: the old photos folder that stays, as the owner's folder or the account folder. */
  stays: string | null
  /** The new account folder; null when moving back to the older layout. */
  to: string | null
  /** Why it did not move (`failed`, `stuck`), with `path`, `name` or `error` in `args`. */
  reason: { code: FolderMoveReasonCode; args: MessageArgs } | null
  ownerBefore: UserSummary | null
  ownerAfter: UserSummary | null
}

/** `GET /accounts/{id}/owner/preview?userId=`: what giving the account to that user does to its folder. */
export interface OwnerPreview {
  /** The account folder moves to the new owner's folder. */
  moves: boolean
  /** A person chose the account folder: it stays. */
  custom: boolean
  /** The older layout: it moves to the new owner's folder when its move after the upgrade runs. */
  older: boolean
  from: string | null
  /** The new owner's default; null when `custom`. */
  to: string | null
}

/**
 * The account's shared albums (docs/api/shared-albums.md); the website does
 * not show them yet, the mock keeps them right.
 */
export interface SharedAlbumsSettings {
  enabled: boolean
  follow: boolean
  followSince: string | null
  blocked: Message | null
  albums: number
  owned: number
  subscribed: number
  notShared: number
  items: number
  bytes: number
  failing: number
  held: { id: string; name: string | null; since: string; count: number; whole: boolean }[]
}

/** An account in full, for its detail page. */
export interface AccountDetail {
  id: string
  name: string
  appleId: string
  /** Null when the account has no owner. */
  owner: UserSummary | null
  viewers: UserSummary[]
  access: AccountAccess
  status: 'new' | 'ok' | 'syncing' | 'needs_reauth' | 'error' | 'disabled'
  statusSince: string | null
  /** When the account last completed verification with a code from a trusted device; null when never. */
  lastVerifiedAt: string | null
  /** What went wrong, for `error` and `needs_reauth`. */
  statusDetail: Message | null
  /** Apple asked to slow down and the last run stopped: manual syncs wait until then. */
  syncWait: SyncWait | null
  itemCount: number
  lastSuccessAt: string | null
  nextRunAt: string | null
  createdAt: string
  /** Off: the status is `disabled` (which the website reads). */
  enabled: boolean
  /** Requests to iCloud at a time; null: the service's default. */
  concurrency: number | null
  policy: VaultPolicy
  schedule: Schedule
  versions: Versions
  filters: Filters
  signIn: AppleSignIn
  /** The photos folder (the account folder's `photos/`, or the older layout's own). */
  backupFolder: BackupFolder
  folder: AccountFolder
  /** The account's folders moving, in full (null when there is nothing to show). */
  folderMove: FolderMove | null
  /** What this account has given back to iCloud and keeps only here. */
  vault: { freedBytes: number; onlyInVaultCount: number }
  freeSpace: FreeSpaceAllowance
  sync: SyncProgress | null
  held: HeldDeletions | null
  /** What the signed-in user may change: administrators everything; the owner the schedule, mode and viewers. */
  canManage: boolean
  /** The backup of iCloud Drive; null for those who do not see its files (docs/api/files.md). */
  files: AccountFiles | null
  /** Ids of the viewers who see the files too. */
  fileViewers: string[]
  sharedAlbums: SharedAlbumsSettings
}

export interface SyncRunList {
  items: SyncRun[]
  /** For `?before=`; null at the end. */
  next: string | null
}

export interface SyncFailureList {
  items: SyncFailure[]
}

/**
 * `PATCH /accounts/{id}`: what to change; fields left out stay as they are.
 * `enabled` is for administrators only.
 */
export interface AccountUpdate {
  name?: string
  schedule?: Schedule
  /** `trashDays` (1 to 365) left out keeps the account's trash period. */
  policy?: { mode: SyncMode; mirrorAfterDays: number; trashDays?: number }
  /** Must be true when `policy.mode` turns mirror mode on (as the command line's `--yes`). */
  confirmMirror?: boolean
  /** Merges with the current versions. */
  versions?: Partial<Versions>
  filters?: Filters
  enabled?: boolean
  /** The file layout template for files from now on. */
  template?: string
  /** Requests to iCloud at a time, from 1 to the service's limit; null: the default. */
  concurrency?: number | null
  /** `false` forgets the stored Apple ID password; `true` only while one is kept. */
  savePassword?: boolean
}

/** `PUT /accounts/{id}/owner` (administrators): the owner before becomes a viewer. */
export interface OwnerChange {
  userId: string
}

/**
 * `DELETE /accounts/{id}` with a body. `keep` leaves the backed-up files on
 * the disk (as without a body); `erase` also deletes the files this service
 * wrote there, and needs the account's name typed again.
 */
export interface RemoveAccountRequest {
  files: 'keep' | 'erase'
  confirmName?: string
}

/** What removing did (`200`, when a body was sent). */
export interface RemovalResult {
  filesErased: number
  /** Files the catalog knew that stayed (all of them with `keep`). */
  filesKept: number
}

/** `GET /accounts/{id}/removal`: what removing would take away. */
export interface RemovalPreview {
  name: string
  /** The account folder; null with the older layout. */
  accountFolder: string | null
  backupFolder: string
  items: number
  /** Files this service wrote into the backup folder. */
  files: number
  backupBytes: number
  /** The files folder of the account's iCloud Drive; null when it was never turned on. */
  filesFolder: string | null
  /** Files this service wrote into the files folder, and their bytes. */
  driveFiles: number
  driveBytes: number
}

/** `POST /accounts/{id}/failures/retry`: which failures (null: every retryable one). */
export interface RetryFailuresRequest {
  ids: string[] | null
}

export interface RetryFailuresResult {
  /** Items queued again; a run with cause `retry` downloads them. */
  queued: number
}

/** `GET /accounts/{id}/viewer-candidates`: who could be added as a viewer. */
export interface ViewerCandidates {
  items: UserSummary[]
}

/** A folder the backup may go in: under one of the allowed roots. */
export interface FolderEntry {
  path: string
  freeBytes: number
  /** Already the backup folder of another account. */
  inUseBy: string | null
}

/** Messages the server sends about accounts and syncing (codes in docs/api/accounts.md). */
export const accountMessages = {
  sessionExpired: msg(
    "Apple's sign-in expired on {expiredAt} and syncing is paused. The code will go to {owner}'s trusted devices.",
  ),
  diskFull: msg(
    "Only {freeBytes} is left on the backup folder's disk; {failures} writes in a row failed. Free up space or choose another backup folder, then retry.",
  ),
  downloadTimeout: msg('Download: the connection timed out, retried {attempts} times.'),
  sizeMismatch: msg("Verify: the size differs from iCloud's, so the file was not written."),
  alreadyRunning: msg('A sync is already running for this account.'),
  notRunning: msg('No sync is running for this account.'),
  needsReauth: msg('Sign in to Apple again before this account can sync.'),
  disabled: msg('This account is turned off. Turn it on first.'),
  notOwner: msg('Only the owner, {owner}, can free iCloud space; the photos stay in the vault.'),
  mirrorMode: msg(
    'Not in mirror mode: photos taken out of iCloud would be deleted from the vault too.',
  ),
  removeConfirmation: msg("Type the account's name to confirm."),
  viewerExists: msg('{name} can already see this account.'),
  ownerIsNotViewer: msg('The owner sees the account already.'),
  mirrorUnconfirmed: msg(
    'Confirm turning on mirror mode: photos deleted in iCloud will then be deleted here too.',
  ),
  freeingSpace: msg(
    'This account is freeing up iCloud storage. Turn on mirror mode once that has finished.',
  ),
  nothingHeld: msg('Nothing is waiting for a decision on this account.'),
  throttled: msg('Apple asked to slow down, so this sync stopped. The next one tries again.'),
  tooSoon: msg(
    'Apple asked to slow down. Wait {minutes} minutes before syncing this account again; trying sooner only makes the wait longer.',
  ),
  tooSoonMinute: msg(
    'Apple asked to slow down. Wait {minutes} minute before syncing this account again; trying sooner only makes the wait longer.',
  ),
} as const

/** Messages the server sends about account folders and their moves (docs/api/accounts.md, "The account folder"). */
export const folderMessages = {
  /** `409 account.folder_moving` */
  moving: msg(
    "This account's folders are moving. It syncs again when they are in their new place.",
  ),
  /** `409 upgrade.folders_moving` */
  upgradeWaits: msg("An iCloud account's folders are moving. Try again in a minute."),
  /** `422 fields.folder` `folder.unchanged` */
  unchanged: msg('The account already uses this folder.'),
  /** `409 folder.nothing_to_retry` */
  nothingToRetry: msg(
    "No move of this account's folders failed, so there is nothing to try again.",
  ),
  movedTitle: msg('The folders of {account} moved'),
  movedBody: msg(
    'They are now in {folder}. Update backup jobs or other programs that used the old place.',
  ),
  failedTitle: msg('The folders of {account} did not move'),
  /** Why a move did not happen, by `reason.code` (the notification's body). */
  target_exists: msg(
    "{path} already exists and is not this account's folder, so nothing moved. The account syncs in its old place. Rename or move that folder, or choose another account folder.",
  ),
  cross_device: msg(
    'The folders are not on the same volume, so they cannot just be renamed. Nothing moved; the account syncs in its old place. Choose an account folder on the same volume as the photos.',
  ),
  symlink: msg(
    'There is a symbolic link on the path ({path}), so the real place is not certain. Nothing moved; the account syncs in its old place. Use the real path for the account folder.',
  ),
  name_taken: msg(
    'The old folder already holds {name}, the name the move needs, so nothing moved. The account syncs in its old place. Rename that entry, or choose another account folder.',
  ),
  source_missing: msg(
    '{path} is not there, so nothing moved. Check that its volume is mounted, then try again.',
  ),
  target_in_use: msg(
    "{path} overlaps another account's folders, so nothing moved. The account syncs in its old place. Choose another account folder.",
  ),
  io: msg(
    'The file system refused a step of the move, so nothing moved. The account syncs in its old place. Try again, or choose another account folder.',
  ),
  undo_failed: msg(
    "Moving the folders stopped half way and could not be undone. The account does not sync until its folders are put right; see the account's page.",
  ),
  auditMoved: msg('{actor} moved the folders of {target} to {folder}.'),
  auditFailed: msg('The folders of {target} did not move to {folder}.'),
} as const

/** Messages for fields of `PATCH /accounts/{id}` (`422 validation.failed`). */
export const accountFieldMessages = {
  nameInvalid: msg('Enter a name of 1 to 100 characters.'),
  intervalInvalid: msg('Sync at most every 15 minutes and at least once a week.'),
  cronInvalid: msg('Use a cron expression of five fields, such as 30 2 * * *.'),
  numberRange: msg('Use a number from {min} to {max}.'),
  valueInvalid: msg('This value is not valid.'),
  templateInvalid: msg(
    "This file layout template can't be used. Check it against the fields listed under it.",
  ),
  windowInvalid: msg('Use a start and an end time such as 02:00 and 06:00, not the same time.'),
  daysInvalid: msg('Use 0 to 365 days.'),
  dateInvalid: msg('Use a date such as 2024-01-31.'),
  dateRangeInvalid: msg('The first day must come before the last day.'),
  recentInvalid: msg('Use a whole number above 0.'),
  mediaInvalid: msg('Choose photos, videos or Live Photos.'),
} as const
