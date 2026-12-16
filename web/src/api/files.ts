/**
 * Files, the backup of iCloud Drive (docs/api/files.md): the drives, a
 * folder's items a page at a time, an item's details and text, archives,
 * removing from the vault, the trash, what left iCloud, search, and an
 * account's files settings.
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

import { accountKeys } from './accounts'
import { apiRequest, type RequestOptions } from './client'
import { queryKeys, useAccounts } from './queries'
import type {
  FileDetail,
  FileLeftPage,
  FileLocations,
  FilePurgeResult,
  FileRemovePreview,
  FileRemoveResult,
  FileRestoreResult,
  FileSearchPage,
  FileSort,
  FilesEstimate,
  FilesSettings,
  FilesUpdate,
  FileText,
  FileTrashPage,
  FolderPage,
  SortOrder,
  ZipEstimate,
  ZipStart,
} from './types'

export interface FolderOrder {
  sort: FileSort
  order: SortOrder
}

/** The order a sort starts with: names and kinds A to Z, times and sizes newest and largest first. */
export function defaultOrder(sort: FileSort): SortOrder {
  return sort === 'name' || sort === 'kind' ? 'asc' : 'desc'
}

export const filesKeys = {
  all: ['files'] as const,
  locations: ['files', 'locations'] as const,
  folder: (id: string, order: FolderOrder) => ['files', 'folder', id, order] as const,
  folderAll: (id: string) => ['files', 'folder', id] as const,
  item: (id: string) => ['files', 'item', id] as const,
  text: (id: string) => ['files', 'text', id] as const,
  trash: (accounts: readonly string[]) => ['files', 'trash', accounts] as const,
  left: (accounts: readonly string[]) => ['files', 'left', accounts] as const,
  search: (q: string, accounts: readonly string[]) => ['files', 'search', q, accounts] as const,
  /** Under `accounts`, so an account's change reloads them too. */
  settings: (accountId: string) => ['accounts', 'files', accountId] as const,
  estimate: (accountId: string) => ['files-estimate', accountId] as const,
}

function query(params: Record<string, string | number | null | undefined>): string {
  const search = new URLSearchParams()
  for (const [key, value] of Object.entries(params)) {
    if (value !== null && value !== undefined && value !== '') search.set(key, String(value))
  }
  const text = search.toString()
  return text ? `?${text}` : ''
}

const item = (id: string, rest = '') => `/files/items/${encodeURIComponent(id)}${rest}`

