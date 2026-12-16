/**
 * Freeing iCloud storage: calls and queries (docs/api/free-space.md).
 */
import {
  keepPreviousData,
  useInfiniteQuery,
  useMutation,
  useQuery,
  useQueryClient,
  type QueryClient,
  type QueryKey,
} from '@tanstack/react-query'
import { useCallback } from 'react'

import { accountViews } from './accounts'
import { apiRequest, type RequestOptions } from './client'
import { useServerEvent } from './events'
import { refresh } from './refresh'
import type {
  CandidatePage,
  FreeSpaceCriteria,
  FreeSpaceLimits,
  FreeSpacePlan,
  FreeSpaceRun,
  FreeSpaceRunList,
  FreeSpaceSelection,
  StartFreeSpaceRunWith,
} from './types'

import { isActiveRun } from './model/free-space'

export const freeSpaceKeys = {
  all: ['free-space'] as const,
  limits: ['free-space', 'limits'] as const,
  candidates: (accountId: string, criteria: FreeSpaceCriteria) =>
    ['free-space', 'candidates', accountId, criteria] as const,
  runs: ['free-space', 'runs'] as const,
  run: (id: string) => ['free-space', 'run', id] as const,
}

/** The conditions as query parameters (`taken=year&kind=all&largeOnly=false…`). */
export function criteriaQuery(criteria: FreeSpaceCriteria): URLSearchParams {
  const params = new URLSearchParams({
    taken: criteria.taken,
    kind: criteria.kind,
    largeOnly: String(criteria.largeOnly),
    includeFavorites: String(criteria.includeFavorites),
    includeShared: String(criteria.includeShared),
  })
  if (criteria.taken === 'range') {
    if (criteria.from) params.set('from', criteria.from)
    if (criteria.to) params.set('to', criteria.to)
  }
  return params
}

const account = (id: string) => `/accounts/${encodeURIComponent(id)}/free-space`
const run = (id: string) => `/free-space/runs/${encodeURIComponent(id)}`

export const freeSpaceApi = {
  limits: (options?: RequestOptions) =>
    apiRequest<FreeSpaceLimits>('GET', '/free-space/limits', undefined, options),
  candidates: (
    accountId: string,
    criteria: FreeSpaceCriteria,
    cursor: string | null,
    options?: RequestOptions,
  ) => {
    const params = criteriaQuery(criteria)
    params.set('limit', '24')
    if (cursor) params.set('cursor', cursor)
    return apiRequest<CandidatePage>(
      'GET',
      `${account(accountId)}/candidates?${params.toString()}`,
      undefined,
      options,
    )
  },
  dryRun: (accountId: string, selection: FreeSpaceSelection) =>
    apiRequest<FreeSpacePlan>('POST', `${account(accountId)}/dry-run`, { selection }),
  start: (accountId: string, body: StartFreeSpaceRunWith) =>
    apiRequest<FreeSpaceRun>('POST', `${account(accountId)}/runs`, body),
  runs: (options?: RequestOptions) =>
    apiRequest<FreeSpaceRunList>('GET', '/free-space/runs', undefined, options),
  run: (id: string, options?: RequestOptions) =>
    apiRequest<FreeSpaceRun>('GET', run(id), undefined, options),
  cancel: (id: string) => apiRequest<FreeSpaceRun>('POST', `${run(id)}/cancel`),
  stop: (id: string) => apiRequest<FreeSpaceRun>('POST', `${run(id)}/stop`),
  dismiss: (id: string) => apiRequest<undefined>('POST', `${run(id)}/dismiss`),
}

export function useFreeSpaceLimits() {
  return useQuery({
    queryKey: freeSpaceKeys.limits,
    queryFn: ({ signal }) => freeSpaceApi.limits({ signal }),
    staleTime: Infinity,
  })
}

