/**
 * Freeing iCloud storage: moving photos that are safely backed up into
 * iCloud's Recently Deleted. The contract is docs/api/free-space.md, which
 * the server implements (its "Server notes" list what it adds). Shapes
 * follow what the catalog holds (`assets`, `asset_files`, `libraries`).
 */
import type { UserSummary } from '../types'

import type { BackupHealth } from './backup-health'

import { msg } from '@/i18n/server-messages'

/** Taken more than a year ago, more than two years ago, or between two dates. */
export type TakenCondition = 'year' | 'two_years' | 'range'

export type KindCondition = 'all' | 'videos' | 'photos'

/** What to list (the conditions of step 1). */
export interface FreeSpaceCriteria {
  taken: TakenCondition
  /** `YYYY-MM-DD`, inclusive; `range` only. Null: no lower bound. */
  from: string | null
  /** `YYYY-MM-DD`, inclusive; `range` only. Null: up to today. */
  to: string | null
  kind: KindCondition
  /** Only items larger than `limits.largeBytes`. */
  largeOnly: boolean
  /** Favourites are left out unless this is set. */
  includeFavorites: boolean
  /** Items of the shared library are left out unless this is set. */
  includeShared: boolean
}

export const defaultCriteria: FreeSpaceCriteria = {
  taken: 'year',
  from: null,
  to: null,
  kind: 'all',
  largeOnly: false,
  includeFavorites: false,
  includeShared: false,
}

export interface FreeSpaceLimits {
  maxPerRun: number
  /** Items per batch; each batch waits for iCloud's answer before the next. */
  batchSize: number
  /** A run can be cancelled for this long before anything moves. */
  countdownSeconds: number
  /** How long iCloud keeps Recently Deleted. */
  recentlyDeletedDays: number
  /** "Only larger than": 100 MB. */
  largeBytes: number
  /** Files must have been checked within this many days. */
  recheckDays: number
  /** Whether shared-library items can be chosen (false for now: not offered yet). */
  sharedLibrary: boolean
  /** Kinds never offered yet: `live_photo`, `raw` (RAW + JPEG pairs), `burst`. */
  unsupportedKinds: string[]
}

/** A photo or video that can be chosen. */
export interface FreeSpaceCandidate {
  id: string
  fileName: string
  takenAt: string | null
  kind: 'photo' | 'video'
  /** Its files in iCloud. */
  bytes: number
  durationMs: number | null
  favorite: boolean
  /** In the shared library. */
  shared: boolean
  /** The grid thumbnail; null until there is one. */
  thumbnail: string | null
}

export interface CandidatePage {
  criteria: FreeSpaceCriteria
  /** The cut-off date of `year` and `two_years`. */
  takenBefore: string | null
  /** Every item that can be chosen with these conditions. */
  matching: { count: number; bytes: number; takenFrom: string | null; takenTo: string | null }
  /** Of the items matching the other conditions: favourites and shared-library items. */
  leftOut: { favorites: number; shared: number }
  /** Matching, but not safely backed up. */
  blocked: {
    notDownloaded: number
    verifyFailed: number
    notRechecked: number
    /** The oldest last check among `notRechecked`. */
    oldestCheckAt: string | null
    /** Live Photos, RAW + JPEG pairs and bursts: not offered yet. */
    unsupported: number
    /** The account keeps no original of them. */
    notKept: number
  }
  /** Oldest first. */
  items: FreeSpaceCandidate[]
  next: string | null
  /** The account's backup health: shown before choosing, not instead of each item's checks. */
  health: BackupHealth
}

/** What is chosen: conditions and the items left out, or what a run did not move. */
export type FreeSpaceSelection =
  { criteria: FreeSpaceCriteria; exclude: string[] } | { retryOf: string }

/** A dry run: what a run would do, without moving anything. */
export interface FreeSpacePlan {
  count: number
  bytes: number
  batches: number
  takenFrom: string | null
  takenTo: string | null
  /** Newest year first; null: items without a date. */
  byYear: { year: number | null; count: number; bytes: number }[]
}

