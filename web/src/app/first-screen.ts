/**
 * Starts what the first page needs before React renders, so the requests
 * run beside the downloads instead of after them: the session at once
 * (alongside the translations and the first page's code), then, once it
 * says someone is signed in, the iCloud accounts (the top bar and most
 * pages read them) and, on the timeline, its buckets. Nothing is kept in
 * the browser's storage: everything lives in the query cache, which forgets
 * it when the user changes (useForgetPreviousUser).
 */
import type { QueryClient } from '@tanstack/react-query'

import { bucketsQuery } from '@/api/library'
import { accountsQuery, sessionQuery } from '@/api/queries'
import type { Session } from '@/api/types'
import { timelineSource } from '@/features/photos/timeline-filter'

interface Prefetch {
  queryKey: readonly unknown[]
  queryFn: (context: { signal: AbortSignal }) => Promise<unknown>
}

/** The queries the first page will ask for, for a signed-in session at `location`. */
export function firstScreenQueries(
  session: Session,
  location: { pathname: string; search: string },
): Prefetch[] {
  if (session.state !== 'authenticated' || session.restriction || !session.user) return []
  const queries: Prefetch[] = [accountsQuery()]
  // The timeline of every account; with `?account=` the page waits for the accounts to check it.
  const filtered = new URLSearchParams(location.search).has('account')
  if (location.pathname === '/' && !filtered)
    queries.push(bucketsQuery(timelineSource(null), 'day'))
  return queries
}

/**
 * How long the boot frame may wait for the first screen's accounts: a
 * quick answer lets the top bar be drawn once, complete; a slow one does
 * not hold the page back (the bar then fills in when they arrive).
 */
export const accountsWait = 300

/** Whether the first screen's accounts are still on their way (once false, it stays false). */
let accountsComing = false
const listeners = new Set<() => void>()

function setAccountsComing(value: boolean): void {
  accountsComing = value
  for (const listener of listeners) listener()
}

export function firstAccountsComing(): boolean {
  return accountsComing
}

export function onFirstAccounts(listener: () => void): () => void {
  listeners.add(listener)
  return () => listeners.delete(listener)
}

export function startFirstScreen(client: QueryClient): void {
  // Failures stay in the cache: the pages show them when they ask.
  const noop = () => undefined
  void client
    .query(sessionQuery())
    .then((session) => {
      for (const query of firstScreenQueries(session, window.location)) {
        const done = client.query(query).catch(noop)
        if (query.queryKey[0] === 'accounts') {
          // The boot frame waits for them a moment, never longer (SessionGate).
          setAccountsComing(true)
          const timer = window.setTimeout(() => setAccountsComing(false), accountsWait)
          void done.then(() => {
            window.clearTimeout(timer)
            setAccountsComing(false)
          })
        }
      }
    })
    .catch(noop)
}
