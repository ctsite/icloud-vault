/**
 * Made-up metadata of a generated item, as the catalog keeps it from iCloud
 * and the files: place, camera and exposure, title, keywords, file name and
 * size. Deterministic from the item, so the viewer's info and search agree.
 * Places and words are English, as all mock data.
 */
import { hash, random, type GeneratedItem } from './generate'

export interface Place {
  /** Address text, as the viewer shows it. */
  name: string
  latitude: number
  longitude: number
}

export interface ItemMetadata {
  /** The capture time's offset from UTC, `+08:00`. */
  timeZone: string
  place: Place | null
  camera: { make: string; model: string; lens: string | null } | null
  exposure: {
    fNumber: number
    /** `1/120` or `2` (seconds). */
    exposureTime: string
    iso: number
    /** Millimetres. */
    focalLength: number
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

const home: Place[] = [
  { name: "Da'an District, Taipei", latitude: 25.026, longitude: 121.543 },
  { name: 'Xinyi District, Taipei', latitude: 25.033, longitude: 121.565 },
  { name: 'Tamsui District, New Taipei', latitude: 25.169, longitude: 121.441 },
  { name: 'Zhongshan District, Taipei', latitude: 25.064, longitude: 121.533 },
]

const away: [Place, string][] = [
  [{ name: 'Shibuya, Tokyo', latitude: 35.659, longitude: 139.7 }, '+09:00'],
  [{ name: 'Higashiyama, Kyoto', latitude: 34.996, longitude: 135.778 }, '+09:00'],
  [{ name: 'West Central District, Tainan', latitude: 22.992, longitude: 120.197 }, '+08:00'],
  [{ name: 'Hualien City, Hualien', latitude: 23.977, longitude: 121.604 }, '+08:00'],
  [{ name: 'Jung-gu, Seoul', latitude: 37.563, longitude: 126.997 }, '+09:00'],
  [{ name: '4th Arrondissement, Paris', latitude: 48.854, longitude: 2.357 }, '+01:00'],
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

function daySpent(accountId: string, dayNumber: number): { place: Place | null; timeZone: string } {
  const day = random(hash(`${accountId}:${dayNumber}:place`))
  const awayToday = day() < 0.22
  const trip = away[Math.floor(day() * away.length)] ?? away[0]
  if (awayToday && trip) return { place: trip[0], timeZone: trip[1] }
  return { place: home[Math.floor(day() * home.length)] ?? null, timeZone: '+08:00' }
}

export function metadataOf(item: GeneratedItem): ItemMetadata {
  const r = random(hash(`${item.id}:meta`))
  const year = Number(item.day.slice(0, 4))
  const screenshot = item.flags.includes('screenshot')
  // A day is at home or away, the same for the day's items.
  const spent = daySpent(item.accountId, item.dayNumber)
  const timeZone = spent.timeZone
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
  const exposure =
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
