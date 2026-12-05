/**
 * The mock's shared albums (docs/api/shared-albums.md): the albums, which
 * account has a copy of which, and their items, generated from the album so
 * that two copies of one album hold the same pictures under their own ids.
 * People's changes (the trash) live in the library area's state; what
 * iCloud says about each copy (shared now, held, a failed listing) lives in
 * this area's state, so tweaks can change it.
 *
 * Ids: an item is `<account>~sa~<copy>~<n>`, so the timeline's id parser
 * (four parts, not three) never takes it for one of the library's.
 */
import type { MockDb } from '../db'
import { areaState } from '../kit'

import { dayString, hash, localEpoch, random, type GeneratedItem } from './generate'

const dayMs = 86_400_000

/** One batch: who added how many, when (days before today, at an hour). */
export interface BatchSeed {
  /** A person's name in iCloud; one of the accounts' holders is the account itself. */
  by: string
  daysAgo: number
  hour: number
  count: number
  videos: number
}

export interface AlbumSeed {
  /** iCloud's key of the album: the same in every account that has it. */
  key: string
  name: string
  /** The older kind: reduced copies. */
  reduced: boolean
  owner: string
  public: boolean
  allowContributions: boolean
  createdDaysAgo: number
  /** Everyone but the owner; `accepted: false` is still invited. */
  members: { name: string; accepted: boolean }[]
  /** Capture days, days before today. */
  takenDaysAgo: number[]
  /** Newest first. */
  batches: BatchSeed[]
}

/** The name each account's holder has in iCloud. */
export const accountHolders: Record<string, string> = {
  a_ming: 'Ming Wang',
  a_meiling: 'Meiling Chen',
  a_hua: 'Hua Wang',
}

export const albumSeeds: AlbumSeed[] = [
  {
    key: 'album-camping',
    name: 'Camping club 2026',
    reduced: true,
    owner: 'Guohua Huang',
    public: false,
    allowContributions: true,
    createdDaysAgo: 140,
    members: [
      { name: 'Hua Wang', accepted: true },
      { name: 'Jiayi Wu', accepted: true },
      { name: 'Tingting Lai', accepted: false },
    ],
    takenDaysAgo: [16, 17, 18, 118, 119, 120],
    batches: [
      { by: 'Guohua Huang', daysAgo: 15, hour: 21, count: 41, videos: 3 },
      { by: 'Hua Wang', daysAgo: 17, hour: 20, count: 60, videos: 4 },
      { by: 'Jiayi Wu', daysAgo: 18, hour: 22, count: 80, videos: 6 },
      { by: 'Guohua Huang', daysAgo: 117, hour: 19, count: 90, videos: 5 },
      { by: 'Hua Wang', daysAgo: 118, hour: 21, count: 70, videos: 4 },
    ],
  },
  {
    key: 'album-reunion',
    name: 'University reunion',
    reduced: true,
    owner: 'Zhihao Lin',
    public: false,
    allowContributions: true,
    createdDaysAgo: 75,
    members: [
      { name: 'Ming Wang', accepted: true },
      { name: 'Wei Chen', accepted: true },
      { name: 'Yating Li', accepted: true },
    ],
    takenDaysAgo: [69, 70],
    batches: [
      { by: 'Zhihao Lin', daysAgo: 63, hour: 22, count: 60, videos: 4 },
      { by: 'Ming Wang', daysAgo: 67, hour: 21, count: 96, videos: 7 },
      { by: 'Wei Chen', daysAgo: 67, hour: 18, count: 100, videos: 7 },
      { by: 'Yating Li', daysAgo: 68, hour: 23, count: 56, videos: 4 },
    ],
  },
  {
    key: 'album-barbecue',
    name: 'Mid-Autumn barbecue',
    reduced: false,
    owner: 'Ming Wang',
    public: true,
    allowContributions: true,
    createdDaysAgo: 72,
    members: [
      { name: 'Yating Li', accepted: true },
      { name: 'Guohua Huang', accepted: true },
      { name: 'Shufen Zhang', accepted: false },
    ],
    takenDaysAgo: [69, 70, 71],
    batches: [
      { by: 'Yating Li', daysAgo: 69, hour: 22, count: 12, videos: 1 },
      { by: 'Ming Wang', daysAgo: 70, hour: 23, count: 34, videos: 3 },
      { by: 'Guohua Huang', daysAgo: 70, hour: 21, count: 16, videos: 1 },
      { by: 'Ming Wang', daysAgo: 71, hour: 22, count: 24, videos: 2 },
    ],
  },
  {
    key: 'album-graduation',
    name: "Hua's graduation",
    reduced: false,
    owner: 'Meiling Chen',
    public: false,
    allowContributions: false,
    createdDaysAgo: 176,
    members: [
      { name: 'Hua Wang', accepted: true },
      { name: 'Ming Wang', accepted: true },
    ],
    takenDaysAgo: [176],
    batches: [
      { by: 'Meiling Chen', daysAgo: 174, hour: 20, count: 52, videos: 4 },
      { by: 'Meiling Chen', daysAgo: 175, hour: 21, count: 30, videos: 2 },
      { by: 'Meiling Chen', daysAgo: 176, hour: 22, count: 50, videos: 3 },
    ],
  },
  {
    key: 'album-grandma',
    name: "Grandma's 80th birthday",
    reduced: true,
    owner: 'Shufen Zhang',
    public: false,
    allowContributions: true,
    createdDaysAgo: 300,
    members: [
      { name: 'Ming Wang', accepted: true },
      { name: 'Meiling Chen', accepted: true },
      { name: 'Zhihao Lin', accepted: true },
      { name: 'Yating Li', accepted: true },
    ],
    takenDaysAgo: [300, 301],
    batches: [
      { by: 'Zhihao Lin', daysAgo: 296, hour: 21, count: 6, videos: 1 },
      { by: 'Ming Wang', daysAgo: 299, hour: 22, count: 48, videos: 4 },
      { by: 'Shufen Zhang', daysAgo: 299, hour: 20, count: 72, videos: 5 },
      { by: 'Yating Li', daysAgo: 300, hour: 23, count: 40, videos: 3 },
      { by: 'Shufen Zhang', daysAgo: 300, hour: 21, count: 48, videos: 3 },
    ],
  },
  {
    key: 'album-year-end',
    name: 'Company year-end party',
    reduced: true,
    owner: 'Yating Li',
    public: false,
    allowContributions: true,
    createdDaysAgo: 312,
    members: [{ name: 'Meiling Chen', accepted: true }],
    takenDaysAgo: [310],
    batches: [
      { by: 'Yating Li', daysAgo: 309, hour: 22, count: 57, videos: 4 },
      { by: 'Meiling Chen', daysAgo: 310, hour: 23, count: 40, videos: 3 },
    ],
  },
]

