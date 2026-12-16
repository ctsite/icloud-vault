/**
 * iCloud accounts: calls and queries (docs/api/accounts.md). The list for
 * people's own photos is `useAccounts` in queries.ts; administrators manage
 * every account through `useManagedAccounts`.
 */
import {
  useInfiniteQuery,
  useMutation,
  useQuery,
  useQueryClient,
  type QueryClient,
  type QueryKey,
} from '@tanstack/react-query'

import { apiRequest, type RequestOptions } from './client'
import { queryKeys } from './queries'
import type {
  AccountDetail,
  AccountList,
  HealthGroup,
  RecheckResult,
  UnrecoverableList,
  AccountUpdate,
  OwnerPreview,
  RemovalPreview,
  RemovalResult,
  RemoveAccountRequest,
  RetryFailuresResult,
  SyncFailureList,
  SyncProgress,
  SyncRunList,
  ViewerCandidates,
} from './types'

export const accountKeys = {
  all: ['accounts'] as const,
  managed: ['accounts', 'manage'] as const,
  detail: (id: string) => ['accounts', 'detail', id] as const,
  runs: (id: string) => ['accounts', 'runs', id] as const,
  failures: (id: string) => ['accounts', 'failures', id] as const,
  candidates: (id: string) => ['accounts', 'candidates', id] as const,
  /** Under `accounts`: reloaded with the account (`account.updated` after checking again). */
  unrecoverable: (id: string, group: HealthGroup) =>
    ['accounts', 'unrecoverable', id, group] as const,
  /** Outside `accounts`, so reloading accounts does not ask for it again once it is gone. */
  removal: (id: string) => ['account-removal', id] as const,
  ownerPreview: (id: string, userId: string) => ['account-owner-preview', id, userId] as const,
}

function path(id: string, rest = ''): string {
  return `/accounts/${encodeURIComponent(id)}${rest}`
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
  /**
   * Adds a viewer, or changes what one sees: `files` true for the photos and
   * the files, false for the photos only; left out, a new viewer sees the
   * photos only and an existing one keeps what they had.
   */
  addViewer: (id: string, userId: string, files?: boolean) =>
    apiRequest<AccountDetail>(
      'PUT',
      `/accounts/${encodeURIComponent(id)}/viewers/${encodeURIComponent(userId)}`,
      files === undefined ? undefined : { files },
    ),
  removeViewer: (id: string, userId: string) =>
    apiRequest<AccountDetail>(
      'DELETE',
      `/accounts/${encodeURIComponent(id)}/viewers/${encodeURIComponent(userId)}`,
    ),
  viewerCandidates: (id: string, options?: RequestOptions) =>
    apiRequest<ViewerCandidates>('GET', path(id, '/viewer-candidates'), undefined, options),
  update: (id: string, body: AccountUpdate) => apiRequest<AccountDetail>('PATCH', path(id), body),
  /** Without a body the files stay and the answer is `204`; with one it is `200` and what was done. */
  remove: (id: string, body?: RemoveAccountRequest) =>
    apiRequest<RemovalResult | undefined>('DELETE', path(id), body),
  removal: (id: string, options?: RequestOptions) =>
    apiRequest<RemovalPreview>('GET', path(id, '/removal'), undefined, options),
  changeOwner: (id: string, userId: string) =>
    apiRequest<AccountDetail>('PUT', path(id, '/owner'), { userId }),
  decideHeld: (id: string, decision: 'confirm' | 'keep') =>
    apiRequest<AccountDetail>('POST', path(id, `/held/${decision}`)),
  retryFailures: (id: string, ids: string[] | null) =>
    apiRequest<RetryFailuresResult>('POST', path(id, '/failures/retry'), { ids }),
  ownerPreview: (id: string, userId: string, options?: RequestOptions) =>
    apiRequest<OwnerPreview>(
      'GET',
      path(id, `/owner/preview?userId=${encodeURIComponent(userId)}`),
      undefined,
      options,
    ),
  moveFolder: (id: string, folder: string) =>
    apiRequest<AccountDetail>('PUT', path(id, '/folder'), { folder }),
  retryFolderMove: (id: string) => apiRequest<AccountDetail>('POST', path(id, '/folder/retry')),
  dismissFolderMove: (id: string) => apiRequest<undefined>('POST', path(id, '/folder/dismiss')),
  /** The files that can no longer be retrieved from iCloud, a page at a time. */
  unrecoverable: (
    id: string,
    group: HealthGroup,
    cursor: string | null,
    options?: RequestOptions,
  ) => {
    const query = new URLSearchParams({ group })
    if (cursor) query.set('cursor', cursor)
    return apiRequest<UnrecoverableList>(
      'GET',
      path(id, `/backup-health/unrecoverable?${query.toString()}`),
      undefined,
      options,
    )
  },
  /** Checks those files again (both groups), at most about 200 files or 2 GiB a call. */
  recheck: (id: string) => apiRequest<RecheckResult>('POST', path(id, '/backup-health/recheck')),
}

