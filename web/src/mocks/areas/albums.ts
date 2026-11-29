/**
 * Mock handlers: albums, folders, the shared library, the sizes of smart
 * albums and areas, and search (docs/api/albums.md).
 *
 * Albums are made per account from rules (a year or the latest days,
 * a share of the items, a place), so their members are deterministic and
 * cost nothing until asked for. An album keeps its last known content:
 * items that left iCloud stay in it, and one album deleted in iCloud stays
 * because it still holds items that are only in the vault.
 *
 * The items of an album, a shared library or a search are listed by the
 * library's own list engine (`listFromRequest` with an `extra` selection),
 * on the same endpoints as every grid. These handlers come before the
 * library's: a list request without any of their parameters falls through.
 *
 * Search reads a compact index per account (place, camera, keyword, title,
 * file name, labels as small numbers in typed arrays), made once from
 * `metadataOf` and `annotationsOf`, so the viewer and search agree and a
 * search does not make every item.
 */
import { http, HttpResponse, type HttpHandler } from 'msw'

import type { MockAccount, MockDb, MockUser } from '../db'
import { areaState, type MockKit } from '../kit'
import {
  assetId,
  dayItems,
  hash,
  parseAssetId,
  parseDay,
  random,
  type GeneratedItem,
  type LibrarySpec,
} from '../library/generate'
import { annotationsOf, metadataOf } from '../library/metadata'
import {
  avatarSvg,
  avatarUrl,
  facesOf,
  nameFits,
  peopleOfAccount,
  personById,
  type MockPerson,
} from '../library/people'

import { fileSuggestions } from './files'
import {
  answerBuckets,
  answerPage,
  areaOf,
  cachedDay,
  libraryState,
  listFromRequest,
  specOf,
  thumbWidths,
  touch,
  visibleAccounts,
  type LibraryList,
  type LibraryState,
  type ListQuery,
} from './library'

import type {
  AlbumCover,
  AlbumRef,
  AlbumList,
  AlbumSummary,
  LibraryCounts,
  ListFacets,
  MediaType,
  PeopleList,
  Person,
  PlaceName,
  SearchOptions,
  SearchSuggestions,
  SharedLibrarySummary,
  SmartAlbumKind,
} from '@/api/types'

const hourMs = 3_600_000

interface AlbumsState {
  /** Accounts that made no albums in iCloud (a tweak). */
  withoutAlbums: string[]
}

function albumsState(db: MockDb): AlbumsState {
  return areaState(db, 'albums', () => ({ withoutAlbums: [] as string[] }))
}

// ---------------------------------------------------------------------------
// Albums and folders

interface AlbumRule {
  /** Capture days of one calendar year. */
  year?: number
  /** The newest `take` days with items, at least `skip` days before today. */
  recent?: { skip: number; take: number }
  /** The share of those items in the album (by the item's id). */
  share: number
  /** Only items whose place names one of these. */
  places?: readonly string[]
  /** Only items no longer in iCloud: what an album deleted in iCloud keeps. */
  leftOnly?: boolean
}

export interface AlbumDef {
  id: string
  accountId: string
  name: string
  kind: 'album' | 'folder'
  parentId: string | null
  position: number
  /** False: deleted in iCloud, kept because it still holds items only in the vault. */
  inIcloud: boolean
  rule?: AlbumRule
  /** The album's order in iCloud. */
  order?: 'oldest' | 'newest' | 'custom'
  /** iCloud's key photo: the member at this position (else the first). */
  key?: number
}

type Node = Omit<AlbumDef, 'id' | 'accountId' | 'parentId' | 'position' | 'inIcloud'> & {
  inIcloud?: boolean
  children?: Node[]
}

const album = (name: string, rule: AlbumRule, extra: Partial<Node> = {}): Node => ({
  name,
  kind: 'album',
  rule,
  order: 'oldest',
  ...extra,
})
const folder = (name: string, children: Node[]): Node => ({ name, kind: 'folder', children })

/** Each account's albums and folders, in iCloud's order. */
const trees: Record<string, Node[]> = {
  a_ming: [
    album('Tainan Weekend', { recent: { skip: 7, take: 3 }, share: 0.85 }),
    album('Tamsui Sunsets', { year: 2025, places: ['Tamsui'], share: 0.3 }, { order: 'newest' }),
    folder('Trips', [
      album('Japan 2024', { year: 2024, places: ['Tokyo', 'Kyoto'], share: 0.9 }, { key: 4 }),
      album('Kyoto 2023', { year: 2023, places: ['Kyoto'], share: 0.9 }),
      album('Hualien 2022', { year: 2022, places: ['Hualien'], share: 0.9 }, { order: 'custom' }),
      folder('Earlier trips', [
        // Deleted in iCloud; it stays while it holds photos kept only in the vault.
        album('Kenting 2021', { year: 2021, share: 0.35, leftOnly: true }, { inIcloud: false }),
        album('Paris 2019', { year: 2019, places: ['Paris'], share: 0.9 }),
      ]),
    ]),
    album('Rice Fields', { year: 2021, share: 0.03 }, { order: 'custom' }),
    album('Dunes', { year: 2020, share: 0.02 }),
  ],
  a_meiling: [
    album('Family', { recent: { skip: 0, take: 90 }, share: 0.12 }, { order: 'newest', key: 3 }),
    folder('Hua Growing Up', [
      album('Year One', { year: 2017, share: 0.05 }),
      album('First Steps', { year: 2017, share: 0.01 }, { order: 'custom' }),
      album('Year Two', { year: 2018, share: 0.05 }),
      album('School Days', { year: 2023, share: 0.04 }),
    ]),
    album('Garden', { year: 2026, share: 0.05 }, { order: 'custom' }),
    album('Grandparents', { year: 2024, share: 0.04 }),
    album('Seoul 2025', { year: 2025, places: ['Seoul'], share: 0.9 }),
  ],
  a_hua: [
    album('Night Views', { year: 2026, share: 0.04 }, { order: 'newest' }),
    album('Camping', { year: 2025, share: 0.05 }),
  ],
  a_dad: [
    album('Fishing', { year: 2025, share: 0.03 }),
    album('Old Photos', { year: 2016, share: 0.1 }, { order: 'custom' }),
  ],
  a_ming_old: [album('Before 2020', { year: 2019, share: 0.05 })],
}

