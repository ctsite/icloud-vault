/**
 * Mock handlers: the photo library's lists and thumbnails
 * (docs/api/library.md). Items come from the procedural generator
 * (../library/generate.ts); people's changes (the trash, removals) are kept
 * in this area's state. Every grid (timeline, album, search, hidden, trash)
 * lists through `GET /library/buckets` and `GET /library/assets`.
 */
import { http, HttpResponse, type HttpHandler } from 'msw'

import type { MockAccount, MockDb, MockUser } from '../db'
import { areaState, type MockKit } from '../kit'
import {
  dayItems,
  dayNumber,
  dayString,
  hash,
  parseAssetId,
  parseDay,
  random,
  specFor,
  type GeneratedItem,
  type LibrarySpec,
} from '../library/generate'

import type {
  AssetPage,
  AssetSummary,
  Bucket,
  BucketList,
  Granularity,
  LibraryArea,
  MediaFlag,
  MediaKind,
} from '@/api/types'

const dayMs = 86_400_000
export const thumbWidths = [160, 320, 640]

export interface LibraryState {
  /** The day the library was made: what "today" is for leaving iCloud. */
  today: number
  /** Items per account (defaults to the account's item count). */
  totals: Record<string, number>
  /** Items people put in the trash, with when (ms). */
  trashed: Record<string, number>
  /** Items removed for good (purged from the trash). */
  purged: Record<string, true>
}

export function libraryState(db: MockDb): LibraryState {
  return areaState(db, 'library', () => {
    const today = dayNumber(new Date())
    const state: LibraryState = { today, totals: {}, trashed: {}, purged: {} }
    // The trash the vault summary counts (Meiling's nine), removed over the last weeks.
    const meiling = db.accounts.find((a) => a.id === 'a_meiling')
    if (meiling) {
      const spec = specOf(state, meiling)
      let found = 0
      for (let i = 0; i < spec.days.length && found < 9; i += 7) {
        const item = dayItems(spec, spec.days[i] ?? 0, today)[0]
        if (!item) continue
        state.trashed[item.id] = (today - 2 - found * 3) * dayMs + 20 * 3_600_000
        found += 1
      }
    }
    return state
  })
}

const specCache = new Map<string, LibrarySpec>()

/** The generator's plan for an account (cached: it is the same for the same inputs). */
export function specOf(state: LibraryState, account: MockAccount): LibrarySpec {
  const total = state.totals[account.id] ?? account.itemCount
  const firstDay = dayNumber(new Date(account.detail.createdAt)) - 365 * 9
  const key = `${account.id}:${total}:${firstDay}:${state.today}`
  let spec = specCache.get(key)
  if (!spec) {
    spec = specFor(account.id, total, firstDay, state.today)
    specCache.set(key, spec)
  }
  return spec
}

/** What a list asks for (the query parameters every list takes). */
export interface ListQuery {
  accountIds: string[]
  area: LibraryArea
  kind?: MediaKind
  flag?: MediaFlag
  favorite?: boolean
  inIcloud?: boolean
  /** Days, inclusive and exclusive. */
  from?: number
  until?: number
  /** Extra tests other areas add (an album's members, a search's words). */
  extra?: (item: GeneratedItem) => boolean
}

/** The accounts whose photos the user sees: owned, shared with them, or all for the super administrator. */
export function visibleAccounts(kit: MockKit, db: MockDb, user: MockUser): MockAccount[] {
  return db.accounts.filter((a) => kit.canSee(user, a))
}

export function areaOf(state: LibraryState, item: GeneratedItem): LibraryArea | null {
  if (state.purged[item.id]) return null
  if (state.trashed[item.id] !== undefined) return 'trash'
  return item.hidden ? 'hidden' : 'library'
}

function matches(state: LibraryState, item: GeneratedItem, query: ListQuery): boolean {
  if (areaOf(state, item) !== query.area) return false
  if (query.kind && item.kind !== query.kind) return false
  if (query.flag && !item.flags.includes(query.flag)) return false
  if (query.favorite !== undefined && item.favorite !== query.favorite) return false
  if (query.inIcloud !== undefined && item.inIcloud !== query.inIcloud) return false
  if (query.extra && !query.extra(item)) return false
  return true
}