/** Every account, for administrators (to manage, not necessarily to see the photos). */
export function useManagedAccounts(enabled = true) {
  return useQuery({
    queryKey: accountKeys.managed,
    queryFn: ({ signal }) => accountsApi.managed({ signal }),
    enabled,
  })
}

export function useAccountDetail(id: string) {
  return useQuery({
    queryKey: accountKeys.detail(id),
    queryFn: ({ signal }) => accountsApi.detail(id, { signal }),
  })
}

/** The sync history, newest first, a page at a time. */
export function useAccountRuns(id: string) {
  return useInfiniteQuery({
    queryKey: accountKeys.runs(id),
    queryFn: ({ signal, pageParam }) => accountsApi.runs(id, pageParam, { signal }),
    initialPageParam: null as string | null,
    getNextPageParam: (page) => page.next,
  })
}

/** The items that still fail to back up. */
export function useAccountFailures(id: string) {
  return useQuery({
    queryKey: accountKeys.failures(id),
    queryFn: ({ signal }) => accountsApi.failures(id, { signal }),
  })
}

/** The files of a group that can no longer be retrieved from iCloud, a page at a time. */
export function useUnrecoverable(id: string, group: HealthGroup, enabled = true) {
  return useInfiniteQuery({
    queryKey: accountKeys.unrecoverable(id, group),
    queryFn: ({ signal, pageParam }) => accountsApi.unrecoverable(id, group, pageParam, { signal }),
    initialPageParam: null as string | null,
    getNextPageParam: (page) => page.next,
    enabled,
  })
}

/** Checks the files that could not be retrieved again, after they were put back. */
export function useRecheck(id: string) {
  const client = useQueryClient()
  return useMutation({
    mutationFn: () => accountsApi.recheck(id),
    onSuccess: () => invalidateAccounts(client, id),
  })
}

/** Who could be added as a viewer; only asked for while the dialog is open. */
export function useViewerCandidates(id: string, enabled: boolean) {
  return useQuery({
    queryKey: accountKeys.candidates(id),
    queryFn: ({ signal }) => accountsApi.viewerCandidates(id, { signal }),
    enabled,
    staleTime: 0,
  })
}

/** What shows accounts: the lists and pages, the attention dot, the vault's figures. */
export function accountViews(id?: string): QueryKey[] {
  return [
    accountKeys.all,
    queryKeys.attention,
    queryKeys.vault,
    ...(id ? [accountKeys.detail(id)] : []),
  ]
}

