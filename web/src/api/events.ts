/**
 * The event stream (`GET /api/v1/events`, server-sent events) that keeps the
 * website current: notifications, sync progress, and whatever an area adds.
 * `useServerEvents` (in the app shell) holds one connection while signed in;
 * `useServerEvent` lets a page listen to an event by name.
 */
import { useQueryClient, type QueryClient } from '@tanstack/react-query'
import { useEffect } from 'react'

import { applyProgress, invalidateAccounts } from './accounts'
import { filesKeys, invalidateFiles } from './files'
import { queryKeys, useSession } from './queries'
import { subscribe, type SseSubscription } from './sse'
import { updateKeys } from './updates'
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
    [
      'sync.finished',
      (data) => {
        invalidateAccounts(client, accountId(data))
        // A first sync of files ends with the run.
        void client.invalidateQueries({ queryKey: filesKeys.all })
      },
    ],
    // Someone removed, restored or cleared files, or a sync changed a drive: the files pages reload.
    ['files.changed', () => invalidateFiles(client)],
    ['account.updated', (data) => invalidateAccounts(client, accountId(data))],
    // Administrators: a check, a skip, "remind me later", an upgrade starting or ending.
    // The update status, the upgrade and the navigation's dot reload wherever they show.
    [
      'updates.changed',
      () => {
        void client.invalidateQueries({ queryKey: updateKeys.status })
        void client.invalidateQueries({ queryKey: updateKeys.upgrade })
        void client.invalidateQueries({ queryKey: queryKeys.attention })
      },
    ],
    // The server dropped events it can no longer replay: reload everything shown.
    ['lagged', () => void client.invalidateQueries()],
  ]
}

/** Keeps the event stream open while mounted (the signed-in shell). */
export function useServerEvents() {
  const client = useQueryClient()
  // The stream is the session's user's: it starts again when that changes
  // (signing in as someone, going back), as the server ends the old one.
  const userId = useSession().data?.user?.id ?? null
  useEffect(() => {
    // Unit tests run without EventSource; the website always has it.
    if (typeof EventSource === 'undefined') return undefined
    const removers = coreHandlers(client).map(([name, handler]) => onServerEvent(name, handler))
    let openedBefore = false
    const subscription = subscribe('/events', {
      handlers: Object.fromEntries([...handlers.keys()].map((name) => [name, dispatch(name)])),
      onStateChange: (state) => {
        if (state !== 'open') return
        // The server replays what was missed while away, or sends `lagged` when it
        // cannot; reloading what is shown on reconnecting also covers a restarted server.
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
  }, [client, userId])
}
