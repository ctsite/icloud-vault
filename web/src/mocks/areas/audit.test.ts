import { describe, expect, it } from 'vitest'

import { matchesAction } from './audit'

import { accountsApi } from '@/api/accounts'
import { auditApi } from '@/api/audit'
import { api } from '@/api/client'
import { ApiError } from '@/api/errors'
import { usersApi } from '@/api/users'
import { setupMockApi } from '@/test/server'

const mock = setupMockApi()

async function as(scenario: 'user' | 'admin' | 'super-admin', ...tweaks: string[]) {
  mock.reset(scenario, ...tweaks)
  await api.session.get()
}

describe('the audit log mock', () => {
  it('lists the history newest first, a page at a time', async () => {
    await as('admin')
    const first = await auditApi.list({ limit: 20 })
    expect(first.items).toHaveLength(20)
    expect(Date.parse(first.items[0]?.at ?? '')).toBeLessThanOrEqual(Date.now())
    const times = first.items.map((e) => Date.parse(e.at))
    expect([...times].sort((a, b) => b - a)).toEqual(times)
    expect(first.nextBefore).toBe(first.items.at(-1)?.id)
    const second = await auditApi.list({ limit: 20, before: first.nextBefore ?? '' })
    expect(second.items[0]?.id).not.toBe(first.items[0]?.id)
    const all = await auditApi.list({ limit: 500 })
    expect(all.nextBefore).toBeNull()
    expect(all.items.at(-1)).toMatchObject({
      action: 'setup.complete',
      actorName: 'system',
      args: { target: 'ming' },
    })
  })

  it('filters by actor, account, actions and time', async () => {
    await as('admin')
    const ming = await auditApi.list({ actor: 'u_ming', limit: 500 })
    expect(ming.items.every((e) => e.actorUserId === 'u_ming')).toBe(true)
    const dad = await auditApi.list({ account: 'a_dad', limit: 500 })
    expect(dad.items.map((e) => e.action)).toEqual(['account.create'])
    const tokens = await auditApi.list({ action: 'token.*,integration.*', limit: 500 })
    expect(new Set(tokens.items.map((e) => e.action))).toEqual(
      new Set(['token.create', 'integration.create']),
    )
    const exact = await auditApi.list({ action: 'auth.locked' })
    expect(exact.items).toHaveLength(1)
    const day = await auditApi.list({
      since: new Date(Date.now() - 24 * 3_600_000).toISOString(),
      limit: 500,
    })
    expect(day.items.every((e) => Date.parse(e.at) >= Date.now() - 24 * 3_600_000)).toBe(true)
    expect(day.items.length).toBeLessThan(ming.items.length + 20)
  })

  it("shows what other handlers log, under the server's action names", async () => {
    await as('admin')
    await usersApi.update('u_hua', { disabled: true })
    await accountsApi.addViewer('a_dad', 'u_meiling')
    const { items } = await auditApi.list({ limit: 2 })
    expect(items[0]).toMatchObject({
      action: 'access.self_grant',
      actorUserId: 'u_meiling',
      actorName: 'meiling',
      accountId: 'a_dad',
      message: '{actor} gave themself access to an iCloud account.',
    })
    expect(items[1]).toMatchObject({ action: 'user.disable', args: { target: 'hua' } })
  })

  it('is for administrators only', async () => {
    await as('user')
    const error = await auditApi.list({}).catch((e: unknown) => e)
    expect(error).toBeInstanceOf(ApiError)
    expect(error).toMatchObject({ status: 403, code: 'auth.forbidden' })
  })

  it('matches actions exactly or by a prefix', () => {
    expect(matchesAction('user.create', 'user.*')).toBe(true)
    expect(matchesAction('user.create', 'auth.*, user.create')).toBe(true)
    expect(matchesAction('users.create', 'user.*')).toBe(false)
    expect(matchesAction('user.create', 'user.update')).toBe(false)
  })
})