function flatten(accountId: string): AlbumDef[] {
  const out: AlbumDef[] = []
  let n = 0
  const walk = (nodes: Node[], parentId: string | null) => {
    nodes.forEach((node, i) => {
      n += 1
      const id = `al_${hash(`${accountId}:${n}`).toString(36)}`
      const { children, ...rest } = node
      out.push({
        ...rest,
        id,
        accountId,
        parentId,
        position: i + 1,
        inIcloud: node.inIcloud ?? true,
      })
      if (children) walk(children, id)
    })
  }
  walk(trees[accountId] ?? [], null)
  return out
}

const definitions = new Map<string, AlbumDef[]>()

/** An account's albums and folders, in iCloud's order (parents before their children). */
export function albumDefs(accountId: string): AlbumDef[] {
  let defs = definitions.get(accountId)
  if (!defs) {
    defs = flatten(accountId)
    definitions.set(accountId, defs)
  }
  return defs
}

/** The account's albums in this state of the mock. */
function accountAlbums(db: MockDb, accountId: string): AlbumDef[] {
  return albumsState(db).withoutAlbums.includes(accountId) ? [] : albumDefs(accountId)
}

function findDef(db: MockDb, id: string): AlbumDef | null {
  for (const account of db.accounts) {
    const def = accountAlbums(db, account.id).find((d) => d.id === id)
    if (def) return def
  }
  return null
}

function daysOf(spec: LibrarySpec, rule: AlbumRule, today: number): number[] {
  if (rule.recent) {
    const { skip, take } = rule.recent
    return Array.from(spec.days)
      .filter((day) => day <= today - skip)
      .slice(0, take)
  }
  if (rule.year !== undefined) {
    const from = parseDay(`${rule.year}-01-01`)
    const until = parseDay(`${rule.year + 1}-01-01`)
    return Array.from(spec.days).filter((day) => day >= from && day < until)
  }
  return []
}

interface Members {
  /** In the album's order. */
  items: GeneratedItem[]
  /** Larger first: the list engine's sort key for each member. */
  keys: Map<string, number>
}

const memberCache = new WeakMap<LibrarySpec, Map<string, Members>>()

/**
 * An album's members in its order, whatever their area (the list leaves out
 * hidden items and the trash, as the catalog does for albums).
 */
function membersOf(spec: LibrarySpec, def: AlbumDef, today: number): Members {
  let cache = memberCache.get(spec)
  if (!cache) {
    cache = new Map()
    memberCache.set(spec, cache)
  }
  const cached = cache.get(def.id)
  if (cached) return cached
  const rule = def.rule
  const items: GeneratedItem[] = []
  if (rule) {
    for (const day of daysOf(spec, rule, today)) {
      for (const item of cachedDay(spec, day, today)) {
        if (random(hash(`${def.id}:${item.id}`))() >= rule.share) continue
        if (rule.leftOnly && item.inIcloud) continue
        if (rule.places) {
          const place = metadataOf(item).place?.name ?? ''
          if (!rule.places.some((p) => place.includes(p))) continue
        }
        items.push(item)
      }
    }
  }
  items.sort((a, b) => a.localMs - b.localMs || (a.id < b.id ? -1 : 1))
  if (def.order === 'newest') items.reverse()
  if (def.order === 'custom') {
    // Arranged by hand: runs of five turned around, so it is not the capture order.
    for (let start = 0; start < items.length; start += 5) {
      const run = items.slice(start, start + 5).reverse()
      items.splice(start, run.length, ...run)
    }
  }
  const keys = new Map<string, number>()
  items.forEach((item, i) => keys.set(item.id, items.length - i))
  const members = { items, keys }
  cache.set(def.id, members)
  return members
}

function cover(item: GeneratedItem): AlbumCover {
  return {
    id: item.id,
    thumb: { url: `/api/v1/assets/${encodeURIComponent(item.id)}/thumb`, widths: thumbWidths },
    color: item.color,
  }
}

/** An album as the list shows it, or null when it is gone (deleted in iCloud, nothing left). */
function summarise(state: LibraryState, spec: LibrarySpec, def: AlbumDef): AlbumSummary | null {
  const base = {
    id: def.id,
    accountId: def.accountId,
    name: def.name,
    kind: def.kind,
    parentId: def.parentId,
    position: def.position,
  }
  if (def.kind === 'folder') {
    return { ...base, count: 0, covers: [], firstDay: null, lastDay: null }
  }
  const all = membersOf(spec, def, state.today).items
  const shown = all.filter((item) => areaOf(state, item) === 'library')
  // An album deleted in iCloud goes once nothing of it is left in the vault.
  if (!def.inIcloud && all.every((item) => areaOf(state, item) === null)) return null
  const days = shown.map((item) => item.day).sort()
  const keyItem = def.key !== undefined ? all[def.key] : undefined
  const coverItem =
    keyItem && areaOf(state, keyItem) === 'library' ? keyItem : (shown[0] ?? undefined)
  return {
    ...base,
    count: shown.length,
    covers: coverItem ? [cover(coverItem)] : [],
    firstDay: days[0] ?? null,
    lastDay: days.at(-1) ?? null,
  }
}

/** Every album and folder of the accounts, in iCloud's order (by account, then position). */
function albumsOf(db: MockDb, state: LibraryState, accounts: MockAccount[]): AlbumSummary[] {
  const out: AlbumSummary[] = []
  for (const account of accounts) {
    const spec = specOf(state, account)
    const gone = new Set<string>()
    for (const def of accountAlbums(db, account.id)) {
      if (def.parentId && gone.has(def.parentId)) continue
      const summary = summarise(state, spec, def)
      if (summary) out.push(summary)
      else gone.add(def.id)
    }
  }
  return out
}

/**
 * The albums an item is in, for the viewer's info (`albums` of
 * `GET /assets/{id}`, through ../library/item-albums.ts): its account's
 * albums whose members include it, with the folders they are in and their
 * covers, in iCloud's order.
 */
