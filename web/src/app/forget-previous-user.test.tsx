import { QueryClient } from '@tanstack/react-query'
import { describe, expect, it } from 'vitest'

import { forgetPreviousUser } from './forget-previous-user'

function session(id: string | null) {
  return { state: id ? 'authenticated' : 'anonymous', user: id ? { id } : null }
}

function setup(initial: string | null | undefined) {
  const client = new QueryClient()
  if (initial !== undefined) client.setQueryData(['session'], session(initial))
  client.setQueryData(['accounts'], { items: ['previous user'] })
  forgetPreviousUser(client)
  return client
}

describe('forgetPreviousUser', () => {
  it('keeps the cache on the first sign-in of the page', () => {
    for (const initial of [undefined, null]) {
      const client = setup(initial)
      client.setQueryData(['session'], session('u_1'))
      expect(client.getQueryData(['accounts'])).toBeDefined()
    }
  })

  it("forgets the previous user's data as the session ends or another user's is taken in", () => {
    const client = setup('u_1')
    client.setQueryData(['session'], session('u_1'))
    expect(client.getQueryData(['accounts'])).toBeDefined()
    client.setQueryData(['session'], session(null))
    expect(client.getQueryData(['accounts'])).toBeUndefined()
    expect(client.getQueryData(['session'])).toBeDefined()
    client.setQueryData(['session'], session('u_2'))
    client.setQueryData(['accounts'], { items: ['second user'] })
    client.setQueryData(['session'], session('u_3'))
    expect(client.getQueryData(['accounts'])).toBeUndefined()
  })

  it('forgets before anyone hears of the new session', () => {
    const client = setup('u_1')
    const seen: unknown[] = []
    // A listener added later hears of the change after it: the old data is gone by then.
    client.getQueryCache().subscribe((event) => {
      if (event.query.queryHash === '["session"]') seen.push(client.getQueryData(['accounts']))
    })
    client.setQueryData(['session'], session('u_2'))
    expect(seen).toEqual([undefined])
  })
})