export const filesApi = {
  locations: (options?: RequestOptions) =>
    apiRequest<FileLocations>('GET', '/files/locations', undefined, options),
  folder: (id: string, order: FolderOrder, after: string | null, options?: RequestOptions) =>
    apiRequest<FolderPage>(
      'GET',
      `/files/folders/${encodeURIComponent(id)}${query({ sort: order.sort, order: order.order, after })}`,
      undefined,
      options,
    ),
  item: (id: string, options?: RequestOptions) =>
    apiRequest<FileDetail>('GET', item(id), undefined, options),
  text: (url: string, options?: RequestOptions) =>
    apiRequest<FileText>('GET', url.replace(/^\/api\/v1/, ''), undefined, options),
  zipEstimate: (ids: readonly string[]) =>
    apiRequest<ZipEstimate>('POST', '/files/zip/estimate', { ids }),
  zip: (ids: readonly string[], confirm: boolean) =>
    apiRequest<ZipStart>('POST', '/files/zip', confirm ? { ids, confirm } : { ids }),
  removePreview: (ids: readonly string[]) =>
    apiRequest<FileRemovePreview>('POST', '/files/remove/preview', { ids }),
  remove: (ids: readonly string[]) =>
    apiRequest<FileRemoveResult>('POST', '/files/remove', { ids }),
  trash: (accounts: readonly string[], after: string | null, options?: RequestOptions) =>
    apiRequest<FileTrashPage>(
      'GET',
      `/files/trash${query({ accounts: accounts.join(','), after })}`,
      undefined,
      options,
    ),
  restore: (ids: readonly string[]) =>
    apiRequest<FileRestoreResult>('POST', '/files/trash/restore', { ids }),
  purge: (ids: readonly string[]) =>
    apiRequest<FilePurgeResult>('POST', '/files/trash/purge', { ids }),
  /** Every account the user may clear, or only those named. */
  empty: (accounts?: readonly string[]) =>
    apiRequest<FilePurgeResult>('POST', '/files/trash/empty', accounts ? { accounts } : {}),
  left: (accounts: readonly string[], after: string | null, options?: RequestOptions) =>
    apiRequest<FileLeftPage>(
      'GET',
      `/files/left-icloud${query({ accounts: accounts.join(','), days: 30, after })}`,
      undefined,
      options,
    ),
  search: (
    q: string,
    accounts: readonly string[],
    after: string | null,
    limit: number,
    options?: RequestOptions,
  ) =>
    apiRequest<FileSearchPage>(
      'GET',
      `/files/search${query({ q, accounts: accounts.join(','), after, limit })}`,
      undefined,
      options,
    ),
  settings: (accountId: string, options?: RequestOptions) =>
    apiRequest<FilesSettings>(
      'GET',
      `/accounts/${encodeURIComponent(accountId)}/files`,
      undefined,
      options,
    ),
  updateSettings: (accountId: string, body: FilesUpdate) =>
    apiRequest<FilesSettings>('PUT', `/accounts/${encodeURIComponent(accountId)}/files`, body),
  /** Mirror mode's held files: to the trash (`confirm`), or kept (`keep`). */
  held: (accountId: string, decision: 'confirm' | 'keep') =>
    apiRequest<FilesSettings>(
      'POST',
      `/accounts/${encodeURIComponent(accountId)}/files/held/${decision}`,
    ),
  estimate: (accountId: string, options?: RequestOptions) =>
    apiRequest<FilesEstimate>(
      'GET',
      `/accounts/${encodeURIComponent(accountId)}/files/estimate`,
      undefined,
      options,
    ),
}

/** The content of an item, as an attachment. */
export function fileContentUrl(id: string): string {
  return `/api/v1${item(id, '/content')}`
}

/** What shows files: the pages, the vault figures and the accounts. */
export const filesViews: QueryKey[] = [filesKeys.all, queryKeys.vault, accountKeys.all]

/** Everything about files shown anywhere reloads. */
export function invalidateFiles(client: QueryClient) {
  for (const queryKey of filesViews) void client.invalidateQueries({ queryKey })
}

/**
 * Whether the user sees any account's files (owners always do): Files is in
 * the navigation and search covers files only then.
 */
export function useSeesFiles(): boolean {
  return useAccounts().data?.items.some((account) => account.files != null) ?? false
}

/** The drives the user sees, with the counts of the trash and of what left iCloud. */
export function useFileLocations(enabled = true) {
  return useQuery({
    queryKey: filesKeys.locations,
    queryFn: ({ signal }) => filesApi.locations({ signal }),
    enabled,
  })
}

/** A folder's items, a page (200) at a time. */
export function useFolder(id: string | null, order: FolderOrder) {
  return useInfiniteQuery({
    queryKey: filesKeys.folder(id ?? '', order),
    queryFn: ({ signal, pageParam }) => filesApi.folder(id ?? '', order, pageParam, { signal }),
    initialPageParam: null as string | null,
    getNextPageParam: (last) => last.next,
    enabled: id !== null,
    placeholderData: (previous, previousQuery) =>
      // Keep the rows while the order changes, not while another folder loads.
      previousQuery?.queryKey[2] === id ? previous : undefined,
  })
}

export function useFileItem(id: string | null) {
  return useQuery({
    queryKey: filesKeys.item(id ?? ''),
    queryFn: ({ signal }) => filesApi.item(id ?? '', { signal }),
    enabled: id !== null,
  })
}

/** The first 1 MiB of a text file. */
export function useFileText(id: string, url: string | null) {
  return useQuery({
    queryKey: filesKeys.text(id),
    queryFn: ({ signal }) => filesApi.text(url ?? '', { signal }),
    enabled: url !== null,
    staleTime: 0,
  })
}

