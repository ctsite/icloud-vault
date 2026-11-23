/**
 * The photo library as the album site reads it: timeline buckets and pages,
 * the items in a grid, and the conventions every list shares (contract:
 * docs/api/library.md). Shapes follow the catalog's read API
 * (`crates/icv-catalog/src/query.rs`: `AssetSummary`, `Bucket`, `Cursor`,
 * `AssetFilter`); ids and cursors are opaque strings.
 */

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
}

/** Days or months: how a list is grouped for the scrubber and headers. */
export type Granularity = 'day' | 'month'

/** One group of a list (the catalog's `Bucket`). */
export interface Bucket {
  /** `YYYY-MM` for months, `YYYY-MM-DD` for days. */
  key: string
  count: number
  /** Pass as `after` to list the group from its newest item. */
  start: string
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
}

/**
 * Filters every list takes as query parameters (the catalog's
 * `AssetFilter`): `accounts` (comma-separated ids; default every account
 * the user can see), `kind`, `flag`, `favorite`, `from`/`until` (local
 * days, inclusive/exclusive), `inIcloud`, and `area` where it applies.
 */
export interface ListFilters {
  accounts?: string[]
  kind?: MediaKind
  flag?: MediaFlag
  favorite?: boolean
  from?: string
  until?: string
  inIcloud?: boolean
}
