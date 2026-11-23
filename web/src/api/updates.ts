/**
 * About and updates, the upgrade: calls and queries (docs/api/updates.md).
 * The overview's update card reads `useUpdateStatus` and calls
 * `useRemindLater` too.
 */
import { useMutation, useQuery, useQueryClient, type QueryClient } from '@tanstack/react-query'

import { apiRequest, type RequestOptions } from './client'
import { isApiError } from './errors'
import { queryKeys } from './queries'
import type { Upgrade, UpdateStatus, UpgradeLog, UpgradeView } from './types'

export const updateKeys = {
  status: ['updates'] as const,
  upgrade: ['upgrade'] as const,
  log: ['upgrade', 'log'] as const,
}

export const updatesApi = {
  status: (options?: RequestOptions) =>
    apiRequest<UpdateStatus>('GET', '/updates', undefined, options),
  check: () => apiRequest<UpdateStatus>('POST', '/updates/check'),
  skip: (version: string) => apiRequest<UpdateStatus>('POST', '/updates/skip', { version }),
  unskip: () => apiRequest<UpdateStatus>('DELETE', '/updates/skip'),
  remindLater: () => apiRequest<UpdateStatus>('POST', '/updates/remind-later'),
  start: (version: string) => apiRequest<Upgrade>('POST', '/upgrade', { version }),
  upgrade: (options?: RequestOptions) =>
    apiRequest<UpgradeView>('GET', '/upgrade', undefined, options),
  log: (options?: RequestOptions) =>
    apiRequest<UpgradeLog>('GET', '/upgrade/log', undefined, options),
}

/** The update status: versions, the release offered, the install mode and the last upgrade. */
export function useUpdateStatus() {
  return useQuery({
    queryKey: updateKeys.status,
    queryFn: ({ signal }) => updatesApi.status({ signal }),
  })
}

function statusChanged(client: QueryClient, status: UpdateStatus) {
  client.setQueryData(updateKeys.status, status)
  // The navigation's dot follows `remind`.
  void client.invalidateQueries({ queryKey: queryKeys.attention })
}

export function useCheckNow() {
  const client = useQueryClient()
  return useMutation({
    mutationFn: () => updatesApi.check(),
    onSuccess: (status) => statusChanged(client, status),
  })
}

export function useSkipVersion() {
  const client = useQueryClient()
  return useMutation({
    mutationFn: (version: string | null) =>
      version ? updatesApi.skip(version) : updatesApi.unskip(),
    onSuccess: (status) => statusChanged(client, status),
  })
}

export function useRemindLater() {
  const client = useQueryClient()
  return useMutation({
    mutationFn: () => updatesApi.remindLater(),
    onSuccess: (status) => statusChanged(client, status),
  })
}

export function useStartUpgrade() {
  const client = useQueryClient()
  return useMutation({
    mutationFn: (version: string) => updatesApi.start(version),
    onSuccess: (upgrade) => {
      client.setQueryData<UpgradeView>(updateKeys.upgrade, { upgrade })
      void client.invalidateQueries({ queryKey: updateKeys.status })
    },
  })
}

/** How often the upgrade page asks while an upgrade runs (also while the server is away). */
export const upgradePollMs = 3000

/**
 * The latest upgrade. While one runs it is asked for every 3 seconds, also
 * while the server restarts and every request fails; no retries in between.
 */
export function useUpgrade() {
  return useQuery({
    queryKey: updateKeys.upgrade,
    queryFn: ({ signal }) => updatesApi.upgrade({ signal }),
    retry: false,
    staleTime: 0,
    refetchOnWindowFocus: false,
    refetchIntervalInBackground: true,
    refetchInterval: (query) => {
      const known = query.state.data?.upgrade
      if (known?.state === 'running') return upgradePollMs
      // Unreachable before anything was known: keep trying too.
      if (!known && isApiError(query.state.error) && query.state.error.status === 0) {
        return upgradePollMs
      }
      return false
    },
  })
}

export function useUpgradeLog(enabled: boolean) {
  return useQuery({
    queryKey: updateKeys.log,
    queryFn: ({ signal }) => updatesApi.log({ signal }),
    enabled,
  })
}
