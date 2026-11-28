/**
 * Made-up metadata of a generated item, as the catalog keeps it from iCloud
 * and the files: place, camera and exposure, title, keywords, file name and
 * size. Deterministic from the item, so the viewer's info and search agree.
 * Words are English, as all mock data; places are named in English and
 * Traditional Chinese, as the server names them.
 */
import type { PlaceName } from '@/api/types'

import { hash, random, type GeneratedItem } from './generate'

export interface Place {
  /** In English, as the server's `placeName.short.en` (a day group's `place`). */
  name: string
  /** In every language, as the server names it from the location. */
  label: PlaceName
  latitude: number
  longitude: number
}

export interface ItemMetadata {
  /** The capture time's offset from UTC, `+08:00`. */
  timeZone: string
  /** The capture time's zone (IANA), as iCloud names it. */
  timeZoneName: string
  place: Place | null
  camera: { make: string; model: string; lens: string | null } | null
  exposure: {
    fNumber: number
    /** `1/120` or `2` (seconds). */
    exposureTime: string
    iso: number
    /** Millimetres. */
    focalLength: number
    /** The 35 mm equivalent. */
    focalLength35mm: number
  } | null
  title: string | null
  description: string | null
  keywords: string[]
  /** The original's file name, as in iCloud. */
  fileName: string
  /** The original's size in bytes. */
  fileSize: number
  /** Edited in Photos (the viewer shows the edited version by default). */
  edited: boolean
}

/** A name in English and Traditional Chinese (English where there is no Chinese name). */
type Names = readonly [en: string, zhHant: string]

const cjk = /[\u3400-\u9fff\uf900-\ufaff]/

/**
 * A place's labels as the server makes them (crates/icv-catalog/src/places.rs):
 * the two most specific names and all of them with the country, a name said
 * once; Chinese biggest first, written together.
 */
export function placeName(country: string, names: readonly Names[]): PlaceName {
  const distinct = (parts: string[]) =>
    parts.filter((p, i) => i === 0 || p.toLowerCase() !== parts[i - 1]?.toLowerCase())
  // Most specific first.
  const en = distinct([...names].reverse().map((n) => n[0]))
  const zh = distinct([...names].reverse().map((n) => n[1]))
  const short = (parts: string[]) => parts.slice(0, Math.min(2, Math.max(1, parts.length - 1)))
  const together = (parts: string[]) =>
    [...parts]
      .reverse()
      .reduce(
        (out, p) =>
          !out ? p : cjk.test(out.slice(-1)) && cjk.test(p.charAt(0)) ? out + p : `${out} ${p}`,
        '',
      )
  return {
    short: { en: short(en).join(', '), zhHant: together(short(zh)) },
    full: { en: en.join(', '), zhHant: together(zh) },
    country,
  }
}

function at(country: string, names: readonly Names[], latitude: number, longitude: number): Place {
  const label = placeName(country, names)
  return { name: label.short.en, label, latitude, longitude }
}

const taiwan: Names = ['Taiwan', '\u81fa\u7063']
const taipei: Names = ['Taipei City', '\u81fa\u5317\u5e02']
const japan: Names = ['Japan', '\u65e5\u672c']

const home: Place[] = [
  at('TW', [taiwan, taipei, ["Da'an District", '\u5927\u5b89\u5340']], 25.026, 121.543),
  at('TW', [taiwan, taipei, ['Xinyi District', '\u4fe1\u7fa9\u5340']], 25.033, 121.565),
  at(
    'TW',
    [taiwan, ['New Taipei City', '\u65b0\u5317\u5e02'], ['Tamsui District', '\u6de1\u6c34\u5340']],
    25.169,
    121.441,
  ),
  at('TW', [taiwan, taipei, ['Zhongshan District', '\u4e2d\u5c71\u5340']], 25.064, 121.533),
]