export function albumRefsOf(db: MockDb, item: GeneratedItem): AlbumRef[] {
  const account = db.accounts.find((a) => a.id === item.accountId)
  if (!account) return []
  const state = libraryState(db)
  const spec = specOf(state, account)
  const defs = accountAlbums(db, account.id)
  const byId = new Map(defs.map((def) => [def.id, def]))
  const folders = (def: AlbumDef): string[] => {
    const out: string[] = []
    for (let parent = def.parentId; parent; parent = byId.get(parent)?.parentId ?? null) {
      out.unshift(byId.get(parent)?.name ?? '')
    }
    return out
  }
  return defs
    .filter((def) => def.kind === 'album')
    .filter((def) => membersOf(spec, def, state.today).keys.has(item.id))
    .map((def) => {
      const thumb = summarise(state, spec, def)?.covers[0]?.thumb ?? null
      return { id: def.id, name: def.name, folders: folders(def), cover: thumb }
    })
}

// ---------------------------------------------------------------------------
// The shared library

interface SharedDef {
  id: string
  accountId: string
  name: string
  /** The first day of the shared library: items from then on may be in it. */
  since: string
  share: number
}

const sharedLibraries: SharedDef[] = [
  {
    id: 'lib_k3v9q',
    accountId: 'a_ming',
    name: 'Wang Family Library',
    since: '2023-03-01',
    share: 0.3,
  },
]

const sharedCache = new WeakMap<LibrarySpec, Map<string, GeneratedItem[]>>()

/** The shared library's items, newest first, whatever their area. */
function sharedMembers(spec: LibrarySpec, def: SharedDef, today: number): GeneratedItem[] {
  let cache = sharedCache.get(spec)
  if (!cache) {
    cache = new Map()
    sharedCache.set(spec, cache)
  }
  const cached = cache.get(def.id)
  if (cached) return cached
  const since = parseDay(def.since)
  const items: GeneratedItem[] = []
  for (const day of spec.days) {
    if (day < since) break
    for (const item of cachedDay(spec, day, today)) {
      if (random(hash(`${def.id}:${item.id}`))() < def.share) items.push(item)
    }
  }
  items.sort((a, b) => b.localMs - a.localMs || (a.id < b.id ? 1 : -1))
  cache.set(def.id, items)
  return items
}

function sharedSummary(
  state: LibraryState,
  spec: LibrarySpec,
  def: SharedDef,
): SharedLibrarySummary {
  const shown = sharedMembers(spec, def, state.today).filter(
    (item) => areaOf(state, item) === 'library',
  )
  const newest = shown[0]
  return {
    id: def.id,
    accountIds: [def.accountId],
    name: def.name,
    count: shown.length,
    // Added to the library a couple of hours after it was taken (local time is UTC+8 here).
    lastAddedAt: newest ? new Date(newest.localMs - 8 * hourMs + 2 * hourMs).toISOString() : null,
    covers: shown.slice(0, 5).map(cover),
  }
}

// ---------------------------------------------------------------------------
// The search index

/** Names met while indexing, numbered in order (the index keeps the numbers). */
class Vocabulary {
  readonly names: string[] = []
  readonly tokens: string[][] = []
  private readonly ids = new Map<string, number>()
  id(name: string): number {
    let id = this.ids.get(name)
    if (id === undefined) {
      id = this.names.length
      this.ids.set(name, id)
      this.names.push(name)
      this.tokens.push(tokenize(name))
    }
    return id
  }
}

const vocabulary = {
  place: new Vocabulary(),
  camera: new Vocabulary(),
  keyword: new Vocabulary(),
  title: new Vocabulary(),
  extension: new Vocabulary(),
}
/**
 * Every form of each place's names, as the server searches them: both
 * labels in English and Chinese, in lower case, and each Chinese one also
 * with the other way of writing Tai.
 */
const placeForms: string[][] = []
const placeLabels: PlaceName[] = []
const cjk = /[\u3400-\u9fff\uf900-\ufaff]/

function formsOf(label: PlaceName): string[] {
  const out = new Set<string>()
  for (const text of [label.short.en, label.full.en, label.short.zhHant, label.full.zhHant]) {
    const lower = text.toLowerCase()
    out.add(lower)
    out.add(lower.replaceAll('\u81fa', '\u53f0'))
    out.add(lower.replaceAll('\u53f0', '\u81fa'))
  }
  return [...out]
}

/** Whether a word of a search starts a word of a place's names (Chinese: is in them). */
function placeFits(id: number, word: string): boolean {
  return (placeForms[id] ?? []).some(
    (form) =>
      tokenize(form).some((t) => t.startsWith(word)) || (cjk.test(word) && form.includes(word)),
  )
}

function placeIds(test: (id: number) => boolean): Set<number> {
  const out = new Set<number>()
  placeForms.forEach((_, id) => {
    if (test(id)) out.add(id)
  })
  return out
}

/** Labels integrations wrote (at most 32: the index keeps them as bits), and their sources. */
const labels = new Vocabulary()
const sources = new Vocabulary()
/** The name of each source (its token's), and the source each label first came from. */
const sourceNames = new Map<string, string>()
const labelSource = new Map<number, string>()
const descriptionWords = new Set<string>()

/** Words for search: lower case, split at anything that is not a letter or a digit. */
export function tokenize(text: string): string[] {
  return text
    .toLowerCase()
    .split(/[^\p{L}\p{N}]+/u)
    .filter(Boolean)
}

const attr = { video: 1, favorite: 2, hidden: 4, gone: 8, live: 16, screenshot: 32 } as const

interface SpecIndex {
  /** First ordinal of each day (in the spec's order), and one past the end. */
  offsets: Int32Array
  /** −1: none; else a number of the vocabulary. */
  place: Int8Array
  camera: Int8Array
  keyword: Int8Array
  title: Int8Array
  described: Uint8Array
  stem: Uint16Array
  extension: Int8Array
  /** Scene labels, one bit each. */
  labels: Uint32Array
  /** Annotation sources, one bit each. */
  sources: Uint8Array
  /** The account's people in it, one bit each. */
  people: Uint8Array
  attrs: Uint8Array
}

const indexes = new WeakMap<LibrarySpec, SpecIndex>()