function summary(state: LibraryState, item: GeneratedItem): AssetSummary {
  return {
    id: item.id,
    accountId: item.accountId,
    localTime: item.localTime,
    day: item.day,
    kind: item.kind,
    flags: item.flags,
    favorite: item.favorite,
    area: areaOf(state, item) ?? 'library',
    inIcloud: item.inIcloud,
    width: item.width,
    height: item.height,
    durationMs: item.durationMs,
    thumb: { url: `/api/v1/assets/${encodeURIComponent(item.id)}/thumb`, widths: thumbWidths },
    color: item.color,
  }
}

/** A list over several accounts: its days, newest first, and each day's items. */
export class LibraryList {
  private readonly state: LibraryState
  private readonly specs: LibrarySpec[]
  private readonly query: ListQuery
  private readonly days: number[]

  constructor(state: LibraryState, specs: LibrarySpec[], query: ListQuery) {
    this.state = state
    this.specs = specs
    this.query = query
    const all = new Set<number>()
    for (const spec of specs) for (const day of spec.days) all.add(day)
    this.days = [...all]
      .filter(
        (day) =>
          (query.from === undefined || day >= query.from) &&
          (query.until === undefined || day < query.until),
      )
      .sort((a, b) => b - a)
  }

  /** One day's items of every account, filtered, newest first. */
  itemsOf(day: number): GeneratedItem[] {
    const items: GeneratedItem[] = []
    for (const spec of this.specs) {
      for (const item of dayItems(spec, day, this.state.today)) {
        if (matches(this.state, item, this.query)) items.push(item)
      }
    }
    return items.sort((a, b) => b.localMs - a.localMs || (a.id < b.id ? 1 : -1))
  }

  /** Whether the list counts straight from the generator's plan (no filter but the library area). */
  private plain(): boolean {
    const q = this.query
    return (
      q.area === 'library' &&
      !q.kind &&
      !q.flag &&
      q.favorite === undefined &&
      q.inIcloud === undefined &&
      !q.extra &&
      Object.keys(this.state.trashed).length === 0 &&
      Object.keys(this.state.purged).length === 0
    )
  }

  /** Count per day, newest first. */
  dayCounts(): [number, number][] {
    if (this.plain()) {
      // Hidden items are not in the library: counted once per account and kept.
      return this.days.map((day) => [
        day,
        this.specs.reduce((sum, spec) => sum + libraryCount(spec, day, this.state.today), 0),
      ])
    }
    return this.days.map((day) => [day, this.itemsOf(day).length])
  }

  buckets(granularity: Granularity): BucketList {
    const buckets: Bucket[] = []
    let total = 0
    for (const [day, count] of this.dayCounts()) {
      if (count === 0) continue
      total += count
      const text = dayString(day)
      const key = granularity === 'month' ? text.slice(0, 7) : text
      const last = buckets.at(-1)
      if (last?.key === key) {
        last.count += count
      } else {
        // The bucket starts just after its newest day.
        buckets.push({ key, count, start: cursorFor((day + 1) * dayMs, '') })
      }
    }
    // A month's start is after its newest day, which is the first one met.
    return { granularity, buckets, total }
  }

  /** Items older than `after` (or from the newest), up to `limit`. */
  pageAfter(after: Cursor | null, limit: number): AssetPage {
    const items: GeneratedItem[] = []
    const startDay = after ? Math.floor((after.key - 1) / dayMs) : Number.POSITIVE_INFINITY
    let hasMore = false
    for (const day of this.days) {
      if (day > startDay) continue
      for (const item of this.itemsOf(day)) {
        if (after && !olderThan(item, after)) continue
        if (items.length === limit) {
          hasMore = true
          break
        }
        items.push(item)
      }
      if (hasMore) break
    }
    const first = items[0]
    const last = items.at(-1)
    return {
      items: items.map((item) => summary(this.state, item)),
      next: hasMore && last ? cursorFor(last.localMs, last.id) : null,
      // Something newer exists exactly when the page did not start at the top.
      prev: first && after !== null ? cursorFor(first.localMs, first.id) : null,
    }
  }

