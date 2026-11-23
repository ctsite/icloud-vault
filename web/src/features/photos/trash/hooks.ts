/**
 * State the trash and the review of what left iCloud keep: the account the
 * list is narrowed to, and what is chosen for the action bar.
 */
import { useMemo, useState } from 'react'

import { useAccounts } from '@/api/queries'
import type { AssetSummary } from '@/api/types'
import { useAccountFilter } from '@/components/shell/account-filter'

/** The account the list is narrowed to (`?account=`), its name, and a way back to all of them. */
export function useListAccount(): {
  accountId: string | null
  name: string | null
  showAll: () => void
} {
  const [accountId, setAccount] = useAccountFilter()
  const name = useAccounts().data?.items.find((a) => a.id === accountId)?.name ?? null
  return { accountId, name, showAll: () => setAccount(null) }
}

/** What a page has chosen for its action bar, by id (whole items: actions check their accounts). */
export interface PageSelection {
  /** Selection mode is on (possibly with nothing chosen yet). */
  active: boolean
  items: ReadonlyMap<string, AssetSummary>
  count: number
  start: () => void
  /** Leaves selection mode, forgetting the choice. */
  exit: () => void
  /** Chooses nothing, staying in selection mode. */
  clear: () => void
  toggle: (item: AssetSummary) => void
}

export function usePageSelection(): PageSelection {
  const [state, setState] = useState<{
    active: boolean
    items: ReadonlyMap<string, AssetSummary>
  }>({ active: false, items: new Map() })
  return useMemo(
    () => ({
      ...state,
      count: state.items.size,
      start: () => setState((s) => ({ ...s, active: true })),
      exit: () => setState({ active: false, items: new Map() }),
      clear: () => setState((s) => ({ ...s, items: new Map() })),
      toggle: (item: AssetSummary) =>
        setState((s) => {
          const items = new Map(s.items)
          if (items.has(item.id)) items.delete(item.id)
          else items.set(item.id, item)
          return { active: true, items }
        }),
    }),
    [state],
  )
}

/** Puts focus on the page's heading (after the action bar it was in is gone). */
export function focusHeading(): void {
  const heading = document.querySelector<HTMLElement>('#main h1')
  if (!heading) return
  if (!heading.hasAttribute('tabindex')) heading.setAttribute('tabindex', '-1')
  heading.focus()
}