export type FreeSpaceRunState = 'countdown' | 'running' | 'stopping' | 'finished' | 'cancelled'

export type FreeSpaceBatchState = 'pending' | 'sending' | 'retrying' | 'done' | 'busy' | 'skipped'

export interface FreeSpaceBatch {
  number: number
  size: number
  state: FreeSpaceBatchState
  moved: number
  gone: number
  /** iCloud's answers so far, busy ones included. */
  attempts: number
  /** While retrying: when the batch is sent again. */
  retryAt: string | null
  startedAt: string | null
  finishedAt: string | null
}

/**
 * Why items of a run were not moved. `busy`, `stopped` and `signed_out`
 * can be tried again (`signed_out` after signing in to Apple again);
 * `changed` items changed in iCloud or in the vault since they were chosen.
 */
export type NotMovedReason = 'busy' | 'stopped' | 'gone' | 'changed' | 'signed_out'

export interface NotMoved {
  reason: NotMovedReason
  count: number
  bytes: number
  retryable: boolean
  /** busy: the batch that stayed busy; stopped: the last batch sent. */
  batch: number | null
}

export interface FreeSpaceRun {
  id: string
  account: { id: string; name: string; appleId: string }
  state: FreeSpaceRunState
  /** Finished runs: `done` when nothing is left to try again. */
  outcome: 'done' | 'partial' | null
  createdAt: string
  /** The end of the countdown. */
  startsAt: string
  finishedAt: string | null
  /** The owner (the server may leave it out). */
  startedBy: UserSummary | null
  total: number
  bytes: number
  takenFrom: string | null
  takenTo: string | null
  moved: number
  movedBytes: number
  batchSize: number
  batches: FreeSpaceBatch[]
  stopRequested: boolean
  notMoved: NotMoved[]
  /** When iCloud empties them from Recently Deleted (an estimate until the next sync). */
  clearsAt: string | null
  /** The owner has read the result. */
  dismissed: boolean
  /** The run whose remaining items this one tries again. */
  retryOf: string | null
}

export interface FreeSpaceRunList {
  items: FreeSpaceRun[]
}

export interface StartFreeSpaceRun {
  selection: FreeSpaceSelection
  /** The number the person typed. */
  count: number
  /** The website password; never a verification code. */
  password: string
}

/**
 * Starting a run with the password or, as an addition, a passkey in its
 * place (docs/api/passkeys.md); never a verification code.
 */
export type StartFreeSpaceRunWith = Omit<StartFreeSpaceRun, 'password'> &
  ({ password: string } | { passkey: AuthenticationResponseJSON })

/** Whether a run is still counting down or moving photos. */
export function isActiveRun(run: Pick<FreeSpaceRun, 'state'>): boolean {
  return run.state === 'countdown' || run.state === 'running' || run.state === 'stopping'
}

/** Messages the server sends about freeing iCloud storage (docs/api/free-space.md). */
export const freeSpaceMessages = {
  rangeInvalid: msg('The end date is before the start date.'),
  countMismatch: msg(
    'The choice now has {count} photos, not the number you typed. Check the choice and type the number again.',
  ),
  empty: msg('Choose at least one photo.'),
  tooMany: msg('At most {max} photos can be moved in one run. Narrow the conditions.'),
  runActive: msg('iCloud storage is already being freed for this account.'),
  retryNothing: msg('Nothing is left to try again from that run.'),
  started: msg('The countdown is over and photos are moving. Stop the run instead.'),
  countingDown: msg("The run hasn't started yet. Cancel it instead."),
  notRunning: msg('This run has already ended.'),
} as const

/** The audit log's messages about freeing iCloud storage. */
export const freeSpaceAuditMessages = {
  freed: msg('{actor} freed iCloud storage: {count} photos from {account}.'),
  freedOne: msg('{actor} freed iCloud storage: {count} photo from {account}.'),
  cancelled: msg('{actor} cancelled freeing iCloud storage for {account} before anything moved.'),
  confirmFailed: msg('{target} entered a wrong password to confirm an action.'),
  locked: msg('Signing in as {target} was locked after too many failed attempts.'),
} as const