/** The account's search index (made once: about 0.1 s per 30,000 items). */
function indexOf(spec: LibrarySpec, today: number): SpecIndex {
  let index = indexes.get(spec)
  if (index) return index
  const n = spec.total
  index = {
    offsets: new Int32Array(spec.days.length + 1),
    place: new Int8Array(n),
    camera: new Int8Array(n),
    keyword: new Int8Array(n),
    title: new Int8Array(n),
    described: new Uint8Array(n),
    stem: new Uint16Array(n),
    extension: new Int8Array(n),
    labels: new Uint32Array(n),
    sources: new Uint8Array(n),
    people: new Uint8Array(n),
    attrs: new Uint8Array(n),
  }
  let k = 0
  spec.days.forEach((day, i) => {
    index.offsets[i] = k
    for (const item of dayItems(spec, day, today)) {
      const meta = metadataOf(item)
      if (meta.place) {
        const id = vocabulary.place.id(meta.place.name)
        placeLabels[id] = meta.place.label
        placeForms[id] ??= formsOf(meta.place.label)
        index.place[k] = id
      } else {
        index.place[k] = -1
      }
      index.camera[k] = meta.camera ? vocabulary.camera.id(meta.camera.model) : -1
      index.keyword[k] = meta.keywords[0] ? vocabulary.keyword.id(meta.keywords[0]) : -1
      index.title[k] = meta.title ? vocabulary.title.id(meta.title) : -1
      if (meta.description) {
        index.described[k] = 1
        for (const word of tokenize(meta.description)) descriptionWords.add(word)
      }
      const [stem = '', ext = ''] = meta.fileName.replace(/^IMG_/, '').split('.')
      index.stem[k] = Number(stem)
      index.extension[k] = vocabulary.extension.id(ext.toLowerCase())
      for (const annotation of annotationsOf(item)) {
        const source = sources.id(annotation.namespace)
        sourceNames.set(annotation.namespace, annotation.source)
        if (source < 8) index.sources[k] = (index.sources[k] ?? 0) | (1 << source)
        const words = [
          ...(annotation.body.labels ?? []),
          ...(annotation.body.objects ?? []).map((o) => o.label),
        ]
        for (const word of words) {
          const bit = labels.id(word)
          if (!labelSource.has(bit)) labelSource.set(bit, annotation.namespace)
          if (bit < 32) index.labels[k] = (index.labels[k] ?? 0) | (1 << bit)
        }
      }
      for (const face of facesOf(item, false)) {
        index.people[k] = (index.people[k] ?? 0) | (1 << face.person.n)
      }
      let a = 0
      if (item.kind === 'video') a |= attr.video
      if (item.favorite) a |= attr.favorite
      if (item.hidden) a |= attr.hidden
      if (!item.inIcloud) a |= attr.gone
      if (item.flags.includes('live')) a |= attr.live
      if (item.flags.includes('screenshot')) a |= attr.screenshot
      index.attrs[k] = a
      k += 1
    }
  })
  index.offsets[spec.days.length] = k
  indexes.set(spec, index)
  return index
}

function ordinalOf(spec: LibrarySpec, index: SpecIndex, item: GeneratedItem): number {
  const i = spec.index.get(item.dayNumber)
  return i === undefined ? -1 : (index.offsets[i] ?? 0) + item.index
}

// ---------------------------------------------------------------------------
// Selections: an album, a shared library, a search

/** The list parameters this area adds (docs/api/albums.md). */
const ownParams = [
  'album',
  'library',
  'q',
  'camera',
  'place',
  'hasLocation',
  'annotationSource',
  'media',
  'person',
] as const

function hasOwnParams(request: Request): boolean {
  const params = new URL(request.url).searchParams
  return ownParams.some((name) => params.has(name))
}

const mediaTypes: MediaType[] = ['photo', 'video', 'live', 'screenshot']

/** What one search word may match in an account's index. */
interface WordMatch {
  places: Set<number>
  cameras: Set<number>
  keywords: Set<number>
  titles: Set<number>
  extensions: Set<number>
  described: boolean
  /** Every file name starts with IMG_. */
  everyFile: boolean
  stem: string | null
  labels: number
  /** Ids of the items in albums whose name matches. */
  inAlbums: Set<string>
  /** The account's named people whose names match, one bit each. */
  people: number
}

function matchingIds(vocab: Vocabulary, word: string): Set<number> {
  const out = new Set<number>()
  vocab.tokens.forEach((tokens, id) => {
    if (tokens.some((t) => t.startsWith(word))) out.add(id)
  })
  return out
}

interface Selection {
  words: string[]
  camera: string | null
  place: string | null
  hasLocation: boolean | null
  /** An annotation namespace. */
  source: string | null
  media: MediaType[]
  /** A person (`person`); `none` for one the user does not see, which matches nothing. */
  person: MockPerson | 'none' | null
  /** The album's members (in its order) or the shared library's. */
  members: GeneratedItem[] | null
  /** Sort by the album's position. */
  albumKeys: Map<string, number> | null
}

/** Whether the selection needs the index (anything but an album or a library alone). */
function searches(selection: Selection): boolean {
  return (
    selection.words.length > 0 ||
    selection.camera !== null ||
    selection.place !== null ||
    selection.hasLocation !== null ||
    selection.source !== null ||
    selection.media.length > 0 ||
    selection.person !== null
  )
}

