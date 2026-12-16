import { hashKey, type QueryClient } from '@tanstack/react-query'

import { forgetRefreshes } from '@/api/refresh'
import type { Session } from '@/api/types'

function userOf(data: unknown): string | null {
  return (data as Session | undefined)?.user?.id ?? null
}

/**
 * Drops every cached answer except the session the moment the session's user
 * goes away or changes (sign-out, an expired session, someone else signing in
 * on the same tab, signing in as someone beginning or ending), as the new
 * session is taken in: before anything is drawn for it, so nobody sees the
 * previous user's accounts, photos or notifications, not even for a frame.
 * Reloads asked for the previous user are dropped too. The first sign-in of
 * a page keeps what is loading (main.tsx starts the first screen early).
 *
 * Returns the function that stops it.
 */
export function forgetPreviousUser(client: QueryClient): () => void {
  const session = hashKey(['session'])
  let shown = userOf(client.getQueryData(['session']))
  return client.getQueryCache().subscribe((event) => {
    if (event.type !== 'updated' || event.query.queryHash !== session) return
    const before = shown
    shown = userOf(event.query.state.data)
    if (before === null || before === shown) return
    forgetRefreshes(client)
    client.removeQueries({ predicate: (query) => query.queryKey[0] !== 'session' })
  })
}
