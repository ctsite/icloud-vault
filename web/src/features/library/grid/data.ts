/**
 * The grid's data: a list's day buckets (or its single bucket) and its
 * items fetched in blocks, each block a query under the list's
 * `libraryKeys.pages` key, so a removal or a `library.changed` event
 * reloads them like every other list, and a block that scrolls away before
 * it arrives is cancelled with its observer.
 */
import { useQueries, useQuery, useQueryClient, type QueryClient } from '@tanstack/react-query'
import { useCallback, useMemo } from 'react'

import { libraryApi, libraryKeys } from '@/api/library'
import type { AssetPage, AssetSummary, BucketList } from '@/api/types'

import type { ListSource } from '../list-source'

import { blockBefore, buildBlocks, pageLimit, type Block } from './model'

export interface BlockData {
  items: AssetSummary[]
  /** Continues after the block's last item. */
  next: string | null
}

/** Blocks stay in memory for a while after they scroll away, so going back is instant. */
const blockGcTime = 120_000

export function blockKey(source: ListSource, block: Block) {
  return [...libraryKeys.pages(source), 'block', block.key] as const
}

/** Fetches one block: whole buckets from the first one's start, or a run after the previous run. */
export async function loadBlock(
  client: QueryClient,
  source: ListSource,
  blocks: readonly Block[],
  block: Block,
  signal?: AbortSignal,
): Promise<BlockData> {
  let after = block.after
  if (after === null) {
    const previous = blockBefore(blocks, block)
    if (!previous) return { items: [], next: null }
    const data = await client.query(blockQuery(client, source, blocks, previous))
    if (!data.next) return { items: [], next: null }
    after = data.next
  }
  const options = { signal }
  const head = libraryApi.page(source, { after }, Math.min(pageLimit, block.count), options)
  // A big block: its tail from its end at the same time (keyset paging backwards), the middle after the head.
  const tailCount = Math.min(pageLimit, block.count - pageLimit)
  const tail =
    tailCount > 0 && block.before
      ? libraryApi.page(source, { before: block.before }, tailCount, options)
      : null
  const first: AssetPage = await head
  const items = [...first.items]
  let next = first.next
  const middleEnd = block.count - (tail ? tailCount : 0)
  while (items.length < middleEnd && next) {
    const page = await libraryApi.page(
      source,
      { after: next },
      Math.min(pageLimit, middleEnd - items.length),
      options,
    )
    if (page.items.length === 0) break
    items.push(...page.items)
    next = page.next
  }
  if (tail) {
    const last = await tail
    items.push(...last.items)
    next = last.next
  }
  return { items, next }
}

export function blockQuery(
  client: QueryClient,
  source: ListSource,
  blocks: readonly Block[],
  block: Block,
) {
  return {
    queryKey: blockKey(source, block),
    queryFn: ({ signal }: { signal: AbortSignal }) =>
      loadBlock(client, source, blocks, block, signal),
    gcTime: blockGcTime,
    staleTime: 60_000,
  }
}

/** The list's buckets: by day for a dated list, one bucket for an album in its own order. */
export function useListBuckets(source: ListSource, dated: boolean) {
  return useQuery({
    queryKey: libraryKeys.buckets(source, dated ? 'day' : 'none'),
    queryFn: ({ signal }) => libraryApi.buckets(source, dated ? 'day' : 'none', { signal }),
  })
}

/** The blocks of a list. */
export function useBlocks(buckets: BucketList | undefined, dated: boolean): Block[] {
  return useMemo(() => (buckets ? buildBlocks(buckets.buckets, dated) : []), [buckets, dated])
}

/**
 * Subscribes to the blocks the grid needs now (fetching those not in the
 * cache); re-renders as they arrive. Returns how many are still on the way.
 */
export function useBlockData(
  source: ListSource,
  blocks: readonly Block[],
  wanted: readonly Block[],
): { arrived: number; fetching: number } {
  const client = useQueryClient()
  const combine = useCallback(
    (results: { data?: BlockData; isFetching: boolean }[]) => ({
      arrived: results.filter((result) => result.data).length,
      fetching: results.filter((result) => result.isFetching).length,
    }),
    [],
  )
  return useQueries({
    queries: wanted.map((block) => blockQuery(client, source, blocks, block)),
    combine,
  })
}

/** A block's items if they are in the cache (loaded earlier, maybe not wanted now). */
export function cachedBlock(
  client: QueryClient,
  source: ListSource,
  block: Block,
): BlockData | undefined {
  return client.getQueryData<BlockData>(blockKey(source, block))
}
