import { QueryClient, QueryObserver } from '@tanstack/react-query'
import { afterEach, describe, expect, it, vi } from 'vitest'

import {
  forgetRefreshes,
  holdStream,
  refresh,
  refreshAfterAway,
  refreshAll,
  takeOwedRefresh,
} from './refresh'

const stops: (() => void)[] = []
afterEach(() => {
  for (const stop of stops.splice(0)) stop()
})

function sleep(ms: number) {
  return new Promise((resolve) => setTimeout(resolve, ms))
}

/** Queries shown on a page, answered when the test says. */
function setup(...names: string[]) {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } })
  const asked: string[] = []
  const aborted: string[] = []
  const waiting: (() => void)[] = []
  for (const name of names) {
    const observer = new QueryObserver(client, {
      queryKey: [name],
      queryFn: ({ signal }) =>
        new Promise<string>((resolve) => {
          asked.push(name)
          signal.addEventListener('abort', () => aborted.push(name))
          waiting.push(() => resolve(name))
        }),
    })
    stops.push(observer.subscribe(() => undefined))
  }
  /** Answers every request waiting, and lets what follows start. */
  async function answer() {
    for (const done of waiting.splice(0)) done()
    await sleep(0)
  }
  return { client, asked, aborted, answer, waiting }
}

describe('the refresher', () => {
  it('reloads together what one task asks for', async () => {
    const page = setup('a', 'b', 'c')
    await page.answer()
    page.asked.length = 0
    refresh(page.client, ['a'])
    refresh(page.client, ['b'])
    await sleep(0)
    expect(page.asked).toEqual(['a', 'b'])
  })

  it('never cancels a reload under way, and does what was asked meanwhile once, after it', async () => {
    const page = setup('a', 'b', 'c')
    await page.answer()
    page.asked.length = 0
    refresh(page.client, ['a'])
    await sleep(0)
    expect(page.asked).toEqual(['a'])
    refresh(page.client, ['a'])
    await sleep(0)
    refresh(page.client, ['b'])
    await sleep(0)
    refreshAll(page.client)
    await sleep(0)
    expect(page.asked).toEqual(['a'])
    await page.answer()
    expect(page.asked).toEqual(['a', 'a', 'b', 'c'])
    await page.answer()
    expect(page.asked).toHaveLength(4)
    expect(page.aborted).toEqual([])
  })

  it('fetches once more what was already being fetched when it started', async () => {
    const page = setup('a', 'b')
    await page.answer()
    page.asked.length = 0
    // Something else is asking for `a` (from before the change).
    void page.client.refetchQueries({ queryKey: ['a'] })
    refresh(page.client, ['a'], ['b'])
    await sleep(0)
    expect(page.asked).toEqual(['a', 'b'])
    await page.answer()
    expect(page.asked).toEqual(['a', 'b', 'a'])
    await page.answer()
    expect(page.asked).toEqual(['a', 'b', 'a'])
    expect(page.aborted).toEqual([])
  })

  it('holds a reload back for what comes meanwhile', async () => {
    const page = setup('a', 'b')
    await page.answer()
    page.asked.length = 0
    refreshAll(page.client, 30)
    refresh(page.client, ['a'])
    await sleep(10)
    expect(page.asked).toEqual([])
    await sleep(30)
    expect(page.asked).toEqual(['a', 'b'])
  })

  it('leaves the reload to the event stream while it is down, and reconnects it', async () => {
    const page = setup('a')
    await page.answer()
    page.asked.length = 0
    const stream = { open: false, isOpen: () => stream.open, reconnect: vi.fn() }
    stops.push(holdStream(page.client, stream))
    refreshAfterAway(page.client)
    await sleep(0)
    expect(stream.reconnect).toHaveBeenCalledTimes(1)
    expect(page.asked).toEqual([])
    expect(takeOwedRefresh(page.client)).toBe(true)
    expect(takeOwedRefresh(page.client)).toBe(false)
    stream.open = true
    refreshAfterAway(page.client)
    await sleep(0)
    expect(page.asked).toEqual(['a'])
    expect(stream.reconnect).toHaveBeenCalledTimes(1)
  })

  it('drops what was asked and not started when it is forgotten', async () => {
    const page = setup('a')
    await page.answer()
    page.asked.length = 0
    refreshAll(page.client, 20)
    forgetRefreshes(page.client)
    await sleep(40)
    expect(page.asked).toEqual([])
  })
})