/** After a change to an account: everything that shows accounts reloads. */
export function invalidateAccounts(client: QueryClient, id?: string) {
  for (const queryKey of accountViews(id)) void client.invalidateQueries({ queryKey })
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

/** Changes the account's settings (or turns it off and on). */
export function useUpdateAccount(id: string) {
  const client = useQueryClient()
  return useMutation({
    mutationFn: (body: AccountUpdate) => accountsApi.update(id, body),
    onSuccess: (detail) => {
      client.setQueryData(accountKeys.detail(id), detail)
      invalidateAccounts(client, id)
    },
  })
}

/**
 * Removes the account (administrators). Its files stay in the backup folder,
 * unless `erase` with the name typed again deletes those this service wrote.
 */
export function useRemoveAccount(id: string) {
  const client = useQueryClient()
  return useMutation({
    mutationFn: (body: RemoveAccountRequest) => accountsApi.remove(id, body),
    onSuccess: () => {
      client.removeQueries({ queryKey: accountKeys.removal(id) })
      // The account is gone: everything else about accounts reloads, but not
      // its own page, which is left right after (asking for it would be a 404).
      void client.cancelQueries({ queryKey: accountKeys.detail(id) })
      void client.invalidateQueries({
        queryKey: accountKeys.all,
        predicate: (query) => !(query.queryKey[1] === 'detail' && query.queryKey[2] === id),
      })
      void client.invalidateQueries({ queryKey: queryKeys.attention })
      void client.invalidateQueries({ queryKey: queryKeys.vault })
      // Forgotten once the page has moved on.
      setTimeout(() => client.removeQueries({ queryKey: accountKeys.detail(id) }), 0)
    },
  })
}

/** What removing the account would take away; only asked for while the dialog is open. */
export function useRemovalPreview(id: string, enabled: boolean) {
  return useQuery({
    queryKey: accountKeys.removal(id),
    queryFn: ({ signal }) => accountsApi.removal(id, { signal }),
    enabled,
    staleTime: 0,
  })
}

/** Gives the account another owner (administrators); the owner before becomes a viewer. */
export function useOwnerChange(id: string) {
  const client = useQueryClient()
  return useMutation({
    mutationFn: (userId: string) => accountsApi.changeOwner(id, userId),
    onSuccess: (detail) => {
      client.setQueryData(accountKeys.detail(id), detail)
      invalidateAccounts(client, id)
    },
  })
}

/** What giving the account to `userId` would do to its folder (administrators). */
export function useOwnerPreview(id: string, userId: string | null) {
  return useQuery({
    queryKey: accountKeys.ownerPreview(id, userId ?? ''),
    queryFn: ({ signal }) => accountsApi.ownerPreview(id, userId ?? '', { signal }),
    enabled: userId !== null,
    staleTime: 0,
    retry: false,
  })
}

/**
 * The account's folders: moved to another account folder, a failed move
 * tried again, or the notice of the last finished move put away.
 */
export function useFolderMove(id: string) {
  const client = useQueryClient()
  const settled = (detail?: AccountDetail) => {
    if (detail) client.setQueryData(accountKeys.detail(id), detail)
    invalidateAccounts(client, id)
    void client.invalidateQueries({ queryKey: queryKeys.attention })
  }
  return {
    move: useMutation({
      mutationFn: (folder: string) => accountsApi.moveFolder(id, folder),
      onSuccess: settled,
    }),
    retry: useMutation({
      mutationFn: () => accountsApi.retryFolderMove(id),
      onSuccess: settled,
    }),
    dismiss: useMutation({
      mutationFn: () => accountsApi.dismissFolderMove(id),
      onSuccess: () => settled(),
    }),
  }
}

/** Mirror mode: let the held deletions go ahead, or keep those photos. */
export function useHeldDecision(id: string) {
  const client = useQueryClient()
  return useMutation({
    mutationFn: (decision: 'confirm' | 'keep') => accountsApi.decideHeld(id, decision),
    onSuccess: (detail) => {
      client.setQueryData(accountKeys.detail(id), detail)
      invalidateAccounts(client, id)
    },
  })
}

/** Queues failed items again (null: all of them). */
export function useRetryFailures(id: string) {
  const client = useQueryClient()
  return useMutation({
    mutationFn: (ids: string[] | null) => accountsApi.retryFailures(id, ids),
    onSuccess: () => invalidateAccounts(client, id),
  })
}

export function useViewerChange(id: string) {
  const client = useQueryClient()
  return useMutation({
    mutationFn: ({ userId, add, files }: { userId: string; add: boolean; files?: boolean }) =>
      add ? accountsApi.addViewer(id, userId, files) : accountsApi.removeViewer(id, userId),
    onSuccess: (detail) => {
      client.setQueryData(accountKeys.detail(id), detail)
      invalidateAccounts(client, id)
    },
  })
}
