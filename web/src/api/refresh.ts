/**
 * Reloading what the page shows when the server says something changed (the
 * event stream: an event, `lagged`, reconnecting) or answers again after
 * being away (the connection banner).
 *
 * One reload runs at a time and is never cancelled midway: what is asked for
 * while it runs is gathered and done once, right after it. Queries that were
 * already being fetched when a reload starts are let finish and fetched once
 * more after it, as their answer may be from before the change. A full
 * reload that is due while the event stream is down is left to the stream:
 * it reconnects at once and reloads when it is back (`useServerEvents`).
 */
import { partialMatchKey, type Query, type QueryClient, type QueryKey } from '@tanstack/react-query'

/** The event stream, as the page holds it. */
export interface HeldStream {
  isOpen: () => boolean
  /** Reconnects now instead of after its backoff. */
  reconnect: () => void
}

/** What a reload is to cover. */
interface Asked {
  /** Everything. */
  all: boolean
  /** The queries under these keys. */
  keys: QueryKey[]
  /** These queries (by hash) only. */
  queries: Set<string>
}

class Refresher {
  readonly #client: QueryClient
  #asked: Asked | null = null
  #running = false
  #queued = false
  #timer: ReturnType<typeof setTimeout> | null = null
  #stream: HeldStream | null = null
  #owed = false

  constructor(client: QueryClient) {
    this.#client = client
  }

  ask(more: Partial<Asked>, waitMs = 0) {
    const asked = this.#asked ?? { all: false, keys: [], queries: new Set<string>() }
    asked.all ||= more.all ?? false
    asked.keys.push(...(more.keys ?? []))
    for (const hash of more.queries ?? []) asked.queries.add(hash)
    this.#asked = asked
    this.#schedule(waitMs)
  }

  #schedule(waitMs: number) {
    if (!this.#asked) return
    if (waitMs > 0 && this.#timer === null) {
      // Not before then, even when a start is on its way.
      this.#timer = setTimeout(() => {
        this.#timer = null
        void this.#run()
      }, waitMs)
      return
    }
    // After the reload under way, or already on its way.
    if (this.#running || this.#queued || this.#timer !== null) return
    // What one task asks for (an event's handlers) goes into one reload.
    this.#queued = true
    queueMicrotask(() => {
      this.#queued = false
      void this.#run()
    })
  }

  async #run() {
    const asked = this.#asked
    if (!asked || this.#running || this.#timer !== null) return
    this.#asked = null
    this.#running = true
    try {
      const changed = (query: Query) =>
        asked.all || asked.keys.some((key) => partialMatchKey(query.queryKey, key))
      const covers = (query: Query) => changed(query) || asked.queries.has(query.queryHash)
      const cache = this.#client.getQueryCache()
      // (Not those only asked for once more: a third time is not asked.)
      const busy = cache.findAll({ predicate: changed, fetchStatus: 'fetching' })
      await this.#client.invalidateQueries({ predicate: covers }, { cancelRefetch: false })
      // Their answer may be from before the change: once more (unless they are gone).
      const again = busy.filter((query) => cache.get(query.queryHash) === query)
      if (again.length > 0) this.ask({ queries: new Set(again.map((query) => query.queryHash)) })
    } finally {
      this.#running = false
      // What was asked for meanwhile.
      this.#schedule(0)
    }
  }

  back() {
    const stream = this.#stream
    if (stream && !stream.isOpen()) {
      this.#owed = true
      stream.reconnect()
    } else {
      this.ask({ all: true })
    }
  }

  hold(stream: HeldStream): () => void {
    this.#stream = stream
    return () => {
      if (this.#stream === stream) this.#stream = null
    }
  }

  takeOwed(): boolean {
    const owed = this.#owed
    this.#owed = false
    return owed
  }

  forget() {
    this.#asked = null
    this.#owed = false
    if (this.#timer !== null) clearTimeout(this.#timer)
    this.#timer = null
  }
}

const refreshers = new WeakMap<QueryClient, Refresher>()

function refresher(client: QueryClient): Refresher {
  let found = refreshers.get(client)
  if (!found) {
    found = new Refresher(client)
    refreshers.set(client, found)
  }
  return found
}

/** Reloads the queries under these keys (partial keys, as `invalidateQueries` takes them). */
export function refresh(client: QueryClient, ...keys: QueryKey[]): void {
  refresher(client).ask({ keys })
}

/**
 * Reloads everything shown. `waitMs` holds the start back, so that what
 * arrives meanwhile (the first events of a reconnected stream) goes into the
 * same reload.
 */
export function refreshAll(client: QueryClient, waitMs = 0): void {
  refresher(client).ask({ all: true }, waitMs)
}

/** The service answers again, or the device is back online: reload what is shown. */
export function refreshAfterAway(client: QueryClient): void {
  refresher(client).back()
}

/** The page holds this event stream until the returned function is called. */
export function holdStream(client: QueryClient, stream: HeldStream): () => void {
  return refresher(client).hold(stream)
}

/** Whether a full reload was left to the stream; it is then the caller's to do. */
export function takeOwedRefresh(client: QueryClient): boolean {
  return refresher(client).takeOwed()
}

/** Drops the reloads asked for and not started: the session's user changed. */
export function forgetRefreshes(client: QueryClient): void {
  refresher(client).forget()
}