  /** Items newer than `before`, the `limit` closest to it, newest first. */
  pageBefore(before: Cursor, limit: number): AssetPage {
    const collected: GeneratedItem[] = []
    const startDay = Math.floor(before.key / dayMs)
    let hasMore = false
    for (let i = this.days.length - 1; i >= 0; i -= 1) {
      const day = this.days[i] ?? 0
      if (day < startDay) continue
      const items = this.itemsOf(day)
      for (let k = items.length - 1; k >= 0; k -= 1) {
        const item = items[k]
        if (!item || !newerThan(item, before)) continue
        if (collected.length === limit) {
          hasMore = true
          break
        }
        collected.push(item)
      }
      if (hasMore) break
    }
    collected.reverse()
    const first = collected[0]
    const last = collected.at(-1)
    return {
      items: collected.map((item) => summary(this.state, item)),
      next: last ? cursorFor(last.localMs, last.id) : null,
      prev: hasMore && first ? cursorFor(first.localMs, first.id) : null,
    }
  }
}

const libraryCounts = new Map<string, Map<number, number>>()

/** Items of an account's day in the library area (not hidden), from the generator. */
function libraryCount(spec: LibrarySpec, day: number, today: number): number {
  const key = `${spec.accountId}:${spec.total}:${today}`
  let counts = libraryCounts.get(key)
  if (!counts) {
    counts = new Map()
    libraryCounts.set(key, counts)
  }
  let count = counts.get(day)
  if (count === undefined) {
    count = dayItems(spec, day, today).filter((item) => !item.hidden).length
    counts.set(day, count)
  }
  return count
}

export interface Cursor {
  key: number
  id: string
}

export function cursorFor(key: number, id: string): string {
  return `${key.toString(36)}.${id}`
}

export function parseCursor(text: string | null): Cursor | null {
  if (!text) return null
  const dot = text.indexOf('.')
  if (dot < 0) return null
  const key = parseInt(text.slice(0, dot), 36)
  if (Number.isNaN(key)) return null
  return { key, id: text.slice(dot + 1) }
}

function olderThan(item: GeneratedItem, cursor: Cursor): boolean {
  return item.localMs < cursor.key || (item.localMs === cursor.key && item.id < cursor.id)
}

function newerThan(item: GeneratedItem, cursor: Cursor): boolean {
  return item.localMs > cursor.key || (item.localMs === cursor.key && item.id > cursor.id)
}

/** The list a request asks for, or an error to answer. */
export function listFromRequest(
  kit: MockKit,
  request: Request,
  extra?: ListQuery['extra'],
): { list: LibraryList; state: LibraryState; db: MockDb; user: MockUser } | { error: Response } {
  const db = kit.store.get()
  const user = kit.signedIn(db)
  if (!user) return { error: kit.problem(401, 'auth.unauthenticated') }
  const params = new URL(request.url).searchParams
  const state = libraryState(db)
  const visible = visibleAccounts(kit, db, user)
  const asked = params.get('accounts')?.split(',').filter(Boolean)
  const accounts = asked ? visible.filter((a) => asked.includes(a.id)) : visible
  const area = (params.get('area') ?? 'library') as LibraryArea
  if (!['library', 'hidden', 'trash'].includes(area)) {
    return { error: kit.problem(422, 'validation.failed') }
  }
  const bool = (name: string) => (params.has(name) ? params.get(name) === 'true' : undefined)
  const query: ListQuery = {
    accountIds: accounts.map((a) => a.id),
    area,
    kind: (params.get('kind') as MediaKind | null) ?? undefined,
    flag: (params.get('flag') as MediaFlag | null) ?? undefined,
    favorite: bool('favorite'),
    inIcloud: bool('inIcloud'),
    from: params.get('from') ? parseDay(params.get('from') ?? '') : undefined,
    until: params.get('until') ? parseDay(params.get('until') ?? '') : undefined,
    extra,
  }
  const list = new LibraryList(
    state,
    accounts.map((a) => specOf(state, a)),
    query,
  )
  return { list, state, db, user }
}

/** A generated item by id, if the user may see it. */
export function findItem(
  kit: MockKit,
  db: MockDb,
  user: MockUser,
  id: string,
): GeneratedItem | null {
  const parsed = parseAssetId(id)
  if (!parsed) return null
  const account = db.accounts.find((a) => a.id === parsed.accountId)
  if (!account || !kit.canSee(user, account)) return null
  const state = libraryState(db)
  const item = dayItems(specOf(state, account), parsed.day, state.today)[parsed.index]
  if (!item || state.purged[item.id]) return null
  return item
}

