import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { act, renderHook, waitFor } from '@testing-library/react'
import type { ReactNode } from 'react'
import { describe, expect, it } from 'vitest'

import { api } from './client'
import { isApiError } from './errors'
import { useSaveNotificationChoice } from './personal'
import { queryKeys } from './queries'
import type { NotificationPreferences, Session } from './types'

import { setupMockApi } from '@/test/server'

const mock = setupMockApi()

async function start(scenario: 'user' | 'admin', ...tweaks: string[]) {
  mock.reset(scenario, ...tweaks)
  const client = new QueryClient({ defaultOptions: { mutations: { retry: false } } })
  client.setQueryData(queryKeys.session, await api.session.get())
  const wrapper = ({ children }: { children: ReactNode }) => (
    <QueryClientProvider client={client}>{children}</QueryClientProvider>
  )
  const hook = renderHook(() => useSaveNotificationChoice(), { wrapper })
  const shown = (): NotificationPreferences | undefined =>
    client.getQueryData<Session>(queryKeys.session)?.user?.preferences.notifications
  const saved = () => mock.db.users.find((u) => u.id === mock.db.session.userId)?.notifications
  return { client, hook, shown, saved }
}

describe('saving a notification choice', () => {
  it('shows it at once and saves all three kinds', async () => {
    const { client, hook, shown, saved } = await start('user')
    act(() => hook.result.current.save('syncReports', true))
    await waitFor(() => expect(shown()?.syncReports).toBe(true))
    await waitFor(() => expect(client.isMutating()).toBe(0))
    expect(saved()).toEqual({ accountProblems: true, syncReports: true, system: true })
    expect(hook.result.current.error).toBeNull()
  })

  it('puts back only the choice whose save failed, and keeps a later one', async () => {
    const { client, hook, shown, saved } = await start('admin', 'preferences-unreachable')
    act(() => {
      hook.result.current.save('accountProblems', false)
      hook.result.current.save('syncReports', true)
    })
    await waitFor(() => expect(client.isMutating()).toBe(0))
    expect(shown()).toEqual({ accountProblems: true, syncReports: true, system: true })
    // The second save went after the first had failed, so it did not carry its change.
    expect(saved()).toEqual({ accountProblems: true, syncReports: true, system: true })
    const error = hook.result.current.error
    expect(isApiError(error) && error.code).toBe('network.unreachable')
    // The next choice clears the error.
    act(() => hook.result.current.save('system', false))
    await waitFor(() => expect(client.isMutating()).toBe(0))
    expect(hook.result.current.error).toBeNull()
    expect(saved()).toEqual({ accountProblems: true, syncReports: true, system: false })
  })

  it('leaves a choice made again while its first save failed', async () => {
    const { client, hook, shown, saved } = await start('admin', 'preferences-unreachable')
    act(() => {
      hook.result.current.save('syncReports', true)
      hook.result.current.save('syncReports', false)
    })
    await waitFor(() => expect(client.isMutating()).toBe(0))
    expect(shown()?.syncReports).toBe(false)
    expect(saved()?.syncReports).toBe(false)
  })
})
