/**
 * The administration overview: storage and recent activity
 * (docs/api/overview.md). Both are server additions.
 */
import type { MessageArgs } from '../types'

import { msg } from '@/i18n/server-messages'

/** One folder backups go under, with its disk and what uses it. */
export interface StorageRoot {
  path: string
  totalBytes: number
  freeBytes: number
  /**
   * The accounts whose backup folders are under it, largest first:
   * `usedBytes` is `photosBytes` (the photos folder) plus `filesBytes` (the
   * files folder, docs/api/files.md), each counted under the root it lies in.
   */
  accounts: {
    id: string
    name: string
    usedBytes: number
    photosBytes: number
    filesBytes: number
    disabled: boolean
  }[]
}

export interface StorageSummary {
  roots: StorageRoot[]
  /** Thumbnails and previews. */
  cache: { path: string; usedBytes: number }
  /** Everything in three, for the overview's bar (addition). */
  totals: { photosBytes: number; filesBytes: number; cacheBytes: number }
  /**
   * Every disk the roots, the accounts' folders, the cache and the data
   * folder are on, with the capacity forecast; a disk the server cannot
   * read is left out (it stays in `roots` with both sizes 0). Absent from
   * servers before 0.2.1: the overview then shows `roots` as before.
   */
  disks?: StorageDisk[]
}

/**
 * What a folder on a disk is: an allowed backup root, an account's folder
 * outside the roots (or on a disk of its own below one), the cache or the
 * data folder.
 */
export type StoragePathRole = 'root' | 'account_folder' | 'cache' | 'data'

/** How long a disk's free space lasts at the pace of the last 30 days. */
export interface StorageForecast {
  /**
   * `estimate`; `insufficient` (fewer than 7 days recorded); `no_growth`
   * (the vault's files did not grow on average: more was cleared than added).
   */
  state: 'estimate' | 'insufficient' | 'no_growth'
  /** With `estimate`: whole days until the disk is full at the average pace. */
  days: number | null
  /** With `insufficient`: days until there is an estimate. */
  daysUntilEstimate: number | null
  /** The average daily growth: zero or less with `no_growth`; null while `insufficient`. */
  dailyBytes: number | null
  /** The days the average covers, 1 to 30. */
  basisDays: number
}

/**
 * `full`: an account's sync stopped because it was; `urgent`: under 7 days;
 * `low`: under 30 days or 5% free; else `ok`.
 */
export type StorageDiskState = 'full' | 'urgent' | 'low' | 'ok'

/** An account's share of a disk. */
export interface StorageDiskAccount {
  id: string
  name: string
  disabled: boolean
  /** Its photos folder, if on this disk (else 0). */
  photosBytes: number
  /** Its shared-albums folder, if on this disk. */
  sharedAlbumsBytes: number
  /** Its files folder (iCloud Drive), if on this disk. */
  filesBytes: number
  /** Its thumbnails and previews, if the cache is on this disk. */
  cacheBytes: number
  /** The four together. */
  usedBytes: number
  /** What those grew by over the last 30 days (added less removed). */
  growthBytes: number
  /** The growth up to the end of each of the last 30 days, oldest first (the last is `growthBytes`). */
  growth: number[]
}

/** A disk: how full, what the vault's files take on it, how long it lasts. */
export interface StorageDisk {
  paths: { path: string; role: StoragePathRole }[]
  totalBytes: number
  freeBytes: number
  usedBytes: number
  photosBytes: number
  sharedAlbumsBytes: number
  filesBytes: number
  /** Thumbnails and previews, when the cache is on it. */
  cacheBytes: number
  /** `usedBytes` less the four above, never below 0: the data folder, other programs, what the catalog does not record. */
  otherBytes: number
  /** Of the four: what emptying the trash would free here. */
  trashBytes: number
  forecast: StorageForecast
  state: StorageDiskState
  /** The accounts whose last sync stopped because a disk was full (listed on the fullest of theirs). */
  fullAccounts: { id: string; name: string }[]
  /** The accounts with a folder or cached files on it. */
  accounts: StorageDiskAccount[]
}

/**
 * A disk holding folders of accounts whose photos the user sees, for the
 * vault page (`GET /vault/summary` → `space`): never its size, what is used
 * on it, other data or other people's accounts.
 */
export interface VaultDisk {
  /**
   * The backup roots on it that hold those folders; a folder of the user's
   * own account outside the roots as itself. Empty when the only folder
   * there is someone else's outside the roots.
   */
  paths: string[]
  freeBytes: number
  forecast: StorageForecast
  /**
   * As the overview's disk: `low` and `urgent` say it is almost full (as the
   * owners' notice does, never the share free), `full` that a sync stopped
   * because of it. Missing from a server before it: under 30 days is almost full.
   */
  state?: StorageDiskState
  accounts: VaultDiskAccount[]
}

/** What an account the user sees takes on a disk. */
export interface VaultDiskAccount {
  id: string
  name: string
  access: 'owner' | 'viewer'
  /** Its folders on this disk (else 0). */
  photosBytes: number
  sharedAlbumsBytes: number
  /** Null for a viewer who does not see the account's files. */
  filesBytes: number | null
  usedBytes: number
}

/** The disks the accounts the user sees are on, the one expected to fill up first first. */
export interface VaultSpace {
  disks: VaultDisk[]
}

/** A disk expected to be full within 7 days (`GET /attention` → `storage`, administrators). */
export interface DiskAttention {
  /** The disk's first path, as its notice names it. */
  path: string
  paths: string[]
  /** Whole days until it is full. */
  days: number
}

/** How an activity reads at a glance: the dot beside it. */
export type ActivityTone = 'ok' | 'sync' | 'neutral' | 'err'

export interface ActivityItem {
  id: string
  at: string
  tone: ActivityTone
  /** English message key with {placeholders}, translated by the website. */
  message: string
  args: MessageArgs
  accountId: string | null
}

export interface ActivityList {
  items: ActivityItem[]
}

/** Messages of the activity list. */
export const activityMessages = {
  syncCompleted: msg('{account} finished syncing: {added} added, {updated} updated'),
  syncStarted: msg('{account} started its first sync'),
  syncFailedDiskFull: msg('{account} failed to sync: not enough disk space'),
  syncFailed: msg('{account} failed to sync'),
  viewerAdded: msg('{actor} made {target} a viewer of {account}'),
} as const