/** A copy of an album in one account, and what iCloud last said about it. */
export interface CopyState {
  id: string
  accountId: string
  albumKey: string
  /** The account folder's `shared-albums/<folder>`. */
  folder: string
  /** No longer shared with the account since (ms); null while it is. */
  notSharedSince: number | null
  /** The last sync could not read it. */
  failed: boolean
  held: { since: number; count: number; whole: boolean } | null
  /** iCloud gave no names (tweak): the owner and everyone but the account itself are unknown. */
  nameless: boolean
}

export interface SharedState {
  copies: CopyState[]
}

function seedCopies(today: number): CopyState[] {
  const copy = (
    id: string,
    accountId: string,
    albumKey: string,
    notSharedDaysAgo: number | null = null,
  ): CopyState => {
    const album = albumSeeds.find((a) => a.key === albumKey)
    return {
      id,
      accountId,
      albumKey,
      folder: album?.name ?? albumKey,
      notSharedSince: notSharedDaysAgo === null ? null : localEpoch(today - notSharedDaysAgo, 3),
      failed: false,
      held: null,
      nameless: false,
    }
  }
  return [
    copy('sa_ming_reunion', 'a_ming', 'album-reunion', 12),
    copy('sa_ming_barbecue', 'a_ming', 'album-barbecue'),
    copy('sa_ming_grandma', 'a_ming', 'album-grandma'),
    copy('sa_meiling_grandma', 'a_meiling', 'album-grandma'),
    copy('sa_meiling_graduation', 'a_meiling', 'album-graduation'),
    copy('sa_meiling_year_end', 'a_meiling', 'album-year-end', 40),
    copy('sa_hua_camping', 'a_hua', 'album-camping'),
  ]
}

/** Today as a day number, as the library area counts days. */
function todayOf(db: MockDb): number {
  const library = db.areas.library as { today?: number } | undefined
  if (library?.today !== undefined) return library.today
  const now = new Date()
  return Math.floor(Date.UTC(now.getFullYear(), now.getMonth(), now.getDate()) / dayMs)
}

export function sharedState(db: MockDb): SharedState {
  return areaState(db, 'sharedAlbums', () => ({ copies: seedCopies(todayOf(db)) }))
}

export function albumOf(copy: Pick<CopyState, 'albumKey'>): AlbumSeed | undefined {
  return albumSeeds.find((a) => a.key === copy.albumKey)
}

/** An item of a shared album and what the album knows of it. */
export interface SharedItem {
  item: GeneratedItem
  copyId: string
  /** Its place in the album's order of addition (0 is the newest). */
  n: number
  /** When it was added (ms, a moment). */
  addedAt: number
  /** Index of its batch in the album's seed. */
  batch: number
  /** Who added it (a name in iCloud). */
  by: string
  fileName: string
  /** Bytes of its file. */
  size: number
}

