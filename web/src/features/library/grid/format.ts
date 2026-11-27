/**
 * Dates and durations as the grid shows them, with the formatters cached:
 * a fling renders hundreds of tiles and headings a second.
 */
import type { TFunction } from 'i18next'

import type { AssetSummary, Language } from '@/api/types'

const cache = new Map<string, Intl.DateTimeFormat>()

function formatter(language: string, options: Intl.DateTimeFormatOptions): Intl.DateTimeFormat {
  const key = `${language}|${JSON.stringify(options)}`
  let found = cache.get(key)
  if (!found) {
    found = new Intl.DateTimeFormat(language, options)
    cache.set(key, found)
  }
  return found
}

const zh = (language: string) => language.startsWith('zh')

/** A local day `YYYY-MM-DD` as a date at noon (clear of any zone change). */
export function dayDate(day: string): Date {
  const [y, m, d] = day.split('-').map(Number)
  return new Date(y ?? 1970, (m ?? 1) - 1, d ?? 1, 12)
}

/** Today as `YYYY-MM-DD`, local. */
export function todayKey(now: Date = new Date()): string {
  const pad = (n: number) => String(n).padStart(2, '0')
  return `${now.getFullYear()}-${pad(now.getMonth() + 1)}-${pad(now.getDate())}`
}

/** Yesterday as `YYYY-MM-DD`, local. */
export function yesterdayKey(now: Date = new Date()): string {
  return todayKey(new Date(now.getFullYear(), now.getMonth(), now.getDate() - 1, 12))
}

/** A day heading: Sun, Nov 23 (the year only when it is not this year); in Chinese, the date, a space, the weekday. */
export function dayTitle(day: string, language: Language, now: Date = new Date()): string {
  const date = dayDate(day)
  if (zh(language)) {
    // The date, a space, the weekday (as the designs write it).
    return `${dayShort(day, language, now)} ${formatter(language, { weekday: 'long' }).format(date)}`
  }
  const sameYear = date.getFullYear() === now.getFullYear()
  return formatter(language, {
    year: sameYear ? undefined : 'numeric',
    month: 'short',
    day: 'numeric',
    weekday: 'short',
  }).format(date)
}

/** A day without the weekday, for phones: Nov 22. */
export function dayShort(day: string, language: Language, now: Date = new Date()): string {
  const date = dayDate(day)
  const sameYear = date.getFullYear() === now.getFullYear()
  return formatter(language, {
    year: sameYear ? undefined : 'numeric',
    month: zh(language) ? 'long' : 'short',
    day: 'numeric',
  }).format(date)
}

/** The day within its month, under the month's large heading: Sunday 23 (the date, then the weekday, in Chinese). */
export function dayInMonth(day: string, language: Language): string {
  const date = dayDate(day)
  if (zh(language)) {
    return `${formatter(language, { day: 'numeric' }).format(date)} ${formatter(language, { weekday: 'long' }).format(date)}`
  }
  return formatter(language, { weekday: 'long', day: 'numeric' }).format(date)
}

/** The month's large heading: its name (November; the month's number in Chinese), the year beside it. */
export function monthParts(month: string, language: Language): { name: string; year: string } {
  const date = dayDate(`${month}-01`)
  return {
    name: formatter(language, { month: zh(language) ? 'numeric' : 'long' }).format(date),
    year: formatter(language, { year: 'numeric' }).format(date).replace(/\D+$/, ''),
  }
}

/** A month heading and the scrubber's label: November 2026. */
export function monthTitle(month: string, language: Language): string {
  return formatter(language, { year: 'numeric', month: 'long' }).format(dayDate(`${month}-01`))
}

/** When an item was taken, for its accessible name: Nov 23, 2026, 15:41. */
export function takenAt(localTime: string, language: Language): string {
  return formatter(language, {
    year: 'numeric',
    month: zh(language) ? 'long' : 'short',
    day: 'numeric',
    hour: '2-digit',
    minute: '2-digit',
    hourCycle: 'h23',
  }).format(new Date(localTime))
}

/** A video's length: 0:42, 12:05, 1:02:09. */
export function duration(ms: number): string {
  const total = Math.max(0, Math.round(ms / 1000))
  const h = Math.floor(total / 3600)
  const m = Math.floor((total % 3600) / 60)
  const s = total % 60
  const ss = String(s).padStart(2, '0')
  return h > 0 ? `${h}:${String(m).padStart(2, '0')}:${ss}` : `${m}:${ss}`
}

/** A tile's accessible name: its kind, length for videos, when it was taken, and whether a favourite. */
export function tileLabel(t: TFunction, item: AssetSummary, language: Language): string {
  const when = takenAt(item.localTime, language)
  if (item.kind === 'video') {
    // The length is on the tile, so it is in the name too.
    const length = duration(item.durationMs ?? 0)
    return item.favorite
      ? t('Video, {duration}, {when}, favorite', { duration: length, when })
      : t('Video, {duration}, {when}', { duration: length, when })
  }
  if (item.flags.includes('live')) {
    return item.favorite
      ? t('Live Photo, {when}, favorite', { when })
      : t('Live Photo, {when}', { when })
  }
  if (item.flags.includes('burst')) {
    return item.favorite ? t('Burst, {when}, favorite', { when }) : t('Burst, {when}', { when })
  }
  return item.favorite ? t('Photo, {when}, favorite', { when }) : t('Photo, {when}', { when })
}
