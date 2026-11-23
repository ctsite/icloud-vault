/**
 * What the trash and the review of what left iCloud say about their items:
 * days left before the purge, the heading and the line under it of each
 * day. Plain functions of the items, so they are tested on their own.
 */
import type { TFunction } from 'i18next'

import type { AccountSummary, AssetSummary } from '@/api/types'
import { joinNames } from '@/i18n/labels'
import { formatDay, formatNumber } from '@/lib/format'

const dayMs = 86_400_000

function startOfDay(date: Date): number {
  return new Date(date.getFullYear(), date.getMonth(), date.getDate()).getTime()
}

/** Whole local days from `from` to `to` (DST-safe). */
function daysBetween(from: Date, to: Date): number {
  return Math.round((startOfDay(to) - startOfDay(from)) / dayMs)
}

/**
 * When an item in the trash is deleted from the NAS (ms): its `purgeAt`, or
 * its removal plus the trash days when the server does not send it.
 */
export function purgeTime(
  item: Pick<AssetSummary, 'purgeAt' | 'trashedAt'>,
  trashDays: number,
): number | null {
  if (item.purgeAt) return Date.parse(item.purgeAt)
  if (item.trashedAt) return Date.parse(item.trashedAt) + trashDays * dayMs
  return null
}

/**
 * Days left in the trash, in whole calendar days: the day of the purge
 * minus today. Removed today with a 30-day trash: 30. On the day of the
 * purge (and after it, until the purge has run): 0.
 */
export function daysLeft(purgeAt: number, now: Date = new Date()): number {
  return Math.max(0, daysBetween(now, new Date(purgeAt)))
}

/** The label in an item's corner: "{n} days left", or "Last day" on the day of the purge. */
export function daysLeftLabel(t: TFunction, days: number): string {
  if (days <= 0) return t('Last day')
  return t('{n} days left', {
    count: days,
    n: formatNumber(days),
    defaultValue_one: '{n} day left',
  })
}

/** A day of a list (`YYYY-MM-DD`, local) as a date. */
function dayDate(day: string): Date {
  const [year = 1970, month = 1, date = 1] = day.split('-').map(Number)
  return new Date(year, month - 1, date, 12)
}

/** The heading of a day in the trash: removed today, yesterday, or on a date. */
export function removedHeading(
  t: TFunction,
  day: string,
  now: Date = new Date(),
  language?: string,
): string {
  const date = dayDate(day)
  const ago = daysBetween(date, now)
  if (ago === 0) return t('Removed today')
  if (ago === 1) return t('Removed yesterday')
  return t('Removed {date}', { date: formatDay(date, language, now) })
}

/** The heading of a day photos left iCloud: its date. */
export function leftHeading(day: string, now: Date = new Date(), language?: string): string {
  return formatDay(dayDate(day), language, now)
}

/** The names of the items' iCloud accounts, in the order they first appear. */
export function accountNames(
  items: readonly Pick<AssetSummary, 'accountId'>[],
  accounts: readonly Pick<AccountSummary, 'id' | 'name'>[] | undefined,
): string[] {
  const names = new Map(accounts?.map((a) => [a.id, a.name]))
  const out: string[] = []
  for (const item of items) {
    const name = names.get(item.accountId)
    if (name && !out.includes(name)) out.push(name)
  }
  return out
}

/**
 * Under a day of the trash: who removed its items, then from which iCloud
 * accounts ("Ming Wang, Ming's iCloud"). Mirror mode stands in for a person
 * when the account's mirror mode put items there.
 */
export function removedByLine(
  t: TFunction,
  language: string,
  items: readonly Pick<AssetSummary, 'accountId' | 'trashedBy'>[],
  accounts: readonly Pick<AccountSummary, 'id' | 'name'>[] | undefined,
): string {
  const people: string[] = []
  const seen = new Set<string>()
  let mirror = false
  for (const item of items) {
    if (item.trashedBy) {
      if (!seen.has(item.trashedBy.id)) {
        seen.add(item.trashedBy.id)
        people.push(item.trashedBy.displayName)
      }
    } else if (item.trashedBy === null) mirror = true
  }
  if (mirror) people.push(t('Mirror mode'))
  const names = joinNames(language, accountNames(items, accounts))
  if (people.length === 0) return names
  return t('{people}, {accounts}', { people: joinNames(language, people), accounts: names })
}

/** Under a day photos left iCloud: the iCloud accounts, and how many items ("Ming's iCloud, 7 items"). */
export function leftLine(
  t: TFunction,
  language: string,
  items: readonly Pick<AssetSummary, 'accountId'>[],
  accounts: readonly Pick<AccountSummary, 'id' | 'name'>[] | undefined,
  count: number,
): string {
  const n = formatNumber(count, language)
  const names = accountNames(items, accounts)
  // Until the day's items have arrived, only how many.
  if (names.length === 0) return t('{n} items', { count, n, defaultValue_one: '{n} item' })
  return t('{accounts}, {n} items', {
    accounts: joinNames(language, names),
    count,
    n,
    defaultValue_one: '{accounts}, {n} item',
  })
}

/** How far back the review of what left iCloud reaches, in days (today included). */
export const reviewDays = 30

/** The first local day of the review (`YYYY-MM-DD`): 29 days before today. */
export function reviewFrom(now: Date = new Date()): string {
  const from = new Date(now.getFullYear(), now.getMonth(), now.getDate() - (reviewDays - 1))
  const pad = (n: number) => String(n).padStart(2, '0')
  return `${from.getFullYear()}-${pad(from.getMonth() + 1)}-${pad(from.getDate())}`
}
