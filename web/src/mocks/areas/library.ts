/**
 * Mock handlers: the photo library's lists and thumbnails
 * (docs/api/library.md). Items come from the procedural generator
 * (../library/generate.ts); people's changes (the trash, removals) are kept
 * in this area's state. Every grid (timeline, album, search, hidden, trash,
 * the review of what left iCloud) lists through `GET /library/buckets` and
 * `GET /library/assets`.
 *
 * Two kinds of list: by capture day (the timeline and its filters), which
 * walks the generator's days and counts from a compact table of each item's
 * attributes, so 150,000 items stay cheap; and materialised lists (another
 * order, the trash, an album or a search), which collect their items once
 * per state and keep them sorted.
 *
 * The handlers run on the page's main thread (the service worker hands each
 * request to the page): keep them cheap, and measure the grid without them.
 */
import { http, HttpResponse, type HttpHandler, type HttpResponseResolver } from 'msw'

import type { MockAccount, MockDb, MockUser } from '../db'
import { areaState, type MockKit } from '../kit'
import { dayPlace } from '../library/metadata'
import { sharedItemById, sharedState } from '../library/shared-albums'
import {
  dayItems,
  dayNumber,
  dayString,
  hash,
  localEpoch,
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
  ListOrder,
  MediaFlag,
  MediaKind,
} from '@/api/types'

const dayMs = 86_400_000
export const thumbWidths = [160, 320, 640]

export interface TrashEntry {
  /** When it went to the trash (ms). */
  at: number
  /** Who put it there (user id); null when the account's mirror mode did. */
  by: string | null
  /** Why it is there (the catalog's `TrashReason`); `removed` when absent. */
  reason?: 'removed' | 'mirror'
}

export interface LibraryState {
  /** The day the library was made: what "today" is for leaving iCloud. */
  today: number
  /**
   * The generator's inputs per account, as they were when the library was
   * made: items, and how many of them are no longer in iCloud. The
   * account's figures change with removals and restores; the library must
   * not be planned again from them (ids would name other items).
   */
  totals: Record<string, number>
  vaultOnly?: Record<string, number>
  /** Items people put in the trash. */
  trashed: Record<string, TrashEntry>
  /** Items removed for good (purged from the trash). */
  purged: Record<string, true>
  /** Bumped on every change, so cached lists know to collect again. */
  version: number
  /** No thumbnails at all (the performance harness measures the grid without them). */
  noThumbs?: boolean
  /**
   * Thumbnails as small JPEG pictures instead of drawings: the browser
   * decodes them off the main thread, as it does the server's, so the
   * performance harness measures what people will see.
   */
  rasterThumbs?: boolean
}

export function libraryState(db: MockDb): LibraryState {
  return areaState(db, 'library', () => {
    const state: LibraryState = {
      today: dayNumber(new Date()),
      totals: Object.fromEntries(db.accounts.map((a) => [a.id, a.itemCount])),
      vaultOnly: Object.fromEntries(db.accounts.map((a) => [a.id, a.detail.onlyInVaultCount])),
      trashed: {},
      purged: {},
      version: 0,
    }
    seedTrash(db, state)
    return state
  })
}

/**
 * The trash the vault summary counts: Meiling's nine, removed over the last
 * weeks. Photos still in iCloud, so the vault-only figures stay as seeded.
 */
export function seedTrash(db: MockDb, state: LibraryState): void {
  state.trashed = {}
  touch(state)
  const meiling = db.accounts.find((a) => a.id === 'a_meiling')
  if (!meiling) return
  const spec = specOf(state, meiling)
  let found = 0
  for (let i = 0; i < spec.days.length && found < 9; i += 7) {
    const item = cachedDay(spec, spec.days[i] ?? 0, state.today).find(
      (it) => !it.hidden && it.inIcloud,
    )
    if (!item) continue
    state.trashed[item.id] = {
      at: localEpoch(state.today - 2 - found * 3, 20),
      by: meiling.ownerId,
    }
    found += 1
  }
}

/** The last version given out, so a new state (a reset) never reuses one a cached list holds. */
let lastVersion = 0

/** Marks a change: cached lists collect again. */
export function touch(state: LibraryState): void {
  lastVersion = Math.max(lastVersion, state.version) + 1
  state.version = lastVersion
}

const specCache = new Map<string, LibrarySpec>()

