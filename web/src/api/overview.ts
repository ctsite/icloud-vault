/** The administration overview: storage and recent activity (docs/api/overview.md). */
import { useQuery } from '@tanstack/react-query'

import { apiRequest } from './client'
import type { ActivityList, StorageSummary } from './types'

export const overviewKeys = {
  storage: ['storage'] as const,
  activity: (limit: number) => ['activity', limit] as const,
}

export function useStorage() {
  return useQuery({
    queryKey: overviewKeys.storage,
    queryFn: ({ signal }) => apiRequest<StorageSummary>('GET', '/storage', undefined, { signal }),
  })
}

export function useActivity(limit = 4) {
  return useQuery({
    queryKey: overviewKeys.activity(limit),
    queryFn: ({ signal }) =>
      apiRequest<ActivityList>('GET', `/activity?limit=${limit}`, undefined, { signal }),
  })
}
