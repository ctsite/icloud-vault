/** The audit log: calls and queries (docs/api/audit.md). */
import { keepPreviousData, useInfiniteQuery } from '@tanstack/react-query'

import { apiRequest, type RequestOptions } from './client'
import type { AuditPage, AuditQuery } from './types'

export const auditKeys = {
  all: ['audit'] as const,
  list: (query: AuditQuery) => ['audit', query] as const,
}

function search(query: AuditQuery): string {
  const params = new URLSearchParams()
  for (const [name, value] of Object.entries(query)) {
    if (value !== undefined && value !== '') params.set(name, String(value))
  }
  const text = params.toString()
  return text ? `?${text}` : ''
}

export const auditApi = {
  list: (query: AuditQuery, options?: RequestOptions) =>
    apiRequest<AuditPage>('GET', `/audit${search(query)}`, undefined, options),
}

/**
 * Pages of the audit log, newest first; `fetchNextPage` loads older entries.
 * `withinMs` limits it to the last so many milliseconds, counted when the
 * first page loads.
 */
export function useAuditLog(query: Omit<AuditQuery, 'before' | 'since'>, withinMs?: number) {
  return useInfiniteQuery({
    queryKey: [...auditKeys.list(query), withinMs ?? null] as const,
    queryFn: ({ pageParam, signal }) =>
      auditApi.list(
        {
          ...query,
          ...(withinMs ? { since: new Date(Date.now() - withinMs).toISOString() } : {}),
          ...(pageParam ? { before: pageParam } : {}),
        },
        { signal },
      ),
    initialPageParam: null as string | null,
    getNextPageParam: (page) => page.nextBefore,
    // A changed filter keeps the list in place until the new one arrives.
    placeholderData: keepPreviousData,
  })
}