export function useFileTrash(accounts: readonly string[]) {
  return useInfiniteQuery({
    queryKey: filesKeys.trash(accounts),
    queryFn: ({ signal, pageParam }) => filesApi.trash(accounts, pageParam, { signal }),
    initialPageParam: null as string | null,
    getNextPageParam: (last) => last.next,
    placeholderData: keepPreviousData,
  })
}

export function useFilesLeft(accounts: readonly string[]) {
  return useInfiniteQuery({
    queryKey: filesKeys.left(accounts),
    queryFn: ({ signal, pageParam }) => filesApi.left(accounts, pageParam, { signal }),
    initialPageParam: null as string | null,
    getNextPageParam: (last) => last.next,
    placeholderData: keepPreviousData,
  })
}

/** Files and folders matching the words, most recently modified first. */
export function useFileSearch(
  q: string,
  accounts: readonly string[],
  enabled: boolean,
  limit = 50,
) {
  return useInfiniteQuery({
    queryKey: [...filesKeys.search(q, accounts), limit],
    queryFn: ({ signal, pageParam }) => filesApi.search(q, accounts, pageParam, limit, { signal }),
    initialPageParam: null as string | null,
    getNextPageParam: (last) => last.next,
    enabled: enabled && q.trim() !== '',
    placeholderData: keepPreviousData,
  })
}

export function useFilesSettings(accountId: string, enabled = true) {
  return useQuery({
    queryKey: filesKeys.settings(accountId),
    queryFn: ({ signal }) => filesApi.settings(accountId, { signal }),
    enabled,
  })
}

/** The drive's top level as iCloud has it now (it asks iCloud: a few seconds). */
export function useFilesEstimate(accountId: string, enabled: boolean) {
  return useQuery({
    queryKey: filesKeys.estimate(accountId),
    queryFn: ({ signal }) => filesApi.estimate(accountId, { signal }),
    enabled,
    staleTime: 5 * 60_000,
    retry: false,
  })
}

export function useUpdateFilesSettings(accountId: string) {
  const client = useQueryClient()
  return useMutation({
    mutationFn: (body: FilesUpdate) => filesApi.updateSettings(accountId, body),
    onSuccess: (settings) => {
      client.setQueryData(filesKeys.settings(accountId), settings)
      invalidateFiles(client)
      void client.invalidateQueries({ queryKey: accountKeys.detail(accountId) })
    },
  })
}

/** Decides on files mirror mode held: they go to the trash, or stay. */
export function useFilesHeld(accountId: string) {
  const client = useQueryClient()
  return useMutation({
    mutationFn: (decision: 'confirm' | 'keep') => filesApi.held(accountId, decision),
    onSuccess: (settings) => {
      client.setQueryData(filesKeys.settings(accountId), settings)
      invalidateFiles(client)
      void client.invalidateQueries({ queryKey: queryKeys.attention })
      void client.invalidateQueries({ queryKey: queryKeys.notificationsAll })
    },
  })
}

function useFilesChange<T, V>(change: (variables: V) => Promise<T>) {
  const client = useQueryClient()
  return useMutation({ mutationFn: change, onSuccess: () => invalidateFiles(client) })
}

/** Puts items in the files' trash (nothing changes in iCloud). */
export function useRemoveFiles() {
  return useFilesChange((ids: readonly string[]) => filesApi.remove(ids))
}

export function useRestoreFiles() {
  return useFilesChange((ids: readonly string[]) => filesApi.restore(ids))
}

export function usePurgeFiles() {
  return useFilesChange((ids: readonly string[]) => filesApi.purge(ids))
}

export function useEmptyFileTrash() {
  return useFilesChange((accounts?: readonly string[]) => filesApi.empty(accounts))
}

/** What removing these items would take: asked when the confirmation opens. */
export function useFileRemovePreview(ids: readonly string[], enabled: boolean) {
  return useQuery({
    queryKey: ['files', 'remove-preview', [...ids].sort()],
    queryFn: () => filesApi.removePreview(ids),
    enabled: enabled && ids.length > 0,
    staleTime: 0,
    retry: false,
  })
}