/** The generator's plan for an account (cached: it is the same for the same inputs). */
export function specOf(state: LibraryState, account: MockAccount): LibrarySpec {
  const total = state.totals[account.id] ?? account.itemCount
  const firstDay = dayNumber(new Date(account.detail.createdAt)) - 365 * 9
  const vaultOnly = state.vaultOnly?.[account.id] ?? account.detail.onlyInVaultCount
  const key = `${account.id}:${total}:${firstDay}:${state.today}:${vaultOnly}`
  let spec = specCache.get(key)
  if (!spec) {
    spec = specFor(account.id, total, firstDay, state.today, vaultOnly)
    specCache.set(key, spec)
  }
  return spec
}

const dayCache = new WeakMap<LibrarySpec, Map<number, GeneratedItem[]>>()

/** A day's generated items, cached (the newest few thousand days). */
export function cachedDay(spec: LibrarySpec, day: number, today: number): GeneratedItem[] {
  let days = dayCache.get(spec)
  if (!days) {
    days = new Map()
    dayCache.set(spec, days)
  }
  let items = days.get(day)
  if (!items) {
    if (days.size > 4000) days.clear()
    items = dayItems(spec, day, today)
    days.set(day, items)
  }
  return items
}

// Each item's attributes in 16 bits, for counting without making the items.
const bit = { video: 1, favorite: 2, hidden: 4, gone: 8 } as const
const flagNames: MediaFlag[] = [
  'live',
  'screenshot',
  'panorama',
  'slow_motion',
  'time_lapse',
  'burst',
  'selfie',
  'portrait',
  'hdr',
  'raw',
  'cinematic',
]
const flagBit = (flag: MediaFlag) => 1 << (4 + flagNames.indexOf(flag))

interface AttributeTable {
  /** Start of each day's items (in the spec's day order), and one past the end. */
  offsets: Int32Array
  attrs: Uint16Array
}

const tables = new WeakMap<LibrarySpec, AttributeTable>()

function attributesOf(item: GeneratedItem): number {
  let a = 0
  if (item.kind === 'video') a |= bit.video
  if (item.favorite) a |= bit.favorite
  if (item.hidden) a |= bit.hidden
  if (!item.inIcloud) a |= bit.gone
  for (const flag of item.flags) a |= flagBit(flag)
  return a
}

/** The attribute table of an account (made once: about 0.1 s per 100,000 items). */
function tableOf(spec: LibrarySpec, today: number): AttributeTable {
  let table = tables.get(spec)
  if (!table) {
    const offsets = new Int32Array(spec.days.length + 1)
    const attrs = new Uint16Array(spec.total)
    let k = 0
    spec.days.forEach((day, i) => {
      offsets[i] = k
      for (const item of dayItems(spec, day, today)) attrs[k++] = attributesOf(item)
    })
    offsets[spec.days.length] = k
    table = { offsets, attrs }
    tables.set(spec, table)
  }
  return table
}

/** What a list asks for (the query parameters every list takes). */
export interface ListQuery {
  accountIds: string[]
  area: LibraryArea
  order: ListOrder
  kind?: MediaKind
  flag?: MediaFlag
  favorite?: boolean
  inIcloud?: boolean
  /** The trash lists hidden items only with the password confirmed (as the hidden area). */
  hiddenOk?: boolean
  /** Days of the order's date, inclusive and exclusive. */
  from?: number
  until?: number
  /**
   * An area's own selection (an album's members, a search's words), with a
   * key naming it for the cache. Its `key` sorts the list instead of the
   * order's date when given (an album's position; larger is listed first).
   */
  extra?: {
    cacheKey: string
    test: (item: GeneratedItem) => boolean
    key?: (item: GeneratedItem) => number
    /** The items to consider, when the area knows them (faster than every item). */
    candidates?: () => GeneratedItem[]
  }
}

/** The accounts whose photos the user sees: owned or shared with them. */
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
  if (item.hidden && query.area === 'trash' && !query.hiddenOk) return false
  if (query.kind && item.kind !== query.kind) return false
  if (query.flag && !item.flags.includes(query.flag)) return false
  if (query.favorite !== undefined && item.favorite !== query.favorite) return false
  if (query.inIcloud !== undefined && item.inIcloud !== query.inIcloud) return false
  if (query.extra && !query.extra.test(item)) return false
  return true
}

const iso = (ms: number) => new Date(ms).toISOString()