/** The test of one account's ordinals against a selection's search part. */
function compile(
  db: MockDb,
  state: LibraryState,
  spec: LibrarySpec,
  selection: Selection,
): (ordinal: number, id: () => string) => boolean {
  const index = indexOf(spec, state.today)
  const account = db.accounts.find((a) => a.id === spec.accountId)
  const words: WordMatch[] = selection.words.map((word) => {
    const inAlbums = new Set<string>()
    if (account) {
      for (const def of accountAlbums(db, account.id)) {
        if (def.kind !== 'album' || !tokenize(def.name).some((t) => t.startsWith(word))) continue
        for (const item of membersOf(spec, def, state.today).items) inAlbums.add(item.id)
      }
    }
    let mask = 0
    labels.tokens.forEach((tokens, bit) => {
      if (bit < 32 && tokens.some((t) => t.startsWith(word))) mask |= 1 << bit
    })
    let people = 0
    for (const person of peopleOfAccount(spec.accountId)) {
      if (person.name && nameFits(person.name, word)) people |= 1 << person.n
    }
    return {
      places: placeIds((id) => placeFits(id, word)),
      cameras: new Set<number>(),
      keywords: matchingIds(vocabulary.keyword, word),
      titles: matchingIds(vocabulary.title, word),
      extensions: matchingIds(vocabulary.extension, word),
      described: [...descriptionWords].some((t) => t.startsWith(word)),
      everyFile: 'img'.startsWith(word),
      stem: /^\d+$/.test(word) ? word : null,
      labels: mask,
      inAlbums,
      people,
    }
  })
  const camera =
    selection.camera === null
      ? null
      : vocabulary.camera.names.findIndex(
          (name) => name.toLowerCase() === selection.camera?.toLowerCase(),
        )
  // Text one of the place's names contains, in either language.
  const placeText = selection.place?.toLowerCase() ?? null
  const places =
    placeText === null
      ? null
      : placeIds((id) => (placeForms[id] ?? []).some((form) => form.includes(placeText)))
  const media = selection.media
  // After the index is made, the namespace has its number (−1: no item of this account has it).
  const source = selection.source === null ? null : sources.names.indexOf(selection.source)
  const person = selection.person
  return (k, id) => {
    if (person === 'none') return false
    if (
      person &&
      (person.accountId !== spec.accountId || !((index.people[k] ?? 0) & (1 << person.n)))
    ) {
      return false
    }
    const a = index.attrs[k] ?? 0
    if (media.length > 0) {
      const video = (a & attr.video) !== 0
      const fits =
        (media.includes('photo') && !video) ||
        (media.includes('video') && video) ||
        (media.includes('live') && (a & attr.live) !== 0) ||
        (media.includes('screenshot') && (a & attr.screenshot) !== 0)
      if (!fits) return false
    }
    const place = index.place[k] ?? -1
    if (selection.hasLocation === true && place < 0) return false
    if (selection.hasLocation === false && place >= 0) return false
    if (places && !places.has(place)) return false
    if (camera !== null && (index.camera[k] ?? -1) !== camera) return false
    if (source !== null && (source < 0 || ((index.sources[k] ?? 0) & (1 << source)) === 0)) {
      return false
    }
    for (const word of words) {
      const stem = word.stem
      const found =
        word.places.has(place) ||
        word.keywords.has(index.keyword[k] ?? -1) ||
        word.titles.has(index.title[k] ?? -1) ||
        (word.described && index.described[k] === 1) ||
        word.everyFile ||
        word.extensions.has(index.extension[k] ?? -1) ||
        (stem !== null && String(index.stem[k] ?? 0).startsWith(stem)) ||
        ((index.labels[k] ?? 0) & word.labels) !== 0 ||
        ((index.people[k] ?? 0) & word.people) !== 0 ||
        (word.inAlbums.size > 0 && word.inAlbums.has(id()))
      if (!found) return false
    }
    return true
  }
}

/** A parameter's text, or null when absent or empty. */
const nonEmpty = (text: string | null | undefined): string | null =>
  text === undefined || text === null || text === '' ? null : text

/** Reads this area's parameters; an error for an album or a library the user cannot see. */
function readSelection(
  kit: MockKit,
  db: MockDb,
  user: MockUser,
  params: URLSearchParams,
  accounts: MockAccount[],
): { selection: Selection } | { error: Response } {
  const state = libraryState(db)
  const visible = (accountId: string) => accounts.some((a) => a.id === accountId)
  let members: GeneratedItem[] | null = null
  let albumKeys: Map<string, number> | null = null
  const albumId = params.get('album')
  if (albumId) {
    const def = findDef(db, albumId)
    const account = def && db.accounts.find((a) => a.id === def.accountId)
    if (def?.kind !== 'album' || !account || !kit.canSee(user, account)) {
      return { error: kit.problem(404, 'not_found') }
    }
    const found = membersOf(specOf(state, account), def, state.today)
    members = visible(account.id) ? found.items : []
    // In the album's order, unless the list asks for another.
    if (!params.has('order')) albumKeys = found.keys
  }
  const libraryId = params.get('library')
  if (libraryId) {
    const def = sharedLibraries.find((l) => l.id === libraryId)
    const account = def && db.accounts.find((a) => a.id === def.accountId)
    if (!def || !account || !kit.canSee(user, account)) {
      return { error: kit.problem(404, 'not_found') }
    }
    const items = visible(account.id) ? sharedMembers(specOf(state, account), def, state.today) : []
    if (members) {
      const ids = new Set(items.map((item) => item.id))
      members = members.filter((item) => ids.has(item.id))
    } else members = items
  }
  const bool = (name: string) => (params.has(name) ? params.get(name) === 'true' : null)
  const source = params.get('annotationSource')
  // A person of an account the user does not see matches nothing (no error).
  const personId = nonEmpty(params.get('person'))
  const found = personId === null ? null : personById(personId)
  const person =
    personId === null
      ? null
      : found?.name && accounts.some((a) => a.id === found.accountId)
        ? found
        : ('none' as const)
  const media = (params.get('media') ?? '')
    .split(',')
    .filter((m): m is MediaType => mediaTypes.includes(m as MediaType))
  return {
    selection: {
      words: tokenize(params.get('q') ?? ''),
      camera: nonEmpty(params.get('camera')),
      place: nonEmpty(params.get('place')?.trim()),
      hasLocation: bool('hasLocation'),
      source: nonEmpty(source),
      media,
      person,
      members,
      albumKeys,
    },
  }
}

/** The accounts a request names (`accounts`, or `account`), among those the user sees. */
function askedAccounts(kit: MockKit, db: MockDb, user: MockUser, request: Request): MockAccount[] {
  const params = new URL(request.url).searchParams
  const visible = visibleAccounts(kit, db, user)
  const asked = (params.get('accounts') ?? params.get('account'))?.split(',').filter(Boolean)
  return asked ? visible.filter((a) => asked.includes(a.id)) : visible
}

