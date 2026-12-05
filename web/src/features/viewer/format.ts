/**
 * How the viewer words an item's time, zone and camera. The capture time is
 * local to where the photo was taken (no zone), so it is formatted as it is,
 * never converted to the reader's zone.
 */
import type { AccountSummary, Exif, Language } from '@/api/types'

/** A local capture time (`YYYY-MM-DDTHH:mm:ss`) as a Date whose UTC fields are the local ones. */
function wall(localTime: string): Date {
  return new Date(`${localTime.slice(0, 19)}Z`)
}

export interface TakenOptions {
  weekday: boolean
  /** `auto`: only when not this year. */
  year: 'always' | 'auto'
  now?: Date
}

/**
 * Sat, Nov 22, 2026, 17:42 (the parts asked for). Chinese gets spaces between
 * the date, the weekday and the time, as the designs show.
 */
export function formatTaken(localTime: string, language: Language, options: TakenOptions): string {
  const date = wall(localTime)
  const now = options.now ?? new Date()
  const withYear = options.year === 'always' || date.getUTCFullYear() !== now.getFullYear()
  const zh = language.startsWith('zh')
  const base: Intl.DateTimeFormatOptions = { timeZone: 'UTC' }
  const time = new Intl.DateTimeFormat(language, {
    ...base,
    hour: '2-digit',
    minute: '2-digit',
    hourCycle: 'h23',
  }).format(date)
  if (zh) {
    // Chinese puts spaces between the date, the weekday and the time.
    const day = new Intl.DateTimeFormat(language, {
      ...base,
      year: withYear ? 'numeric' : undefined,
      month: 'long',
      day: 'numeric',
    }).format(date)
    const weekday = options.weekday
      ? new Intl.DateTimeFormat(language, { ...base, weekday: 'long' }).format(date)
      : null
    return [day, weekday, time].filter(Boolean).join(' ')
  }
  return new Intl.DateTimeFormat(language, {
    ...base,
    weekday: options.weekday ? 'short' : undefined,
    year: withYear ? 'numeric' : undefined,
    month: 'short',
    day: 'numeric',
    hour: '2-digit',
    minute: '2-digit',
    hourCycle: 'h23',
  }).format(date)
}

/** An offset from UTC in seconds as GMT+8, GMT+5:30, GMT-3 or GMT. */
export function formatOffset(seconds: number): string {
  if (seconds === 0) return 'GMT'
  const sign = seconds < 0 ? '-' : '+'
  const minutes = Math.round(Math.abs(seconds) / 60)
  const h = Math.floor(minutes / 60)
  const m = minutes % 60
  return `GMT${sign}${String(h)}${m ? `:${String(m).padStart(2, '0')}` : ''}`
}

/** The zone's name in the reader's language at the capture time (Taiwan Standard Time), if known. */
export function zoneName(
  tzName: string | null,
  localTime: string,
  tzOffset: number | null,
  language: Language,
): string | null {
  if (!tzName) return null
  try {
    const instant = new Date(wall(localTime).getTime() - (tzOffset ?? 0) * 1000)
    const part = new Intl.DateTimeFormat(language, {
      timeZone: tzName,
      timeZoneName: 'longGeneric',
    })
      .formatToParts(instant)
      .find((p) => p.type === 'timeZoneName')
    return part?.value ?? null
  } catch {
    return null
  }
}

/** The camera's name: iPhone 15 Pro, Canon EOS R6. */
export function cameraName(exif: Exif): string | null {
  const make = exif.cameraMake?.trim() ?? ''
  const model = exif.cameraModel?.trim() ?? ''
  if (!model) return make || null
  if (!make || make === 'Apple' || model.toLowerCase().startsWith(make.toLowerCase())) return model
  return `${make} ${model}`
}

/** The lens, unless it only repeats the camera (iPhone lenses are named after the phone). */
export function lensName(exif: Exif): string | null {
  const lens = exif.lens?.trim()
  if (!lens) return null
  const model = exif.cameraModel?.trim()
  if (model && lens.toLowerCase().startsWith(model.toLowerCase())) return null
  return lens
}

const trim = (n: number, digits: number) => String(Number(n.toFixed(digits)))

/** Focal length (the 35 mm equivalent when known) and aperture: 24 mm f/1.78. */
export function opticsText(exif: Exif): string | null {
  const focal = exif.focalLength35mm ?? exif.focalLength
  const parts = [
    focal ? `${trim(focal, 1)} mm` : null,
    exif.fNumber ? `f/${trim(exif.fNumber, 2)}` : null,
  ].filter(Boolean)
  return parts.length ? parts.join(' ') : null
}

/** An exposure time in seconds as photographers write it: 1/1250, 0.5, 2. */
export function exposureTimeText(seconds: number): string {
  if (seconds <= 0) return '0'
  if (seconds >= 0.3) return trim(seconds, 1)
  return `1/${String(Math.round(1 / seconds))}`
}

/** Pixel size: 4032 × 3024. */
export function dimensionsText(width: number, height: number): string {
  return `${String(width)} × ${String(height)}`
}

/** The file type a name shows (JPEG for .jpg), for the download menu: HEIC, MOV, JPEG. */
export function fileType(name: string): string {
  const ext = name.split('.').pop()?.toUpperCase() ?? ''
  if (ext === 'JPG') return 'JPEG'
  return ext
}

/**
 * Where the original lies, from the account folder (`photos/2025/…`). The
 * server gives it from the photos folder; an account still waiting to move
 * out of the older layout has no account folder yet, so it shows as given.
 */
export function backupLocation(
  path: string,
  account: Pick<AccountSummary, 'folderMove'> | undefined,
): { inAccountFolder: boolean; path: string } {
  const older = account?.folderMove?.cause === 'upgrade' && account.folderMove.state !== 'done'
  return older
    ? { inAccountFolder: false, path }
    : { inAccountFolder: true, path: `photos/${path}` }
}