/** A drawn stand-in for a photo: a sky, a sun and hills in the item's colours. */
export function thumbnailSvg(
  id: string,
  color: string,
  width: number,
  height: number,
  w: number,
): string {
  const h = Math.max(1, Math.round((w * height) / width))
  const r = random(hash(id))
  const sun = {
    x: w * (0.15 + r() * 0.7),
    y: h * (0.15 + r() * 0.35),
    r: Math.min(w, h) * (0.06 + r() * 0.08),
  }
  const hill = (base: number, amp: number) => {
    const points = Array.from(
      { length: 6 },
      (_, i) => `${((i / 5) * w).toFixed(1)},${(h * base + (r() - 0.5) * h * amp).toFixed(1)}`,
    )
    return `M0,${h} L${points.join(' L')} L${w},${h} Z`
  }
  return `<svg xmlns="http://www.w3.org/2000/svg" width="${w}" height="${h}" viewBox="0 0 ${w} ${h}"><defs><linearGradient id="g" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="${color}"/><stop offset="1" stop-color="#1d2a2e"/></linearGradient></defs><rect width="${w}" height="${h}" fill="url(#g)"/><circle cx="${sun.x.toFixed(1)}" cy="${sun.y.toFixed(1)}" r="${sun.r.toFixed(1)}" fill="#f6e7c8" opacity="0.85"/><path d="${hill(0.68, 0.18)}" fill="#000" opacity="0.28"/><path d="${hill(0.82, 0.12)}" fill="#000" opacity="0.38"/></svg>`
}

export function handlers(kit: MockKit): HttpHandler[] {
  const { base, route } = kit
  return [
    http.get(
      `${base}/library/buckets`,
      route(({ request }) => {
        const found = listFromRequest(kit, request)
        if ('error' in found) return found.error
        const granularity = (new URL(request.url).searchParams.get('granularity') ??
          'month') as Granularity
        return HttpResponse.json(found.list.buckets(granularity === 'day' ? 'day' : 'month'))
      }),
    ),

    http.get(
      `${base}/library/assets`,
      route(({ request }) => {
        const found = listFromRequest(kit, request)
        if ('error' in found) return found.error
        const params = new URL(request.url).searchParams
        const limit = Math.min(500, Math.max(1, Number(params.get('limit') ?? 120) || 120))
        const before = parseCursor(params.get('before'))
        const after = parseCursor(params.get('after'))
        return HttpResponse.json(
          before ? found.list.pageBefore(before, limit) : found.list.pageAfter(after, limit),
        )
      }),
    ),

    // Thumbnails are drawn: an SVG per item, the size asked for, cached for good.
    http.get(`${base}/assets/:id/thumb`, ({ params, request }) => {
      const db = kit.store.get()
      const user = kit.signedIn(db)
      if (!user) return kit.problem(401, 'auth.unauthenticated')
      const item = findItem(kit, db, user, String(params.id))
      if (!item) return kit.problem(404, 'not_found')
      const asked = Number(new URL(request.url).searchParams.get('w') ?? 320)
      const w = thumbWidths.find((width) => width >= asked) ?? thumbWidths.at(-1) ?? 320
      return new HttpResponse(thumbnailSvg(item.id, item.color, item.width, item.height, w), {
        headers: {
          'Content-Type': 'image/svg+xml',
          'Cache-Control': 'private, max-age=31536000, immutable',
        },
      })
    }),
  ]
}

/** Named changes to a fresh state, for screenshots and tests (`?mock=admin&tweak=<name>`). */
export const tweaks: Record<string, (db: MockDb) => void> = {
  /** 150,000 items across three accounts, for the performance work. */
  'library-150k': (db) => {
    const state = libraryState(db)
    state.totals = { a_ming: 100_000, a_meiling: 40_000, a_hua: 10_000 }
    for (const account of db.accounts) {
      const total = state.totals[account.id]
      if (total !== undefined) account.itemCount = total
    }
  },
}
