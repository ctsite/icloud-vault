/**
 * Removing photos from the vault and the trash (docs/api/trash.md).
 */
import { useMutation, useQueryClient } from '@tanstack/react-query'

import { apiRequest } from './client'
import { libraryKeys } from './library'
import { queryKeys } from './queries'
import type { AccountAccess, RemoveResult, Role } from './types'

export const trashApi = {
  remove: (ids: readonly string[]) => apiRequest<RemoveResult>('POST', '/library/remove', { ids }),
}

/** Puts items in the trash (nothing changes in iCloud). */
export function useRemoveFromVault() {
  const client = useQueryClient()
  return useMutation({
    mutationFn: (ids: readonly string[]) => trashApi.remove(ids),
    onSuccess: () => {
      void client.invalidateQueries({ queryKey: libraryKeys.all })
      void client.invalidateQueries({ queryKey: queryKeys.vault })
    },
  })
}

/**
 * Who may remove an account's photos from the vault: its owner and the super
 * administrator. Give the role too: the super administrator who is also a
 * viewer of the account has `access: 'viewer'`.
 */
export function canRemove(access: AccountAccess | undefined, role?: Role): boolean {
  return access === 'owner' || access === 'all' || (role === 'super_admin' && access !== undefined)
}
