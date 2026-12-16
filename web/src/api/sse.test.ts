import { afterEach, describe, expect, it } from 'vitest'

import { subscribe } from './sse'

/** A controllable EventSource. */
class FakeSource {
  static CONNECTING = 0
  static OPEN = 1
  static CLOSED = 2
  static created: FakeSource[] = []
  readyState = FakeSource.CONNECTING
  onopen: (() => void) | null = null
  onerror: (() => void) | null = null
  listeners = new Map<string, ((event: MessageEvent<string>) => void)[]>()
  closed = false
  url: string
  constructor(url: string) {
    this.url = url
    FakeSource.created.push(this)
  }
  addEventListener(name: string, listener: (event: MessageEvent<string>) => void) {
    this.listeners.set(name, [...(this.listeners.get(name) ?? []), listener])
  }
  close() {
    this.closed = true
    this.readyState = FakeSource.CLOSED
  }
  open() {
    this.readyState = FakeSource.OPEN
    this.onopen?.()
  }
  emit(name: string, data: string, lastEventId = '') {
    for (const listener of this.listeners.get(name) ?? []) {
      listener(new MessageEvent(name, { data, lastEventId }))
    }
  }
  fail(closed: boolean) {
    this.readyState = closed ? FakeSource.CLOSED : FakeSource.CONNECTING
    this.onerror?.()
  }
}

const open: { close: () => void }[] = []
afterEach(() => {
  for (const sub of open.splice(0)) sub.close()
})

function setup() {
  FakeSource.created = []
  const timers: { cb: () => void; ms: number }[] = []
  const states: string[] = []
  const received: unknown[] = []
  const sub = subscribe('/events', {
    handlers: { notification: (data) => received.push(data) },
    onStateChange: (state) => states.push(state),
    eventSource: FakeSource as unknown as typeof EventSource,
    random: () => 1,
    setTimer: (cb, ms) => {
      timers.push({ cb, ms })
      return timers.length
    },
    clearTimer: () => undefined,
  })
  open.push(sub)
  return { sub, timers, states, received, current: () => FakeSource.created.at(-1) }
}

describe('subscribe', () => {
  it('parses JSON events and reports the connection state', () => {
    const { current, states, received } = setup()
    expect(current()?.url).toBe('/api/v1/events')
    current()?.open()
    current()?.emit('notification', '{"id":"n_1"}', '41')
    current()?.emit('notification', 'not json')
    expect(received).toEqual([{ id: 'n_1' }, 'not json'])
    expect(states).toEqual(['connecting', 'open'])
  })

  it('leaves dropped connections to the browser, but reconnects itself after a refusal', () => {
    const { current, timers, states } = setup()
    const first = current()
    first?.open()
    first?.emit('notification', '{}', '41')
    first?.fail(false)
    expect(timers).toHaveLength(0)
    first?.fail(true)
    expect(first?.closed).toBe(true)
    expect(timers.map((t) => t.ms)).toEqual([1000])
    timers[0]?.cb()
    expect(current()).not.toBe(first)
    expect(current()?.url).toBe('/api/v1/events?lastEventId=41')
    expect(states.at(-1)).toBe('connecting')
  })

  it('backs off exponentially up to the limit and resets after a successful open', () => {
    const { current, timers } = setup()
    for (let i = 0; i < 7; i += 1) {
      current()?.fail(true)
      timers.at(-1)?.cb()
    }
    expect(timers.map((t) => t.ms)).toEqual([1000, 2000, 4000, 8000, 16000, 30000, 30000])
    current()?.open()
    current()?.fail(true)
    expect(timers.at(-1)?.ms).toBe(1000)
  })

  it('stops for good when closed', () => {
    const { sub, current, states } = setup()
    const source = current()
    sub.close()
    expect(source?.closed).toBe(true)
    expect(states.at(-1)).toBe('closed')
    const before = FakeSource.created.length
    source?.fail(true)
    expect(FakeSource.created.length).toBe(before)
  })

  it('ends the wait before the next try when asked, and leaves an attempt under way alone', () => {
    const { sub, current, timers } = setup()
    current()?.open()
    expect(sub.isOpen()).toBe(true)
    sub.reconnect()
    // The browser reconnecting by itself.
    current()?.fail(false)
    expect(sub.isOpen()).toBe(false)
    sub.reconnect()
    expect(FakeSource.created).toHaveLength(1)
    // Refused: waiting to try again.
    current()?.fail(true)
    expect(timers).toHaveLength(1)
    sub.reconnect()
    expect(FakeSource.created).toHaveLength(2)
    expect(current()?.url).toBe('/api/v1/events')
    sub.reconnect()
    expect(FakeSource.created).toHaveLength(2)
  })

  it('reconnects at once when the device comes back online', () => {
    const { current, timers } = setup()
    current()?.fail(true)
    const count = FakeSource.created.length
    window.dispatchEvent(new Event('online'))
    expect(FakeSource.created.length).toBe(count + 1)
    expect(timers).toHaveLength(1)
  })
})
