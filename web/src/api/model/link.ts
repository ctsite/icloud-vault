/**
 * Linking an iCloud account and signing in to Apple again (docs/api/link.md).
 *
 * Both run an Apple sign-in session on the server: the server signs in to
 * Apple (SRP), Apple shows a code on the Apple ID's trusted devices, the
 * person types it here, and the server finishes the sign-in. The password
 * goes to the server once and is either sealed with the account or forgotten
 * when the session ends; it is never sent back.
 */
import type { UserSummary } from '../types'

import type { Filters, Message, Realm, Schedule, SyncMode, Versions } from './accounts'

import { msg } from '@/i18n/server-messages'

/** A folder an account's backup may go in: a direct subfolder of an allowed root. */
export interface LinkFolder {
  path: string
  /** The last part of the path. */
  name: string
  /** Equals, contains or lies inside an account's backup folder, so it can't be chosen. */
  inUse: boolean
}

/** A folder backups may go under (the engine's allowed roots), with its disk. */
export interface LinkRoot {
  path: string
  totalBytes: number
  freeBytes: number
  folders: LinkFolder[]
}

/** The settings a new account starts with. */
export interface LinkDefaults {
  template: string
  policy: { mode: SyncMode; mirrorAfterDays: number }
  schedule: Schedule
  versions: Versions
}

/** What the link flow needs before it starts (`GET /link`). */
export interface LinkContext {
  /** Whether this user may link an iCloud account now. */
  allowed: boolean
  /** Why not (`link.not_allowed`). */
  reason: Message | null
  /** Administrators choose the owner and the viewers. */
  canChooseOwner: boolean
  /** Administrators: every user, for the owner and viewers. Others: empty. */
  people: UserSummary[]
  roots: LinkRoot[]
  defaults: LinkDefaults
}

/** How big the iCloud library is, as far as iCloud tells (the server sends null for now). */
export interface LibraryEstimate {
  itemCount: number | null
  approxBytes: number | null
}

/**
 * - `code_sent`: Apple asked for a second factor; the trusted devices show a code.
 * - `verified`: Apple accepted the sign-in (the code, or a still trusted session).
 */
export type AppleSessionState = 'code_sent' | 'verified'

/** An Apple sign-in in progress, for a new account (`link`) or an existing one (`sign_in_again`). */
export interface AppleSession {
  id: string
  purpose: 'link' | 'sign_in_again'
  /** The account signing in again; null while linking. */
  accountId: string | null
  appleId: string
  realm: Realm
  /** Whether the password will be kept (sealed) with the account. */
  keepPassword: boolean
  state: AppleSessionState
  /** Digits in Apple's code (6). */
  codeLength: number
  /** When the last code was asked for. */
  codeSentAt: string | null
  /** When another code may be asked for; asking sooner gets `429 apple.code_too_soon`. */
  resendAt: string | null
  /** When the server drops the session: 10 minutes after the last code, 30 minutes after verification. */
  expiresAt: string
  /** How big the library is (server addition: CloudKit's counts). The server sends null for now. */
  library: LibraryEstimate | null
  /** The Apple ID's first name after verification, when Apple says it (`dsInfo`). */
  firstName: string | null
  /** Wrong codes left before the sign-in ends (5 to start with). */
  attemptsLeft: number
  /** New codes that may still be asked for (5 to start with). */
  resendsLeft: number
}

/** `POST /apple/sessions` */
export interface StartLinkRequest {
  appleId: string
  password: string
  realm: Realm
  keepPassword: boolean
}

/**
 * `POST /accounts/{id}/sign-in`. Without a password the stored one is used.
 * The answer may be `verified` at once: with an empty `id` when the stored
 * web session still worked (nothing more to do, no session to drop), or with
 * an `id` already gone when Apple took the trust token.
 */
export interface SignInAgainRequest {
  password?: string
  keepPassword?: boolean
}

/**
 * How the new account starts: a first full sync now, a dry run that
 * downloads nothing, or nothing until the schedule's first run (`none`).
 */
export type FirstRun = 'sync' | 'dry_run' | 'none'

