import { http, HttpResponse } from 'msw'
import { describe, expect, it, vi } from 'vitest'

import { api, onUnauthenticated, onUserChanged, setCsrfToken } from './client'
import { ApiError, errorMessage, fieldMessage } from './errors'

import i18n from '@/i18n'
import { mockPassword, mockTotpCode } from '@/mocks/db'
import { setupMockApi } from '@/test/server'

const mock = setupMockApi()
const t = i18n.getFixedT('en')

describe('the API client against the mock API', () => {
  it('reads the session and keeps its CSRF token for later requests', async () => {
    const session = await api.session.get()
    expect(session.state).toBe('anonymous')
    expect(session.csrfToken).toMatch(/^[0-9a-f]{32}$/)
    const signedIn = await api.session.signIn({ username: 'hua', password: mockPassword })
    expect(signedIn.state).toBe('authenticated')
    expect(signedIn.user?.role).toBe('user')
    expect(signedIn.superAdministrator?.displayName).toBe('Ming Wang')
  })

  it('refuses a state-changing request without the CSRF token', async () => {
    setCsrfToken('wrong')
    let seen: Request | undefined
    mock.server.events.on('request:start', ({ request }) => {
      seen ??= request
    })
    // The client fetches a fresh token once and retries.
    const session = await api.session.signIn({ username: 'hua', password: mockPassword })
    expect(session.state).toBe('authenticated')
    expect(seen?.headers.get('X-CSRF-Token')).toBe('wrong')
  })

  it('reports a wrong password with the attempts left, as a translated message', async () => {
    await api.session.get()
    const error = await api.session
      .signIn({ username: 'hua', password: 'nope' })
      .catch((e: unknown) => e)
    expect(error).toBeInstanceOf(ApiError)
    expect(error).toMatchObject({ status: 401, code: 'auth.invalid_credentials' })
    expect(errorMessage(t, error)).toBe(
      'The user name or password is not right. 4 more failed tries lock sign-in for 15 minutes.',
    )
    expect(errorMessage(i18n.getFixedT('zh-TW'), error)).not.toContain('user name')
  })

  it('locks sign-in after five wrong passwords', async () => {
    await api.session.get()
    for (let i = 0; i < 4; i += 1) {
      await api.session.signIn({ username: 'hua', password: 'nope' }).catch(() => undefined)
    }
    const error = await api.session
      .signIn({ username: 'hua', password: 'nope' })
      .catch((e: unknown) => e)
    expect(error).toMatchObject({ status: 429, code: 'auth.locked' })
    expect(errorMessage(t, error)).toContain('Try again in 15 minutes')
  })

  it('asks for the second step when the user has TOTP, and accepts a recovery code once', async () => {
    await api.session.get()
    const first = await api.session.signIn({ username: 'meiling', password: mockPassword })
    expect(first).toMatchObject({ state: 'totp_required', pendingUsername: 'meiling', user: null })
    const wrong = await api.session.totp({ code: '000000' }).catch((e: unknown) => e)
    expect(wrong).toMatchObject({ code: 'auth.totp_invalid' })
    const done = await api.session.totp({ recoveryCode: 'h4kd-92mf' })
    expect(done.state).toBe('authenticated')
    expect(done.user?.totp.recoveryCodesRemaining).toBe(7)
    await api.session.signOut()
    await api.session.signIn({ username: 'meiling', password: mockPassword })
    const reused = await api.session.totp({ recoveryCode: 'H4KD-92MF' }).catch((e: unknown) => e)
    expect(reused).toMatchObject({ code: 'auth.recovery_code_invalid' })
    expect((await api.session.totp({ code: mockTotpCode })).state).toBe('authenticated')
  })

  it('tells listeners when the session is gone', async () => {
    const listener = vi.fn()
    const stop = onUnauthenticated(listener)
    await api.session.get()
    await expect(api.me.get()).rejects.toMatchObject({ status: 401, code: 'auth.unauthenticated' })
    expect(listener).toHaveBeenCalledOnce()
    stop()
  })

  it('returns field errors for validation failures', async () => {
    mock.reset('user')
    await api.session.get()
    const error = await api.me
      .changePassword({ currentPassword: mockPassword, newPassword: '' })
      .catch((e: unknown) => e)
    expect(error).toMatchObject({ status: 422, code: 'validation.failed' })
    expect(fieldMessage(t, error, 'newPassword')).toBe('Enter a password.')
    expect(fieldMessage(t, error, 'currentPassword')).toBeUndefined()
  })

  it('maps network failures and unknown server errors to messages', async () => {
    mock.server.use(
      http.get('/api/v1/accounts', () => HttpResponse.error()),
      http.get('/api/v1/attention', () => new HttpResponse('boom', { status: 500 })),
    )
    const offline = await api.accounts.list().catch((e: unknown) => e)
    expect(offline).toMatchObject({ status: 0, code: 'network.unreachable' })
    expect(errorMessage(t, offline)).toContain("Can't reach Vault for iCloud")
    const broken = await api.attention.get().catch((e: unknown) => e)
    expect(broken).toMatchObject({ status: 500, code: 'server.error' })
  })

  it("sends the page's user and reports once when the session is someone else", async () => {
    mock.reset('super-admin', 'acting-meiling')
    const session = await api.session.get()
    expect(session.user?.id).toBe('u_meiling')
    let seen: Request | undefined
    mock.server.events.on('request:start', ({ request }) => {
      if (new URL(request.url).pathname === '/api/v1/accounts') seen ??= request
    })
    await api.accounts.list()
    expect(seen?.headers.get('X-Session-User')).toBe('u_meiling')

    const listener = vi.fn()
    const stop = onUserChanged(listener)
    // It ended after an hour without activity: every request after that is refused, told once.
    mock.tweak('acting-ends-idle')
    await expect(api.accounts.list()).rejects.toMatchObject({
      status: 409,
      code: 'auth.user_changed',
    })
    await expect(api.attention.get()).rejects.toMatchObject({ code: 'auth.user_changed' })
    expect(listener).toHaveBeenCalledTimes(1)
    expect(listener).toHaveBeenCalledWith({ name: 'Ming Wang', reason: 'idle' })
    // Once the page reads the session, requests go through as Ming.
    const mine = await api.session.get()
    expect(mine.user?.id).toBe('u_ming')
    expect(mine.impersonator ?? null).toBeNull()
    await expect(api.accounts.list()).resolves.toBeTruthy()
    stop()
  })

  it('narrows accounts to what the user may see', async () => {
    mock.reset('user')
    await api.session.get()
    const mine = await api.accounts.list()
    expect(mine.items.map((a) => a.id)).toEqual(['a_hua'])
    // The super administrator too sees only what is theirs or shared with them.
    mock.reset('super-admin')
    // The page reads the session again: requests made for the user before are refused.
    await expect(api.accounts.list()).rejects.toMatchObject({
      status: 409,
      code: 'auth.user_changed',
    })
    await api.session.get()
    const seen = await api.accounts.list()
    expect(seen.items.map((a) => a.id)).not.toContain('a_dad')
    expect(seen.items.find((a) => a.id === 'a_meiling')?.access).toBe('viewer')
    const managed = (await fetch(
      new URL('/api/v1/accounts?scope=manage', window.location.href),
    ).then((r) => r.json())) as {
      items: { id: string; access: string }[]
    }
    expect(managed.items).toHaveLength(5)
    expect(managed.items.find((a) => a.id === 'a_dad')?.access).toBe('none')
  })

  it('lists notifications with action items first and marks them read', async () => {
    mock.reset('admin')
    await api.session.get()
    const list = await api.notifications.list('all')
    expect(list.needsActionCount).toBe(3)
    expect(list.items.slice(0, 3).every((n) => n.needsAction)).toBe(true)
    const actionOnly = await api.notifications.list('needs_action')
    expect(actionOnly.items).toHaveLength(3)
    await api.notifications.markAllRead()
    expect((await api.notifications.list('all')).unreadCount).toBe(0)
  })
})

