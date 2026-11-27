/**
 * The mock's photos for freeing iCloud storage: a deterministic library per
 * iCloud account (dates, sizes, kinds, favourites, the shared library, and a
 * few items that are not safely backed up), made relative to when the mock
 * state was created, and the thumbnails drawn for them. Nothing here is
 * stored: the same account and start time always give the same library.
 */

const day = 86_400_000

export type AssetState =
  | 'eligible'
  | 'not_downloaded'
  | 'verify_failed'
  | 'not_rechecked'
  /** A Live Photo, a RAW + JPEG pair or part of a burst: not offered yet (as the server). */
  | 'unsupported'
  /** The account keeps no original of it. */
  | 'not_kept'

export interface MockAsset {
  id: string
  fileName: string
  takenAt: number
  kind: 'photo' | 'video'
  bytes: number
  durationMs: number | null
  favorite: boolean
  shared: boolean
  /** Which drawing its thumbnail shows (1–18). */
  scene: number
  state: AssetState
  /** When its files were last confirmed to be there and match. */
  verifiedAt: number | null
}

/** How an account's library is made. Ages are in days before the start. */
interface Profile {
  /** Chosen by default (more than a year old, not favourite, not shared): older than two years, and one to two years. */
  older: number
  middle: number
  /** Their total size in bytes, as the designs show it. */
  bytes: number
  /** Videos among them, one in every so many. */
  videoEvery: number
  favorites: number
  shared: number
  notDownloaded: number
  verifyFailed: number
  notRechecked: number
  /** Taken within the last year (chosen only with a custom range). */
  recent: number
  /** Not downloaded yet among the recent ones. */
  recentNotDownloaded: number
  /** The oldest item's age. */
  oldestDays: number
  /** Start of the file names. */
  firstNumber: number
  /** Live Photos, RAW + JPEG pairs and bursts among the older items (never offered yet). */
  unsupported?: number
}

const profiles: Record<string, Profile> = {
  a_ming: {
    older: 1_630,
    middle: 520,
    bytes: 38_300_000_000,
    videoEvery: 7,
    favorites: 412,
    shared: 1_030,
    notDownloaded: 12,
    verifyFailed: 3,
    notRechecked: 22,
    recent: 1_400,
    recentNotDownloaded: 5,
    oldestDays: 2_800,
    firstNumber: 1_040,
    unsupported: 186,
  },
  a_hua: {
    older: 400,
    middle: 240,
    bytes: 9_600_000_000,
    videoEvery: 9,
    favorites: 30,
    shared: 0,
    notDownloaded: 1_120,
    verifyFailed: 0,
    notRechecked: 0,
    recent: 300,
    recentNotDownloaded: 600,
    oldestDays: 2_100,
    firstNumber: 2_010,
  },
  a_meiling: {
    older: 900,
    middle: 380,
    bytes: 26_400_000_000,
    videoEvery: 6,
    favorites: 140,
    shared: 220,
    notDownloaded: 6,
    verifyFailed: 1,
    notRechecked: 9,
    recent: 900,
    recentNotDownloaded: 4,
    oldestDays: 3_300,
    firstNumber: 3_100,
    unsupported: 64,
  },
  a_dad: {
    older: 600,
    middle: 260,
    bytes: 14_200_000_000,
    videoEvery: 8,
    favorites: 50,
    shared: 0,
    notDownloaded: 4,
    verifyFailed: 0,
    notRechecked: 0,
    recent: 200,
    recentNotDownloaded: 0,
    oldestDays: 2_500,
    firstNumber: 5_200,
  },
  a_ming_old: {
    older: 0,
    middle: 0,
    bytes: 0,
    videoEvery: 8,
    favorites: 100,
    shared: 0,
    notDownloaded: 0,
    verifyFailed: 0,
    notRechecked: 2_004,
    recent: 0,
    recentNotDownloaded: 0,
    oldestDays: 4_000,
    firstNumber: 7_000,
  },
}