export function summary(state: LibraryState, item: GeneratedItem): AssetSummary {
  const trashed = state.trashed[item.id]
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
    thumb: state.noThumbs
      ? null
      : { url: `/api/v1/assets/${encodeURIComponent(item.id)}/thumb`, widths: thumbWidths },
    color: item.color,
    ...(trashed ? { trashedAt: iso(trashed.at) } : {}),
    ...(item.leftIcloudAt !== null ? { leftIcloudAt: iso(item.leftIcloudAt) } : {}),
  }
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

interface Entry {
  item: GeneratedItem
  key: number
}

/** Newer first: larger key, then larger id. */
function compare(a: Entry, b: Entry): number {
  return b.key - a.key || (a.item.id < b.item.id ? 1 : a.item.id > b.item.id ? -1 : 0)
}

function olderThan(entry: Entry, cursor: Cursor): boolean {
  return entry.key < cursor.key || (entry.key === cursor.key && entry.item.id < cursor.id)
}

function newerThan(entry: Entry, cursor: Cursor): boolean {
  return entry.key > cursor.key || (entry.key === cursor.key && entry.item.id > cursor.id)
}

/** A list's interface: buckets, pages both ways, and a page around one item. */
export interface LibraryList {
  buckets(granularity: Granularity): BucketList
  pageAfter(after: Cursor | null, limit: number): AssetPage
  pageBefore(before: Cursor, limit: number): AssetPage
  /** A page with the item in it, about half newer and half older; null when it is not in the list. */
  around(id: string, limit: number): AssetPage | null
}

function page(state: LibraryState, entries: Entry[], newer: boolean, older: boolean): AssetPage {
  const first = entries[0]
  const last = entries.at(-1)
  return {
    items: entries.map((e) => summary(state, e.item)),
    next: older && last ? cursorFor(last.key, last.item.id) : null,
    prev: newer && first ? cursorFor(first.key, first.item.id) : null,
  }
}

function bucketsOf(
  granularity: Granularity,
  dayCounts: Iterable<[number, number]>,
  start: (day: number) => string,
): BucketList {
  const buckets: Bucket[] = []
  let total = 0
  for (const [day, count] of dayCounts) {
    if (count === 0) continue
    total += count
    if (granularity === 'none') {
      const only = buckets[0]
      if (only) only.count += count
      else buckets.push({ key: '', count, start: start(day) })
      continue
    }
    const text = dayString(day)
    const key = granularity === 'month' ? text.slice(0, 7) : text
    const last = buckets.at(-1)
    // A bucket starts just after its newest day, which is the first one met.
    if (last?.key === key) last.count += count
    else buckets.push({ key, count, start: start(day) })
  }
  return { granularity, buckets, total }
}

/** The timeline and its filters, by capture day: walks days, counts from the attribute tables. */
class DayList implements LibraryList {
  private readonly state: LibraryState
  private readonly specs: LibrarySpec[]
  private readonly query: ListQuery
  private readonly days: number[]
  private counts: Map<number, number> | null = null
  private active: number[] | null = null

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

  /** Count per day, newest first, from the attribute tables and the trash. */
  private dayCounts(): Map<number, number> {
    if (this.counts) return this.counts
    const q = this.query
    let require = 0
    let forbid = 0
    if (q.kind === 'video') require |= bit.video
    if (q.kind === 'photo') forbid |= bit.video
    if (q.favorite === true) require |= bit.favorite
    if (q.favorite === false) forbid |= bit.favorite
    if (q.area === 'hidden') require |= bit.hidden
    else forbid |= bit.hidden
    if (q.inIcloud === false) require |= bit.gone
    if (q.inIcloud === true) forbid |= bit.gone
    if (q.flag) require |= flagBit(q.flag)
    const fits = (a: number) => (a & require) === require && (a & forbid) === 0
    const wanted = new Set(this.days)
    const counts = new Map<number, number>()
    const gone = new Set([...Object.keys(this.state.trashed), ...Object.keys(this.state.purged)])
    for (const spec of this.specs) {
      const table = tableOf(spec, this.state.today)
      spec.days.forEach((day, i) => {
        if (!wanted.has(day)) return
        let n = 0
        for (let k = table.offsets[i] ?? 0; k < (table.offsets[i + 1] ?? 0); k += 1) {
          if (fits(table.attrs[k] ?? 0)) n += 1
        }
        if (n) counts.set(day, (counts.get(day) ?? 0) + n)
      })
      // What left the library or the hidden area for the trash, or for good.
      for (const id of gone) {
        const parsed = parseAssetId(id)
        if (parsed?.accountId !== spec.accountId || !wanted.has(parsed.day)) continue
        const i = spec.index.get(parsed.day)
        if (i === undefined) continue
        if (fits(table.attrs[(table.offsets[i] ?? 0) + parsed.index] ?? 0)) {
          counts.set(parsed.day, (counts.get(parsed.day) ?? 0) - 1)
        }
      }
    }
    this.counts = counts
    return counts
  }

