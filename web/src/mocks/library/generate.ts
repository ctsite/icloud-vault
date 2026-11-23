/**
 * The mock's photo library, generated from each account's id: deterministic,
 * and procedural so that 100,000+ items cost almost nothing until they are
 * asked for. An account's items are spread over days (more in recent years,
 * on weekends and on a few trips); a day's items are generated when listed.
 * Nothing here is stored: what people change (the trash, removals) lives in
 * the library area's state.
 *
 * Ids: `<account>~<day>~<index>`, opaque to the website. Days are counted
 * from 1970-01-01 (local, no zone).
 */
import type { AssetSummary, MediaFlag, MediaKind } from '@/api/types'

const dayMs = 86_400_000

/** A small, fast, seeded random number generator (mulberry32). */
export function random(seed: number): () => number {
  let a = seed >>> 0
  return () => {
    a = (a + 0x6d2b79f5) >>> 0
    let t = a
    t = Math.imul(t ^ (t >>> 15), t | 1)
    t ^= t + Math.imul(t ^ (t >>> 7), t | 61)
    return ((t ^ (t >>> 14)) >>> 0) / 4_294_967_296
  }
}

/** A 32-bit hash of a string (FNV-1a). */
export function hash(text: string): number {
  let h = 0x811c9dc5
  for (let i = 0; i < text.length; i += 1) {
    h ^= text.charCodeAt(i)
    h = Math.imul(h, 0x01000193)
  }
  return h >>> 0
}

export function dayNumber(date: Date): number {
  return Math.floor(Date.UTC(date.getFullYear(), date.getMonth(), date.getDate()) / dayMs)
}

export function dayString(day: number): string {
  return new Date(day * dayMs).toISOString().slice(0, 10)
}

export function parseDay(text: string): number {
  return Math.floor(Date.parse(`${text}T00:00:00Z`) / dayMs)
}

export interface LibrarySpec {
  accountId: string
  total: number
  /** Days with items, newest first, and their counts. */
  days: Int32Array
  counts: Int32Array
  /** Index of each day in `days`. */
  index: Map<number, number>
}

/**
 * Spreads `total` items over the days from `firstDay` to `lastDay`: more in
 * recent years, on weekends, and on a few trips a year.
 */
export function specFor(
  accountId: string,
  total: number,
  firstDay: number,
  lastDay: number,
): LibrarySpec {
  const next = random(hash(accountId))
  const span = Math.max(1, lastDay - firstDay + 1)
  const weights = new Float64Array(span)
  const trips = new Set<number>()
  for (let year = 0; year < span / 365 + 1; year += 1) {
    for (let trip = 0; trip < 3; trip += 1) {
      const start = Math.floor(year * 365 + next() * 365)
      const length = 3 + Math.floor(next() * 8)
      for (let d = start; d < start + length; d += 1) trips.add(d)
    }
  }
  let sum = 0
  for (let d = 0; d < span; d += 1) {
    const day = firstDay + d
    const weekday = (day + 4) % 7 // 1970-01-01 was a Thursday
    const recency = 0.25 + (d / span) ** 1.6 * 1.75
    let w = recency * (weekday === 0 || weekday === 6 ? 1.8 : 1)
    if (trips.has(d)) w *= 9
    // Quiet days: about a third of the days have nothing.
    if (next() < 0.33) w = 0
    else w *= 0.4 + next() * 1.2
    weights[d] = w
    sum += w
  }
  const counts = new Int32Array(span)
  let given = 0
  const remainders: [number, number][] = []
  for (let d = 0; d < span; d += 1) {
    const exact = sum > 0 ? ((weights[d] ?? 0) / sum) * total : 0
    const whole = Math.floor(exact)
    counts[d] = whole
    given += whole
    remainders.push([exact - whole, d])
  }
  remainders.sort((a, b) => b[0] - a[0])
  for (let i = 0; i < total - given; i += 1) {
    const d = remainders[i % remainders.length]?.[1] ?? 0
    counts[d] = (counts[d] ?? 0) + 1
  }
  const days: number[] = []
  const dayCounts: number[] = []
  for (let d = span - 1; d >= 0; d -= 1) {
    const count = counts[d] ?? 0
    if (count > 0) {
      days.push(firstDay + d)
      dayCounts.push(count)
    }
  }
  const index = new Map<number, number>()
  days.forEach((day, i) => index.set(day, i))
  return {
    accountId,
    total,
    days: Int32Array.from(days),
    counts: Int32Array.from(dayCounts),
    index,
  }
}

/** An item before people's changes: everything the generator decides. */
export interface GeneratedItem extends Omit<AssetSummary, 'thumb'> {
  /** Milliseconds of local time since 1970 (the sort key). */
  localMs: number
  hidden: boolean
  /** When it left iCloud's library (ms), when it did. */
  leftIcloudAt: number | null
  /** The day number and the index within the account's day. */
  dayNumber: number
  index: number
}