export function sharedItemId(copy: Pick<CopyState, 'id' | 'accountId'>, n: number): string {
  return `${copy.accountId}~sa~${copy.id}~${n.toString(36)}`
}

/** `{ copy, n }` of a shared item's id; null for every other id. */
export function parseSharedId(id: string): { accountId: string; copyId: string; n: number } | null {
  const parts = id.split('~')
  if (parts.length !== 4 || parts[1] !== 'sa') return null
  const [accountId, , copyId, n] = parts
  if (!accountId || !copyId || !n) return null
  return { accountId, copyId, n: parseInt(n, 36) }
}

/** The account an item id belongs to, for either kind of id. */
export function accountOfId(id: string): string | null {
  return id.split('~')[0] ?? null
}

const itemCache = new Map<string, SharedItem[]>()

/** The items of a copy, newest addition first (generated once per copy and day). */
export function copyItems(db: MockDb, copy: CopyState): SharedItem[] {
  const album = albumOf(copy)
  if (!album) return []
  const today = todayOf(db)
  const cacheKey = `${copy.id}:${copy.accountId}:${today}:${copy.notSharedSince === null}`
  const cached = itemCache.get(cacheKey)
  if (cached) return cached
  const next = random(hash(album.key))
  const total = album.batches.reduce((sum, b) => sum + b.count, 0)
  const items: SharedItem[] = []
  let n = 0
  album.batches.forEach((batch, b) => {
    // Which of the batch's items are videos: spread over it.
    const videoAt = new Set(
      Array.from({ length: batch.videos }, (_, v) =>
        Math.floor(((v + 0.5) * batch.count) / Math.max(1, batch.videos)),
      ),
    )
    const added = localEpoch(today - batch.daysAgo, batch.hour)
    for (let k = 0; k < batch.count; k += 1, n += 1) {
      const video = videoAt.has(k)
      const day = today - (album.takenDaysAgo[Math.floor(next() * album.takenDaysAgo.length)] ?? 0)
      const seconds = Math.floor((9 + next() * 12) * 3600)
      const localMs = day * dayMs + seconds * 1000
      const portrait = next() < 0.4
      const live = !album.reduced && !video && next() < 0.3
      const long = album.reduced ? (video ? 1280 : 2048) : video ? 1920 : 4032
      const short = album.reduced ? (video ? 720 : 1536) : video ? 1080 : 3024
      const hue = Math.floor(next() * 360)
      const number = 1000 + total - n
      const extension = video ? (album.reduced ? 'MP4' : 'MOV') : album.reduced ? 'JPG' : 'HEIC'
      const item: GeneratedItem = {
        id: sharedItemId(copy, n),
        accountId: copy.accountId,
        localTime: new Date(localMs).toISOString().slice(0, 19),
        day: dayString(day),
        kind: video ? 'video' : 'photo',
        flags: live ? ['live'] : [],
        favorite: false,
        area: 'library',
        hidden: false,
        inIcloud: copy.notSharedSince === null,
        leftIcloudAt: null,
        width: portrait ? short : long,
        height: portrait ? long : short,
        durationMs: video ? Math.round((4 + next() * 70) * 1000) : null,
        color: hsl(hue, 30 + Math.floor(next() * 30), 38 + Math.floor(next() * 26)),
        localMs,
        dayNumber: day,
        index: n,
      }
      items.push({
        item,
        copyId: copy.id,
        n,
        // Added one after another, a few seconds apart, the album's order kept.
        addedAt: added - k * 7_000,
        batch: b,
        by: batch.by,
        fileName: `IMG_${String(number).padStart(4, '0')}.${extension}`,
        size: video
          ? Math.round((album.reduced ? 1.6 : 9) * 1_000_000 * ((item.durationMs ?? 1000) / 10_000))
          : album.reduced
            ? 420_000 + Math.floor(next() * 380_000)
            : 2_200_000 + Math.floor(next() * 1_800_000),
      })
    }
  })
  if (itemCache.size > 40) itemCache.clear()
  itemCache.set(cacheKey, items)
  return items
}

/** A shared item by id, whatever its area (no permission check); null for other ids. */
export function sharedItemById(db: MockDb, id: string): SharedItem | null {
  const parsed = parseSharedId(id)
  if (!parsed) return null
  const copy = sharedState(db).copies.find(
    (c) => c.id === parsed.copyId && c.accountId === parsed.accountId,
  )
  if (!copy) return null
  return copyItems(db, copy)[parsed.n] ?? null
}

function hsl(h: number, s: number, l: number): string {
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