  private itemsOf(day: number): Entry[] {
    const entries: Entry[] = []
    for (const spec of this.specs) {
      for (const item of cachedDay(spec, day, this.state.today)) {
        if (matches(this.state, item, this.query)) entries.push({ item, key: item.localMs })
      }
    }
    return entries.sort(compare)
  }

  private activeDays(): number[] {
    if (!this.active) {
      const counts = this.dayCounts()
      this.active = this.days.filter((day) => (counts.get(day) ?? 0) > 0)
    }
    return this.active
  }

  buckets(granularity: Granularity): BucketList {
    const counts = this.dayCounts()
    const list = bucketsOf(
      granularity,
      this.days.map((day) => [day, counts.get(day) ?? 0] as [number, number]),
      (day) => cursorFor((day + 1) * dayMs, ''),
    )
    if (granularity === 'day') {
      // Where the day was spent: the place of the account with the most items that day.
      for (const bucket of list.buckets) {
        const day = parseDay(bucket.key)
        let best: LibrarySpec | null = null
        let most = 0
        for (const spec of this.specs) {
          const i = spec.index.get(day)
          const n = i === undefined ? 0 : (spec.counts[i] ?? 0)
          if (n > most) {
            most = n
            best = spec
          }
        }
        const place = best ? dayPlace(best.accountId, day) : null
        bucket.place = place?.name ?? null
        bucket.placeName = place?.label ?? null
      }
    }
    return list
  }

  private collectOlder(after: Cursor | null, limit: number): [Entry[], boolean] {
    const out: Entry[] = []
    const startDay = after ? Math.floor((after.key - 1) / dayMs) : Number.POSITIVE_INFINITY
    for (const day of this.activeDays()) {
      if (day > startDay) continue
      for (const entry of this.itemsOf(day)) {
        if (after && !olderThan(entry, after)) continue
        if (out.length === limit) return [out, true]
        out.push(entry)
      }
    }
    return [out, false]
  }

  private collectNewer(before: Cursor, limit: number): [Entry[], boolean] {
    const out: Entry[] = []
    const startDay = Math.floor(before.key / dayMs)
    const days = this.activeDays()
    for (let i = days.length - 1; i >= 0; i -= 1) {
      const day = days[i] ?? 0
      if (day < startDay) continue
      const entries = this.itemsOf(day)
      for (let k = entries.length - 1; k >= 0; k -= 1) {
        const entry = entries[k]
        if (!entry || !newerThan(entry, before)) continue
        if (out.length === limit) return [out.reverse(), true]
        out.push(entry)
      }
    }
    return [out.reverse(), false]
  }

  pageAfter(after: Cursor | null, limit: number): AssetPage {
    const [entries, more] = this.collectOlder(after, limit)
    const first = entries[0]
    const newer = !!first && this.collectNewer(cursorOf(first), 1)[0].length > 0
    return page(this.state, entries, newer, more)
  }

  pageBefore(before: Cursor, limit: number): AssetPage {
    const [entries, more] = this.collectNewer(before, limit)
    const last = entries.at(-1)
    const older = !!last && this.collectOlder(cursorOf(last), 1)[0].length > 0
    return page(this.state, entries, more, older)
  }

  around(id: string, limit: number): AssetPage | null {
    const parsed = parseAssetId(id)
    if (!parsed || !this.days.includes(parsed.day)) return null
    const sameDay = this.itemsOf(parsed.day)
    const within = sameDay.findIndex((e) => e.item.id === id)
    const entry = sameDay[within]
    if (!entry) return null
    const half = Math.floor((limit - 1) / 2)
    const [newer, moreNewer] = this.collectNewer(cursorOf(entry), half)
    const [older, moreOlder] = this.collectOlder(cursorOf(entry), limit - 1 - half)
    // The item's place in the list: the days before its day, then its place in the day.
    const counts = this.dayCounts()
    let before = 0
    for (const day of this.activeDays()) {
      if (day <= parsed.day) break
      before += counts.get(day) ?? 0
    }
    return {
      ...page(this.state, [...newer, entry, ...older], moreNewer, moreOlder),
      offset: before + within - newer.length,
    }
  }
}

