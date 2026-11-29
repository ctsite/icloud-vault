/**
 * Albums, counts, search and the hidden photos (docs/api/albums.md). The
 * items of an album or a search come from the list endpoints
 * (src/api/library.ts) with the parameters of their list source.
 */
import { keepPreviousData, useMutation, useQuery, useQueryClient } from '@tanstack/react-query'

import { apiRequest, setCsrfToken, type RequestOptions } from './client'
import { libraryKeys } from './library'
import { queryKeys } from './queries'
import type {
  AlbumList,
  AlbumSummary,
  LibraryCounts,
  ListFacets,
  PeopleList,
  Person,
  SearchOptions,
  SearchSuggestions,
  Confirmation,
  Session,
} from './types'

import { sourceKey, type ListSource } from '@/features/library/list-source'

function accountsQuery(accounts: readonly string[] | undefined, extra?: Record<string, string>) {
  const params = new URLSearchParams(extra)
  if (accounts?.length) params.set('accounts', [...accounts].sort().join(','))
  const text = params.toString()
  return text ? `?${text}` : ''
}

const accountsKey = (accounts: readonly string[] | undefined) =>
  accounts?.length ? [...accounts].sort().join(',') : 'all'

/** Under the library's key, so `library.changed` reloads them with the lists. */
export const albumKeys = {
  list: (accounts?: readonly string[]) =>
    [...libraryKeys.all, 'albums', accountsKey(accounts)] as const,
  counts: (accounts?: readonly string[]) =>
    [...libraryKeys.all, 'counts', accountsKey(accounts)] as const,
  facets: (source: ListSource) => [...libraryKeys.all, 'facets', sourceKey(source)] as const,
  suggestions: (q: string, accounts?: readonly string[]) =>
    [...libraryKeys.all, 'suggestions', q, accountsKey(accounts)] as const,
  options: (accounts?: readonly string[]) =>
    [...libraryKeys.all, 'search-options', accountsKey(accounts)] as const,
  people: (accounts?: readonly string[]) =>
    [...libraryKeys.all, 'people', accountsKey(accounts)] as const,
  person: (id: string) => [...libraryKeys.all, 'person', id] as const,
}

export const albumsApi = {
  list: (accounts?: readonly string[], options?: RequestOptions) =>
    apiRequest<AlbumList>('GET', `/albums${accountsQuery(accounts)}`, undefined, options),
  get: (id: string, options?: RequestOptions) =>
    apiRequest<AlbumSummary>('GET', `/albums/${encodeURIComponent(id)}`, undefined, options),
  counts: (accounts?: readonly string[], options?: RequestOptions) =>
    apiRequest<LibraryCounts>(
      'GET',
      `/library/counts${accountsQuery(accounts)}`,
      undefined,
      options,
    ),
  facets: (source: ListSource, options?: RequestOptions) => {
    const text = new URLSearchParams(source.params).toString()
    return apiRequest<ListFacets>(
      'GET',
      `/library/facets${text ? `?${text}` : ''}`,
      undefined,
      options,
    )
  },
  suggestions: (q: string, accounts?: readonly string[], options?: RequestOptions) =>
    apiRequest<SearchSuggestions>(
      'GET',
      `/search/suggestions${accountsQuery(accounts, { q })}`,
      undefined,
      options,
    ),
  /** The named people of the accounts, from iCloud (docs/api/albums.md, "People"). */
  people: (accounts?: readonly string[], options?: RequestOptions) =>
    apiRequest<PeopleList>('GET', `/people${accountsQuery(accounts)}`, undefined, options),
  person: (id: string, options?: RequestOptions) =>
    apiRequest<Person>('GET', `/people/${encodeURIComponent(id)}`, undefined, options),
  options: (accounts?: readonly string[], options?: RequestOptions) =>
    apiRequest<SearchOptions>(
      'GET',
      `/search/options${accountsQuery(accounts)}`,
      undefined,
      options,
    ),
  /**
   * Confirms the password again, or a passkey (docs/api/passkeys.md): opens
   * the hidden photos for 15 minutes.
   */
  elevate: async (proof: string | Confirmation) => {
    const body = typeof proof === 'string' ? { password: proof } : proof
    const session = await apiRequest<Session>('POST', '/session/elevate', body)
    // The server renews the session, and with it the CSRF token.
    setCsrfToken(session.csrfToken)
    return session
  },
}

export function useAlbums(accounts?: readonly string[]) {
  return useQuery({
    queryKey: albumKeys.list(accounts),
    queryFn: ({ signal }) => albumsApi.list(accounts, { signal }),
  })
}

export function usePeople(accounts?: readonly string[]) {
  return useQuery({
    queryKey: albumKeys.people(accounts),
    queryFn: ({ signal }) => albumsApi.people(accounts, { signal }),
  })
}

/** A person by id (the search's person filter names them). */
export function usePerson(id: string) {
  return useQuery({
    queryKey: albumKeys.person(id),
    queryFn: ({ signal }) => albumsApi.person(id, { signal }),
    enabled: !!id,
  })
}

export function useLibraryCounts(accounts?: readonly string[]) {
  return useQuery({
    queryKey: albumKeys.counts(accounts),
    queryFn: ({ signal }) => albumsApi.counts(accounts, { signal }),
  })
}

export function useFacets(source: ListSource, enabled = true) {
  return useQuery({
    queryKey: albumKeys.facets(source),
    queryFn: ({ signal }) => albumsApi.facets(source, { signal }),
    enabled,
    placeholderData: keepPreviousData,
  })
}

export function useSuggestions(q: string, accounts?: readonly string[]) {
  const text = q.trim()
  return useQuery({
    queryKey: albumKeys.suggestions(text, accounts),
    queryFn: ({ signal }) => albumsApi.suggestions(text, accounts, { signal }),
    enabled: text.length > 0,
    placeholderData: keepPreviousData,
    staleTime: 60_000,
  })
}

export function useSearchOptions(accounts?: readonly string[]) {
  return useQuery({
    queryKey: albumKeys.options(accounts),
    queryFn: ({ signal }) => albumsApi.options(accounts, { signal }),
    staleTime: 60_000,
  })
}

/** Opens the hidden photos: the session comes back with `elevatedUntil` set. */
export function useElevate() {
  const client = useQueryClient()
  return useMutation({
    mutationFn: (proof: string | Confirmation) => albumsApi.elevate(proof),
    onSuccess: (session) => {
      client.setQueryData(queryKeys.session, session)
    },
  })
}

/** Until when the hidden photos are open (ms), or 0 when they are closed. */
export function elevatedUntil(session: Session | undefined): number {
  const until = session?.elevatedUntil ? Date.parse(session.elevatedUntil) : 0
  return Number.isNaN(until) ? 0 : until
}
