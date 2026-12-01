/**
 * Starts what the first page needs before React renders, so the requests
 * run beside the downloads instead of after them: the session at once
 * (alongside the translations and the first page's code), then, once it
 * says someone is signed in and the frame with its answer (the real top
 * bar) is drawn, the iCloud accounts (the top bar and most pages read
 * them) and, on the timeline, its buckets, whether or not the page's code
 * has arrived. Nothing is kept in the browser's storage: everything lives
 * in the query cache, which forgets it when the user changes
 * (useForgetPreviousUser).
 */
import type { QueryClient } from '@tanstack/react-query'

import { afterNextFrame, pageVisible } from './boot-hold'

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

export function startFirstScreen(client: QueryClient): void {
  // Failures stay in the cache: the pages show them when they ask.
  const noop = () => undefined
  void client
    .query(sessionQuery())
    .then((session) => {
      const queries = firstScreenQueries(session, window.location)
      if (queries.length === 0) return
      // Once the frame with the session's answer is drawn (the top bar comes
      // first), or at once in a hidden tab (it draws no frames).
      const start = () => {
        for (const query of queries) void client.query(query).catch(noop)
      }
      if (pageVisible()) afterNextFrame(start)
      else start()
    })
    .catch(noop)
}