/**
 * The first 24 items of Ming's iCloud, oldest first, as the design shows
 * them: the drawing, and the size of the four videos among them.
 */
const mingHead: [scene: number, videoBytes?: number][] = [
  [3],
  [4],
  [17, 312_000_000],
  [13],
  [12],
  [5],
  [1],
  [14, 146_000_000],
  [18],
  [2],
  [16],
  [10],
  [6],
  [4],
  [3],
  [13, 208_000_000],
  [7],
  [1],
  [12],
  [18],
  [5, 1_200_000_000],
  [14],
  [17],
  [10],
]

/** A small deterministic random number generator (mulberry32). */
function random(seed: number): () => number {
  let a = seed >>> 0
  return () => {
    a = (a + 0x6d2b79f5) >>> 0
    let t = a
    t = Math.imul(t ^ (t >>> 15), t | 1)
    t ^= t + Math.imul(t ^ (t >>> 7), t | 61)
    return ((t ^ (t >>> 14)) >>> 0) / 4_294_967_296
  }
}

function hash(text: string): number {
  let h = 2_166_136_261
  for (const char of text) h = Math.imul(h ^ char.charCodeAt(0), 16_777_619)
  return h >>> 0
}

interface Draft {
  ageDays: number
  kind: 'photo' | 'video'
  bytes: number
  favorite: boolean
  shared: boolean
  state: AssetState
  scene: number
  /** Part of the default choice, whose total size is fixed. */
  counted: boolean
  fixed: boolean
}

/** Ages spread evenly over a span, with a little noise, never closer than a week to a cut-off. */
function spread(count: number, oldest: number, newest: number, next: () => number): number[] {
  const out: number[] = []
  for (let i = 0; i < count; i += 1) {
    const base = oldest - ((oldest - newest) * (i + 0.5)) / Math.max(1, count)
    out.push(Math.min(oldest, Math.max(newest, base + (next() - 0.5) * 2)))
  }
  return out
}

function photoBytes(next: () => number): number {
  return Math.round(1_600_000 + next() * 5_900_000)
}

const cache = new Map<string, MockAsset[]>()

/** The library of an account, oldest first. */
export function assetsFor(accountId: string, seededAt: number): MockAsset[] {
  const key = `${accountId}@${seededAt}`
  const known = cache.get(key)
  if (known) return known
  const profile = profiles[accountId]
  const assets = profile ? build(accountId, profile, seededAt) : []
  cache.set(key, assets)
  return assets
}