const away: [Place, string, string][] = [
  [
    at(
      'JP',
      [japan, ['Tokyo', '\u6771\u4eac\u90fd'], ['Shibuya', '\u6f80\u8c37\u5340']],
      35.659,
      139.7,
    ),
    '+09:00',
    'Asia/Tokyo',
  ],
  [
    at(
      'JP',
      [japan, ['Kyoto', '\u4eac\u90fd\u5e9c'], ['Kyoto', '\u4eac\u90fd\u5e02']],
      34.996,
      135.778,
    ),
    '+09:00',
    'Asia/Tokyo',
  ],
  [
    at(
      'TW',
      [taiwan, ['Tainan', '\u81fa\u5357\u5e02'], ['West Central District', '\u4e2d\u897f\u5340']],
      22.992,
      120.197,
    ),
    '+08:00',
    'Asia/Taipei',
  ],
  [
    at(
      'TW',
      [taiwan, ['Hualien County', '\u82b1\u84ee\u7e23'], ['Hualien City', '\u82b1\u84ee\u5e02']],
      23.977,
      121.604,
    ),
    '+08:00',
    'Asia/Taipei',
  ],
  // A district with no Chinese name: its English one.
  [
    at(
      'KR',
      [
        ['South Korea', '\u5357\u97d3'],
        ['Seoul', '\u9996\u723e\u7279\u5225\u5e02'],
        ['Jung-gu', 'Jung-gu'],
      ],
      37.563,
      126.997,
    ),
    '+09:00',
    'Asia/Seoul',
  ],
  [
    at(
      'FR',
      [
        ['France', '\u6cd5\u570b'],
        ['Île-de-France', '\u6cd5\u862d\u897f\u5cf6'],
        ['Paris', '\u5df4\u9ece'],
      ],
      48.854,
      2.357,
    ),
    '+01:00',
    'Europe/Paris',
  ],
]

/** The iPhone of each year (a household upgrading now and then). */
const phones: [number, string][] = [
  [2017, 'iPhone 8'],
  [2018, 'iPhone XS'],
  [2019, 'iPhone 11 Pro'],
  [2020, 'iPhone 12 Pro'],
  [2021, 'iPhone 13 Pro'],
  [2022, 'iPhone 14 Pro'],
  [2023, 'iPhone 15 Pro'],
  [2024, 'iPhone 16 Pro'],
  [2025, 'iPhone 17 Pro'],
]

const titles = [
  'Morning walk',
  'Birthday dinner',
  'First snow',
  'Harbour lights',
  'Lunch with Grandma',
]
const words = ['family', 'food', 'beach', 'mountains', 'city', 'cat', 'sunset', 'friends', 'garden']

/** Where an account's day was spent (home or a trip), and its time zone: the same for the day's items. */
export function dayPlace(accountId: string, dayNumber: number): Place | null {
  return daySpent(accountId, dayNumber).place
}

function daySpent(
  accountId: string,
  dayNumber: number,
): { place: Place | null; timeZone: string; timeZoneName: string } {
  const day = random(hash(`${accountId}:${dayNumber}:place`))
  const awayToday = day() < 0.22
  const trip = away[Math.floor(day() * away.length)] ?? away[0]
  if (awayToday && trip) return { place: trip[0], timeZone: trip[1], timeZoneName: trip[2] }
  return {
    place: home[Math.floor(day() * home.length)] ?? null,
    timeZone: '+08:00',
    timeZoneName: 'Asia/Taipei',
  }
}

export function metadataOf(item: GeneratedItem): ItemMetadata {
  const r = random(hash(`${item.id}:meta`))
  const year = Number(item.day.slice(0, 4))
  const screenshot = item.flags.includes('screenshot')
  // A day is at home or away, the same for the day's items.
  const spent = daySpent(item.accountId, item.dayNumber)
  const timeZone = spent.timeZone
  const timeZoneName = spent.timeZoneName
  const place = !screenshot && r() < 0.86 ? spent.place : null
  const phone = [...phones].reverse().find(([since]) => year >= since)?.[1] ?? 'iPhone 7'
  const dslr = !screenshot && item.kind === 'photo' && r() < 0.04
  const camera = screenshot
    ? null
    : dslr
      ? { make: 'Canon', model: 'EOS R6', lens: 'RF24-105mm F4 L IS USM' }
      : {
          make: 'Apple',
          model: phone,
          lens: item.flags.includes('selfie') ? `${phone} front camera` : `${phone} back camera`,
        }
  const settings =
    camera && item.kind === 'photo'
      ? {
          fNumber: dslr ? 4 : ([1.5, 1.6, 1.78, 2.2, 2.8][Math.floor(r() * 5)] ?? 1.78),
          exposureTime: `1/${[30, 60, 120, 250, 500, 1000][Math.floor(r() * 6)] ?? 120}`,
          iso: [32, 50, 64, 100, 200, 400, 800][Math.floor(r() * 7)] ?? 100,
          focalLength: dslr
            ? 24 + Math.floor(r() * 81)
            : ([2.2, 4.2, 6.9, 9][Math.floor(r() * 4)] ?? 6.9),
        }
      : null
  const exposure = settings
    ? {
        ...settings,
        focalLength35mm: dslr
          ? settings.focalLength
          : (({ 2.2: 13, 4.2: 26, 6.9: 24, 9: 77 } as Record<number, number>)[
              settings.focalLength
            ] ?? 26),
      }
    : null
  const stem = String(1000 + (hash(item.id) % 9000)).padStart(4, '0')
  const raw = item.flags.includes('raw')
  const fileName = screenshot
    ? `IMG_${stem}.PNG`
    : item.kind === 'video'
      ? `IMG_${stem}.MOV`
      : raw
        ? `IMG_${stem}.DNG`
        : year < 2018
          ? `IMG_${stem}.JPG`
          : `IMG_${stem}.HEIC`
  const pixels = item.width * item.height
  const fileSize =
    item.kind === 'video'
      ? Math.round(((item.durationMs ?? 10_000) / 1000) * (item.width > 1080 ? 4.2e6 : 2.6e6))
      : Math.round(pixels * (raw ? 3.1 : screenshot ? 0.35 : 0.22) * (0.8 + r() * 0.4))
  const titled = r() < 0.04
  return {
    timeZone,
    timeZoneName,
    place,
    camera,
    exposure,
    title: titled ? (titles[Math.floor(r() * titles.length)] ?? null) : null,
    description: titled && r() < 0.5 ? 'A quiet afternoon, before everyone arrived.' : null,
    keywords: r() < 0.08 ? [words[Math.floor(r() * words.length)] ?? 'family'] : [],
    fileName,
    fileSize,
    edited: !screenshot && r() < 0.12,
  }
}

