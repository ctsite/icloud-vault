/**
 * The logic of the free-space flow that does not draw anything: what is
 * chosen, how the typed number compares, which run to show on return, and
 * the dates and durations the pages write.
 */
import type { TFunction } from 'i18next'

import type { AccountSummary, CandidatePage, FreeSpaceCriteria, FreeSpaceRun } from '@/api/types'
import { isActiveRun } from '@/api/model/free-space'
import { currentLanguage } from '@/i18n'
import { formatBytes } from '@/lib/format'

/** The items left out by hand, with their sizes (so the totals stay right). */
export type Excluded = Readonly<Record<string, number>>

/** What is chosen: everything matching, less what was left out. */
export function chosen(
  matching: { count: number; bytes: number },
  excluded: Excluded,
): { count: number; bytes: number; left: number } {
  const sizes = Object.values(excluded)
  return {
    count: Math.max(0, matching.count - sizes.length),
    bytes: Math.max(0, matching.bytes - sizes.reduce((sum, size) => sum + size, 0)),
    left: sizes.length,
  }
}

export function toggle(excluded: Excluded, id: string, bytes: number): Excluded {
  if (id in excluded) {
    const { [id]: _removed, ...rest } = excluded
    return rest
  }
  return { ...excluded, [id]: bytes }
}

export type TypedState =
  { kind: 'empty' } | { kind: 'match' } | { kind: 'partial'; missing: number } | { kind: 'wrong' }

/** Separators people may type with a number (2,148; 2 148; 2.148). */
const separators = /[\s,.、，．]/g

/** How the typed number compares with the count, digit by digit. */
export function typedState(typed: string, count: number): TypedState {
  const digits = typed.replace(separators, '')
  if (digits === '') return { kind: 'empty' }
  const target = String(count)
  if (digits === target) return { kind: 'match' }
  if (/^\d+$/.test(digits) && target.startsWith(digits)) {
    return { kind: 'partial', missing: target.length - digits.length }
  }
  return { kind: 'wrong' }
}

/** Whether an account (as listed) allows freeing iCloud storage. */
export function allowsFreeing(account: Pick<AccountSummary, 'mode' | 'status'>): boolean {
  return (
    account.mode !== 'mirror' && account.status !== 'disabled' && account.status !== 'needs_reauth'
  )
}

/** Which of the user's own accounts to start with. */
export function startingAccount(
  owned: readonly AccountSummary[],
  runs: readonly FreeSpaceRun[],
): string | null {
  const running = runs.find((run) => isActiveRun(run) && owned.some((a) => a.id === run.account.id))
  if (running) return running.account.id
  return (owned.find(allowsFreeing) ?? owned[0])?.id ?? null
}

const recentMs = 24 * 3_600_000

/**
 * The run the page shows when opened without one: the account's run that is
 * counting down or moving, else its newest run, if it finished in the last
 * 24 hours and its result was not dismissed.
 */
export function runToShow(
  runs: readonly FreeSpaceRun[],
  accountId: string,
  now: number,
): FreeSpaceRun | null {
  const mine = runs.filter((run) => run.account.id === accountId)
  const active = mine.find(isActiveRun)
  if (active) return active
  const newest = mine[0]
  if (
    newest?.state === 'finished' &&
    !newest.dismissed &&
    newest.finishedAt !== null &&
    now - Date.parse(newest.finishedAt) < recentMs
  ) {
    return newest
  }
  return null
}

/** The number to type: plain digits, no separators. */
export function plainCount(count: number): string {
  return String(count)
}

function lang(language?: string): string {
  return language ?? currentLanguage()
}

/** A month and year, in the reader's form (Mar 2019). */
export function formatMonth(value: string | number | Date, language?: string): string {
  const l = lang(language)
  return new Intl.DateTimeFormat(l, {
    year: 'numeric',
    month: l.startsWith('zh') ? 'long' : 'short',
  }).format(new Date(value))
}

/** How long ago, in the largest whole unit: 4 months ago, 3 days ago. */
export function formatAgo(value: string | number, now: number, language?: string): string {
  const days = Math.max(0, Math.floor((now - new Date(value).getTime()) / 86_400_000))
  const format = new Intl.RelativeTimeFormat(lang(language), { numeric: 'always' })
  if (days >= 365) return format.format(-Math.floor(days / 365), 'year')
  if (days >= 30) return format.format(-Math.floor(days / 30), 'month')
  return format.format(-Math.max(1, days), 'day')
}

/** A duration as people say it: 4 min 12 s, 1 h 5 min, 40 s. */
export function formatDuration(t: TFunction, ms: number): string {
  const total = Math.max(0, Math.round(ms / 1000))
  const hours = Math.floor(total / 3600)
  const minutes = Math.floor((total % 3600) / 60)
  const seconds = total % 60
  if (hours > 0) return t('{hours} h {minutes} min', { hours, minutes })
  if (minutes > 0) return t('{minutes} min {seconds} s', { minutes, seconds })
  return t('{seconds} s', { seconds })
}

/** `YYYY-MM-DD` of a local date. */
export function isoDate(value: Date): string {
  return `${String(value.getFullYear())}-${String(value.getMonth() + 1).padStart(2, '0')}-${String(value.getDate()).padStart(2, '0')}`
}

/** The default dates of a custom range: from the oldest photo up to a year ago. */
export function defaultRange(now: Date): Pick<FreeSpaceCriteria, 'from' | 'to'> {
  const yearAgo = new Date(now.getFullYear() - 1, now.getMonth(), now.getDate() - 1)
  return { from: null, to: isoDate(yearAgo) }
}

/** The date some days after a moment. */
export function daysAfter(value: string | number | Date, days: number): Date {
  const date = new Date(value)
  return new Date(date.getTime() + days * 86_400_000)
}

/** The conditions as short labels (the phone's first step). */
export function conditionLabels(
  t: TFunction,
  criteria: FreeSpaceCriteria,
  largeBytes: number,
): string[] {
  const labels = [
    criteria.taken === 'year'
      ? t('Over a year ago')
      : criteria.taken === 'two_years'
        ? t('Over two years ago')
        : t('Custom', { context: 'dates' }),
  ]
  if (criteria.kind === 'videos') labels.push(t('Videos only'))
  if (criteria.kind === 'photos') labels.push(t('Photos only'))
  if (criteria.largeOnly) labels.push(t('Larger than {size}', { size: formatBytes(largeBytes) }))
  if (!criteria.includeFavorites) labels.push(t('No favourites'))
  if (!criteria.includeShared) labels.push(t('No shared library'))
  return labels
}

/** Everything that matches but cannot be chosen: the sum of the groups. */
export function blockedTotal(blocked: CandidatePage['blocked']): number {
  return (
    blocked.unsupported +
    blocked.notKept +
    blocked.notDownloaded +
    blocked.verifyFailed +
    blocked.notRechecked
  )
}
