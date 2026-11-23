import { useMemo } from 'react'

import { useAccounts } from '@/api/queries'
import { useAccountFilter } from '@/components/shell/account-filter'
import type { AccountSummary } from '@/api/types'

/** The accounts the user sees, by id (for an album's account mark and name). */
export function useAccountMap(): ReadonlyMap<string, AccountSummary> {
  const accounts = useAccounts().data?.items
  return useMemo(() => new Map((accounts ?? []).map((a) => [a.id, a])), [accounts])
}

/**
 * The account the filter in the address names, when the user sees it; an
 * account they do not see shows them all, as on the timeline.
 */
export function useChosenAccount(): string | null {
  const [account] = useAccountFilter()
  const accounts = useAccounts().data?.items
  if (!account) return null
  // Until the accounts are known, trust the address (it is checked again then).
  return !accounts || accounts.some((a) => a.id === account) ? account : null
}