const dayLists = new Map<string, { version: number; list: DayList }>()

/** The timeline's list for a query, kept while the library stays the same (counting is the costly part). */
function dayList(state: LibraryState, accounts: MockAccount[], query: ListQuery): DayList {
  const specs = accounts.map((a) => specOf(state, a))
  const key = JSON.stringify({ ...query, totals: specs.map((s) => `${s.accountId}:${s.total}`) })
  const cached = dayLists.get(key)
  if (cached?.version === state.version) return cached.list
  const list = new DayList(state, specs, query)
  if (dayLists.size > 30) dayLists.clear()
  dayLists.set(key, { version: state.version, list })
  return list
}

function cursorOf(entry: Entry): Cursor {
  return { key: entry.key, id: entry.item.id }
}

const collected = new Map<string, { version: number; entries: Entry[] }>()

/** How a list's sort keys fall into days, and where each day starts. */
interface Days {
  of: (key: number) => number
  start: (day: number) => number
}

/** Capture times are local times already (milliseconds as if they were UTC). */
const localTimes: Days = {
  of: (key) => Math.floor(key / dayMs),
  start: (day) => day * dayMs,
}

/**
 * Removals and leaving iCloud are moments: their day is the server's local
 * day (in the mock, the browser's), so the grid's headings and the buckets agree.
 */
const moments: Days = {
  of: (key) => dayNumber(new Date(key)),
  start: (day) => {
    const date = new Date(day * dayMs)
    return new Date(date.getUTCFullYear(), date.getUTCMonth(), date.getUTCDate()).getTime()
  },
}

/** Another order, the trash, an album or a search: collected once per state, kept sorted. */
class SortedList implements LibraryList {
  private readonly state: LibraryState
  private readonly entries: Entry[]
  /** The day of a sort key, for buckets; null when the key is no date (an album's order). */
  private readonly days: Days | null

  constructor(state: LibraryState, entries: Entry[], days: Days | null) {
    this.state = state
    this.entries = entries
    this.days = days
  }

  buckets(granularity: Granularity): BucketList {
    const days = this.days
    if (!days) {
      const first = this.entries[0]
      return {
        granularity: 'none',
        buckets: first ? [{ key: '', count: this.entries.length, start: '' }] : [],
        total: this.entries.length,
      }
    }
    const counts: [number, number][] = []
    for (const entry of this.entries) {
      const day = days.of(entry.key)
      const last = counts.at(-1)
      if (last?.[0] === day) last[1] += 1
      else counts.push([day, 1])
    }
    return bucketsOf(granularity, counts, (day) => cursorFor(days.start(day + 1), ''))
  }

  /** Index of the first entry older than the cursor. */
  private indexAfter(cursor: Cursor | null): number {
    if (!cursor) return 0
    let lo = 0
    let hi = this.entries.length
    while (lo < hi) {
      const mid = (lo + hi) >> 1
      const entry = this.entries[mid]
      if (entry && olderThan(entry, cursor)) hi = mid
      else lo = mid + 1
    }
    return lo
  }

  pageAfter(after: Cursor | null, limit: number): AssetPage {
    const start = this.indexAfter(after)
    const end = Math.min(this.entries.length, start + limit)
    return page(this.state, this.entries.slice(start, end), start > 0, end < this.entries.length)
  }

  pageBefore(before: Cursor, limit: number): AssetPage {
    // Entries newer than the cursor end where the older ones start, less an exact match.
    let end = this.indexAfter(before)
    const at = this.entries[end - 1]
    if (at?.key === before.key && at.item.id === before.id) end -= 1
    const start = Math.max(0, end - limit)
    return page(this.state, this.entries.slice(start, end), start > 0, end < this.entries.length)
  }

  around(id: string, limit: number): AssetPage | null {
    const index = this.entries.findIndex((e) => e.item.id === id)
    if (index < 0) return null
    const half = Math.floor((limit - 1) / 2)
    const start = Math.max(0, index - half)
    const end = Math.min(this.entries.length, start + limit)
    return {
      ...page(this.state, this.entries.slice(start, end), start > 0, end < this.entries.length),
      offset: start,
    }
  }
}