/** The list engine's `extra` for a selection over the accounts. */
function extraFor(
  db: MockDb,
  state: LibraryState,
  accounts: MockAccount[],
  selection: Selection,
  params: URLSearchParams,
): NonNullable<ListQuery['extra']> {
  const specs = accounts.map((a) => specOf(state, a))
  const bySpec = new Map(specs.map((spec) => [spec.accountId, spec]))
  const tests = new Map<string, (ordinal: number, id: () => string) => boolean>()
  const testOf = (spec: LibrarySpec) => {
    let test = tests.get(spec.accountId)
    if (!test) {
      test = searches(selection) ? compile(db, state, spec, selection) : () => true
      tests.set(spec.accountId, test)
    }
    return test
  }
  const memberIds = selection.members ? new Set(selection.members.map((m) => m.id)) : null
  const keys = selection.albumKeys
  return {
    // Everything the test and the key read: the parameters, and whether the album's order applies.
    cacheKey: `albums:${keys ? 'album-order' : 'list-order'}:${ownParams.map((name) => params.get(name) ?? '').join('|')}`,
    test: (item) => {
      if (memberIds && !memberIds.has(item.id)) return false
      const spec = bySpec.get(item.accountId)
      if (!spec) return false
      if (!searches(selection)) return true
      return testOf(spec)(ordinalOf(spec, indexOf(spec, state.today), item), () => item.id)
    },
    ...(keys ? { key: (item: GeneratedItem) => keys.get(item.id) ?? 0 } : {}),
    candidates: () => {
      if (selection.members) return selection.members
      // A search: walk the index, and make only the days that have a match.
      const out: GeneratedItem[] = []
      for (const spec of specs) {
        const index = indexOf(spec, state.today)
        const test = testOf(spec)
        spec.days.forEach((day, i) => {
          const start = index.offsets[i] ?? 0
          const end = index.offsets[i + 1] ?? 0
          let items: GeneratedItem[] | null = null
          for (let k = start; k < end; k += 1) {
            if (!test(k, () => assetId(spec.accountId, day, k - start))) continue
            items ??= cachedDay(spec, day, state.today)
            const item = items[k - start]
            if (item) out.push(item)
          }
        })
      }
      return out
    },
  }
}

/** The list a request with this area's parameters asks for. */
function selectionList(
  kit: MockKit,
  request: Request,
): { list: LibraryList; state: LibraryState } | { error: Response } {
  const db = kit.store.get()
  const user = kit.signedIn(db)
  if (!user) return { error: kit.problem(401, 'auth.unauthenticated') }
  const params = new URL(request.url).searchParams
  const accounts = askedAccounts(kit, db, user, request)
  const read = readSelection(kit, db, user, params, accounts)
  if ('error' in read) return read
  const state = libraryState(db)
  const found = listFromRequest(kit, request, extraFor(db, state, accounts, read.selection, params))
  if ('error' in found) return found
  return { list: found.list, state }
}

// ---------------------------------------------------------------------------
// Counts, facets, suggestions, options

const smartParams: Record<SmartAlbumKind, string> = {
  favorites: 'favorite=true',
  videos: 'kind=video',
  live_photos: 'flag=live',
  selfies: 'flag=selfie',
  portraits: 'flag=portrait',
  screenshots: 'flag=screenshot',
  panoramas: 'flag=panorama',
  slow_motion: 'flag=slow_motion',
  time_lapse: 'flag=time_lapse',
  bursts: 'flag=burst',
  raw: 'flag=raw',
}

/** A list request like this one, with other parameters: counts come from the list engine itself. */
function variant(request: Request, set: string, drop: readonly string[] = []): Request {
  const url = new URL(request.url)
  url.pathname = url.pathname.replace(/\/[^/]+\/[^/]+$/, '/library/buckets')
  for (const name of drop) url.searchParams.delete(name)
  for (const [name, value] of new URLSearchParams(set)) url.searchParams.set(name, value)
  return new Request(url)
}

function totalOf(kit: MockKit, request: Request): number | null {
  const found = hasOwnParams(request) ? selectionList(kit, request) : listFromRequest(kit, request)
  if ('error' in found) return null
  return found.list.buckets('none').total
}

function counts(kit: MockKit, request: Request): LibraryCounts {
  const keep = (name: string) => ['accounts', 'account'].includes(name)
  const url = new URL(request.url)
  const base = new URL(url.origin + url.pathname)
  for (const [name, value] of url.searchParams) if (keep(name)) base.searchParams.set(name, value)
  const plain = new Request(base)
  const total = (set: string) => totalOf(kit, variant(plain, set)) ?? 0
  const hidden = totalOf(kit, variant(plain, 'area=hidden'))
  const hiddenGone = hidden === null ? 0 : total('area=hidden&inIcloud=false')
  const smart = Object.fromEntries(
    Object.entries(smartParams).map(([kind, set]) => [kind, total(set)]),
  ) as Record<SmartAlbumKind, number>
  return {
    library: total(''),
    hidden,
    trash: total('area=trash'),
    vaultOnly: total('inIcloud=false') + hiddenGone,
    smart,
  }
}

const mediaParams: Record<MediaType, string> = {
  photo: 'kind=photo',
  video: 'kind=video',
  live: 'flag=live',
  screenshot: 'flag=screenshot',
}

function facets(kit: MockKit, request: Request): ListFacets | { error: Response } {
  const base = variant(request, '', ['media'])
  if (!hasOwnParams(base)) {
    // Only the library's own filters: count with them, from the library's tables.
    const total = totalOf(kit, base) ?? 0
    const media = Object.fromEntries(
      mediaTypes.map((type) => [type, totalOf(kit, variant(base, mediaParams[type])) ?? 0]),
    ) as Record<MediaType, number>
    return { total, media }
  }
  const found = selectionList(kit, base)
  if ('error' in found) return found
  const items = found.list.pageAfter(null, Number.MAX_SAFE_INTEGER).items
  const media: Record<MediaType, number> = { photo: 0, video: 0, live: 0, screenshot: 0 }
  for (const item of items) {
    if (item.kind === 'video') media.video += 1
    else media.photo += 1
    if (item.flags.includes('live')) media.live += 1
    if (item.flags.includes('screenshot')) media.screenshot += 1
  }
  return { total: items.length, media }
}

interface Tally {
  version: number
  place: Map<number, number>
  camera: Map<number, number>
  keyword: Map<number, number>
  labels: Map<number, number>
  sources: Map<number, number>
  people: Map<number, number>
}