/** `POST /accounts` */
export interface NewAccountRequest {
  /** A verified Apple sign-in session (`purpose: 'link'`) of this user. */
  session: string
  name: string
  ownerId: string
  viewerIds: string[]
  /**
   * The account folder: absolute, strictly inside an allowed root, new or
   * empty; made with its `photos/`, `files/` and `shared-albums/`. Left
   * out: the owner's default (`GET /link/folder`).
   */
  accountFolder?: string
  /** Left out: the defaults of `GET /link` (and no filters). */
  template?: string
  policy?: { mode: SyncMode; mirrorAfterDays: number }
  schedule?: Schedule
  versions?: Versions
  filters?: Filters
  /** Left out: `sync`. */
  firstRun?: FirstRun
  /** Sync the account's shared albums; left out: on (docs/api/shared-albums.md). */
  sharedAlbums?: boolean
}

/**
 * `GET /link/folder?session=&ownerId=&folder=`: the owner's default account
 * folder for the Apple ID signed in, and the check of `folder` (the default
 * when left out), as the person types.
 */
export interface LinkFolderCheck {
  /** `<first root>/<owner's user name>/<Apple ID>`; null without roots. */
  default: string | null
  /** The folder checked. */
  path: string | null
  /** Not the default: it stays where it is when the owner changes. */
  custom: boolean
  /** Not there yet: made when the account is linked. */
  new: boolean
  photos: string | null
  files: string | null
  sharedAlbums: string | null
  /** Free on its disk (or its nearest existing parent's); 0 when unreadable. */
  freeBytes: number
  /** Why it can't be used: a `fields.accountFolder` code of `POST /accounts`. */
  error: {
    code: string
    message: string
    args?: Record<string, string | number | boolean | null>
  } | null
}

/** `POST /accounts/layout-preview`: where a few example files would go with a file layout. */
export interface LayoutPreviewRequest {
  template: string
  /** `<accountFolder>/photos` goes in front of the examples when given. */
  accountFolder?: string
  /** A photos folder put in front of the examples (when there is no account folder). */
  backupFolder?: string
}

export interface LayoutPreview {
  template: string
  /** Three made-up files (a HEIC photo, a JPEG in an album, a video) as the server places them. */
  examples: string[]
}

