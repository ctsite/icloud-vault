/**
 * iCloud's shared albums (docs/api/shared-albums.md): the list, an album,
 * removing one from the vault and deciding what one holds back. Their items
 * come from the list endpoints (src/api/library.ts) with `sharedAlbum` or
 * `sharedAlbums` in the list source.
 */
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'

import { invalidateAccounts } from './accounts'
import { apiRequest, type RequestOptions } from './client'
import { libraryKeys } from './library'
import type {
  SharedAlbumDetail,
  SharedAlbumList,
  SharedHeldResult,
  SharedRemoveResult,
} from './types'

const accountsKey = (accounts: readonly string[] | undefined) =>
  accounts?.length ? [...accounts].sort().join(',') : 'all'

/** Under the library's key, so `library.changed` reloads them with the lists. */
export const sharedAlbumKeys = {
  all: [...libraryKeys.all, 'shared-albums'] as const,
  list: (accounts?: readonly string[]) =>
    [...libraryKeys.all, 'shared-albums', 'list', accountsKey(accounts)] as const,
  detail: (id: string) => [...libraryKeys.all, 'shared-albums', 'detail', id] as const,
}

const path = (id: string, rest = '') => `/shared-albums/${encodeURIComponent(id)}${rest}`

export const sharedAlbumsApi = {
  list: (accounts?: readonly string[], options?: RequestOptions) => {
    const query = accounts?.length ? `?accounts=${[...accounts].sort().join(',')}` : ''
    return apiRequest<SharedAlbumList>('GET', `/shared-albums${query}`, undefined, options)
  },
  get: (id: string, options?: RequestOptions) =>
    apiRequest<SharedAlbumDetail>('GET', path(id), undefined, options),
  /** Every copy the user sees goes to the vault's trash; iCloud is not touched. */
  remove: (id: string) => apiRequest<SharedRemoveResult>('POST', path(id, '/remove')),
  decideHeld: (id: string, decision: 'confirm' | 'keep') =>
    apiRequest<SharedHeldResult>('POST', path(id, `/held/${decision}`)),
}

export function useSharedAlbums(accounts?: readonly string[], enabled = true) {
  return useQuery({
    queryKey: sharedAlbumKeys.list(accounts),
    queryFn: ({ signal }) => sharedAlbumsApi.list(accounts, { signal }),
    enabled,
  })
}

export function useSharedAlbum(id: string) {
  return useQuery({
    queryKey: sharedAlbumKeys.detail(id),
    queryFn: ({ signal }) => sharedAlbumsApi.get(id, { signal }),
    retry: false,
  })
}

/**
 * Removes an album from the vault. Across copies it is not all or
 * nothing: whatever the answer, every list is read again.
 */
export function useRemoveSharedAlbum(id: string) {
  const client = useQueryClient()
  return useMutation({
    mutationFn: () => sharedAlbumsApi.remove(id),
    onSettled: () => {
      void client.invalidateQueries({ queryKey: libraryKeys.all })
      invalidateAccounts(client)
    },
  })
}

/** Lets what an album holds back go to the trash, or keeps it (the album's account's page). */
export function useSharedHeldDecision(accountId: string) {
  const client = useQueryClient()
  return useMutation({
    mutationFn: ({ id, decision }: { id: string; decision: 'confirm' | 'keep' }) =>
      sharedAlbumsApi.decideHeld(id, decision),
    onSettled: () => {
      void client.invalidateQueries({ queryKey: libraryKeys.all })
      invalidateAccounts(client, accountId)
    },
  })
}
