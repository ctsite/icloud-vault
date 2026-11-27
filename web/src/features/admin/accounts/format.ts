/**
 * Plain helpers for the iCloud account pages: which accounts a filter shows,
 * how far a sync is, and dates the way these pages say them. The words are in
 * text.ts.
 */
import type { AccountSummary, Language, SyncProgress } from '@/api/types'
import i18n, { currentLanguage } from '@/i18n'
import { formatDate, formatDateTime, formatTime } from '@/lib/format'

const dayMs = 86_400_000

/** The status filter on the accounts page. */
export type AccountFilter = 'all' | 'attention' | 'syncing' | 'disabled'

export const accountFilters: readonly AccountFilter[] = ['all', 'attention', 'syncing', 'disabled']

/**
 * Needs someone: Apple's sign-in, repeated failures, or deletions held in
 * mirror mode, of photos or of files.
 */
export function needsAttention(account: AccountSummary): boolean {
  return (
    account.status === 'needs_reauth' ||
    account.status === 'error' ||
    (account.heldCount ?? 0) > 0 ||
    Boolean(account.files?.heldAt)
  )
}

export function inFilter(account: AccountSummary, filter: AccountFilter): boolean {
  switch (filter) {
    case 'all':
      return true
    case 'attention':
      return needsAttention(account)
    case 'syncing':
      return account.status === 'syncing' || account.status === 'new'
    case 'disabled':
      return account.status === 'disabled'
  }
}

/** Search by name, Apple ID or owner, ignoring case and accents. */
export function matchesQuery(account: AccountSummary, query: string): boolean {
  const fold = (text: string) => text.normalize('NFKD').replace(/\p{M}/gu, '').toLocaleLowerCase()
  const wanted = fold(query.trim())
  if (!wanted) return true
  return [
    account.name,
    account.appleId,
    account.owner?.displayName ?? '',
    account.owner?.username ?? '',
  ].some((text) => fold(text).includes(wanted))
}

export function countByFilter(accounts: readonly AccountSummary[]): Record<AccountFilter, number> {
  return {
    all: accounts.length,
    attention: accounts.filter((a) => inFilter(a, 'attention')).length,
    syncing: accounts.filter((a) => inFilter(a, 'syncing')).length,
    disabled: accounts.filter((a) => inFilter(a, 'disabled')).length,
  }
}

function startOfDay(date: Date): number {
  return new Date(date.getFullYear(), date.getMonth(), date.getDate()).getTime()
}

/** Calendar days from today to `value` (negative: in the past). */
export function daysUntil(value: string | number | Date, now: Date = new Date()): number {
  return Math.round((startOfDay(new Date(value)) - startOfDay(now)) / dayMs)
}

/** "in 38 days", "tomorrow", "today", as the reader's language says it. */
export function formatInDays(days: number, language?: Language): string {
  return new Intl.RelativeTimeFormat(language ?? currentLanguage(), { numeric: 'auto' }).format(
    days,
    'day',
  )
}

/** A time to come: today 03:00, tomorrow 03:00, then the date and time. */
export function formatComing(
  value: string | number | Date,
  language?: Language,
  now: Date = new Date(),
): string {
  const l = language ?? currentLanguage()
  const t = i18n.getFixedT(l)
  const days = daysUntil(value, now)
  if (days === 0) return t('Today {time}', { time: formatTime(value, l) })
  if (days === 1) return t('Tomorrow {time}', { time: formatTime(value, l) })
  return formatDateTime(value, l, now)
}

/** A time gone by: today 03:12, yesterday 03:00, Nov 21 03:00; the date alone in another year. */
export function formatPast(
  value: string | number | Date,
  language?: Language,
  now: Date = new Date(),
): string {
  const l = language ?? currentLanguage()
  const t = i18n.getFixedT(l)
  const date = new Date(value)
  const days = daysUntil(date, now)
  if (days === 0) return t('Today {time}', { time: formatTime(date, l) })
  if (days === -1) return t('Yesterday {time}', { time: formatTime(date, l) })
  if (date.getFullYear() !== now.getFullYear()) return formatDate(date, l)
  return formatDateTime(date, l, now)
}

/** How far the download is, 0–100; null before listing has counted the files. */
export function downloadPercent(sync: SyncProgress): number | null {
  if (sync.stage !== 'downloading') return sync.stage === 'listing' ? null : 100
  if (sync.total === null || sync.total === 0) return null
  return Math.min(100, (sync.done / sync.total) * 100)
}

/** Minutes of a run, rounded; at least one. */
export function runMinutes(startedAt: string, finishedAt: string | null): number | null {
  if (!finishedAt) return null
  const ms = Date.parse(finishedAt) - Date.parse(startedAt)
  if (!Number.isFinite(ms) || ms < 0) return null
  return Math.max(1, Math.round(ms / 60_000))
}

export const syncStages = ['listing', 'downloading', 'organizing', 'previews', 'files'] as const