/** Messages the server sends while linking and signing in to Apple (codes in docs/api/link.md). */
export const linkMessages = {
  notAllowed: msg(
    'Only administrators can link iCloud accounts on this site. Ask an administrator to add yours.',
  ),
  wrongPassword: msg(
    "Apple didn't accept this Apple ID and password. Check them by signing in at icloud.com, then try again.",
  ),
  storedPasswordWrong: msg(
    "Apple didn't accept the stored password; it may have been changed. Enter the current password.",
  ),
  accountLocked: msg(
    'Apple has locked this Apple ID for security. Unlock it at iforgot.apple.com, then try again.',
  ),
  securityKey: msg(
    "This Apple ID signs in with a security key, which Vault for iCloud can't use yet, so it can't be linked.",
  ),
  smsOnly: msg(
    "This Apple ID gets its codes only by text message, which Vault for iCloud can't use yet. Sign in to it on an iPhone, iPad or Mac first, so that device can show the code.",
  ),
  throttled: msg(
    'Apple is limiting sign-ins for this Apple ID. Wait {minutes} minutes before trying again; trying sooner can lock it.',
  ),
  /** `link.paused`: the server's own pauses, by `args.reason` and the time left. */
  pausedRefused: msg(
    'Vault for iCloud paused signing in to this Apple ID after Apple refused {count} sign-ins to it in the last 24 hours. Check the password by signing in at icloud.com, then try again in {minutes} minutes. The wait keeps Apple from locking the Apple ID.',
  ),
  pausedRefusedMinute: msg(
    'Vault for iCloud paused signing in to this Apple ID after Apple refused {count} sign-ins to it in the last 24 hours. Check the password by signing in at icloud.com, then try again in {minutes} minute. The wait keeps Apple from locking the Apple ID.',
  ),
  pausedRefusedHour: msg(
    'Vault for iCloud paused signing in to this Apple ID after Apple refused {count} sign-ins to it in the last 24 hours. Check the password by signing in at icloud.com, then try again in {hours} hour. The wait keeps Apple from locking the Apple ID.',
  ),
  pausedRefusedHours: msg(
    'Vault for iCloud paused signing in to this Apple ID after Apple refused {count} sign-ins to it in the last 24 hours. Check the password by signing in at icloud.com, then try again in {hours} hours. The wait keeps Apple from locking the Apple ID.',
  ),
  pausedAppleId: msg(
    'Vault for iCloud paused signing in to this Apple ID after {count} sign-ins to it in the last hour. Try again in {minutes} minutes. The wait keeps Apple from locking the Apple ID.',
  ),
  pausedAppleIdMinute: msg(
    'Vault for iCloud paused signing in to this Apple ID after {count} sign-ins to it in the last hour. Try again in {minutes} minute. The wait keeps Apple from locking the Apple ID.',
  ),
  pausedHost: msg(
    'Vault for iCloud paused signing in to Apple after {count} sign-ins in the last hour, for all Apple IDs together. Try again in {minutes} minutes. The wait keeps Apple from limiting sign-ins from here.',
  ),
  pausedHostMinute: msg(
    'Vault for iCloud paused signing in to Apple after {count} sign-ins in the last hour, for all Apple IDs together. Try again in {minutes} minute. The wait keeps Apple from limiting sign-ins from here.',
  ),
  refused: msg(
    "Apple refused this sign-in with code {appleCode}, which Vault for iCloud doesn't know. Sign in at icloud.com to see why, then try again.",
  ),
  codeWrong: msg(
    'That code is not right. Check the digits shown on the device and enter them again.',
  ),
  tooManyCodes: msg(
    'Too many wrong codes, so Apple stopped this sign-in. Wait a few minutes, then sign in again for a new code.',
  ),
  codeTooSoon: msg('Wait {seconds} seconds before asking for another code.'),
  adp: msg(
    "This Apple ID has Advanced Data Protection on, so its photos can't be read through iCloud on the web. Vault for iCloud can't back it up while that is on.",
  ),
  webAccessOff: msg(
    'Access to iCloud data on the web is off for this Apple ID. Turn it on in the iCloud settings of an iPhone, iPad or Mac, then link again.',
  ),
  wrongRegionChina: msg(
    'This Apple ID uses iCloud in China mainland. Choose China mainland as the region and sign in again.',
  ),
  wrongRegionGlobal: msg(
    'This Apple ID uses iCloud outside China mainland. Choose Global as the region and sign in again.',
  ),
  alreadyLinked: msg('This Apple ID is already linked as {account}.'),
  alreadyLinkedElsewhere: msg(
    'This Apple ID is already linked to Vault for iCloud. Ask an administrator about it.',
  ),
  appleUnavailable: msg("Apple's sign-in service didn't answer. Try again in a few minutes."),
  repairNeeded: msg(
    'This Apple ID needs attention at icloud.com first, for example new terms to accept. Sign in there, then try again.',
  ),
  inProgress: msg(
    'Someone is already signing in to this Apple ID here. Finish or cancel that first.',
  ),
  tooMany: msg('Too many sign-ins to Apple are under way. Try again in {minutes} minutes.'),
  wrongStep: msg('This step does not fit where the sign-in is now. Reload and continue.'),
  resendLimit: msg('No more codes can be sent for this sign-in. Cancel it and start again later.'),
  valueInvalid: msg('This value is not valid.'),
  sessionExpired: msg("Apple's sign-in for this account timed out. Sign in again to continue."),
  sessionNotVerified: msg('Enter the code from the trusted device first.'),
  appleIdRequired: msg('Enter the Apple ID.'),
  appleIdInvalid: msg('Enter the Apple ID as an email address or a phone number.'),
  passwordRequired: msg("Enter the Apple ID's password."),
  nameRequired: msg('Enter a name for this iCloud account.'),
  ownerRequired: msg('Choose who owns this iCloud account.'),
  folderOutsideRoots: msg('Choose a folder inside one of the allowed folders.'),
  folderNameInvalid: msg('Use a folder name without slashes, and not only dots.'),
  folderInUse: msg("This folder overlaps another iCloud account's backup folder. Choose another."),
  folderNotEmpty: msg('This folder already exists and is not empty. Choose a new or empty folder.'),
  /** `fields.backupFolder` `folder.field_replaced`: the field of earlier versions. */
  folderFieldReplaced: msg(
    'The backup folder is now the account folder. Send it as accountFolder.',
  ),
  templateInvalid: msg(
    "This file layout template can't be used. Check it against the fields listed under it.",
  ),
} as const

/** The audit log's entries: a new account (`account.create`), a sign-in again (`account.sign_in`). */
export const linkAuditMessages = {
  created: msg('{actor} added an iCloud account.'),
  signedIn: msg('{actor} signed in to Apple for an iCloud account.'),
} as const
