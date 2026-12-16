/**
 * The event stream (`GET /api/v1/events`, server-sent events) that keeps the
 * website current: notifications, sync progress, and whatever an area adds.
 * `useServerEvents` (in the app shell) holds one connection while signed in;
 * `useServerEvent` lets a page listen to an event by name. What the events
 * reload goes through the refresher (refresh.ts): one reload at a time.
 */
import { useQueryClient, type QueryClient } from '@tanstack/react-query'
import { useEffect } from 'react'

import { accountViews, applyProgress } from './accounts'
import { api } from './client'
import { isApiError } from './errors'
import { filesKeys, filesViews } from './files'
import { overviewKeys } from './overview'
import { queryKeys, useSession } from './queries'
import { holdStream, refresh, refreshAll, takeOwedRefresh } from './refresh'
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

/**
 * How long a reconnected stream's first events (`ready`, then the missed
 * events again or `lagged`) are given to arrive before everything shown
 * reloads, so that one reload covers them all.
 */
export const catchUpMs = 100

/** What the website does with the core events. */
function coreHandlers(client: QueryClient): [string, Handler][] {
  return [
    // A disk running low is told by a notification: the overview's disks reload with it.
    [
      'notification',
      () => refresh(client, queryKeys.notificationsAll, queryKeys.attention, overviewKeys.storage),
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
    // A first sync of files ends with the run; what it wrote changes the disks' use and forecast.
    [
      'sync.finished',
      (data) =>
        refresh(client, ...accountViews(accountId(data)), filesKeys.all, overviewKeys.storage),
    ],
    // Someone removed, restored or cleared files, or a sync changed a drive: the files pages
    // reload, and the disks with them.
    ['files.changed', () => refresh(client, ...filesViews, overviewKeys.storage)],
    ['account.updated', (data) => refresh(client, ...accountViews(accountId(data)))],
    // Administrators: a check, a skip, "remind me later", an upgrade starting or ending.
    // The update status, the upgrade and the navigation's dot reload wherever they show.
    [
      'updates.changed',
      () => refresh(client, updateKeys.status, updateKeys.upgrade, queryKeys.attention),
    ],
    // The server dropped events it can no longer replay (more came than the stream could
    // send, or a reconnect came too late for them): reload everything shown. Right after
    // a reconnect this joins the reload the reconnect asked for.
    ['lagged', () => refreshAll(client)],
  ]
}

/** Whose stream it is (`ready`'s data). */
function streamUser(data: unknown): string | null {
  return typeof data === 'object' && data !== null && 'userId' in data ? String(data.userId) : null
}

/**
 * The stream became someone else's (signing in as someone began or ended
 * in another tab, or by itself): one request as the page's user learns who
 * it is now and why (`409 auth.user_changed`, which UserChanges handles),
 * instead of reloading the previous user's pages.
 */
function learnUserChange(client: QueryClient) {
  api.attention.get().then(
    () => refreshAll(client),
    (error: unknown) => {
      if (!isApiError(error) || error.code !== 'auth.user_changed') refreshAll(client)
    },
  )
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
    let opened = false
    let reopened = false
    // `ready` comes first on every connection, then (after a reconnect) the events missed
    // meanwhile again, or `lagged` when the server no longer has them (it restarted, or
    // too much happened). Back from a drop, everything shown reloads once, a moment after
    // `ready`: what those first events ask for goes into that reload. It also covers
    // what no event tells (a request that failed meanwhile).
    const onReady: Handler = (data) => {
      const back = reopened
      reopened = false
      // The service answered again while the stream was down: the reload is this one's.
      const owed = takeOwedRefresh(client)
      const user = streamUser(data)
      if (user !== null && user !== userId) learnUserChange(client)
      else if (back || owed) refreshAll(client, catchUpMs)
    }
    const removers = [
      onServerEvent('ready', onReady),
      ...coreHandlers(client).map(([name, handler]) => onServerEvent(name, handler)),
    ]
    const subscription = subscribe('/events', {
      handlers: Object.fromEntries([...handlers.keys()].map((name) => [name, dispatch(name)])),
      onStateChange: (state) => {
        if (state !== 'open') return
        if (opened) reopened = true
        opened = true
      },
    })
    current = subscription
    const release = holdStream(client, subscription)
    return () => {
      release()
      subscription.close()
      if (current === subscription) current = null
      for (const remove of removers) remove()
    }
  }, [client, userId])
}