/** Every item of the accounts, for a materialised list (cached per account and day). */
function everyItem(state: LibraryState, specs: LibrarySpec[]): GeneratedItem[] {
  const out: GeneratedItem[] = []
  for (const spec of specs) {
    for (const day of spec.days) out.push(...cachedDay(spec, day, state.today))
  }
  return out
}

function sortedList(
  db: MockDb,
  state: LibraryState,
  accounts: MockAccount[],
  query: ListQuery,
): SortedList {
  const specs = accounts.map((a) => specOf(state, a))
  const days = query.extra?.key
    ? null
    : query.order === 'removed' || query.order === 'left'
      ? moments
      : localTimes
  const cacheKey = JSON.stringify({ ...query, extra: query.extra?.cacheKey })
  const cached = collected.get(cacheKey)
  if (cached?.version === state.version) return new SortedList(state, cached.entries, days)
  const keyOf = (item: GeneratedItem): number | null => {
    if (query.extra?.key) return query.extra.key(item)
    if (query.order === 'removed') return state.trashed[item.id]?.at ?? null
    if (query.order === 'left') return item.leftIcloudAt
    return item.localMs
  }
  let candidates: GeneratedItem[]
  if (query.extra?.candidates) candidates = query.extra.candidates()
  else if (query.area === 'trash') {
    candidates = Object.keys(state.trashed)
      .map((id) => itemById(db, state, id))
      .filter((item): item is GeneratedItem => !!item && query.accountIds.includes(item.accountId))
  } else candidates = everyItem(state, specs)
  const entries: Entry[] = []
  for (const item of candidates) {
    if (!matches(state, item, query)) continue
    const key = keyOf(item)
    if (key === null) continue
    if (days) {
      const day = days.of(key)
      if (query.from !== undefined && day < query.from) continue
      if (query.until !== undefined && day >= query.until) continue
    }
    entries.push({ item, key })
  }
  entries.sort(compare)
  if (collected.size > 50) collected.clear()
  collected.set(cacheKey, { version: state.version, entries })
  return new SortedList(state, entries, days)
}

/** A generated item by id, whatever its area (no permission check); shared albums' items too. */
export function itemById(db: MockDb, state: LibraryState, id: string): GeneratedItem | null {
  const parsed = parseAssetId(id)
  if (!parsed) return sharedItemById(db, id)?.item ?? null
  const account = db.accounts.find((a) => a.id === parsed.accountId)
  if (!account) return null
  return cachedDay(specOf(state, account), parsed.day, state.today)[parsed.index] ?? null
}

/** Whether the session confirmed the password in the last 15 minutes (the hidden photos need it). */
export function elevated(db: MockDb): boolean {
  return db.session.elevatedUntil > Date.now()
}

/**
 * A generated item by id, if the user may see it: an account they see,
 * not purged, and when hidden only with the password confirmed again.
 */
export function findItem(
  kit: MockKit,
  db: MockDb,
  user: MockUser,
  id: string,
): GeneratedItem | null {
  const state = libraryState(db)
  const item = itemById(db, state, id)
  if (!item) return null
  const account = db.accounts.find((a) => a.id === item.accountId)
  if (!account || !kit.canSee(user, account)) return null
  const area = areaOf(state, item)
  if (area === null) return null
  // Hidden items, also in the trash, only with the password confirmed.
  if (item.hidden && area !== 'library' && !elevated(db)) return null
  return item
}

const orders: ListOrder[] = ['taken', 'removed', 'left']
const areas: LibraryArea[] = ['library', 'hidden', 'trash']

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
  // `account` (one id) is accepted too, for links from the account pages.
  const asked = (params.get('accounts') ?? params.get('account'))?.split(',').filter(Boolean)
  const accounts = asked ? visible.filter((a) => asked.includes(a.id)) : visible
  const area = (params.get('area') ?? 'library') as LibraryArea
  const order = (params.get('order') ?? (area === 'trash' ? 'removed' : 'taken')) as ListOrder
  if (!areas.includes(area) || !orders.includes(order)) {
    return { error: kit.problem(422, 'validation.failed') }
  }
  // As the server: whole minutes east of UTC within ±18 hours (the mock's days are the browser's).
  const offset = params.get('utcOffset')
  if (offset !== null && !(/^-?\d+$/.test(offset) && Math.abs(Number(offset)) <= 1080)) {
    return { error: kit.problem(422, 'validation.failed') }
  }
  if (area === 'hidden' && !elevated(db)) {
    return { error: kit.problem(403, 'auth.reauth_required') }
  }
  const bool = (name: string) => (params.has(name) ? params.get(name) === 'true' : undefined)
  const query: ListQuery = {
    accountIds: accounts.map((a) => a.id),
    area,
    order,
    kind: (params.get('kind') as MediaKind | null) ?? undefined,
    flag: (params.get('flag') as MediaFlag | null) ?? undefined,
    favorite: bool('favorite'),
    inIcloud: bool('inIcloud'),
    from: params.get('from') ? parseDay(params.get('from') ?? '') : undefined,
    until: params.get('until') ? parseDay(params.get('until') ?? '') : undefined,
    hiddenOk: area === 'trash' ? elevated(db) : undefined,
    extra,
  }
  const list =
    order === 'taken' && area !== 'trash' && !extra
      ? dayList(state, accounts, query)
      : sortedList(db, state, accounts, query)
  return { list, state, db, user }
}

