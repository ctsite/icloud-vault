import type { Language, MessageArgs } from '@/api/types'
import i18n, { currentLanguage } from '@/i18n'

/**
 * Locale-aware formatting. Numbers always use tabular figures in the UI (the
 * `tabular-nums` class); these helpers only produce the text.
 */

function lang(language?: Language): Language {
  return language ?? currentLanguage()
}

export function formatNumber(value: number, language?: Language): string {
  return new Intl.NumberFormat(lang(language)).format(value)
}

const byteUnits = ['B', 'KB', 'MB', 'GB', 'TB', 'PB'] as const

/** Decimal units, three significant digits: 486 MB, 38.3 GB, 2.1 GB, 1.06 TB. */
export function formatBytes(bytes: number, language?: Language): string {
  if (!Number.isFinite(bytes) || bytes < 0) return '—'
  let value = bytes
  let unit = 0
  while (value >= 1000 && unit < byteUnits.length - 1) {
    value /= 1000
    unit += 1
  }
  const digits = new Intl.NumberFormat(lang(language), {
    maximumSignificantDigits: unit === 0 ? 21 : 3,
  }).format(value)
  return `${digits} ${byteUnits[unit] ?? 'B'}`
}

function toDate(value: Date | string | number): Date {
  return value instanceof Date ? value : new Date(value)
}

/** The full date: 21 November 2026 in the locale's form (Nov 21, 2026 in English). */
export function formatDate(value: Date | string | number, language?: Language): string {
  const l = lang(language)
  return new Intl.DateTimeFormat(l, {
    year: 'numeric',
    month: l.startsWith('zh') ? 'long' : 'short',
    day: 'numeric',
  }).format(toDate(value))
}

/** Day and month (Nov 21); the year only when it is not this year. */
export function formatDay(
  value: Date | string | number,
  language?: Language,
  now: Date = new Date(),
): string {
  const date = toDate(value)
  const l = lang(language)
  const sameYear = date.getFullYear() === now.getFullYear()
  return new Intl.DateTimeFormat(l, {
    year: sameYear ? undefined : 'numeric',
    month: l.startsWith('zh') ? 'long' : 'short',
    day: 'numeric',
  }).format(date)
}

/** 03:00 (24-hour clock in both languages, as in the designs). */
export function formatTime(value: Date | string | number, language?: Language): string {
  return new Intl.DateTimeFormat(lang(language), {
    hour: '2-digit',
    minute: '2-digit',
    hourCycle: 'h23',
  }).format(toDate(value))
}

/** Day, month and time (Nov 21, 03:00). */
export function formatDateTime(
  value: Date | string | number,
  language?: Language,
  now: Date = new Date(),
): string {
  return `${formatDay(value, language, now)}${lang(language).startsWith('zh') ? '' : ','} ${formatTime(value, language)}`
}

function startOfDay(date: Date): number {
  return new Date(date.getFullYear(), date.getMonth(), date.getDate()).getTime()
}

/**
 * When something happened, as the notification centre and activity lists say
 * it: today 03:12, yesterday 21:15, 2 days ago, then the date; ahead,
 * tomorrow 03:00, then the date.
 */
export function formatWhen(
  value: Date | string | number,
  language?: Language,
  now: Date = new Date(),
): string {
  const date = toDate(value)
  const l = lang(language)
  const days = Math.round((startOfDay(now) - startOfDay(date)) / 86_400_000)
  const t = i18n.getFixedT(l)
  if (days === -1) return t('Tomorrow {time}', { time: formatTime(date, l) })
  if (days < -1) return formatDay(date, l, now)
  if (days === 0) return t('Today {time}', { time: formatTime(date, l) })
  if (days === 1) return t('Yesterday {time}', { time: formatTime(date, l) })
  if (days < 7) return new Intl.RelativeTimeFormat(l, { numeric: 'always' }).format(-days, 'day')
  return formatDay(date, l, now)
}

/** A list joined the locale's way (Meiling's iCloud and Dad's iCloud). */
export function formatList(items: readonly string[], language?: Language): string {
  return new Intl.ListFormat(lang(language), { type: 'conjunction' }).format(items)
}

/**
 * Message arguments from the server, ready for the text: numbers in the
 * locale's form, `…Bytes` as a size, `…At` (an RFC 3339 time) as a date.
 */
export function formatArgs(args: MessageArgs, language?: Language): Record<string, string> {
  const out: Record<string, string> = {}
  for (const [name, value] of Object.entries(args)) {
    if (typeof value === 'number') {
      out[name] = name.endsWith('Bytes')
        ? formatBytes(value, language)
        : formatNumber(value, language)
    } else if (
      typeof value === 'string' &&
      name.endsWith('At') &&
      !Number.isNaN(Date.parse(value))
    ) {
      out[name] = formatDay(value, language)
    } else if (typeof value === 'string') {
      out[name] = value
    } else {
      // The server may send other JSON values; show them plainly.
      out[name] = value === null || value === undefined ? '' : JSON.stringify(value)
    }
  }
  return out
}
