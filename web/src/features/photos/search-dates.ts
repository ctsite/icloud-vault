/**
 * The date filter's ranges: whole months from the ruler, the presets, and
 * how a range is written. Days are `YYYY-MM-DD` and months `YYYY-MM`,
 * counted in UTC like the rest of the search's days (search-state.ts).
 */

export type DatePreset = 'last30' | 'thisYear' | 'lastYear'

const pad = (n: number) => String(n).padStart(2, '0')

function dayOf(date: Date): string {
  return `${date.getUTCFullYear()}-${pad(date.getUTCMonth() + 1)}-${pad(date.getUTCDate())}`
}

/** Today as a `YYYY-MM-DD` day of the browser's calendar. */
export function today(now: Date = new Date()): string {
  return `${now.getFullYear()}-${pad(now.getMonth() + 1)}-${pad(now.getDate())}`
}

/** The last day of a `YYYY-MM` month. */
export function lastDayOfMonth(month: string): string {
  const [year, m] = month.split('-').map(Number) as [number, number]
  // Day 0 of the next month is this month's last day (December rolls over to January).
  return dayOf(new Date(Date.UTC(year, m, 0)))
}

/** A range of whole months: the first day of `from` to the last day of `to`. */
export function monthRange(from: string, to: string): { from: string; to: string } {
  const [a, b] = from <= to ? [from, to] : [to, from]
  return { from: `${a}-01`, to: lastDayOfMonth(b) }
}

/** Every month from `first` to `last`, both included, oldest first. */
export function monthsBetween(first: string, last: string): string[] {
  const out: string[] = []
  let [year, month] = first.split('-').map(Number) as [number, number]
  const [lastYear, lastMonth] = last.split('-').map(Number) as [number, number]
  while (year < lastYear || (year === lastYear && month <= lastMonth)) {
    out.push(`${year}-${pad(month)}`)
    month += 1
    if (month > 12) {
      month = 1
      year += 1
    }
  }
  return out
}

/** A preset's days, as of `now` (the browser's today). */
export function presetRange(
  preset: DatePreset,
  now: Date = new Date(),
): { from: string; to: string } {
  const end = today(now)
  const year = Number(end.slice(0, 4))
  switch (preset) {
    case 'last30': {
      const start = new Date(`${end}T00:00:00Z`)
      start.setUTCDate(start.getUTCDate() - 29)
      return { from: dayOf(start), to: end }
    }
    case 'thisYear':
      return { from: `${year}-01-01`, to: `${year}-12-31` }
    case 'lastYear':
      return { from: `${year - 1}-01-01`, to: `${year - 1}-12-31` }
  }
}

/** The preset a range is, if it is one. */
export function presetOf(
  range: { from: string; to: string },
  now: Date = new Date(),
): DatePreset | null {
  for (const preset of ['last30', 'thisYear', 'lastYear'] as const) {
    const p = presetRange(preset, now)
    if (p.from === range.from && p.to === range.to) return preset
  }
  return null
}

/** Whether a range is made of whole months (it is written as months then). */
export function isWholeMonths(range: { from: string; to: string }): boolean {
  const fromOk = !range.from || range.from.endsWith('-01')
  const toOk = !range.to || range.to === lastDayOfMonth(range.to.slice(0, 7))
  return fromOk && toOk
}

function format(day: string, language: string, months: boolean): string {
  return new Intl.DateTimeFormat(language, {
    year: 'numeric',
    month: months ? 'long' : '2-digit',
    ...(months ? {} : { day: '2-digit' }),
    timeZone: 'UTC',
  }).format(new Date(`${day}T12:00:00Z`))
}

/** A range in words: months when it is whole months, days otherwise; null when open. */
export function rangeText(
  range: { from: string; to: string },
  language: string,
  words: {
    both: (from: string, to: string) => string
    from: (from: string) => string
    until: (to: string) => string
  },
): string | null {
  const months = isWholeMonths(range)
  const f = range.from ? format(range.from, language, months) : ''
  const t = range.to ? format(range.to, language, months) : ''
  if (f && t) return f === t ? f : words.both(f, t)
  if (f) return words.from(f)
  if (t) return words.until(t)
  return null
}
