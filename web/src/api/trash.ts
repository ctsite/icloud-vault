/**
 * Removing photos from the vault and the vault's trash (docs/api/trash.md):
 * remove, restore, clear now, empty the trash, and who may do it.
 */
import { useMutation, useQueryClient } from '@tanstack/react-query'

import { accountKeys } from './accounts'
import { apiRequest } from './client'
import { libraryKeys } from './library'
import { queryKeys, useVaultSummary } from './queries'
import type {
  AccountAccess,
  AccountSummary,
  AssetSummary,
  EmptyTrashRequest,
  IdList,
  PurgeResult,
  RemoveResult,
  RestoreResult,
  Role,
} from './types'

export const trashApi = {
  remove: (ids: readonly string[]) =>
    apiRequest<RemoveResult>('POST', '/library/remove', { ids } satisfies IdList),
  restore: (ids: readonly string[]) =>
    apiRequest<RestoreResult>('POST', '/library/restore', { ids } satisfies IdList),
  purge: (ids: readonly string[]) =>
    apiRequest<PurgeResult>('POST', '/library/purge', { ids } satisfies IdList),
  /** Every account the user may clear, or only those named. */
  empty: (accounts?: readonly string[]) =>
    apiRequest<PurgeResult>(
      'POST',
      '/library/empty-trash',
      (accounts ? { accounts } : {}) satisfies EmptyTrashRequest,
    ),
}

/** A change to the library: every list, the vault figures and the accounts' counts reload. */
function useLibraryChange<T, V>(change: (variables: V) => Promise<T>) {
  const client = useQueryClient()
  return useMutation({
    mutationFn: change,
    onSuccess: () => {
      void client.invalidateQueries({ queryKey: libraryKeys.all })
      void client.invalidateQueries({ queryKey: queryKeys.vault })
      void client.invalidateQueries({ queryKey: accountKeys.all })
    },
  })
}

/** Puts items in the trash (nothing changes in iCloud). */
export function useRemoveFromVault() {
  return useLibraryChange((ids: readonly string[]) => trashApi.remove(ids))
}

/** Brings items back from the trash. */
export function useRestore() {
  return useLibraryChange((ids: readonly string[]) => trashApi.restore(ids))
}

/** Deletes items in the trash from the NAS now. */
export function usePurge() {
  return useLibraryChange((ids: readonly string[]) => trashApi.purge(ids))
}

/** Empties the trash of the accounts the user may clear. */
export function useEmptyTrash() {
  return useLibraryChange((accounts?: readonly string[]) => trashApi.empty(accounts))
}

/** The instance's trash period in days (from the vault summary; 30 until it has loaded). */
export function useTrashDays(): number {
  return useVaultSummary().data?.trashDays ?? 30
}

/**
 * Who may remove an account's photos from the vault, restore them and clear
 * them from the trash: its owner and the super administrator. Pass the
 * user's role too: the super administrator may also be a viewer of an
 * account (`access: 'viewer'`) and may still change it.
 */
export function canRemove(access: AccountAccess | undefined, role?: Role): boolean {
  return access === 'owner' || access === 'all' || (role === 'super_admin' && access !== undefined)
}

/**
 * Whether the user may change all of these items (remove, restore, clear):
 * `allowed`, else how many belong to accounts they only view.
 */
export function changeCheck(
  items: Iterable<Pick<AssetSummary, 'accountId'>>,
  accounts: readonly Pick<AccountSummary, 'id' | 'access'>[] | undefined,
  role: Role,
): { allowed: boolean; refused: number } {
  const access = new Map(accounts?.map((a) => [a.id, a.access]))
  let refused = 0
  for (const item of items) if (!canRemove(access.get(item.accountId), role)) refused += 1
  return { allowed: refused === 0, refused }
}