/** Answers `GET …/buckets` for a list (other areas reuse it with their own selection). */
export function answerBuckets(list: LibraryList, request: Request): Response {
  const asked = new URL(request.url).searchParams.get('granularity')
  const granularity: Granularity = asked === 'day' || asked === 'none' ? asked : 'month'
  return HttpResponse.json(list.buckets(granularity))
}

/**
 * Items in the trash say who put them there and when they will be purged
 * (`trashedBy`, `purgeAt`: server additions; the catalog has `trashed_by`
 * and each account's `trash_days`).
 */
function withTrashDetails(kit: MockKit, page: AssetPage): AssetPage {
  if (!page.items.some((item) => item.trashedAt)) return page
  const db = kit.store.get()
  const state = libraryState(db)
  return {
    ...page,
    items: page.items.map((item) => {
      const entry = state.trashed[item.id]
      if (!entry) return item
      const by = entry.by ? db.users.find((u) => u.id === entry.by) : undefined
      const account = db.accounts.find((a) => a.id === item.accountId)
      const days = account?.detail.policy.trashDays ?? 30
      return {
        ...item,
        trashedBy: by ? kit.summary(by) : null,
        purgeAt: iso(entry.at + days * dayMs),
      }
    }),
  }
}

/** Answers `GET …/assets` for a list: `after`, `before` or `around`, and `limit`. */
export function answerPage(kit: MockKit, list: LibraryList, request: Request): Response {
  const params = new URL(request.url).searchParams
  const limit = Math.min(500, Math.max(1, Number(params.get('limit') ?? 120) || 120))
  const around = params.get('around')
  if (around) {
    const found = list.around(around, limit)
    return found ? HttpResponse.json(withTrashDetails(kit, found)) : kit.problem(404, 'not_found')
  }
  const before = parseCursor(params.get('before'))
  if (before) return HttpResponse.json(withTrashDetails(kit, list.pageBefore(before, limit)))
  return HttpResponse.json(
    withTrashDetails(kit, list.pageAfter(parseCursor(params.get('after')), limit)),
  )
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

const rasterHues = 24
const rasterPictures = new Map<string, Promise<ArrayBuffer>>()

function hueOf(color: string): number {
  const [r, g, b] = [1, 3, 5].map((i) => parseInt(color.slice(i, i + 2), 16) / 255) as [
    number,
    number,
    number,
  ]
  const max = Math.max(r, g, b)
  const d = max - Math.min(r, g, b)
  if (d === 0) return 0
  const h = max === r ? ((g - b) / d) % 6 : max === g ? (b - r) / d + 2 : (r - g) / d + 4
  return (h * 60 + 360) % 360
}

/** A JPEG picture for a hue and width (a sky, a sun, hills), made once and kept. */
function rasterPicture(hueIndex: number, w: number): Promise<ArrayBuffer> {
  const key = `${hueIndex}:${w}`
  let picture = rasterPictures.get(key)
  if (!picture) {
    const h = Math.round((w * 3) / 4)
    const canvas = new OffscreenCanvas(w, h)
    const context = canvas.getContext('2d')
    if (context) {
      const hue = (hueIndex * 360) / rasterHues
      const sky = context.createLinearGradient(0, 0, 0, h)
      sky.addColorStop(0, `hsl(${hue} 45% 55%)`)
      sky.addColorStop(1, '#1d2a2e')
      context.fillStyle = sky
      context.fillRect(0, 0, w, h)
      context.fillStyle = 'rgba(246, 231, 200, 0.85)'
      context.beginPath()
      context.arc(w * 0.68, h * 0.3, h * 0.1, 0, Math.PI * 2)
      context.fill()
      context.fillStyle = 'rgba(0, 0, 0, 0.35)'
      context.beginPath()
      context.moveTo(0, h)
      for (let i = 0; i <= 5; i += 1) {
        context.lineTo((i / 5) * w, h * (0.7 + 0.08 * Math.sin(i * 1.7 + hueIndex)))
      }
      context.lineTo(w, h)
      context.fill()
    }
    picture = canvas
      .convertToBlob({ type: 'image/jpeg', quality: 0.8 })
      .then((blob) => blob.arrayBuffer())
    rasterPictures.set(key, picture)
  }
  return picture
}

/** Makes every raster picture now, so none is made while the harness measures. */
export function prepareRasterThumbs(): Promise<unknown> {
  const all: Promise<ArrayBuffer>[] = []
  for (let hue = 0; hue < rasterHues; hue += 1) {
    for (const w of thumbWidths) all.push(rasterPicture(hue, w))
  }
  return Promise.all(all)
}

/**
 * Time spent in the library's handlers, which run on the page's main thread:
 * the performance harness reads it to tell the mock's cost from the grid's.
 */
export const mockTime = { ms: 0, count: 0 }
;(globalThis as { icvMockTime?: typeof mockTime }).icvMockTime = mockTime

function measured(resolver: HttpResponseResolver): HttpResponseResolver {
  return async (info) => {
    const start = performance.now()
    try {
      return await resolver(info)
    } finally {
      mockTime.ms += performance.now() - start
      mockTime.count += 1
    }
  }
}

export function handlers(kit: MockKit): HttpHandler[] {
  const { base, route } = kit
  return [
    http.get(
      `${base}/library/buckets`,
      measured(
        route(({ request }) => {
          const found = listFromRequest(kit, request)
          if ('error' in found) return found.error
          return answerBuckets(found.list, request)
        }),
      ),
    ),

    http.get(
      `${base}/library/assets`,
      measured(
        route(({ request }) => {
          const found = listFromRequest(kit, request)
          if ('error' in found) return found.error
          return answerPage(kit, found.list, request)
        }),
      ),
    ),

    // Thumbnails are drawn: an SVG per item, the size asked for, cached for good.
    http.get(
      `${base}/assets/:id/thumb`,
      measured(({ params, request }) => {
        const db = kit.store.get()
        const user = kit.signedIn(db)
        if (!user) return kit.problem(401, 'auth.unauthenticated')
        const item = findItem(kit, db, user, String(params.id))
        if (!item) return kit.problem(404, 'not_found')
        const asked = Number(new URL(request.url).searchParams.get('w') ?? 320)
        const w = thumbWidths.find((width) => width >= asked) ?? thumbWidths.at(-1) ?? 320
        if (libraryState(db).rasterThumbs) {
          const hue = Math.floor(hueOf(item.color) / (360 / rasterHues)) % rasterHues
          return rasterPicture(hue, w).then(
            (picture) =>
              new HttpResponse(picture, {
                headers: {
                  'Content-Type': 'image/jpeg',
                  'Cache-Control': 'private, max-age=31536000, immutable',
                },
              }),
          )
        }
        return new HttpResponse(thumbnailSvg(item.id, item.color, item.width, item.height, w), {
          headers: {
            'Content-Type': 'image/svg+xml',
            'Cache-Control': 'private, max-age=31536000, immutable',
          },
        })
      }),
    ),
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
    // The trash was chosen from the old plan; choose again from the new one.
    seedTrash(db, state)
  },
  /** Accounts linked but nothing synced yet: no items anywhere. */
  'library-empty': (db) => {
    const state = libraryState(db)
    for (const account of db.accounts) {
      state.totals[account.id] = 0
      account.itemCount = 0
    }
    state.trashed = {}
    // Nor any shared album.
    sharedState(db).copies = []
  },
  /** Items without thumbnails (the grid's own cost, without the drawn images). */
  'library-no-thumbs': (db) => {
    libraryState(db).noThumbs = true
  },
  /** Thumbnails as JPEG pictures, decoded off the main thread like the server's (the harness). */
  'library-raster-thumbs': (db) => {
    libraryState(db).rasterThumbs = true
    if (typeof OffscreenCanvas !== 'undefined') {
      const ready = prepareRasterThumbs().then(() => true)
      ;(globalThis as { icvRasterReady?: Promise<boolean> }).icvRasterReady = ready
    }
  },
}
