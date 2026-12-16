/**
 * The photo library's lists (docs/api/library.md): buckets for the
 * scrubber and the list's height, pages both ways and around an item.
 */
import { useQuery, useQueryClient } from '@tanstack/react-query'
import { useCallback } from 'react'

import { apiRequest, type RequestOptions } from './client'
import { useServerEvent } from './events'
import { refresh } from './refresh'
import type { AssetPage, BucketList, Granularity } from './types'

import { sourceKey, type ListSource } from '@/features/library/list-source'

export const libraryKeys = {
  all: ['library'] as const,
  buckets: (source: ListSource, granularity: Granularity) =>
    ['library', 'buckets', sourceKey(source), granularity] as const,
  pages: (source: ListSource) => ['library', 'pages', sourceKey(source)] as const,
  around: (source: ListSource, id: string) => ['library', 'around', sourceKey(source), id] as const,
}

/** Where a page starts: from the newest, older than a cursor, newer than one, or around an item. */
export type PageAt =
  | { after?: undefined; before?: undefined; around?: undefined }
  | { after: string }
  | { before: string }
  | { around: string }

function query(source: ListSource, extra: Record<string, string | number | undefined>): string {
  const params = new URLSearchParams(source.params)
  for (const [name, value] of Object.entries(extra)) {
    if (value !== undefined) params.set(name, String(value))
  }
  const text = params.toString()
  return text ? `?${text}` : ''
}

export const libraryApi = {
  buckets: (source: ListSource, granularity: Granularity, options?: RequestOptions) =>
    apiRequest<BucketList>(
      'GET',
      `/library/buckets${query(source, { granularity })}`,
      undefined,
      options,
    ),
  page: (source: ListSource, at: PageAt, limit = 120, options?: RequestOptions) =>
    apiRequest<AssetPage>(
      'GET',
      `/library/assets${query(source, { ...at, limit })}`,
      undefined,
      options,
    ),
}

/** A list's buckets; started early for the timeline (app/first-screen.ts). */
export function bucketsQuery(source: ListSource, granularity: Granularity) {
  return {
    queryKey: libraryKeys.buckets(source, granularity),
    queryFn: ({ signal }: { signal: AbortSignal }) =>
      libraryApi.buckets(source, granularity, { signal }),
  }
}

export function useBuckets(source: ListSource, granularity: Granularity = 'month') {
  return useQuery(bucketsQuery(source, granularity))
}

/** Reloads every list when the library changes (a removal, a restore, a sync). */
export function useLibraryEvents(): void {
  const client = useQueryClient()
  const onChanged = useCallback(() => refresh(client, libraryKeys.all), [client])
  useServerEvent('library.changed', onChanged)
}
