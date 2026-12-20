/**
 * What the website asks the server for when its event stream drops and
 * recovers, overflows, or becomes someone else's: the real App against the
 * mock API, with a simulated stream (events arrive one task apart, as in a
 * browser) and a request counter. After each case the page must show what a
 * fresh load of the same address shows.
 *
 * `ICV_MEASURE=1` prints each case's requests.
 */
import { act, cleanup, render, screen, waitFor, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import type { QueryClient } from '@tanstack/react-query'
import { afterAll, afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

import { api } from './client'
import { catchUpMs } from './events'
import { createQueryClient } from './queries'

import { App } from '@/app/app'
import i18n from '@/i18n'
import type { MockDb } from '@/mocks/db'
import {
  countRequests,
  FakeEventSource,
  installFakeEventSource,
  type RequestCounter,
} from '@/test/event-stream'
import { setupMockApi } from '@/test/server'

const mock = setupMockApi()

/** How long the mock server takes to answer. */
const latencyMs = 25

let counter: RequestCounter
let restoreSource: () => void
const measured: Record<string, { requests: number; cancelled: number; paths: string[] }> = {}

beforeEach(async () => {
  // The clock stands still (the mock's syncs do not move on), timers run.
  vi.useFakeTimers({ toFake: ['Date'] })
  vi.setSystemTime(new Date('2026-12-15T10:00:00+08:00'))
  restoreSource = installFakeEventSource()
  counter = countRequests(latencyMs)
  await act(() => i18n.changeLanguage('en'))
})

afterEach(() => {
  cleanup()
  counter.restore()
  restoreSource()
  vi.useRealTimers()
})

afterAll(() => {
  if (import.meta.env.ICV_MEASURE) console.info(JSON.stringify(measured, null, 2))
})

function sleep(ms: number) {
  return new Promise((resolve) => setTimeout(resolve, ms))
}

/** Waits until nothing is being asked and nothing new was asked for a while. */
async function settle(client: QueryClient) {
  let seen = -1
  let quiet = 0
  for (let i = 0; i < 500; i++) {
    await act(() => sleep(10))
    const now = counter.requests.length
    if (counter.pending() === 0 && client.isFetching() === 0 && now === seen) quiet += 1
    else quiet = 0
    seen = now
    if (quiet >= 20) return
  }
  throw new Error('the page did not settle')
}

/** The ids the server gives its events: they keep growing, across restarts too. */
let lastId = 1_765_000_000_000
function eventId() {
  lastId += 1
  return lastId
}

/** Steps of the stream, each in its own task, as a browser delivers them. */
async function deliver(...steps: (() => void)[]) {
  for (const step of steps) {
    act(step)
    await act(() => sleep(2))
  }
}

/** Waits for the page to open another stream than the `count` it opened so far. */
async function nextSource(count: number): Promise<FakeEventSource> {
  await waitFor(() => expect(FakeEventSource.created.length).toBeGreaterThan(count), {
    timeout: 10_000,
  })
  return FakeEventSource.current()
}

/** Opens the stream as the server does for `userId`: `ready`, with the newest id. */
async function openAs(source: FakeEventSource, userId: string) {
  await deliver(
    () => source.open(),
    () => source.emit('ready', { userId }, eventId()),
  )
}

async function renderPage(client: QueryClient, path: string, userId: string) {
  window.history.replaceState(null, '', path)
  const count = FakeEventSource.created.length
  render(<App client={client} />)
  const source = await nextSource(count)
  await openAs(source, userId)
  await settle(client)
  return source
}

/**
 * The page's text, without the status messages (toasts): their region, and
 * what Radix reads out for a toast in its first second on the page, outside
 * that region. A toast can still be on the list when a page is drawn anew
 * (the one of a test before, or one shown before a fresh load), and then is
 * read out again.
 */
function screenText(): string {
  const copy = document.body.cloneNode(true) as HTMLElement
  for (const region of copy.querySelectorAll('[role="region"]')) {
    if (region.getAttribute('aria-label')?.startsWith('Status messages')) region.remove()
  }
  for (const announced of copy.querySelectorAll('[role="status"]')) {
    if (announced.textContent.startsWith('Status messages')) announced.remove()
  }
  return copy.textContent.replace(/\s+/g, ' ').trim()
}

/** What a fresh load of the same address shows, with the same server state. */
async function freshLoad(userId: string): Promise<string> {
  cleanup()
  const client = createQueryClient()
  await renderPage(client, `${window.location.pathname}${window.location.search}`, userId)
  return screenText()
}

function record(name: string) {
  const { requests, cancelled } = counter.counts()
  measured[name] = {
    requests,
    cancelled,
    paths: counter.requests.map(
      (r) => `${r.method} ${r.path} ${r.cancelled ? 'cancelled' : r.status}`,
    ),
  }
  return { requests, cancelled }
}

/** How many times `GET <path>` was asked for since the counter's reset. */
function fetched(path: string): number {
  return counter.requests.filter((r) => r.method === 'GET' && r.path === path).length
}

/** The most any one path was asked for. */
function mostFetched(except: string[] = []): number {
  const counts = new Map<string, number>()
  for (const r of counter.requests) {
    if (except.includes(r.path)) continue
    counts.set(r.path, (counts.get(r.path) ?? 0) + 1)
  }
  return Math.max(0, ...counts.values())
}

/** The timeline's totals as each person sees them. */
const totals = {
  ming: '4 iCloud accounts, 50,392 items',
  hua: '1 iCloud account, 3,190 items',
}

/**
 * Watches every change of the page (as a browser commits it) for the
 * previous person's `text` shown while the page is the new person's.
 */
function watchScreen(text: string, isNew: () => boolean) {
  const seen: string[] = []
  const check = () => {
    if (isNew() && document.body.textContent.includes(text)) seen.push(text)
  }
  const observer = new MutationObserver(check)
  observer.observe(document.body, {
    subtree: true,
    childList: true,
    characterData: true,
    attributes: true,
  })
  return {
    seen,
    stop: () => {
      check()
      observer.disconnect()
    },
  }
}

function actingBar(): HTMLElement | null {
  return document.querySelector('aside[aria-label="Signed in as someone else"]')
}

/** A notification that needs action: the navigation's count goes up. */
function addNotification(db: MockDb, userId: string): string {
  db.nextId += 1
  const id = `n_${db.nextId}`
  db.notifications.push({
    id,
    userId,
    kind: 'sync.failed',
    severity: 'error',
    needsAction: true,
    createdAt: Date.now(),
    readAt: null,
    accountId: 'a_dad',
    params: { reason: 'disk_full', freeBytes: 1_000_000_000, failures: 6 },
    link: { kind: 'account', accountId: 'a_dad' },
  })
  return id
}

const overview = '/settings/overview'

describe('the event stream recovering', () => {
  it('reloads once after a short disconnect, with the missed event replayed', async () => {
    mock.reset('super-admin')
    const client = createQueryClient()
    const source = await renderPage(client, overview, 'u_ming')
    const before = screenText()
    counter.reset()
    // Away for a moment; a notification comes meanwhile.
    const id = addNotification(mock.db, 'u_ming')
    act(() => source.drop())
    await act(() => sleep(5))
    const replayed = eventId()
    await deliver(
      () => source.open(),
      () => source.emit('ready', { userId: 'u_ming' }, eventId()),
      // The missed event, sent again.
      () => source.emit('notification', { id }, replayed),
    )
    await settle(client)
    const { cancelled } = record('short disconnect with replay')
    expect(cancelled).toBe(0)
    expect(mostFetched()).toBe(1)
    const shown = screenText()
    expect(shown).not.toBe(before)
    expect(await freshLoad('u_ming')).toBe(shown)
  })

  it('reloads once after a reconnect answered with lagged', async () => {
    mock.reset('super-admin')
    const client = createQueryClient()
    const source = await renderPage(client, overview, 'u_ming')
    const before = screenText()
    counter.reset()
    addNotification(mock.db, 'u_ming')
    act(() => source.drop())
    await act(() => sleep(5))
    await deliver(
      () => source.open(),
      () => source.emit('ready', { userId: 'u_ming' }, eventId()),
      () => source.emit('lagged', '12'),
    )
    await settle(client)
    const { cancelled } = record('reconnect answered with lagged')
    expect(cancelled).toBe(0)
    expect(mostFetched()).toBe(1)
    const shown = screenText()
    expect(shown).not.toBe(before)
    expect(await freshLoad('u_ming')).toBe(shown)
  })

  it('reloads once after a server restart, though a request got through first', async () => {
    mock.reset('super-admin')
    const client = createQueryClient()
    const first = await renderPage(client, overview, 'u_ming')
    const before = screenText()
    counter.reset()
    // The server goes away: the stream is refused, a request fails.
    mock.db.serverDownUntil = Number.MAX_SAFE_INTEGER
    act(() => first.refuse())
    await act(() => api.session.get().catch(() => undefined))
    // It comes back, with something new.
    mock.db.serverDownUntil = 0
    addNotification(mock.db, 'u_ming')
    // The page's next request gets through; the stream reconnects.
    await act(() => api.session.get())
    const second = await nextSource(1)
    // Ids of the new run start from its clock.
    lastId += 60_000
    await deliver(
      () => second.open(),
      () => second.emit('ready', { userId: 'u_ming' }, eventId()),
      () => second.emit('lagged', '7'),
    )
    await settle(client)
    const { cancelled } = record('server restart')
    expect(cancelled).toBe(0)
    // The two asked above, and the reload's.
    expect(fetched('/session')).toBe(3)
    expect(mostFetched(['/session'])).toBe(1)
    const shown = screenText()
    expect(shown).not.toBe(before)
    expect(await freshLoad('u_ming')).toBe(shown)
  })

  it('reloads once after an event overflow, after what the events before it asked for', async () => {
    mock.reset('super-admin')
    const client = createQueryClient()
    const source = await renderPage(client, overview, 'u_ming')
    const before = screenText()
    counter.reset()
    const id = addNotification(mock.db, 'u_ming')
    await deliver(
      () => source.emit('notification', { id }, eventId()),
      () => source.emit('sync.finished', { accountId: 'a_ming' }, eventId()),
      () => source.emit('account.updated', { accountId: 'a_hua' }, eventId()),
      // Then more than the stream could keep up with.
      () => source.emit('lagged', '40'),
    )
    await settle(client)
    const { cancelled } = record('event overflow')
    expect(cancelled).toBe(0)
    // The notification's reload, then one reload of everything.
    expect(fetched('/updates')).toBe(1)
    expect(mostFetched()).toBeLessThanOrEqual(2)
    const shown = screenText()
    expect(shown).not.toBe(before)
    expect(await freshLoad('u_ming')).toBe(shown)
  })

  it('takes an event that comes with the first ones after a reconnect into its reload', async () => {
    mock.reset('super-admin')
    const client = createQueryClient()
    const source = await renderPage(client, '/', 'u_ming')
    const before = screenText()
    counter.reset()
    addNotification(mock.db, 'u_ming')
    act(() => source.drop())
    await act(() => sleep(5))
    await deliver(
      () => source.open(),
      () => source.emit('ready', { userId: 'u_ming' }, eventId()),
      () => source.emit('lagged', '3'),
      // A sync adds photos.
      () => source.emit('library.changed', {}, eventId()),
    )
    await settle(client)
    const { cancelled } = record('reconnect on the timeline, library changing at once')
    expect(cancelled).toBe(0)
    expect(mostFetched()).toBe(1)
    const shown = screenText()
    expect(shown).not.toBe(before)
    expect(await freshLoad('u_ming')).toBe(shown)
  })

  it('reloads once more, after it, for an event that comes during the reload', async () => {
    mock.reset('super-admin')
    const client = createQueryClient()
    const source = await renderPage(client, '/', 'u_ming')
    const before = screenText()
    counter.reset()
    addNotification(mock.db, 'u_ming')
    act(() => source.drop())
    await act(() => sleep(5))
    await deliver(
      () => source.open(),
      () => source.emit('ready', { userId: 'u_ming' }, eventId()),
      () => source.emit('lagged', '3'),
    )
    // The reload has started and waits for its answers when a sync adds photos.
    await act(() => sleep(catchUpMs + 5))
    const waiting = counter.pending()
    await deliver(() => source.emit('library.changed', {}, eventId()))
    await settle(client)
    const { cancelled } = record('reconnect on the timeline, library changing during the reload')
    expect(waiting).toBeGreaterThan(0)
    expect(cancelled).toBe(0)
    expect(fetched('/library/buckets?granularity=day')).toBe(2)
    expect(mostFetched(['/library/buckets?granularity=day'])).toBe(1)
    const shown = screenText()
    expect(shown).not.toBe(before)
    expect(await freshLoad('u_ming')).toBe(shown)
  })
})

describe('signing in as someone', () => {
  it('begins: the person’s pages, never the super administrator’s data', async () => {
    mock.reset('super-admin')
    const client = createQueryClient()
    await renderPage(client, '/settings/users/u_hua', 'u_ming')
    counter.reset()
    const screen_ = watchScreen(totals.ming, () => actingBar() !== null)
    const user = userEvent.setup()
    await user.click(
      await screen.findByRole('button', { name: 'Sign in as Hua Wang' }, { timeout: 10_000 }),
    )
    const dialog = await screen.findByRole('dialog', { name: 'Sign in as Hua Wang?' })
    await user.click(within(dialog).getByRole('button', { name: 'Sign in as Hua Wang' }))
    await waitFor(() => expect(window.location.pathname).toBe('/'))
    await openAs(await nextSource(1), 'u_hua')
    await settle(client)
    screen_.stop()
    record('signing in as someone begins')
    expect(screen_.seen).toEqual([])
    // Nothing is asked as the previous user.
    expect(counter.requests.filter((r) => r.status === 409)).toEqual([])
    expect(mostFetched()).toBeLessThanOrEqual(2)
    const shown = screenText()
    expect(shown).toContain(totals.hua)
    expect(await freshLoad('u_hua')).toBe(shown)
  })

  it('ends: the super administrator’s pages, never the person’s data', async () => {
    mock.reset('super-admin', 'acting-hua')
    const client = createQueryClient()
    await renderPage(client, '/', 'u_hua')
    expect(screenText()).toContain(totals.hua)
    counter.reset()
    const screen_ = watchScreen(totals.hua, () => actingBar() === null)
    const user = userEvent.setup()
    const bar = await screen.findByRole('complementary', { name: 'Signed in as someone else' })
    await user.click(within(bar).getByRole('button', { name: 'Return to your account' }))
    await waitFor(() => expect(window.location.pathname).toBe('/settings/users/u_hua'))
    await openAs(await nextSource(1), 'u_ming')
    await settle(client)
    screen_.stop()
    record('signing in as someone ends')
    expect(screen_.seen).toEqual([])
    expect(counter.requests.filter((r) => r.status === 409)).toEqual([])
    expect(mostFetched()).toBeLessThanOrEqual(2)
    const shown = screenText()
    expect(await freshLoad('u_ming')).toBe(shown)
  })

  it('ends in another tab: the stream says so, one request learns why', async () => {
    mock.reset('super-admin', 'acting-hua')
    const client = createQueryClient()
    const source = await renderPage(client, '/', 'u_hua')
    expect(screenText()).toContain(totals.hua)
    counter.reset()
    const screen_ = watchScreen(totals.hua, () => actingBar() === null)
    mock.tweak('acting-ends-stopped')
    // The server ends the stream of the session's previous user; the browser reconnects.
    act(() => source.drop())
    await act(() => sleep(5))
    await openAs(source, 'u_ming')
    await settle(client)
    screen_.stop()
    record('signing in as someone ends elsewhere')
    expect(screen_.seen).toEqual([])
    // The one request that learnt of it; nothing else was asked as Hua.
    expect(counter.requests.filter((r) => r.status === 409).map((r) => r.path)).toEqual([
      '/attention',
    ])
    expect(mostFetched()).toBeLessThanOrEqual(2)
    const ended = await screen.findByRole('alertdialog')
    expect(ended).toHaveTextContent('Signing in as Hua Wang has ended')
    // The page was drawn anew for Ming, with a stream of his own.
    await openAs(await nextSource(1), 'u_ming')
    await settle(client)
    const user = userEvent.setup()
    await user.click(within(ended).getByRole('button', { name: 'Got it' }))
    await waitFor(() => expect(screen.queryByRole('alertdialog')).toBeNull())
    const shown = screenText()
    expect(shown).toContain(totals.ming)
    expect(await freshLoad('u_ming')).toBe(shown)
  })
})