describe('first-run setup', () => {
  it('needs the setup code before the first administrator, who becomes the super administrator', async () => {
    mock.reset('first-run')
    expect((await api.session.get()).state).toBe('setup_required')
    expect(await api.setup.status()).toEqual({ step: 'code' })
    await expect(
      api.setup.createAdmin({ username: 'ming', displayName: 'Ming', password: mockPassword }),
    ).rejects.toMatchObject({ code: 'setup.code_required' })
    await expect(api.setup.verifyCode({ code: 'nope' })).rejects.toMatchObject({
      code: 'setup.code_invalid',
    })
    expect(await api.setup.verifyCode({ code: 'k7qp 4xwm 9tda' })).toEqual({ step: 'admin' })
    const invalid = await api.setup
      .createAdmin({ username: 'M', displayName: '', password: '' })
      .catch((e: unknown) => e)
    expect(invalid).toMatchObject({
      code: 'validation.failed',
      fields: {
        username: { code: 'username.invalid' },
        displayName: { code: 'display_name.required' },
        password: { code: 'password.required' },
      },
    })
    expect(fieldMessage(t, invalid, 'password')).toBe('Enter a password.')
    const session = await api.setup.createAdmin({
      username: 'ming',
      displayName: 'Ming',
      password: mockPassword,
    })
    expect(session.state).toBe('authenticated')
    expect(session.user?.role).toBe('super_admin')
    expect(await api.setup.status()).toEqual({ step: 'done' })
  })
})
