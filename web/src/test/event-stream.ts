/**
 * A simulated event stream and a request counter, for tests of what the
 * website does when its event stream drops, recovers or overflows.
 *
 * `FakeEventSource` stands in for the browser's EventSource: the test opens
 * it, sends events (with ids, as the server does), drops the connection
 * (the browser then reconnects by itself) or refuses it (the page's own
 * backoff reconnects). `countRequests` wraps `fetch` to answer after a
 * delay, as a real server does, and records each request and whether it
 * was cancelled before its answer came.
 */

export class FakeEventSource {
  static readonly CONNECTING = 0
  static readonly OPEN = 1
  static readonly CLOSED = 2
  readonly CONNECTING = 0
  readonly OPEN = 1
  readonly CLOSED = 2

  /** Every source made since `install`, the newest last. */
  static created: FakeEventSource[] = []

  readonly url: string
  readyState = FakeEventSource.CONNECTING
  onopen: ((event: Event) => void) | null = null
  onerror: ((event: Event) => void) | null = null
  onmessage: ((event: MessageEvent<string>) => void) | null = null
  readonly withCredentials: boolean
  private listeners = new Map<string, Set<(event: MessageEvent<string>) => void>>()
  /** The id the browser would send as `Last-Event-ID` on reconnecting. */
  lastEventId = ''

  constructor(url: string | URL, init?: EventSourceInit) {
    this.url = String(url)
    this.withCredentials = init?.withCredentials ?? false
    FakeEventSource.created.push(this)
  }

  /** The source the page uses now. */
  static current(): FakeEventSource {
    const source = FakeEventSource.created.at(-1)
    if (!source) throw new Error('no event stream was opened')
    return source
  }

  addEventListener(name: string, listener: (event: MessageEvent<string>) => void) {
    let set = this.listeners.get(name)
    if (!set) {
      set = new Set()
      this.listeners.set(name, set)
    }
    set.add(listener)
  }

  removeEventListener(name: string, listener: (event: MessageEvent<string>) => void) {
    this.listeners.get(name)?.delete(listener)
  }

  close() {
    this.readyState = FakeEventSource.CLOSED
  }

  get closed(): boolean {
    return this.readyState === FakeEventSource.CLOSED
  }

  /** The server answered: the stream is open. */
  open() {
    this.readyState = FakeEventSource.OPEN
    this.onopen?.(new Event('open'))
  }

  /** An event as the server sends it: a name, JSON data and, mostly, an id. */
  emit(name: string, data: unknown, id?: number | string) {
    if (this.readyState !== FakeEventSource.OPEN) throw new Error(`emit on a stream not open`)
    if (id !== undefined) this.lastEventId = String(id)
    const event = new MessageEvent<string>(name, {
      data: typeof data === 'string' ? data : JSON.stringify(data),
      lastEventId: this.lastEventId,
    })
    for (const listener of this.listeners.get(name) ?? []) listener(event)
  }

  /** The connection dropped: the browser reconnects by itself (`open` again on the same source). */
  drop() {
    this.readyState = FakeEventSource.CONNECTING
    this.onerror?.(new Event('error'))
  }

  /** The server refused or could not be reached: the browser gives up, the page reconnects. */
  refuse() {
    this.readyState = FakeEventSource.CLOSED
    this.onerror?.(new Event('error'))
  }
}

/** Puts the fake in place of `EventSource` until the returned function is called. */
export function installFakeEventSource(): () => void {
  const descriptor = Object.getOwnPropertyDescriptor(globalThis, 'EventSource')
  FakeEventSource.created = []
  Object.defineProperty(globalThis, 'EventSource', {
    configurable: true,
    writable: true,
    value: FakeEventSource,
  })
  return () => {
    if (descriptor) Object.defineProperty(globalThis, 'EventSource', descriptor)
    else delete (globalThis as { EventSource?: unknown }).EventSource
    FakeEventSource.created = []
  }
}

export interface CountedRequest {
  method: string
  /** The path under `/api/v1`, with its query. */
  path: string
  /** Aborted before its answer came. */
  cancelled: boolean
  /** Answered (successfully or not) or aborted. */
  done: boolean
  /** The answer's status; 0 when it failed at network level or was aborted. */
  status: number
}

export interface RequestCounter {
  readonly requests: CountedRequest[]
  /** Requests and cancellations since the last `reset`. */
  counts(): { requests: number; cancelled: number }
  /** Starts counting again from zero. */
  reset(): void
  /** Requests still waiting for their answer. */
  pending(): number
  restore(): void
}

function abortError(): DOMException {
  return new DOMException('The operation was aborted.', 'AbortError')
}

/**
 * Wraps `fetch` (as set up by the mock API): each request to `/api/v1` is
 * recorded and answered `latencyMs` later, so a reload that starts while
 * another is under way overlaps it as it would in a browser.
 */
export function countRequests(latencyMs: number): RequestCounter {
  const real = globalThis.fetch
  let requests: CountedRequest[] = []
  globalThis.fetch = async (input: RequestInfo | URL, init?: RequestInit) => {
    const url = new URL(input instanceof Request ? input.url : String(input), window.location.href)
    if (!url.pathname.startsWith('/api/v1/')) return real(input, init)
    const signal = init?.signal ?? (input instanceof Request ? input.signal : undefined)
    const entry: CountedRequest = {
      method: init?.method ?? (input instanceof Request ? input.method : 'GET'),
      path: `${url.pathname.slice('/api/v1'.length)}${url.search}`,
      cancelled: false,
      done: false,
      status: 0,
    }
    requests.push(entry)
    const onAbort = () => {
      if (!entry.done) entry.cancelled = true
    }
    signal?.addEventListener('abort', onAbort)
    try {
      if (signal?.aborted) throw abortError()
      await new Promise<void>((resolve, reject) => {
        const timer = setTimeout(resolve, latencyMs)
        signal?.addEventListener('abort', () => {
          clearTimeout(timer)
          reject(abortError())
        })
      })
      const response = await real(input, init)
      entry.status = response.status
      return response
    } finally {
      entry.done = true
      signal?.removeEventListener('abort', onAbort)
    }
  }
  return {
    get requests() {
      return requests
    },
    counts: () => ({
      requests: requests.length,
      cancelled: requests.filter((r) => r.cancelled).length,
    }),
    reset: () => {
      requests = []
    },
    pending: () => requests.filter((r) => !r.done).length,
    restore: () => {
      globalThis.fetch = real
    },
  }
}