/** A box on the picture as shown, in fractions of its width and height from the top left. */
export interface Box {
  x: number
  y: number
  width: number
  height: number
}

/** What an integration wrote about an item, in the shapes the viewer knows (docs/api/viewer.md). */
export interface ItemAnnotation {
  namespace: string
  /** The integration's name (its token's name in the integrations mock). */
  source: string
  body: {
    labels?: string[]
    description?: string
    faces?: { box: Box; name?: string }[]
    objects?: { label: string; box: Box; confidence: number }[]
  }
  /** Minutes after the capture when it was written. */
  minutesAfter: number
}

const sceneWords = [
  'sunset',
  'coast',
  'pier',
  'sky',
  'mountain',
  'snow',
  'street',
  'food',
  'cat',
  'flowers',
  'beach',
  'night',
  'temple',
  'park',
  'river',
  'cake',
]
const objectWords = ['person', 'cup', 'bicycle', 'dog', 'bench', 'umbrella']

/**
 * The mock's annotations, from the integrations' tokens: "Scene tags" on
 * Ming's and Meiling's accounts, "Face detection" on Ming's. Deterministic,
 * and drawn from their own seed, so the rest of the metadata stays as it was.
 */
export function annotationsOf(item: GeneratedItem): ItemAnnotation[] {
  if (item.flags.includes('screenshot')) return []
  const r = random(hash(`${item.id}:annotations`))
  const out: ItemAnnotation[] = []
  if ((item.accountId === 'a_ming' || item.accountId === 'a_meiling') && r() < 0.45) {
    const labels = new Set<string>()
    const count = 2 + Math.floor(r() * 4)
    while (labels.size < count) labels.add(sceneWords[Math.floor(r() * sceneWords.length)] ?? 'sky')
    const body: ItemAnnotation['body'] = { labels: [...labels] }
    if (r() < 0.25) {
      body.objects = Array.from({ length: 1 + Math.floor(r() * 2) }, () => {
        const width = 0.15 + r() * 0.25
        const height = 0.15 + r() * 0.3
        return {
          label: objectWords[Math.floor(r() * objectWords.length)] ?? 'person',
          box: box(r() * (1 - width), r() * (1 - height), width, height),
          confidence: Math.round((0.7 + r() * 0.29) * 100) / 100,
        }
      })
    }
    out.push({
      namespace: 'scene-tags',
      source: 'Scene tags',
      body,
      minutesAfter: 20 + Math.floor(r() * 60),
    })
  }
  if (item.accountId === 'a_ming' && item.kind === 'photo' && r() < 0.18) {
    const faces = Array.from({ length: 1 + Math.floor(r() * 3) }, (_, i) => {
      const width = 0.08 + r() * 0.06
      const height = Math.min(0.4, (width * item.width) / item.height)
      return { box: box(0.12 + i * 0.25 + r() * 0.08, 0.18 + r() * 0.25, width, height) }
    })
    out.push({
      namespace: 'face-detection',
      source: 'Face detection',
      body: { faces },
      minutesAfter: 25 + Math.floor(r() * 60),
    })
  }
  return out
}

function box(x: number, y: number, width: number, height: number): Box {
  const round = (n: number) => Math.round(n * 1000) / 1000
  return {
    x: round(Math.min(1 - width, Math.max(0, x))),
    y: round(Math.min(1 - height, Math.max(0, y))),
    width: round(width),
    height: round(height),
  }
}
