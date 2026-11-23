/**
 * iCloud accounts: calls and queries (docs/api/accounts.md). The list for
 * people's own photos is `useAccounts` in queries.ts; administrators manage
 * every account through `useManagedAccounts`.
 */
import { useMutation, useQuery, useQueryClient, type QueryClient } from '@tanstack/react-query'

import { apiRequest, type RequestOptions } from './client'
import { queryKeys } from './queries'
import type {
  AccountDetail,
  AccountList,
  SyncFailureList,
  SyncProgress,
  SyncRunList,
} from './types'

export const accountKeys = {
  all: ['accounts'] as const,
  managed: ['accounts', 'manage'] as const,
  detail: (id: string) => ['accounts', 'detail', id] as const,
  runs: (id: string) => ['accounts', 'runs', id] as const,
  failures: (id: string) => ['accounts', 'failures', id] as const,
}

export const accountsApi = {
  managed: (options?: RequestOptions) =>
    apiRequest<AccountList>('GET', '/accounts?scope=manage', undefined, options),
  detail: (id: string, options?: RequestOptions) =>
    apiRequest<AccountDetail>('GET', `/accounts/${encodeURIComponent(id)}`, undefined, options),
  runs: (id: string, before: string | null, options?: RequestOptions) =>
    apiRequest<SyncRunList>(
      'GET',
      `/accounts/${encodeURIComponent(id)}/runs${before ? `?before=${encodeURIComponent(before)}` : ''}`,
      undefined,
      options,
    ),
  failures: (id: string, options?: RequestOptions) =>
    apiRequest<SyncFailureList>(
      'GET',
      `/accounts/${encodeURIComponent(id)}/failures`,
      undefined,
      options,
    ),
  startSync: (id: string) =>
    apiRequest<SyncProgress>('POST', `/accounts/${encodeURIComponent(id)}/sync`),
  syncAction: (id: string, action: 'pause' | 'resume' | 'cancel') =>
    apiRequest<SyncProgress | undefined>(
      'POST',
      `/accounts/${encodeURIComponent(id)}/sync/${action}`,
    ),
  addViewer: (id: string, userId: string) =>
    apiRequest<AccountDetail>(
      'PUT',
      `/accounts/${encodeURIComponent(id)}/viewers/${encodeURIComponent(userId)}`,
    ),
  removeViewer: (id: string, userId: string) =>
    apiRequest<AccountDetail>(
      'DELETE',
      `/accounts/${encodeURIComponent(id)}/viewers/${encodeURIComponent(userId)}`,
    ),
}

/** Every account, for administrators (to manage, not necessarily to see the photos). */
export function useManagedAccounts() {
  return useQuery({
    queryKey: accountKeys.managed,
    queryFn: ({ signal }) => accountsApi.managed({ signal }),
  })
}

export function useAccountDetail(id: string) {
  return useQuery({
    queryKey: accountKeys.detail(id),
    queryFn: ({ signal }) => accountsApi.detail(id, { signal }),
  })
}

/** After a change to an account: everything that shows accounts reloads. */
export function invalidateAccounts(client: QueryClient, id?: string) {
  void client.invalidateQueries({ queryKey: accountKeys.all })
  void client.invalidateQueries({ queryKey: queryKeys.attention })
  void client.invalidateQueries({ queryKey: queryKeys.vault })
  if (id) void client.invalidateQueries({ queryKey: accountKeys.detail(id) })
}

/** Puts live progress from the event stream into every cached view of the account. */
export function applyProgress(
  client: QueryClient,
  accountId: string,
  progress: SyncProgress | null,
) {
  client.setQueryData<AccountDetail>(accountKeys.detail(accountId), (detail) =>
    detail ? { ...detail, sync: progress } : detail,
  )
  for (const key of [accountKeys.all, accountKeys.managed]) {
    client.setQueryData<AccountList>(key, (list) =>
      list
        ? {
            items: list.items.map((item) =>
              item.id === accountId ? { ...item, sync: progress } : item,
            ),
          }
        : list,
    )
  }
}

export function useSyncControl(id: string) {
  const client = useQueryClient()
  return useMutation({
    mutationFn: (action: 'start' | 'pause' | 'resume' | 'cancel') =>
      action === 'start' ? accountsApi.startSync(id) : accountsApi.syncAction(id, action),
    onSuccess: () => invalidateAccounts(client, id),
  })
}

export function useViewerChange(id: string) {
  const client = useQueryClient()
  return useMutation({
    mutationFn: ({ userId, add }: { userId: string; add: boolean }) =>
      add ? accountsApi.addViewer(id, userId) : accountsApi.removeViewer(id, userId),
    onSuccess: (detail) => {
      client.setQueryData(accountKeys.detail(id), detail)
      invalidateAccounts(client, id)
    },
  })
}