const photoShapes: [number, number, number][] = [
  // weight, width, height
  [44, 4032, 3024],
  [30, 3024, 4032],
  [6, 4032, 2268],
  [4, 3024, 3024],
  [2, 8064, 2016],
]

function pick<T>(next: () => number, options: [number, ...T[]][]): T[] {
  const total = options.reduce((s, o) => s + o[0], 0)
  let r = next() * total
  for (const option of options) {
    r -= option[0]
    if (r <= 0) return option.slice(1) as T[]
  }
  return options[0]?.slice(1) as T[]
}

export function assetId(accountId: string, day: number, index: number): string {
  return `${accountId}~${day.toString(36)}~${index.toString(36)}`
}

export function parseAssetId(id: string): { accountId: string; day: number; index: number } | null {
  const parts = id.split('~')
  if (parts.length !== 3) return null
  const [accountId, day, index] = parts
  if (!accountId || !day || !index) return null
  return { accountId, day: parseInt(day, 36), index: parseInt(index, 36) }
}

/** The items of one account's day, newest first. `today` decides what left iCloud. */
export function dayItems(spec: LibrarySpec, day: number, today: number): GeneratedItem[] {
  const i = spec.index.get(day)
  if (i === undefined) return []
  const count = spec.counts[i] ?? 0
  const next = random(hash(`${spec.accountId}:${day}`))
  const times: number[] = []
  // A day's photos cluster around a few moments.
  const moments = Array.from(
    { length: 1 + Math.floor(next() * 3) },
    () => 7 * 3600 + next() * 15 * 3600,
  )
  for (let k = 0; k < count; k += 1) {
    const centre = moments[Math.floor(next() * moments.length)] ?? 12 * 3600
    const seconds = Math.min(86_399, Math.max(0, Math.round(centre + (next() - 0.5) * 5400)))
    times.push(seconds)
  }
  times.sort((a, b) => b - a)
  const age = (today - day) / 365
  return times.map((seconds, index) => {
    const r = random(hash(`${spec.accountId}:${day}:${index}`))
    const video = r() < 0.08
    const flags: MediaFlag[] = []
    let width: number
    let height: number
    let durationMs: number | null = null
    if (video) {
      const portrait = r() < 0.55
      width = portrait ? 1080 : 1920
      height = portrait ? 1920 : 1080
      durationMs = Math.round((3 + r() ** 2.4 * 177) * 1000)
      if (r() < 0.05) flags.push('slow_motion')
      else if (r() < 0.03) flags.push('time_lapse')
    } else if (r() < 0.05) {
      flags.push('screenshot')
      width = 1170
      height = 2532
    } else {
      const [w, h] = pick<number>(r, photoShapes)
      width = w ?? 4032
      height = h ?? 3024
      if (width / height > 3) flags.push('panorama')
      else {
        if (r() < (age < 8 ? 0.35 : 0.05)) flags.push('live')
        if (r() < 0.06) flags.push('selfie')
        if (r() < 0.04) flags.push('portrait')
        if (r() < 0.012) flags.push('burst')
        if (r() < 0.1) flags.push('hdr')
        if (r() < 0.01) flags.push('raw')
      }
    }
    const kind: MediaKind = video ? 'video' : 'photo'
    const localMs = day * dayMs + seconds * 1000
    // Older items more often left iCloud (someone freed space); they stay here.
    const leftIcloud = age > 1 && r() < Math.min(0.35, 0.04 + age * 0.03)
    const leftIcloudAt = leftIcloud
      ? (today - Math.floor(r() * Math.min(400, (today - day) * 0.8))) * dayMs + 3 * 3_600_000
      : null
    const hue = Math.floor(r() * 360)
    const sat = 25 + Math.floor(r() * 35)
    const light = 35 + Math.floor(r() * 30)
    return {
      id: assetId(spec.accountId, day, index),
      accountId: spec.accountId,
      localTime: new Date(localMs).toISOString().slice(0, 19),
      day: dayString(day),
      kind,
      flags,
      favorite: r() < 0.03,
      area: 'library',
      hidden: r() < 0.005,
      inIcloud: !leftIcloud,
      leftIcloudAt,
      width,
      height,
      durationMs,
      color: hslToHex(hue, sat, light),
      localMs,
      dayNumber: day,
      index,
    }
  })
}

function hslToHex(h: number, s: number, l: number): string {
  const a = (s / 100) * Math.min(l / 100, 1 - l / 100)
  const f = (n: number) => {
    const k = (n + h / 30) % 12
    const c = l / 100 - a * Math.max(-1, Math.min(k - 3, 9 - k, 1))
    return Math.round(c * 255)
      .toString(16)
      .padStart(2, '0')
  }
  return `#${f(0)}${f(8)}${f(4)}`
}