const tallies = new WeakMap<LibraryState, Map<LibrarySpec, Tally>>()

/** How many of an account's library items have each place, camera, keyword, label and source. */
function tallyOf(state: LibraryState, spec: LibrarySpec): Tally {
  let ofState = tallies.get(state)
  if (!ofState) {
    ofState = new Map()
    tallies.set(state, ofState)
  }
  const cached = ofState.get(spec)
  if (cached?.version === state.version) return cached
  const index = indexOf(spec, state.today)
  const tally: Tally = {
    version: state.version,
    place: new Map(),
    camera: new Map(),
    keyword: new Map(),
    labels: new Map(),
    sources: new Map(),
    people: new Map(),
  }
  const add = (k: number, by: number) => {
    const bump = (map: Map<number, number>, id: number) => {
      if (id >= 0) map.set(id, (map.get(id) ?? 0) + by)
    }
    bump(tally.place, index.place[k] ?? -1)
    bump(tally.camera, index.camera[k] ?? -1)
    bump(tally.keyword, index.keyword[k] ?? -1)
    const bits = (map: Map<number, number>, value: number) => {
      for (let bit = 0; value !== 0 && bit < 32; bit += 1) {
        if ((value >>> bit) & 1) bump(map, bit)
      }
    }
    bits(tally.labels, index.labels[k] ?? 0)
    bits(tally.sources, index.sources[k] ?? 0)
    bits(tally.people, index.people[k] ?? 0)
  }
  const total = index.offsets[spec.days.length] ?? 0
  for (let k = 0; k < total; k += 1) {
    if (((index.attrs[k] ?? 0) & attr.hidden) === 0) add(k, 1)
  }
  // What went to the trash, or for good, is not in the library any more.
  for (const id of [...Object.keys(state.trashed), ...Object.keys(state.purged)]) {
    const parsed = parseAssetId(id)
    if (parsed?.accountId !== spec.accountId) continue
    const i = spec.index.get(parsed.day)
    if (i === undefined) continue
    const k = (index.offsets[i] ?? 0) + parsed.index
    if (((index.attrs[k] ?? 0) & attr.hidden) === 0) add(k, -1)
  }
  ofState.set(spec, tally)
  return tally
}

function sumTallies(
  tallies: Tally[],
  pick: (tally: Tally) => Map<number, number>,
): Map<number, number> {
  const out = new Map<number, number>()
  for (const tally of tallies) {
    for (const [id, n] of pick(tally)) out.set(id, (out.get(id) ?? 0) + n)
  }
  return out
}

const byCount = <T extends { count: number }>(a: T, b: T) => b.count - a.count

function suggestions(db: MockDb, state: LibraryState, accounts: MockAccount[], q: string) {
  const words = tokenize(q)
  const fits = (tokens: string[]) =>
    words.length > 0 && words.every((w) => tokens.some((t) => t.startsWith(w)))
  const specs = accounts.map((a) => specOf(state, a))
  const counted = specs.map((spec) => tallyOf(state, spec))
  const named = (vocab: Vocabulary, pick: (tally: Tally) => Map<number, number>) =>
    [...sumTallies(counted, pick)]
      .filter(([id, n]) => n > 0 && fits(vocab.tokens[id] ?? []))
      .map(([id, count]) => ({ name: vocab.names[id] ?? '', count }))
      .sort(byCount)
      .slice(0, 5)
  const out: SearchSuggestions = {
    albums: albumsOf(db, state, accounts)
      .filter((a) => a.kind === 'album' && a.name && fits(tokenize(a.name)))
      .map((a) => ({
        id: a.id,
        accountId: a.accountId,
        name: a.name ?? '',
        count: a.count,
        cover: a.covers[0] ?? null,
      }))
      .slice(0, 5),
    keywords: named(vocabulary.keyword, (t) => t.keyword).map(({ name, count }) => ({
      text: name,
      count,
    })),
    places: [...sumTallies(counted, (t) => t.place)]
      .filter(([id, n]) => n > 0 && words.length > 0 && words.every((w) => placeFits(id, w)))
      .flatMap(([id, count]) => {
        const placeName = placeLabels[id]
        return placeName ? [{ name: placeName.short.en, count, placeName }] : []
      })
      .sort(byCount)
      .slice(0, 5),
    cameras: named(vocabulary.camera, (t) => t.camera).map(({ name, count }) => ({
      model: name,
      count,
    })),
    labels: [...sumTallies(counted, (t) => t.labels)]
      .filter(([bit, n]) => n > 0 && fits(labels.tokens[bit] ?? []))
      .map(([bit, count]) => ({
        name: labels.names[bit] ?? '',
        source: sourceRef(labelSource.get(bit) ?? ''),
        count,
      }))
      .sort(byCount)
      .slice(0, 5),
    people: peopleShown(state, accounts)
      .filter((p) => words.length > 0 && words.every((w) => nameFits(p.name, w)))
      .slice(0, 5),
    files: [],
  }
  return out
}

/** The named people of the accounts who show in items of the library, the most shown first. */
function peopleShown(state: LibraryState, accounts: MockAccount[]): Person[] {
  const out: Person[] = []
  for (const account of accounts) {
    const tally = tallyOf(state, specOf(state, account))
    for (const person of peopleOfAccount(account.id)) {
      const count = tally.people.get(person.n) ?? 0
      if (!person.name || count <= 0) continue
      out.push({
        id: person.id,
        accountId: account.id,
        name: person.name,
        count,
        avatar: avatarUrl(person),
      })
    }
  }
  return out.sort(byCount)
}

const noPhotoSuggestions = {
  albums: [],
  keywords: [],
  places: [],
  cameras: [],
  labels: [],
  people: [],
}

function sourceRef(namespace: string) {
  return { namespace, name: sourceNames.get(namespace) ?? namespace }
}

