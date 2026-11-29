/**
 * What the search field offers and what choosing it does: suggestions in
 * the order they are shown, a suggestion applied to a search, and a recent
 * search in words.
 */
import type { TFunction } from 'i18next'

import type { Language, MediaType, SearchSuggestions } from '@/api/types'
import { formatNumber } from '@/lib/format'
import { placeText } from '@/lib/place'

import { filterCount, readSearch, type SearchState } from './search-state'

export type SearchOption =
  | {
      kind: 'album'
      id: string
      /** Null when iCloud gave the album no name. */
      name: string | null
      count: number
      cover: SearchSuggestions['albums'][number]['cover']
    }
  | {
      kind: 'person'
      id: string
      name: string
      count: number
      /** Their face from iCloud, once a sync fetched it. */
      avatar: string | null
    }
  | { kind: 'keyword'; text: string; count: number }
  | { kind: 'place'; name: string; count: number }
  | { kind: 'camera'; model: string; count: number }
  | { kind: 'label'; name: string; source: string; count: number }
  | { kind: 'recent'; query: string }
  | {
      kind: 'file'
      id: string
      name: string
      /** A folder opens in Files, a file its preview. */
      item: 'folder' | 'file'
      /** The folders from the drive's top level (its first part is the account's name). */
      path: string[]
    }

export type Group =
  'albums' | 'people' | 'keywords' | 'places' | 'cameras' | 'labels' | 'files' | 'recent'

/**
 * The suggestions in the order they are shown and moved through. A place is
 * named in `language` (the website's by default), the name its filter then
 * takes.
 */
export function suggestionGroups(
  suggestions: SearchSuggestions | undefined,
  language?: Language,
): { group: Group; options: SearchOption[] }[] {
  if (!suggestions) return []
  const groups: { group: Group; options: SearchOption[] }[] = [
    {
      group: 'albums',
      options: suggestions.albums.map((a) => ({ kind: 'album' as const, ...a })),
    },
    {
      group: 'people',
      options: (suggestions.people ?? []).map((p) => ({
        kind: 'person' as const,
        id: p.id,
        name: p.name,
        count: p.count,
        avatar: p.avatar,
      })),
    },
    {
      group: 'keywords',
      options: suggestions.keywords.map((k) => ({ kind: 'keyword' as const, ...k })),
    },
    {
      group: 'places',
      options: suggestions.places.map((p) => ({
        kind: 'place' as const,
        name: placeText(p.placeName, 'short', language) ?? p.name,
        count: p.count,
      })),
    },
    {
      group: 'cameras',
      options: suggestions.cameras.map((c) => ({ kind: 'camera' as const, ...c })),
    },
    {
      group: 'labels',
      options: suggestions.labels.map((l) => ({
        kind: 'label' as const,
        name: l.name,
        source: l.source.name,
        count: l.count,
      })),
    },
    {
      group: 'files',
      // Older servers send no files.
      options: (suggestions.files ?? []).map((f) => ({
        kind: 'file' as const,
        id: f.id,
        name: f.name,
        item: f.kind,
        path: f.path,
      })),
    },
  ]
  return groups.filter((g) => g.options.length > 0)
}

/** What choosing a suggestion searches for. */
export function applyOption(state: SearchState, option: SearchOption): SearchState {
  switch (option.kind) {
    case 'album':
      return { ...state, q: '', album: option.id }
    case 'person':
      return { ...state, q: '', person: option.id }
    case 'keyword':
      return { ...state, q: option.text }
    case 'label':
      return { ...state, q: option.name }
    case 'place':
      return {
        ...state,
        q: '',
        place: option.name,
        location: state.location === 'without' ? 'any' : state.location,
      }
    case 'camera':
      return { ...state, q: '', camera: option.model }
    case 'recent':
      return readSearch(new URLSearchParams(option.query))
    case 'file':
      // A file or folder opens; the search stays as it is.
      return state
  }
}

/** A recent search in words: its text, or that it was filters only, and how many filters. */
export function recentLabel(t: TFunction, query: string): { text: string; detail: string } {
  const state = readSearch(new URLSearchParams(query))
  const filters = filterCount(state)
  return {
    text: state.q || t('Filters only'),
    detail: filters
      ? t('{n} filters', {
          count: filters,
          n: formatNumber(filters),
          defaultValue_one: '{n} filter',
        })
      : '',
  }
}

export const mediaTypes: readonly MediaType[] = ['photo', 'video', 'live', 'screenshot']

export function mediaName(t: TFunction, type: MediaType): string {
  switch (type) {
    case 'photo':
      return t('Photos')
    case 'video':
      return t('Videos')
    case 'live':
      return t('Live Photos')
    case 'screenshot':
      return t('Screenshots')
  }
}
