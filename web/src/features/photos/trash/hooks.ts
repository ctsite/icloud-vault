/**
 * What the trash and the review of what left iCloud share: the account the
 * list is narrowed to, and where focus goes when an action bar is gone.
 */
import { useAccounts } from '@/api/queries'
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

/** Puts focus on the page's heading (after the action bar it was in is gone). */
export function focusHeading(): void {
  const heading = document.querySelector<HTMLElement>('#main h1')
  if (!heading) return
  if (!heading.hasAttribute('tabindex')) heading.setAttribute('tabindex', '-1')
  heading.focus()
}

/**
 * Turns selection mode on from the page's "Select" button (which then goes
 * away) and puts focus on the grid's current photo, where choosing begins.
 */
export function startSelecting(start: () => void, gridLabel: string): void {
  start()
  window.requestAnimationFrame(() => {
    const grid = [...document.querySelectorAll<HTMLElement>('section[aria-label]')].find(
      (section) => section.getAttribute('aria-label') === gridLabel,
    )
    grid?.querySelector<HTMLElement>('[data-index][tabindex="0"]')?.focus()
  })
}
