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
