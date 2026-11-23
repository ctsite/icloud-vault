/**
 * The viewer (docs/api/viewer.md): one item's detail, and the items around
 * it in the list it was opened from.
 */
import { useInfiniteQuery, useQuery, type InfiniteData } from '@tanstack/react-query'

import { apiRequest, type RequestOptions } from './client'
import { libraryApi, libraryKeys, type PageAt } from './library'
import type { AssetDetail, AssetPage } from './types'

import type { ListSource } from '@/features/library/list-source'

export const viewerKeys = {
  /** Under the library's key, so a removal or a sync reloads it with the lists. */
  detail: (id: string) => [...libraryKeys.all, 'asset', id] as const,
}

export const viewerApi = {
  detail: (id: string, options?: RequestOptions) =>
    apiRequest<AssetDetail>('GET', `/assets/${encodeURIComponent(id)}`, undefined, options),
}

export function useAssetDetail(id: string) {
  return useQuery({
    queryKey: viewerKeys.detail(id),
    queryFn: ({ signal }) => viewerApi.detail(id, { signal }),
  })
}

/** Items per page around the item shown. */
export const neighbourPage = 60

/**
 * The list around an item, newest first, loading further pages both ways as
 * the viewer moves. `anchor` is the item the list was first asked around; it
 * stays the same while the viewer moves, so the pages are kept.
 */
export function useNeighbours(source: ListSource, anchor: string) {
  return useInfiniteQuery<
    AssetPage,
    Error,
    InfiniteData<AssetPage, PageAt>,
    ReturnType<typeof libraryKeys.around>,
    PageAt
  >({
    queryKey: libraryKeys.around(source, anchor),
    queryFn: ({ signal, pageParam }) =>
      libraryApi.page(source, pageParam, neighbourPage, { signal }),
    initialPageParam: { around: anchor },
    getNextPageParam: (page) => (page.next ? { after: page.next } : undefined),
    getPreviousPageParam: (page) => (page.prev ? { before: page.prev } : undefined),
  })
}
