/**
 * Albums, folders, shared libraries, smart albums and search, as the album
 * site reads them (contract: docs/api/albums.md). Shapes follow the
 * catalog's read API (`crates/icv-catalog/src/query.rs`: `AlbumSummary`,
 * `Counts`, `SearchQuery`; `model.rs`: `SmartAlbum`). The items of an album
 * or a search come from the same list endpoints as every grid
 * (docs/api/library.md), with the parameters below.
 */

import type { PlaceName } from './library'

/** A thumbnail to show for an album or a shared library: one of its items. */
export interface AlbumCover {
  /** The item's id. */
  id: string
  /** As on `AssetSummary`: `url` with `?w=` set to one of `widths`. */
  thumb: { url: string; widths: number[] } | null
  /** The thumbnail's dominant colour, for the placeholder. */
  color: string
}

/** An album or a folder (the catalog's `AlbumSummary`). */
export interface AlbumSummary {
  id: string
  accountId: string
  /** As in iCloud; null when iCloud gave none. */
  name: string | null
  kind: 'album' | 'folder'
  /** The folder it is in; null at the top. */
  parentId: string | null
  /** iCloud's order among its siblings. */
  position: number
  /** Photos and videos in it that the user sees (not hidden, not in the trash). 0 for a folder. */
  count: number
  /**
   * The album's cover (iCloud's key photo, else its first item); empty for an
   * empty album and for a folder (the website shows its albums' covers).
   * Server addition: the catalog gives the cover's id only.
   */
  covers: AlbumCover[]
  /** The first and last capture day of its items (`YYYY-MM-DD`); null when empty. Server addition. */
  firstDay: string | null
  lastDay: string | null
}

/**
 * An iCloud Shared Library, as one account sees it (the catalog's library
 * of kind `shared`). Server addition: the catalog has the library, not this
 * summary.
 */
export interface SharedLibrarySummary {
  id: string
  /** The accounts the user sees it through (one today; one per member once libraries are shared). */
  accountIds: string[]
  /** A name, when the server knows one; the website shows a generic name otherwise. */
  name: string | null
  count: number
  /** When its newest item was added (ISO); null when empty. */
  lastAddedAt: string | null
  /** Its newest items, up to five. */
  covers: AlbumCover[]
}

/** `GET /albums`: albums and folders in iCloud's order, and the shared libraries. */
export interface AlbumList {
  albums: AlbumSummary[]
  sharedLibraries: SharedLibrarySummary[]
}

/** The catalog's `SmartAlbum`, by its serialised name. */
export type SmartAlbumKind =
  | 'favorites'
  | 'videos'
  | 'live_photos'
  | 'selfies'
  | 'portraits'
  | 'screenshots'
  | 'panoramas'
  | 'slow_motion'
  | 'time_lapse'
  | 'bursts'
  | 'raw'

/** `GET /library/counts`: the size of each area and smart album (the catalog's `Counts`). */
export interface LibraryCounts {
  library: number
  /** Null unless the password was confirmed in the last 15 minutes. */
  hidden: number | null
  trash: number
  /** Items, of the library and (when open) the hidden area, kept only in the vault. */
  vaultOnly: number
  smart: Record<SmartAlbumKind, number>
}

/** Media types the search filters on, any of them (`media=photo,video`). */
export type MediaType = 'photo' | 'video' | 'live' | 'screenshot'

/** `GET /library/facets`: how many of the list's items are of each media type. Server addition. */
export interface ListFacets {
  /** Items in the list without its `media` filter. */
  total: number
  media: Record<MediaType, number>
}

/** Where an annotation came from: its namespace and the token's name. */
export interface AnnotationSource {
  namespace: string
  name: string
}

/**
 * A named person of a library, from iCloud (`GET /people`, `GET /people/{id}`,
 * the suggestions): the full name, else the name iCloud shows; how many items
 * of the library area show them; their face from iCloud as an avatar, once
 * a sync fetched it. Their items: the lists' `person` filter.
 */
export interface Person {
  id: string
  accountId: string
  name: string
  count: number
  avatar: string | null
}

/** `GET /people`: the named people of the libraries the caller sees, the most shown first. */
export interface PeopleList {
  people: Person[]
}

/** `GET /search/suggestions`: what the typed words could mean, up to five of each. */
export interface SearchSuggestions {
  /** `name` is null for an album iCloud gave no name. */
  albums: {
    id: string
    accountId: string
    name: string | null
    count: number
    cover: AlbumCover | null
  }[]
  keywords: { text: string; count: number }[]
  /** `name` is the place in English; the `place` filter takes it or the name in another language. */
  places: { name: string; count: number; placeName: PlaceName }[]
  cameras: { model: string; count: number }[]
  labels: { name: string; source: AnnotationSource; count: number }[]
  /** Named people, from iCloud, by any form of their names; left out by a server without people. */
  people?: Person[]
  /**
   * Files and folders whose name (or a folder above them) matches every word
   * (addition, docs/api/files.md): `path` names the folders from the
   * drive's top level, its first part the account's name. Empty for those
   * who see no files, and with `scope=photos`; left out by a server without files.
   */
  files?: {
    id: string
    accountId: string
    name: string
    kind: 'folder' | 'file'
    path: string[]
    size: number | null
  }[]
}

/** What a search covers: `?scope=` of the search page and of the suggestions. */
export type SearchScope = 'all' | 'photos' | 'files'

/** `GET /search/options`: the values the filters offer. */
export interface SearchOptions {
  cameras: { model: string; count: number }[]
  sources: (AnnotationSource & { count: number })[]
}
