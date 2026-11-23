import { useMemo } from 'react'

import { useAccounts } from '@/api/queries'
import type { AccountSummary } from '@/api/types'

/** The accounts the user sees, by id (for an album's account mark and name). */
export function useAccountMap(): ReadonlyMap<string, AccountSummary> {
  const accounts = useAccounts().data?.items
  return useMemo(() => new Map((accounts ?? []).map((a) => [a.id, a])), [accounts])
}
