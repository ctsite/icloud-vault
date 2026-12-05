/**
 * One item as the viewer shows it (contract: docs/api/viewer.md): the
 * detail, its files and versions, the renditions a browser can show, and
 * what can be downloaded. Shapes follow the catalog's read API
 * (`crates/icv-catalog/src/query.rs`: `AssetDetail`, `FileSummary`,
 * `DerivativeSummary`, `AlbumRef`; `tokens.rs`: `Annotation`), in camelCase
 * with times as RFC 3339 strings. Fields the catalog does not have are
 * marked "server addition".
 */

import type { AssetSummary, PlaceName } from './library'
import type { SharedAlbumItem } from './shared-albums'

/** Where a record is in iCloud (the catalog's `IcloudState`). */
export type IcloudState = 'present' | 'recently_deleted' | 'gone'

/** Which resource of an item a file is (the catalog's `FileKind`). */
export type FileKind =
  | 'original'
  /** The other half of a RAW + JPEG pair. */
  | 'original_alt'
  | 'live_video'
  /** Full-size rendition; on the item (not the master), the edited version. */
  | 'full'
  | 'large'
  | 'medium'
  | 'thumb'
  /** Full-size video; on the item, the edited video. */
  | 'video_full'
  | 'video_medium'
  | 'video_small'
  | 'live_video_edited'
  | 'sidecar'

/** Download state of a file (the catalog's `FileState`). */
export type FileState =
  'pending' | 'downloading' | 'downloaded' | 'verified' | 'failed' | 'skipped' | 'removed'

/** A file of an item (the catalog's `FileSummary`). */
export interface AssetFile {
  id: string
  kind: FileKind
  /** Owned by the master (original, renditions) rather than the item (edited versions). */
  ofMaster: boolean
  /**
   * `backup`: in the account's backup folder; `shared_albums`: in the
   * account folder's `shared-albums/`; `cache`: renditions only the website uses.
   */
  destination: 'backup' | 'shared_albums' | 'cache'
  uti: string | null
  width: number | null
  height: number | null
  /** Bytes. */
  size: number | null
  state: FileState
  /** Whether the file matched iCloud's checksum; null until checked. */
  checksumOk: boolean | null
  downloadedAt: string | null
  verifiedAt: string | null
  removedFromIcloud: boolean
  /** The file's name as saved. Server addition (the catalog keeps it in the path). */
  name: string | null
  /** Where it is, relative to the account's backup folder (backup files only). Server addition. */
  path: string | null
  /** Downloads this file (an attachment); null while it is not on the NAS. Server addition. */
  url: string | null
}

/** What a derivative is for (the catalog's `Purpose`). */
export type DerivativePurpose = 'thumb' | 'preview' | 'video' | 'poster'

/** A rendition for the website (the catalog's `DerivativeSummary`). */
export interface Derivative {
  id: string
  purpose: DerivativePurpose
  /** Made by Apple (downloaded from iCloud) or here. */
  source: 'apple' | 'local'
  format: string | null
  width: number | null
  height: number | null
  size: number | null
  contentHash: string | null
  ready: boolean
}

/** Metadata read from the file (the catalog's `Exif`). */
export interface Exif {
  cameraMake: string | null
  cameraModel: string | null
  lens: string | null
  /** Millimetres. */
  focalLength: number | null
  focalLength35mm: number | null
  fNumber: number | null
  /** Seconds. */
  exposureTime: number | null
  iso: number | null
  width: number | null
  height: number | null
  durationMs: number | null
  videoCodec: string | null
  frameRate: number | null
}

/** An album the item is in (the catalog's `AlbumRef`). */
export interface AlbumRef {
  id: string
  name: string | null
  /** The folders it is in, outermost first. Server addition. */
  folders: string[]
  /** The album's cover thumbnail (`?w=` as in lists). Server addition. */
  cover: { url: string; widths: number[] } | null
}

/** What an integration wrote about the item (the catalog's `Annotation`). */
export interface Annotation {
  id: string
  /** The writing token's namespace. */
  namespace: string
  /**
   * JSON as written. The website shows the shapes it knows (`labels`,
   * `description`, `faces`, `objects`; docs/api/viewer.md) and any other
   * value as JSON.
   */
  body: unknown
  createdAt: string
  updatedAt: string
  /** The integration's name (its token's name), for the heading. Server addition. */
  source: string
}

/**
 * What a browser can show, each URL carrying the content's hash so it is
 * cached for good. Server addition (the catalog lists derivatives without
 * where they are).
 */
export interface Renditions {
  /** A still as large as the screen needs: `url` with `&w=` set to one of `widths`. Edited version when there is one. */
  preview: { url: string; widths: number[] } | null
  /** A video the browser can play, with Range support (videos). */
  video: { url: string; type: string } | null
  /** The moving part of a Live Photo, playable. */
  liveVideo: { url: string; type: string } | null
  /** A still of the video's first frame (videos). */
  poster: { url: string } | null
}

/** A version of the item to download. */
export type DownloadVariant =
  /** What the browser shows: JPEG for photos, the playable video for videos. */
  | 'web'
  | 'original'
  /** The other half of a RAW + JPEG pair. */
  | 'alternate'
  | 'edited'
  | 'live_video'
  | 'edited_live_video'

/** One entry of the download menu. Server addition. */
export interface DownloadOption {
  variant: DownloadVariant
  /** The file's name, as it will be saved. */
  name: string
  /** Media type. */
  type: string
  /** Bytes, when known before it is made. */
  size: number | null
  /** An attachment. */
  url: string
}

/**
 * A named person in a photo, from iCloud (the website does not recognise
 * faces itself). `box`: their face on the photo as shown, in fractions from
 * its top-left corner; null when iCloud gives no position or the faces were
 * found on another version of the photo (before an edit).
 */
export interface PhotoPerson {
  id: string
  name: string
  box: { x: number; y: number; width: number; height: number } | null
  avatar: string | null
}

/** Everything about one item (`GET /assets/{id}`; the catalog's `AssetDetail`). */
export interface AssetDetail {
  summary: AssetSummary
  addedAt: string | null
  /** The capture time's offset from UTC, in seconds. */
  tzOffset: number | null
  /** The capture time's zone (IANA), when iCloud names it. */
  tzName: string | null
  title: string | null
  description: string | null
  keywords: string[]
  location: { latitude: number; longitude: number; altitude: number | null } | null
  /** Where it was taken, in English, with the country (`placeName.full.en`). */
  place: string | null
  /** Where it was taken, in every language the website has. */
  placeName: PlaceName | null
  /** Edited in Photos: the renditions show the edited version. */
  edited: boolean
  icloudState: IcloudState
  leftIcloudAt: string | null
  trashedAt: string | null
  /** The original file's record. */
  master: {
    filename: string | null
    itemType: string | null
    width: number | null
    height: number | null
  } | null
  files: AssetFile[]
  derivatives: Derivative[]
  exif: Exif | null
  albums: AlbumRef[]
  annotations: Annotation[]
  /** The named people in it, in the order of their faces; left out by a server without people. */
  people?: PhotoPerson[]
  /** The shared album it is in (docs/api/shared-albums.md); null for every other item. */
  sharedAlbum?: SharedAlbumItem | null
  /** Server addition. */
  renditions: Renditions
  /** What can be downloaded, in menu order. Server addition. */
  downloads: DownloadOption[]
  /** Every file of the item in one ZIP archive. Server addition. */
  archive: { url: string; name: string }
}
