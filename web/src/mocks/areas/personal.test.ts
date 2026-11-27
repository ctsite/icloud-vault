import { describe, expect, it } from 'vitest'

import { api } from '@/api/client'
import { ApiError } from '@/api/errors'
import { personalApi } from '@/api/personal'
import { usersApi } from '@/api/users'
import { mockPassword } from '@/mocks/db'
import { setupMockApi } from '@/test/server'

const mock = setupMockApi()

async function as(scenario: 'user' | 'admin' | 'super-admin', ...tweaks: string[]) {
  mock.reset(scenario, ...tweaks)
  await api.session.get()
}

async function failure(promise: Promise<unknown>): Promise<ApiError> {
  const error = await promise.then(
    () => undefined,
    (e: unknown) => e,
  )
  if (!(error instanceof ApiError)) throw new Error('expected the request to fail')
  return error
}

describe('the signed-in browsers mock, as the server', () => {
  it('lists the own browsers, newest sign-in first, this one marked', async () => {
    await as('admin')
    const { items } = await personalApi.sessions()
    expect(items).toHaveLength(4)
    expect(items.filter((s) => s.current)).toHaveLength(1)
    const ids = items.map((s) => Number(s.id))
    expect(ids).toEqual([...ids].sort((a, b) => b - a))
    for (const s of items) {
      expect(s.id).toMatch(/^\d+$/)
      expect(Date.parse(s.lastSeenAt)).toBeGreaterThanOrEqual(Date.parse(s.createdAt))
      expect(Date.parse(s.expiresAt)).toBeGreaterThan(Date.now())
      // At most 7 days after the last use and 30 after signing in.
      expect(Date.parse(s.expiresAt)).toBeLessThanOrEqual(Date.parse(s.lastSeenAt) + 7 * 86_400_000)
      expect(Date.parse(s.expiresAt)).toBeLessThanOrEqual(Date.parse(s.createdAt) + 30 * 86_400_000)
    }
    expect(items.map((s) => s.userAgent).join(' ')).toMatch(/iPhone.*Edg\/|Edg\/.*iPhone/s)
    // The users area counts the same browsers.
    await expect(usersApi.detail('u_meiling')).resolves.toMatchObject({ sessions: 4 })
  })

  it('has only this browser for Hua', async () => {
    await as('user')
    const { items } = await personalApi.sessions()
    expect(items).toEqual([expect.objectContaining({ current: true, ip: '192.168.1.20' })])
  })

  it('signs out one browser, which is then gone, and audits it', async () => {
    await as('admin')
    const before = (await personalApi.sessions()).items
    const other = before.find((s) => !s.current)
    if (!other) throw new Error('no other browser')
    await expect(personalApi.revokeSession(other.id)).resolves.toBeUndefined()
    const after = (await personalApi.sessions()).items
    expect(after.map((s) => s.id)).not.toContain(other.id)
    expect(after).toHaveLength(3)
    expect(mock.db.audit.at(-1)).toMatchObject({
      action: 'auth.session_revoke',
      message: '{actor} signed out one of their browsers.',
      args: { actor: 'meiling' },
      targetType: 'session',
      targetId: other.id,
    })
    await expect(usersApi.detail('u_meiling')).resolves.toMatchObject({ sessions: 3 })
    // Already signed out: not found, as the server answers.
    expect(await failure(personalApi.revokeSession(other.id))).toMatchObject({
      status: 404,
      code: 'not_found',
    })
  })

  it("answers not found for another user's browser or an id that is not one", async () => {
    await as('super-admin')
    const ming = (await personalApi.sessions()).items.map((s) => s.id)
    await as('admin')
    const meiling = (await personalApi.sessions()).items.map((s) => s.id)
    const foreign = ming.find((id) => !meiling.includes(id))
    expect(foreign).toBeDefined()
    for (const id of [foreign ?? '0', 'abc', '-1', '99999']) {
      expect(await failure(personalApi.revokeSession(id))).toMatchObject({
        status: 404,
        code: 'not_found',
      })
    }
  })

  it('signs out every other browser and says how many', async () => {
    await as('super-admin')
    await expect(personalApi.revokeOtherSessions()).resolves.toEqual({ count: 2 })
    const { items } = await personalApi.sessions()
    expect(items).toEqual([expect.objectContaining({ current: true })])
    expect(mock.db.audit.at(-1)).toMatchObject({
      action: 'auth.sessions_revoke',
      message: '{actor} signed {target} out of every browser.',
      args: { actor: 'ming', target: 'ming' },
    })
    await expect(personalApi.revokeOtherSessions()).resolves.toEqual({ count: 0 })
  })

  it('signs this browser out when its own session is signed out', async () => {
    await as('admin')
    const here = (await personalApi.sessions()).items.find((s) => s.current)
    if (!here) throw new Error('no current session')
    await personalApi.revokeSession(here.id)
    await expect(api.session.get()).resolves.toMatchObject({ state: 'anonymous', user: null })
    expect(await failure(personalApi.sessions())).toMatchObject({ status: 401 })
  })

  it('starts a new session for a new sign-in and ends it on signing out', async () => {
    await as('admin')
    const first = (await personalApi.sessions()).items.find((s) => s.current)
    await api.session.signOut()
    await api.session.signIn({ username: 'hua', password: mockPassword })
    const hua = (await personalApi.sessions()).items
    // Hua's browser elsewhere, and this one.
    expect(hua).toHaveLength(2)
    const here = hua.find((s) => s.current)
    expect(here?.id).not.toBe(first?.id)
    expect(Number(here?.id)).toBeGreaterThan(Number(first?.id))
    await api.session.signOut()
    await api.session.signIn({ username: 'hua', password: mockPassword })
    const again = (await personalApi.sessions()).items
    expect(again).toHaveLength(2)
    expect(again.map((s) => s.id)).not.toContain(here?.id)
  })

  it('ends the other browsers when the password changes', async () => {
    await as('admin')
    await api.me.changePassword({
      currentPassword: mockPassword,
      newPassword: 'a brand new passphrase',
    })
    await api.session.get()
    const { items } = await personalApi.sessions()
    expect(items).toEqual([expect.objectContaining({ current: true })])
  })

  it('follows an administrator signing a user out of every browser', async () => {
    await as('super-admin')
    await usersApi.signOut('u_meiling')
    await api.session.signOut()
    await api.session.signIn({ username: 'hua', password: mockPassword })
    // Hua is untouched.
    expect((await personalApi.sessions()).items).toHaveLength(2)
    await as('super-admin')
    await usersApi.signOut('u_meiling')
    await expect(usersApi.detail('u_meiling')).resolves.toMatchObject({ sessions: 0 })
    // Ming signing himself out everywhere else keeps this browser.
    await expect(usersApi.signOut('u_ming')).resolves.toEqual({ count: 2 })
    expect((await personalApi.sessions()).items).toEqual([
      expect.objectContaining({ current: true }),
    ])
  })

  it('is refused to a user who must change their password first', async () => {
    mock.reset('signed-out')
    await api.session.get()
    await api.session.signIn({ username: 'qiang', password: mockPassword })
    expect(await failure(personalApi.sessions())).toMatchObject({
      status: 403,
      code: 'auth.password_change_required',
    })
  })

  it('takes the service away with the list while a tweak says so, until it is back', async () => {
    await as('admin', 'sessions-unreachable')
    for (let i = 0; i < 3; i += 1) {
      expect(await failure(personalApi.sessions())).toMatchObject({ code: 'network.unreachable' })
    }
    expect(await failure(api.session.get())).toMatchObject({ code: 'network.unreachable' })
    mock.tweak('server-back')
    expect((await personalApi.sessions()).items).toHaveLength(4)
  })
})

describe('notification choices', () => {
  it('replaces the choices as a whole, as the server does', async () => {
    await as('admin')
    const all = { accountProblems: false, syncReports: true, system: false }
    await expect(personalApi.saveNotifications({ notifications: all })).resolves.toMatchObject({
      notifications: all,
    })
    // A kind left out takes its default, not what was saved before.
    await expect(
      api.me.updatePreferences({ notifications: { syncReports: true } as never }),
    ).resolves.toMatchObject({
      notifications: { accountProblems: true, syncReports: true, system: true },
    })
    // Other preferences leave them alone.
    await personalApi.saveNotifications({ notifications: all })
    await expect(api.me.updatePreferences({ theme: 'dark' })).resolves.toMatchObject({
      theme: 'dark',
      notifications: all,
    })
  })

  it('fails the next save when a tweak says so, then saves again', async () => {
    await as('user', 'preferences-unreachable')
    const all = { accountProblems: true, syncReports: true, system: true }
    expect(await failure(personalApi.saveNotifications({ notifications: all }))).toMatchObject({
      code: 'network.unreachable',
    })
    await expect(personalApi.saveNotifications({ notifications: all })).resolves.toMatchObject({
      notifications: all,
    })
  })
})
