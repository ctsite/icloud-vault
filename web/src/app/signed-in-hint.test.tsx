import { QueryClientProvider } from '@tanstack/react-query'
import { act, render, renderHook, screen, waitFor } from '@testing-library/react'
import type { ReactNode } from 'react'
import { describe, expect, it } from 'vitest'

import { App } from './app'
import { signedInKey } from './boot-variant'

import { createQueryClient, useSignOut } from '@/api/queries'
import i18n from '@/i18n'
import { setupMockApi } from '@/test/server'

const mock = setupMockApi()

async function renderAt(path: string) {
  await act(() => i18n.changeLanguage('en'))
  window.history.replaceState(null, '', path)
  return render(<App />)
}

/**
 * The mark that tells the next first paint (theme-init.js) to draw the
 * photo pages: set while signed in, gone once signed out.
 */
describe('the signed-in mark', () => {
  it('is written once the session says someone is signed in', async () => {
    mock.reset('user')
    await renderAt('/')
    expect(await screen.findByRole('heading', { name: 'Photos', level: 1 })).toBeInTheDocument()
    expect(window.localStorage.getItem(signedInKey)).toBe('1')
  })

  it('is cleared when the session says nobody is, and the redirect is drawn plain', async () => {
    window.localStorage.setItem(signedInKey, '1')
    document.documentElement.dataset.boot = 'photos'
    await renderAt('/')
    await waitFor(() => expect(window.location.pathname).toBe('/login'))
    expect(window.localStorage.getItem(signedInKey)).toBeNull()
    expect(document.documentElement.dataset.boot).toBe('plain')
  })

  it('is cleared when signing out', async () => {
    mock.reset('user')
    window.localStorage.setItem(signedInKey, '1')
    const client = createQueryClient()
    const wrapper = ({ children }: { children: ReactNode }) => (
      <QueryClientProvider client={client}>{children}</QueryClientProvider>
    )
    const { result } = renderHook(() => useSignOut(), { wrapper })
    await act(() => result.current.mutateAsync())
    expect(window.localStorage.getItem(signedInKey)).toBeNull()
  })
})
