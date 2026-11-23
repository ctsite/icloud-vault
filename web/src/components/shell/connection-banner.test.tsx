import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { act, render, screen } from '@testing-library/react'
import { http, HttpResponse } from 'msw'
import { describe, expect, it, vi } from 'vitest'

import { ConnectionBanner } from './connection-banner'

import { api } from '@/api/client'
import { setupMockApi } from '@/test/server'

const mock = setupMockApi()

function renderBanner(client = new QueryClient()) {
  return render(
    <QueryClientProvider client={client}>
      <ConnectionBanner />
    </QueryClientProvider>,
  )
}

describe('the connection banner', () => {
  it('appears when a request cannot reach the service, and goes when one gets through', async () => {
    mock.reset('user')
    renderBanner()
    expect(screen.queryByText("Can't reach Vault for iCloud")).toBeNull()
    mock.server.use(http.get('*/api/v1/session', () => HttpResponse.error()))
    await act(() => api.session.get().catch(() => undefined))
    expect(screen.getByText("Can't reach Vault for iCloud")).toBeVisible()
    mock.server.resetHandlers()
    await act(() => api.session.get())
    expect(screen.queryByText("Can't reach Vault for iCloud")).toBeNull()
  })

  it('reloads what is shown once the service answers again', async () => {
    mock.reset('user')
    const client = new QueryClient()
    const reload = vi.spyOn(client, 'invalidateQueries')
    renderBanner(client)
    mock.server.use(http.get('*/api/v1/session', () => HttpResponse.error()))
    await act(() => api.session.get().catch(() => undefined))
    expect(reload).not.toHaveBeenCalled()
    mock.server.resetHandlers()
    await act(() => api.session.get())
    expect(reload).toHaveBeenCalledTimes(1)
  })

  it('says so when the device is offline', () => {
    renderBanner()
    const onLine = Object.getOwnPropertyDescriptor(Navigator.prototype, 'onLine')
    Object.defineProperty(Navigator.prototype, 'onLine', { configurable: true, get: () => false })
    try {
      act(() => void window.dispatchEvent(new Event('offline')))
      expect(screen.getByText("You're offline")).toBeVisible()
    } finally {
      if (onLine) Object.defineProperty(Navigator.prototype, 'onLine', onLine)
      act(() => void window.dispatchEvent(new Event('online')))
    }
    expect(screen.queryByText("You're offline")).toBeNull()
  })
})
