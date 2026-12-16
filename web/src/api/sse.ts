import { apiBase } from './client'

export type SseState = 'connecting' | 'open' | 'closed'

export interface SseOptions {
  /** Handlers by event name (`event:` field); `message` receives unnamed events. */
  handlers: Record<string, (data: unknown, event: MessageEvent<string>) => void>
  onStateChange?: (state: SseState) => void
  /** First reconnection delay; doubles up to `maxDelayMs`. */
  initialDelayMs?: number
  maxDelayMs?: number
  /** For tests. */
  eventSource?: typeof EventSource
  random?: () => number
  setTimer?: (callback: () => void, ms: number) => unknown
  clearTimer?: (timer: unknown) => void
}

export interface SseSubscription {
  close: () => void
  /** Adds a handler for another event name, now and after reconnecting. */
  on: (name: string, handler: (data: unknown, event: MessageEvent<string>) => void) => void
  /** Whether the stream is open now. */
  isOpen: () => boolean
  /**
   * Reconnects at once when it is waiting to (the server answers again); an
   * attempt under way, the browser's own included, is left to finish.
   */
  reconnect: () => void
}

function parse(data: string): unknown {
  try {
    return JSON.parse(data) as unknown
  } catch {
    return data
  }
}

/**
 * Subscribes to a server-sent event stream under `/api/v1` (progress and
 * notifications) and keeps it connected.
 *
 * Browsers reconnect by themselves after a dropped connection and send
 * `Last-Event-ID`. When the server answers with an error instead, the browser
 * gives up (readyState CLOSED); this helper then reconnects with exponential
 * backoff and jitter, passing the last seen id as `?lastEventId=` because an
 * EventSource cannot set headers. Coming back online reconnects at once;
 * `reconnect()` (the server answers again) ends the wait before the next try.
 */
export function subscribe(path: string, options: SseOptions): SseSubscription {
  const Source = options.eventSource ?? EventSource
  const initialDelay = options.initialDelayMs ?? 1000
  const maxDelay = options.maxDelayMs ?? 30_000
  const random = options.random ?? Math.random
  const setTimer = options.setTimer ?? ((cb: () => void, ms: number) => window.setTimeout(cb, ms))
  const clearTimer =
    options.clearTimer ?? ((timer: unknown) => window.clearTimeout(timer as number))

  const handlers = new Map(Object.entries(options.handlers))
  let source: EventSource | null = null
  let timer: unknown = null
  let delay = initialDelay
  let lastEventId: string | null = null
  let closed = false
  let state: SseState | null = null

  function setState(next: SseState) {
    if (next === state) return
    state = next
    options.onStateChange?.(next)
  }

  function url(): string {
    const base = `${apiBase}${path}`
    if (!lastEventId) return base
    const separator = base.includes('?') ? '&' : '?'
    return `${base}${separator}lastEventId=${encodeURIComponent(lastEventId)}`
  }

  function connect() {
    if (closed) return
    setState('connecting')
    const current = new Source(url(), { withCredentials: true })
    source = current
    current.onopen = () => {
      delay = initialDelay
      setState('open')
    }
    current.onerror = () => {
      if (closed) return
      if (current.readyState === Source.CLOSED) {
        scheduleReconnect()
      } else {
        // The browser is reconnecting on its own.
        setState('connecting')
      }
    }
    for (const [name, handler] of handlers) attach(current, name, handler)
  }

  function attach(
    target: EventSource,
    name: string,
    handler: (data: unknown, event: MessageEvent<string>) => void,
  ) {
    target.addEventListener(name, (event: MessageEvent<string>) => {
      if (event.lastEventId) lastEventId = event.lastEventId
      handler(parse(event.data), event)
    })
  }

  function scheduleReconnect() {
    source?.close()
    source = null
    setState('connecting')
    if (timer !== null) clearTimer(timer)
    // Full jitter between half the delay and the delay.
    const wait = Math.round(delay / 2 + random() * (delay / 2))
    delay = Math.min(maxDelay, delay * 2)
    timer = setTimer(() => {
      timer = null
      connect()
    }, wait)
  }

  function reconnectNow() {
    if (closed || state === 'open') return
    if (timer !== null) {
      clearTimer(timer)
      timer = null
    }
    delay = initialDelay
    source?.close()
    connect()
  }

  if (typeof window !== 'undefined') window.addEventListener('online', reconnectNow)
  connect()

  return {
    on(name, handler) {
      if (handlers.has(name)) return
      handlers.set(name, handler)
      if (source) attach(source, name, handler)
    },
    isOpen: () => state === 'open',
    reconnect() {
      if (timer !== null) reconnectNow()
    },
    close() {
      closed = true
      if (timer !== null) clearTimer(timer)
      timer = null
      source?.close()
      source = null
      if (typeof window !== 'undefined') window.removeEventListener('online', reconnectNow)
      setState('closed')
    },
  }
}