function build(accountId: string, p: Profile, seededAt: number): MockAsset[] {
  const next = random(hash(accountId))
  const drafts: Draft[] = []
  const scene = () => 1 + Math.floor(next() * 18)
  const kindOf = (i: number) => (i % p.videoEvery === p.videoEvery - 1 ? 'video' : 'photo')
  const add = (ageDays: number, partial: Partial<Draft>) => {
    drafts.push({
      ageDays,
      kind: 'photo',
      bytes: photoBytes(next),
      favorite: false,
      shared: false,
      state: 'eligible',
      scene: scene(),
      counted: false,
      fixed: false,
      ...partial,
    })
  }

  // The default choice: older than two years, then one to two years old.
  const head = accountId === 'a_ming' ? mingHead : []
  head.forEach(([drawing, videoBytes], i) => {
    add(p.oldestDays - i * 0.6, {
      scene: drawing,
      kind: videoBytes ? 'video' : 'photo',
      bytes: videoBytes ?? photoBytes(next),
      counted: true,
      fixed: true,
    })
  })
  const olderAges = spread(p.older - head.length, p.oldestDays - 16, 745, next)
  olderAges.forEach((age, i) => add(age, { kind: kindOf(i), counted: true }))
  spread(p.middle, 715, 375, next).forEach((age, i) =>
    add(age, { kind: kindOf(i + 3), counted: true }),
  )

  // Left out by default, and not safely backed up.
  spread(p.favorites, p.oldestDays - 30, 380, next).forEach((age, i) =>
    add(age, { favorite: true, kind: kindOf(i + 1) }),
  )
  spread(p.shared, p.oldestDays - 40, 390, next).forEach((age, i) =>
    add(age, { shared: true, kind: kindOf(i + 2) }),
  )
  spread(p.notDownloaded, p.oldestDays - 50, 400, next).forEach((age) =>
    add(age, { state: 'not_downloaded' }),
  )
  spread(p.verifyFailed, p.oldestDays - 300, 900, next).forEach((age) =>
    add(age, { state: 'verify_failed' }),
  )
  spread(p.notRechecked, p.oldestDays - 60, 410, next).forEach((age, i) =>
    add(age, { state: 'not_rechecked', kind: kindOf(i) }),
  )

  // The last year.
  spread(p.recent, 355, 8, next).forEach((age, i) => add(age, { kind: kindOf(i) }))
  spread(p.recentNotDownloaded, 120, 2, next).forEach((age) =>
    add(age, { state: 'not_downloaded' }),
  )

  // Videos of the default choice share what its photos leave of its total,
  // unevenly; the last one takes the rest, so the total is exact.
  const counted = drafts.filter((d) => d.counted)
  const videos = counted.filter((d) => d.kind === 'video' && !d.fixed)
  const fixedBytes = counted.filter((d) => !videos.includes(d)).reduce((s, d) => s + d.bytes, 0)
  const weights = videos.map(() => 0.15 + next() ** 2 * 3)
  const totalWeight = weights.reduce((s, w) => s + w, 0)
  const budget = Math.max(0, p.bytes - fixedBytes)
  let given = 0
  videos.forEach((video, i) => {
    const share =
      i === videos.length - 1
        ? budget - given
        : Math.round((budget * (weights[i] ?? 1)) / totalWeight)
    video.bytes = share
    given += share
  })
  // Other videos (favourites, the shared library, the last year).
  for (const draft of drafts) {
    if (draft.kind === 'video' && !draft.counted) {
      draft.bytes = Math.round(30_000_000 + next() * 400_000_000)
    }
  }

  drafts.sort((a, b) => b.ageDays - a.ageDays)
  const made = drafts.map((d, i) => {
    const number = p.firstNumber + i
    const takenAt = Math.round(seededAt - d.ageDays * day)
    const verifiedAt =
      d.state === 'eligible'
        ? seededAt - (3 + (i % 40)) * day
        : d.state === 'not_rechecked'
          ? seededAt - (122 + (i % 12)) * day
          : null
    return {
      id: `${accountId}.${String(number)}`,
      fileName: `IMG_${String(number).padStart(4, '0')}.${d.kind === 'video' ? 'MOV' : 'HEIC'}`,
      takenAt,
      kind: d.kind,
      bytes: d.bytes,
      durationMs: d.kind === 'video' ? Math.max(3_000, Math.round(d.bytes / 1_400)) : null,
      favorite: d.favorite,
      shared: d.shared,
      scene: d.scene,
      state: d.state,
      verifiedAt,
    }
  })
  // Live Photos, RAW pairs and bursts, from a generator of their own, numbered
  // apart: the rest of the library (its names, sizes and order) stays as it was.
  const extra = random(hash(`${accountId}:unsupported`))
  const unsupported = spread(p.unsupported ?? 0, p.oldestDays - 20, 380, extra).map(
    (age, j): MockAsset => {
      const number = p.firstNumber + 50_000 + j
      return {
        id: `${accountId}.${String(number)}`,
        fileName: `IMG_${String(number)}.HEIC`,
        takenAt: Math.round(seededAt - age * day),
        kind: 'photo',
        bytes: Math.round(2_400_000 + extra() * 6_000_000),
        durationMs: null,
        favorite: false,
        shared: false,
        scene: 1 + Math.floor(extra() * 18),
        state: 'unsupported',
        verifiedAt: seededAt - (5 + (j % 30)) * day,
      }
    },
  )
  return [...made, ...unsupported].sort((a, b) => a.takenAt - b.takenAt)
}

