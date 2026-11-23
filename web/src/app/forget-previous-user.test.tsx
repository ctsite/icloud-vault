import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { renderHook } from '@testing-library/react'
import type { ReactNode } from 'react'
import { describe, expect, it } from 'vitest'

import { useForgetPreviousUser } from './forget-previous-user'

function setup(initial: string | null) {
  const client = new QueryClient()
  client.setQueryData(['session'], { state: 'authenticated' })
  client.setQueryData(['accounts'], { items: ['previous user'] })
  const wrapper = ({ children }: { children: ReactNode }) => (
    <QueryClientProvider client={client}>{children}</QueryClientProvider>
  )
  const hook = renderHook(({ id }: { id: string | null }) => useForgetPreviousUser(id), {
    wrapper,
    initialProps: { id: initial },
  })
  return { client, hook }
}

describe('useForgetPreviousUser', () => {
  it('keeps the cache on the first sign-in of the page', () => {
    const { client, hook } = setup(null)
    hook.rerender({ id: 'u_1' })
    expect(client.getQueryData(['accounts'])).toBeDefined()
  })

  it("forgets the previous user's data when the session ends or another user signs in", () => {
    const { client, hook } = setup('u_1')
    hook.rerender({ id: null })
    expect(client.getQueryData(['accounts'])).toBeUndefined()
    expect(client.getQueryData(['session'])).toBeDefined()
    client.setQueryData(['accounts'], { items: ['second user'] })
    hook.rerender({ id: 'u_2' })
    hook.rerender({ id: 'u_3' })
    expect(client.getQueryData(['accounts'])).toBeUndefined()
  })
})
