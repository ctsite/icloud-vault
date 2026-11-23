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

/** How big the iCloud library is, as far as iCloud tells (server addition). */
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
  /** After verification, when known (server addition: CloudKit's counts). */
  library: LibraryEstimate | null
  /** The Apple ID's first name, after verification (server addition: `dsInfo`). */
  firstName: string | null
}

/** `POST /apple/sessions` */
export interface StartLinkRequest {
  appleId: string
  password: string
  realm: Realm
  keepPassword: boolean
}

/** `POST /accounts/{id}/sign-in`. Without a password the stored one is used. */
export interface SignInAgainRequest {
  password?: string
  keepPassword?: boolean
}

/** How the new account starts: a first full sync now, or a dry run that downloads nothing. */
export type FirstRun = 'sync' | 'dry_run'

/** `POST /accounts` */
export interface NewAccountRequest {
  /** A verified Apple sign-in session (`purpose: 'link'`) of this user. */
  session: string
  name: string
  ownerId: string
  viewerIds: string[]
  /** Absolute, strictly inside an allowed root; created when missing. */
  backupFolder: string
  template: string
  policy: { mode: SyncMode; mirrorAfterDays: number }
  schedule: Schedule
  versions: Versions
  filters: Filters
  firstRun: FirstRun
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
  templateInvalid: msg(
    "This file layout template can't be used. Check it against the fields listed under it.",
  ),
} as const

/** The audit log's entry for a new account (the catalog's `account.create`). */
export const linkAuditMessages = {
  created: msg('{actor} added an iCloud account.'),
} as const