/** The account an asset id belongs to (`a_ming.1040` → `a_ming`). */
export function accountOfAsset(id: string): string {
  return id.slice(0, Math.max(0, id.lastIndexOf('.')))
}

function gradient(id: string, stops: [number, string][], vertical = true): string {
  const direction = vertical ? 'x1="0" y1="0" x2="0" y2="1"' : 'x1="0" y1="0" x2="1" y2="1"'
  return `<linearGradient id="${id}" ${direction}>${stops
    .map(([offset, color]) => `<stop offset="${String(offset)}" stop-color="${color}"/>`)
    .join('')}</linearGradient>`
}

/** Grid dots, for windows, snow and stars. */
function dots(
  color: string,
  x0: number,
  y0: number,
  x1: number,
  y1: number,
  dx: number,
  dy: number,
  r: number,
) {
  const out: string[] = []
  for (let y = y0; y <= y1; y += dy) {
    for (let x = x0; x <= x1; x += dx)
      out.push(`<circle cx="${String(x)}" cy="${String(y)}" r="${String(r)}" fill="${color}"/>`)
  }
  return out.join('')
}

/** The drawings of the thumbnails: sea, sunset, mountains, a forest, a city at night… */
const scenes: Record<number, () => string> = {
  1: () =>
    `<defs>${gradient('a', [
      [0, '#8FC3E6'],
      [1, '#D3E8F2'],
    ])}${gradient('b', [
      [0, '#4D93B3'],
      [1, '#2F6F8F'],
    ])}${gradient('c', [
      [0, '#EADCBE'],
      [1, '#D6BF92'],
    ])}</defs><rect width="100" height="46" fill="url(#a)"/><rect y="46" width="100" height="17" fill="url(#b)"/><rect y="63" width="100" height="37" fill="url(#c)"/><circle cx="78" cy="20" r="5" fill="#FFF8DA"/>`,
  2: () =>
    `<defs>${gradient('a', [
      [0, '#57588C'],
      [0.55, '#C57B8D'],
      [0.88, '#F0A672'],
      [1, '#F7CF94'],
    ])}</defs><rect width="100" height="58" fill="url(#a)"/><circle cx="62" cy="57" r="7" fill="#FFE3A8"/><rect y="58" width="100" height="42" fill="#232838"/>`,
  3: () =>
    `<defs>${gradient('a', [
      [0, '#6F9DC8'],
      [1, '#BED5E8'],
    ])}</defs><rect width="100" height="100" fill="url(#a)"/><path d="M70,42L100,72L40,72Z" fill="#B9C7D3"/><path d="M34,26L76,72L-8,72Z" fill="#F2F5F7"/><rect y="72" width="100" height="28" fill="#33513F"/>`,
  4: () =>
    `<defs>${gradient('a', [
      [0, '#D8E6DD'],
      [1, '#F0F2E6'],
    ])}</defs><rect width="100" height="100" fill="url(#a)"/><path d="M16,34L30,84L2,84Z" fill="#24503A"/><path d="M38,18L54,84L22,84Z" fill="#1D4431"/><path d="M62,36L76,84L48,84Z" fill="#2B5C42"/><path d="M86,22L100,84L72,84Z" fill="#21493A"/><rect y="84" width="100" height="16" fill="#46663A"/>`,
  5: () =>
    `<defs>${gradient('a', [
      [0, '#0B1430'],
      [1, '#1F2F5A'],
    ])}</defs><rect width="100" height="42" fill="url(#a)"/><circle cx="80" cy="16" r="4" fill="#F4EFDF"/><rect y="42" width="18" height="58" fill="#141C2E"/><rect x="18" y="38" width="13" height="62" fill="#1B2540"/><rect x="31" y="46" width="16" height="54" fill="#121A2B"/><rect x="47" y="40" width="16" height="60" fill="#1D2844"/><rect x="63" y="44" width="17" height="56" fill="#131B2D"/><rect x="80" y="39" width="20" height="61" fill="#1A243D"/>${dots('#FFD68A', 4, 50, 98, 96, 9, 11, 1.1)}`,
  6: () =>
    `<rect width="100" height="100" fill="#A46A3F"/>${[0, 2, 4, 6, 8].map((i) => `<rect x="${String(i * 12 + 6)}" width="6" height="100" fill="#98603A"/>`).join('')}<circle cx="50" cy="54" r="29" fill="#E8E3D8"/><circle cx="50" cy="54" r="25" fill="#FFFFFF"/><circle cx="50" cy="54" r="12" fill="#F0A33A"/><circle cx="50" cy="54" r="8" fill="#E2563F"/><circle cx="84" cy="18" r="9" fill="#D9CDB6"/><circle cx="84" cy="18" r="7" fill="#F7F1E4"/>`,
  7: () =>
    `<defs>${gradient(
      'a',
      [
        [0, '#557F4D'],
        [1, '#2E5937'],
      ],
      false,
    )}</defs><rect width="100" height="100" fill="url(#a)"/><circle cx="24" cy="34" r="8" fill="#F6A9C0"/><circle cx="62" cy="24" r="6" fill="#F9D2DE"/><circle cx="76" cy="62" r="9" fill="#EF7FA1"/><circle cx="38" cy="72" r="7" fill="#FBE1E8"/><circle cx="88" cy="30" r="5" fill="#F4B5C8"/>`,
  8: () =>
    `<defs>${gradient('a', [
      [0, '#EBDAC6'],
      [1, '#D5C0A8'],
    ])}</defs><rect width="100" height="100" fill="url(#a)"/><ellipse cx="50" cy="100" rx="38" ry="30" fill="#2F5F86"/><ellipse cx="50" cy="37" rx="19" ry="24" fill="#3A2A24"/><ellipse cx="50" cy="43" rx="15" ry="20" fill="#E6B799"/>`,
  9: () =>
    `<defs>${gradient('a', [
      [0, '#BFE0D8'],
      [1, '#96C6BB'],
    ])}</defs><rect width="100" height="100" fill="url(#a)"/><ellipse cx="50" cy="100" rx="36" ry="28" fill="#EFB23C"/><ellipse cx="50" cy="39" rx="20" ry="22" fill="#5A3B2A"/><ellipse cx="50" cy="46" rx="16" ry="20" fill="#F0C7A6"/>`,
  10: () =>
    `<defs>${gradient('a', [
      [0, '#A9D3EF'],
      [1, '#DAEDF6'],
    ])}${gradient('b', [
      [0, '#8CBF63'],
      [1, '#6FA64C'],
    ])}</defs><rect width="100" height="55" fill="url(#a)"/><rect y="55" width="100" height="45" fill="url(#b)"/><ellipse cx="30" cy="47" rx="22" ry="18" fill="#3D7445"/><ellipse cx="74" cy="52" rx="14" ry="12" fill="#4D8650"/>`,
  11: () =>
    `<rect width="100" height="100" fill="#FFFFFF"/><rect width="100" height="7" fill="#DCE1E7"/><rect x="14" y="16" width="52" height="4" fill="#C9D0D9"/><rect x="14" y="28" width="74" height="3" fill="#E6E9EE"/><rect x="14" y="35" width="66" height="3" fill="#E6E9EE"/><rect x="14" y="42" width="46" height="3" fill="#E6E9EE"/><rect x="12" y="55" width="76" height="22" fill="#CFE2F5"/><rect x="14" y="87" width="58" height="3" fill="#E6E9EE"/>`,
  12: () =>
    `<defs>${gradient('a', [
      [0, '#F2B98A'],
      [0.6, '#F7DCC0'],
      [1, '#AAB6C8'],
    ])}</defs><rect width="100" height="100" fill="url(#a)"/><path d="M20,46L64,100L-24,100Z" fill="#4B5D7A"/><path d="M56,34L104,100L8,100Z" fill="#3A4A66"/><path d="M86,50L124,100L48,100Z" fill="#55698A"/>`,
  13: () =>
    `<defs>${gradient('a', [
      [0, '#9EC7D8'],
      [1, '#E7EFE3'],
    ])}${gradient('b', [
      [0, '#6F9A86'],
      [0.4, '#C9DDD9'],
      [1, '#8FB7C9'],
    ])}</defs><rect width="100" height="38" fill="url(#a)"/><rect y="38" width="100" height="11" fill="#47705A"/><rect y="49" width="100" height="51" fill="url(#b)"/>`,
  14: () =>
    `<defs>${gradient('a', [
      [0, '#F0C28E'],
      [1, '#F7E1BF'],
    ])}</defs><rect width="100" height="60" fill="url(#a)"/><rect y="60" width="100" height="40" fill="#E9B77D"/><ellipse cx="86" cy="96" rx="70" ry="34" fill="#DBA468"/><ellipse cx="28" cy="100" rx="80" ry="40" fill="#C98A4D"/>`,
  15: () =>
    `<defs>${gradient(
      'a',
      [
        [0, '#2B1D24'],
        [1, '#46302F'],
      ],
      false,
    )}</defs><rect width="100" height="100" fill="url(#a)"/><circle cx="20" cy="30" r="6" fill="#FFC46E" opacity="0.75"/><circle cx="46" cy="62" r="9" fill="#FFA05A" opacity="0.6"/><circle cx="74" cy="34" r="5" fill="#FFDC96" opacity="0.7"/><circle cx="84" cy="76" r="7" fill="#FA9678" opacity="0.55"/>`,
  16: () =>
    `<defs>${gradient('a', [
      [0, '#1C2340'],
      [0.7, '#3A2E4A'],
      [1, '#2A2230'],
    ])}</defs><rect width="100" height="100" fill="url(#a)"/><ellipse cx="50" cy="30" rx="34" ry="22" fill="#FF8C46" opacity="0.2"/><ellipse cx="22" cy="34" rx="7" ry="10" fill="#E04A2F"/><ellipse cx="42" cy="26" rx="7" ry="10" fill="#EF6A35"/><ellipse cx="62" cy="36" rx="7" ry="10" fill="#D93B2B"/><ellipse cx="82" cy="24" rx="7" ry="10" fill="#F08A3A"/>`,
  17: () =>
    `<defs>${gradient('a', [
      [0, '#AEB9C4'],
      [1, '#D9E0E6'],
    ])}</defs><rect width="100" height="62" fill="url(#a)"/><rect y="62" width="100" height="38" fill="#F3F5F7"/><rect x="30" width="1.5" height="64" fill="#6E5A4C"/>${dots('#FFFFFF', 6, 6, 98, 96, 14, 16, 0.9)}`,
  18: () =>
    `<rect width="100" height="100" fill="#6FA04B"/>${[0, 1, 2, 3, 4, 5, 6, 7, 8].map((i) => `<path d="M-10,${String(30 + i * 12)}L110,${String(16 + i * 12)}L110,${String(22 + i * 12)}L-10,${String(36 + i * 12)}Z" fill="${i % 2 ? '#8CBC5C' : '#5B8F3E'}"/>`).join('')}<rect width="100" height="30" fill="#CFE4F0"/>`,
}

/** The thumbnail of an asset, as an SVG image. */
export function thumbnailSvg(scene: number): string {
  const draw = scenes[scene] ?? scenes[1]
  return `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 100" width="240" height="240" preserveAspectRatio="xMidYMid slice">${draw ? draw() : ''}</svg>`
}