function options(state: LibraryState, accounts: MockAccount[]): SearchOptions {
  const counted = accounts.map((a) => tallyOf(state, specOf(state, a)))
  return {
    cameras: [...sumTallies(counted, (t) => t.camera)]
      .filter(([, n]) => n > 0)
      .map(([id, count]) => ({ model: vocabulary.camera.names[id] ?? '', count }))
      .sort((a, b) => a.model.localeCompare(b.model)),
    sources: [...sumTallies(counted, (t) => t.sources)]
      .filter(([, n]) => n > 0)
      .map(([id, count]) => ({ ...sourceRef(sources.names[id] ?? ''), count }))
      .sort((a, b) => a.name.localeCompare(b.name)),
  }
}

// ---------------------------------------------------------------------------
// Handlers

export function handlers(kit: MockKit): HttpHandler[] {
  const { base, route } = kit
  const signedIn = () => {
    const db = kit.store.get()
    const user = kit.signedIn(db)
    return user ? { db, user, state: libraryState(db) } : null
  }
  return [
    // Lists of an album, a shared library or a search; anything else is the library's.
    http.get(`${base}/library/buckets`, (info) =>
      hasOwnParams(info.request)
        ? route(({ request }) => {
            const found = selectionList(kit, request)
            if ('error' in found) return found.error
            return answerBuckets(found.list, request)
          })(info)
        : undefined,
    ),

    http.get(`${base}/library/assets`, (info) =>
      hasOwnParams(info.request)
        ? route(({ request }) => {
            const found = selectionList(kit, request)
            if ('error' in found) return found.error
            return answerPage(kit, found.list, request)
          })(info)
        : undefined,
    ),

    http.get(
      `${base}/library/facets`,
      route(({ request }) => {
        if (!kit.signedIn(kit.store.get())) return kit.problem(401, 'auth.unauthenticated')
        const found = facets(kit, request)
        if ('error' in found) return found.error
        return HttpResponse.json(found)
      }),
    ),

    http.get(
      `${base}/library/counts`,
      route(({ request }) => {
        if (!kit.signedIn(kit.store.get())) return kit.problem(401, 'auth.unauthenticated')
        return HttpResponse.json(counts(kit, request))
      }),
    ),

    http.get(
      `${base}/albums`,
      route(({ request }) => {
        const session = signedIn()
        if (!session) return kit.problem(401, 'auth.unauthenticated')
        const { db, user, state } = session
        const accounts = askedAccounts(kit, db, user, request)
        const body: AlbumList = {
          albums: albumsOf(db, state, accounts),
          sharedLibraries: sharedLibraries
            .filter((l) => accounts.some((a) => a.id === l.accountId))
            .map((l) => {
              const account = accounts.find((a) => a.id === l.accountId)
              return account ? sharedSummary(state, specOf(state, account), l) : null
            })
            .filter((l): l is SharedLibrarySummary => !!l),
        }
        return HttpResponse.json(body)
      }),
    ),

    http.get(
      `${base}/albums/:id`,
      route(({ params }) => {
        const session = signedIn()
        if (!session) return kit.problem(401, 'auth.unauthenticated')
        const { db, user, state } = session
        const def = findDef(db, String(params.id))
        const account = def && db.accounts.find((a) => a.id === def.accountId)
        if (!def || !account || !kit.canSee(user, account)) return kit.problem(404, 'not_found')
        const summary = albumsOf(db, state, [account]).find((a) => a.id === def.id)
        return summary ? HttpResponse.json(summary) : kit.problem(404, 'not_found')
      }),
    ),

    http.get(
      `${base}/search/suggestions`,
      route(({ request }) => {
        const session = signedIn()
        if (!session) return kit.problem(401, 'auth.unauthenticated')
        const { db, user, state } = session
        const params = new URL(request.url).searchParams
        const q = (params.get('q') ?? '').slice(0, 200)
        // `scope` (addition): `files` leaves out the photo suggestions, `photos` the files.
        const scope = params.get('scope') ?? 'all'
        const accounts = askedAccounts(kit, db, user, request)
        const photos =
          scope === 'files'
            ? { ...noPhotoSuggestions, files: [] }
            : suggestions(db, state, accounts, q)
        const asked = params.get('accounts')
        return HttpResponse.json({
          ...photos,
          files:
            scope === 'photos'
              ? []
              : fileSuggestions(db, user, q, asked ? asked.split(',').filter(Boolean) : null),
        })
      }),
    ),

    http.get(
      `${base}/people`,
      route(({ request }) => {
        const session = signedIn()
        if (!session) return kit.problem(401, 'auth.unauthenticated')
        const { db, user, state } = session
        const body: PeopleList = {
          people: peopleShown(state, askedAccounts(kit, db, user, request)),
        }
        return HttpResponse.json(body)
      }),
    ),

    http.get(
      `${base}/people/:id`,
      route(({ params }) => {
        const session = signedIn()
        if (!session) return kit.problem(401, 'auth.unauthenticated')
        const { db, user, state } = session
        const found = peopleShown(state, visibleAccounts(kit, db, user)).find(
          (p) => p.id === String(params.id),
        )
        return found ? HttpResponse.json(found) : kit.problem(404, 'not_found')
      }),
    ),

    http.get(
      `${base}/people/:id/avatar`,
      route(({ params }) => {
        const session = signedIn()
        if (!session) return kit.problem(401, 'auth.unauthenticated')
        const { db, user } = session
        const person = personById(String(params.id))
        const account = person && db.accounts.find((a) => a.id === person.accountId)
        if (!person?.name || !account || !kit.canSee(user, account)) {
          return kit.problem(404, 'not_found')
        }
        return new HttpResponse(avatarSvg(person), {
          headers: { 'Content-Type': 'image/svg+xml', 'Cache-Control': 'private, max-age=3600' },
        })
      }),
    ),

    http.get(
      `${base}/search/options`,
      route(({ request }) => {
        const session = signedIn()
        if (!session) return kit.problem(401, 'auth.unauthenticated')
        const { db, user, state } = session
        return HttpResponse.json(options(state, askedAccounts(kit, db, user, request)))
      }),
    ),
  ]
}

/** Named changes to a fresh state, for screenshots and tests (`?mock=user&tweak=<name>`). */
export const tweaks: Record<string, (db: MockDb) => void> = {
  /** Hua made no albums in iCloud: the empty album list. */
  'no-albums': (db) => {
    albumsState(db).withoutAlbums = ['a_hua']
    touch(libraryState(db))
  },
}
