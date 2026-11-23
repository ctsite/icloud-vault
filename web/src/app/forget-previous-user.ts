import { useQueryClient } from '@tanstack/react-query'
import { useEffect, useRef } from 'react'

/**
 * Drops every cached answer except the session when the signed-in user goes
 * away or changes (sign-out, an expired session, someone else signing in on
 * the same tab), so nobody sees the previous user's accounts or notifications.
 * The first sign-in of a page keeps what is loading.
 */
export function useForgetPreviousUser(userId: string | null): void {
  const client = useQueryClient()
  const previous = useRef(userId)
  useEffect(() => {
    const before = previous.current
    previous.current = userId
    if (before === null || before === userId) return
    client.removeQueries({ predicate: (query) => query.queryKey[0] !== 'session' })
  }, [client, userId])
}
