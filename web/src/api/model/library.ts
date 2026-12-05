/**
 * The photo library as the album site reads it: timeline buckets and pages,
 * the items in a grid, and the conventions every list shares (contract:
 * docs/api/library.md). Shapes follow the catalog's read API
 * (`crates/icv-catalog/src/query.rs`: `AssetSummary`, `Bucket`, `Cursor`,
 * `AssetFilter`); ids and cursors are opaque strings.
 */

import type { UserSummary } from '../types'

import { msg } from '@/i18n/server-messages'

/** Messages the server sends about the library (codes in docs/api/library.md and trash.md). */
export const libraryMessages = {
  /** Addition (`library.remove_forbidden`). */
  removeForbidden: msg("Only the account's owner can remove its photos from the vault."),
}

/** The catalog's `MediaKind`. */
export type MediaKind = 'photo' | 'video'

/** The catalog's `MediaFlags`, by name. */
export type MediaFlag =
  | 'live'
  | 'screenshot'
  | 'panorama'
  | 'slow_motion'
  | 'time_lapse'
  | 'burst'
  | 'selfie'
  | 'portrait'
  | 'hdr'
  | 'raw'
  | 'cinematic'

/** Where an item is shown (the catalog's `Area`); it does not follow iCloud. */
export type LibraryArea = 'library' | 'hidden' | 'trash'

/** An item as a grid shows it (the catalog's `AssetSummary`). */
export interface AssetSummary {
  id: string
  accountId: string
  /** Local capture time, `YYYY-MM-DDTHH:mm:ss` without a zone: the sort key. */
  localTime: string
  /** The local day, `YYYY-MM-DD`. */
  day: string
  kind: MediaKind
  flags: MediaFlag[]
  favorite: boolean
  area: LibraryArea
  /**
   * Still in iCloud's library. False: kept only in the vault. Grids never
   * show the difference (the vault is the vault); only the viewer's info
   * names it, as where it is stored.
   */
  inIcloud: boolean
  /** Pixel size as shown (orientation applied); the grid lays out from it before images load. */
  width: number
  height: number
  durationMs: number | null
  /**
   * The grid thumbnail: `url` with `?w=` set to one of `widths` (pick by
   * device pixel ratio). Immutable for a given URL, so it is cached long.
   * Null while no thumbnail is ready.
   */
  thumb: { url: string; widths: number[] } | null
  /** The thumbnail's dominant colour (`#rrggbb`), for the placeholder. Server addition. */
  color: string
  /** When it went to the trash (ISO), in the trash only. Server addition (the catalog has it on the detail). */
  trashedAt?: string | null
  /**
   * In the trash only: who removed it from the vault; null when the
   * account's mirror mode put it there. Server addition (the catalog's
   * `trashed_by`).
   */
  trashedBy?: UserSummary | null
  /**
   * In the trash only: when it will be deleted from the NAS (`trashedAt`
   * plus the account's trash days). Server addition.
   */
  purgeAt?: string | null
  /** When it left iCloud's library (ISO), when it did. Server addition (the catalog has it on the detail). */
  leftIcloudAt?: string | null
}

/**
 * What a list is sorted by, newest first: capture time (`taken`, the
 * default), when items went to the trash (`removed`), when they left iCloud
 * (`left`), when they were added to a shared album (`added`, a shared
 * album's default). An album lists in the album's order. Server addition:
 * the catalog sorts by capture time only.
 */
export type ListOrder = 'taken' | 'removed' | 'left' | 'added'

/**
 * Days or months: how a list is grouped for the scrubber and headers, by
 * the day of its order (capture, removal, leaving iCloud). `none`: one
 * group (an album in its own order).
 */
export type Granularity = 'day' | 'month' | 'none'

/** One group of a list (the catalog's `Bucket`). */
export interface Bucket {
  /** `YYYY-MM` for months, `YYYY-MM-DD` for days, `''` for `none`. */
  key: string
  count: number
  /** Pass as `after` to list the group from its newest item. */
  start: string
  /**
   * Day buckets: where most of the day's items were taken, in English
   * (`placeName.short.en`), when known. Server addition.
   */
  place?: string | null
  /** The same place in every language the website has. */
  placeName?: PlaceName | null
}

/** A name in the website's languages (the server's `LocalText`). */
export interface LocalText {
  en: string
  /** Traditional Chinese (English for a part without a Chinese name). */
  zhHant: string
}

/**
 * Where items were taken, by name (the server's `PlaceNameView`): found from
 * their location with the server's offline place data (GeoNames).
 */
export interface PlaceName {
  /** The two most specific names: `Xinyi District, Taipei City`. */
  short: LocalText
  /** All of them with the country: `Xinyi District, Taipei City, Taiwan`. */
  full: LocalText
  /** ISO 3166-1 alpha-2. */
  country: string
}

export interface BucketList {
  granularity: Granularity
  /** Newest first. */
  buckets: Bucket[]
  total: number
}

/** A page of a list, newest first. */
export interface AssetPage {
  items: AssetSummary[]
  /** Pass as `after` for the next (older) page; null at the end. */
  next: string | null
  /** Pass as `before` for the previous (newer) page; null at the start. */
  prev: string | null
  /**
   * `around` pages: the index in the list of the page's first item (0 is
   * the newest), so a page can say where it is ("item N of M", M from the
   * buckets). Addition.
   */
  offset?: number | null
}

/**
 * Filters every list takes as query parameters (the catalog's
 * `AssetFilter`): `accounts` (comma-separated ids; default every account
 * the user can see), `kind`, `flag`, `favorite`, `from`/`until` (local
 * days, inclusive/exclusive), `inIcloud`, and `area` where it applies.
 */
export interface ListFilters {
  accounts?: string[]
  area?: LibraryArea
  order?: ListOrder
  kind?: MediaKind
  flag?: MediaFlag
  favorite?: boolean
  from?: string
  until?: string
  inIcloud?: boolean
}

/** The items a change or a download is about (`POST /library/remove`, `restore`, `purge`, `downloads/estimate`). */
export interface IdList {
  ids: readonly string[]
}

/** `POST /library/downloads`: an archive of items. */
export interface DownloadRequest extends IdList {
  /** `original` (default) or `web`. */
  variant?: ArchiveVariant
  /** With the Live Photo videos (default true). */
  liveVideos?: boolean
}

/** `POST /library/empty-trash`: only these accounts' trash; without it, every account the user may clear. */
export interface EmptyTrashRequest {
  accounts?: readonly string[]
}

/** `POST /library/remove`: what went to the trash. */
export interface RemoveResult {
  removed: number
  /** Of those, how many were kept only in the vault (no longer in iCloud). */
  vaultOnly: number
}

/** Which files an archive of several items holds: the originals, or the web versions. */
export type ArchiveVariant = 'original' | 'web'

/** `POST /library/downloads/estimate`: the bytes of each kind of archive. */
export interface DownloadEstimate {
  count: number
  web: number
  original: number
  /** What including the Live Photo videos adds. */
  liveVideos: number
}

/** `POST /library/downloads`: where to fetch the archive (a short-lived URL). */
export interface DownloadTicket {
  url: string
  filename: string
  expiresAt: string
}