/** The candidates of an account, a page at a time (oldest first). */
export function useCandidates(accountId: string | null, criteria: FreeSpaceCriteria) {
  return useInfiniteQuery({
    queryKey: freeSpaceKeys.candidates(accountId ?? '', criteria),
    queryFn: ({ signal, pageParam }) =>
      freeSpaceApi.candidates(accountId ?? '', criteria, pageParam, { signal }),
    initialPageParam: null as string | null,
    getNextPageParam: (last) => last.next,
    enabled: accountId !== null,
    placeholderData: keepPreviousData,
    // A run elsewhere changes what can be chosen; keep it fresh.
    staleTime: 0,
  })
}

export function useFreeSpaceRuns() {
  return useQuery({
    queryKey: freeSpaceKeys.runs,
    queryFn: ({ signal }) => freeSpaceApi.runs({ signal }),
    staleTime: 0,
  })
}

/** One run; read every few seconds while it is active, as a fallback for the event stream. */
export function useFreeSpaceRun(id: string | null) {
  return useQuery({
    queryKey: freeSpaceKeys.run(id ?? ''),
    queryFn: ({ signal }) => freeSpaceApi.run(id ?? '', { signal }),
    enabled: id !== null,
    staleTime: 0,
    refetchInterval: (query) => {
      const data = query.state.data
      return data && isActiveRun(data) ? 4_000 : false
    },
  })
}

/** Puts a run into the cache wherever it is shown. */
export function applyRun(client: QueryClient, value: FreeSpaceRun) {
  client.setQueryData(freeSpaceKeys.run(value.id), value)
  client.setQueryData<FreeSpaceRunList>(freeSpaceKeys.runs, (list) =>
    list
      ? {
          items: list.items.some((item) => item.id === value.id)
            ? list.items.map((item) => (item.id === value.id ? value : item))
            : [value, ...list.items],
        }
      : list,
  )
}

/** What a run's end changes: the runs, the candidates, the accounts and the vault figures. */
function afterRunViews(accountId: string | undefined): QueryKey[] {
  return [freeSpaceKeys.all, ...accountViews(accountId)]
}

/** After a run ended: everything it changed reloads. */
export function invalidateAfterRun(client: QueryClient, accountId: string | undefined) {
  for (const queryKey of afterRunViews(accountId)) void client.invalidateQueries({ queryKey })
}

/** Follows runs on the event stream while mounted. */
export function useFreeSpaceEvents() {
  const client = useQueryClient()
  const onProgress = useCallback(
    (data: unknown) => {
      const value = (data as { run?: FreeSpaceRun }).run
      if (value) applyRun(client, value)
    },
    [client],
  )
  const onFinished = useCallback(
    (data: unknown) => {
      const accountId = (data as { accountId?: string }).accountId
      refresh(client, ...afterRunViews(accountId))
    },
    [client],
  )
  useServerEvent('free_space.progress', onProgress)
  useServerEvent('free_space.finished', onFinished)
}

export function useDryRun(accountId: string) {
  return useMutation({
    mutationFn: (selection: FreeSpaceSelection) => freeSpaceApi.dryRun(accountId, selection),
  })
}

export function useStartRun(accountId: string) {
  const client = useQueryClient()
  return useMutation({
    mutationFn: (body: StartFreeSpaceRunWith) => freeSpaceApi.start(accountId, body),
    onSuccess: (value) => applyRun(client, value),
  })
}

export function useRunAction(id: string) {
  const client = useQueryClient()
  return useMutation({
    mutationFn: (action: 'cancel' | 'stop') =>
      action === 'cancel' ? freeSpaceApi.cancel(id) : freeSpaceApi.stop(id),
    onSuccess: (value) => {
      applyRun(client, value)
      if (!isActiveRun(value)) invalidateAfterRun(client, value.account.id)
    },
  })
}

export function useDismissRun() {
  const client = useQueryClient()
  return useMutation({
    mutationFn: (id: string) => freeSpaceApi.dismiss(id),
    // At once, so returning to the page does not show the result again.
    onMutate: (id) => {
      client.setQueryData<FreeSpaceRunList>(freeSpaceKeys.runs, (list) =>
        list
          ? {
              items: list.items.map((item) =>
                item.id === id ? { ...item, dismissed: true } : item,
              ),
            }
          : list,
      )
    },
    onSettled: () => void client.invalidateQueries({ queryKey: freeSpaceKeys.runs }),
  })
}
