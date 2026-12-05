/**
 * A search as the search page keeps it in its address: the words and the
 * filters. The address uses an inclusive "to" day, as people read a date
 * range; the list it becomes uses the list's exclusive `until`.
 */
import type { MediaType } from '@/api/types'
import { listSource, type ListSource } from '@/features/library/list-source'

export type LocationFilter = 'any' | 'with' | 'without'
export type StorageFilter = 'all' | 'vault' | 'icloud'

/**
 * What is searched (docs/api/library.md, "Search scope"): everything
 * (default), the library's photos, the photos of shared albums, or files.
 */
export type SearchTab = 'all' | 'photos' | 'shared' | 'files'

export interface SearchState {
  scope: SearchTab
  q: string
  /** Capture days, `YYYY-MM-DD`, both inclusive; empty when open. */
  from: string
  to: string
  media: MediaType[]
  accounts: string[]
  favorite: boolean
  location: LocationFilter
  place: string
  storage: StorageFilter
  camera: string
  album: string
  source: string
  /** A person's id (from iCloud): the photos showing them. */
  person: string
}

export const emptySearch: SearchState = {
  scope: 'all',
  q: '',
  from: '',
  to: '',
  media: [],
  accounts: [],
  favorite: false,
  location: 'any',
  place: '',
  storage: 'all',
  camera: '',
  album: '',
  source: '',
  person: '',
}

const mediaOrder: readonly MediaType[] = ['photo', 'video', 'live', 'screenshot']
const day = /^\d{4}-\d{2}-\d{2}$/

const list = (text: string | null) => (text ?? '').split(',').filter(Boolean)

/** The search in an address's query (unknown or malformed values are ignored). */
export function readSearch(params: URLSearchParams): SearchState {
  const from = params.get('from') ?? ''
  const to = params.get('to') ?? ''
  const location = params.get('hasLocation')
  const storage = params.get('inIcloud')
  const scope = params.get('scope')
  return {
    scope: scope === 'photos' || scope === 'shared' || scope === 'files' ? scope : 'all',
    q: params.get('q') ?? '',
    from: day.test(from) ? from : '',
    to: day.test(to) ? to : '',
    media: mediaOrder.filter((m) => list(params.get('media')).includes(m)),
    accounts: [...new Set(list(params.get('accounts')))].sort(),
    favorite: params.get('favorite') === 'true',
    location: location === 'true' ? 'with' : location === 'false' ? 'without' : 'any',
    place: location === 'false' ? '' : (params.get('place') ?? ''),
    storage: storage === 'false' ? 'vault' : storage === 'true' ? 'icloud' : 'all',
    camera: params.get('camera') ?? '',
    album: params.get('album') ?? '',
    source: params.get('annotationSource') ?? '',
    person: params.get('person') ?? '',
  }
}

/** The address's query for a search: only what is set, in a stable order. */
export function writeSearch(state: SearchState): URLSearchParams {
  const params = new URLSearchParams()
  const set = (name: string, value: string) => {
    if (value) params.set(name, value)
  }
  set('q', state.q.trim())
  set('from', state.from)
  set('to', state.to)
  set('media', mediaOrder.filter((m) => state.media.includes(m)).join(','))
  set('accounts', [...state.accounts].sort().join(','))
  if (state.favorite) params.set('favorite', 'true')
  if (state.location !== 'any') params.set('hasLocation', String(state.location === 'with'))
  if (state.location !== 'without') set('place', state.place.trim())
  if (state.storage !== 'all') params.set('inIcloud', String(state.storage === 'icloud'))
  set('camera', state.camera)
  set('album', state.album)
  set('annotationSource', state.source)
  set('person', state.person)
  if (state.scope !== 'all') params.set('scope', state.scope)
  return params
}

/** The filters that only photos have: choosing one searches photos only. */
export function photoFilters(state: SearchState): boolean {
  return (
    state.media.length > 0 ||
    state.favorite ||
    state.location !== 'any' ||
    !!state.place ||
    state.storage !== 'all' ||
    !!state.camera ||
    !!state.album ||
    !!state.source ||
    !!state.person
  )
}

/**
 * The filters the photos of shared albums do not have (favourites, places,
 * cameras, albums, integrations, people): choosing one searches the
 * library's photos only. Dates, types, accounts and storage apply to both.
 */
export function libraryFilters(state: SearchState): boolean {
  return (
    state.favorite ||
    state.location !== 'any' ||
    !!state.place ||
    !!state.camera ||
    !!state.album ||
    !!state.source ||
    !!state.person
  )
}

/** The same search without the filters shared albums' photos do not have. */
export function withoutLibraryFilters(state: SearchState): SearchState {
  return {
    ...state,
    favorite: false,
    location: 'any',
    place: '',
    camera: '',
    album: '',
    source: '',
    person: '',
  }
}

/** The same search without the filters only photos have (for all, or files). */
export function withoutPhotoFilters(state: SearchState): SearchState {
  return {
    ...state,
    media: [],
    favorite: false,
    location: 'any',
    place: '',
    storage: 'all',
    camera: '',
    album: '',
    source: '',
    person: '',
  }
}

/** The day after a `YYYY-MM-DD` day. */
export function nextDay(text: string): string {
  const date = new Date(`${text}T00:00:00Z`)
  date.setUTCDate(date.getUTCDate() + 1)
  return date.toISOString().slice(0, 10)
}

/** Whether there is anything to search for: words or a filter. */
export function isSearching(state: SearchState): boolean {
  return writeSearch({ ...state, scope: 'all' }).toString() !== ''
}

/** How many filters are set (the words are not a filter). */
export function filterCount(state: SearchState): number {
  return [...writeSearch({ ...state, q: '', scope: 'all' }).keys()].filter((name) => name !== 'to')
    .length
}

/**
 * The search's part in shared albums (docs/api/shared-albums.md, "Search"):
 * the words, dates, types, accounts and storage, by capture time.
 */
export function sharedSource(state: SearchState): ListSource {
  return listSource({
    q: state.q.trim(),
    from: state.from,
    until: state.to ? nextDay(state.to) : undefined,
    media: mediaOrder.filter((m) => state.media.includes(m)).join(','),
    accounts: state.accounts,
    inIcloud: state.storage === 'all' ? undefined : state.storage === 'icloud',
    sharedAlbums: true,
  })
}

/** One shared album's part of a search: the same filters, in that album. */
export function sharedAlbumSearch(state: SearchState, id: string): ListSource {
  const { sharedAlbums: _, ...params } = sharedSource(state).params
  return listSource({ ...params, sharedAlbum: id, order: 'taken' })
}

/**
 * The list a search reads (docs/api/albums.md): newest first by capture
 * time, also with an album filter (`order=taken`), `until` the day after
 * the inclusive "to".
 */
export function searchSource(state: SearchState): ListSource {
  return listSource({
    q: state.q.trim(),
    from: state.from,
    until: state.to ? nextDay(state.to) : undefined,
    media: mediaOrder.filter((m) => state.media.includes(m)).join(','),
    accounts: state.accounts,
    favorite: state.favorite ? true : undefined,
    hasLocation: state.location === 'any' ? undefined : state.location === 'with',
    place: state.location === 'without' ? undefined : state.place.trim(),
    inIcloud: state.storage === 'all' ? undefined : state.storage === 'icloud',
    camera: state.camera,
    album: state.album,
    order: state.album ? 'taken' : undefined,
    annotationSource: state.source,
    person: state.person,
  })
}
