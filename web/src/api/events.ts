/**
 * The event stream (`GET /api/v1/events`, server-sent events) that keeps the
 * website current: notifications, sync progress, and whatever an area adds.
 * `useServerEvents` (in the app shell) holds one connection while signed in;
 * `useServerEvent` lets a page listen to an event by name.
 */
import { useQueryClient, type QueryClient } from '@tanstack/react-query'
import { useEffect } from 'react'

import { applyProgress, invalidateAccounts } from './accounts'
import { queryKeys } from './queries'
import { subscribe, type SseSubscription } from './sse'
import type { SyncProgress } from './types'

type Handler = (data: unknown) => void

const handlers = new Map<string, Set<Handler>>()
let current: SseSubscription | null = null

function dispatch(name: string) {
  return (data: unknown) => {
    for (const handler of handlers.get(name) ?? []) handler(data)
  }
}

/** Listens to an event by name until the returned function is called. */
export function onServerEvent(name: string, handler: Handler): () => void {
  let set = handlers.get(name)
  if (!set) {
    set = new Set()
    handlers.set(name, set)
    current?.on(name, dispatch(name))
  }
  set.add(handler)
  return () => set.delete(handler)
}

/** Listens to an event while the component is mounted. */
export function useServerEvent(name: string, handler: Handler) {
  useEffect(() => onServerEvent(name, handler), [name, handler])
}

function accountId(data: unknown): string | undefined {
  return typeof data === 'object' && data !== null && 'accountId' in data
    ? String(data.accountId)
    : undefined
}

/** What the website does with the core events. */
function coreHandlers(client: QueryClient): [string, Handler][] {
  return [
    ['ready', () => undefined],
    [
      'notification',
      () => {
        void client.invalidateQueries({ queryKey: queryKeys.notificationsAll })
        void client.invalidateQueries({ queryKey: queryKeys.attention })
      },
    ],
    [
      'sync.progress',
      (data) => {
        const id = accountId(data)
        if (!id) return
        const progress = (data as { progress: SyncProgress | null }).progress
        applyProgress(client, id, progress)
      },
    ],
    ['sync.finished', (data) => invalidateAccounts(client, accountId(data))],
    ['account.updated', (data) => invalidateAccounts(client, accountId(data))],
    // The server dropped events: reload everything shown.
    ['lagged', () => void client.invalidateQueries()],
  ]
}

/** Keeps the event stream open while mounted (the signed-in shell). */
export function useServerEvents() {
  const client = useQueryClient()
  useEffect(() => {
    // Unit tests run without EventSource; the website always has it.
    if (typeof EventSource === 'undefined') return undefined
    const removers = coreHandlers(client).map(([name, handler]) => onServerEvent(name, handler))
    let openedBefore = false
    const subscription = subscribe('/events', {
      handlers: Object.fromEntries([...handlers.keys()].map((name) => [name, dispatch(name)])),
      onStateChange: (state) => {
        if (state !== 'open') return
        // The server does not replay what was missed while away: reload what is shown.
        if (openedBefore) void client.invalidateQueries()
        openedBefore = true
      },
    })
    current = subscription
    return () => {
      subscription.close()
      if (current === subscription) current = null
      for (const remove of removers) remove()
    }
  }, [client])
}
