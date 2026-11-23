import { afterEach, describe, expect, it, vi } from 'vitest'

import { api } from '@/api/client'
import { linkApi } from '@/api/link'
import type { NewAccountRequest } from '@/api/types'
import { mockPassword } from '@/mocks/db'
import { setupMockApi } from '@/test/server'

import { mockAppleCode } from './link'

const mock = setupMockApi()

afterEach(() => {
  vi.useRealTimers()
})

async function as(username: string) {
  await api.session.get()
  await api.session.signIn({ username, password: mockPassword })
}

async function verified(appleId = 'hua.family@example.com') {
  const session = await linkApi.start({
    appleId,
    password: mockPassword,
    realm: 'global',
    keepPassword: true,
  })
  return linkApi.verify(session.id, mockAppleCode)
}

function request(session: string, extra: Partial<NewAccountRequest> = {}): NewAccountRequest {
  return {
    session,
    name: 'Hua family',
    ownerId: 'u_hua',
    viewerIds: [],
    backupFolder: '/photos/hua-family',
    template: '{yyyy}/{mm}/{dd}/{filename}',
    policy: { mode: 'vault', mirrorAfterDays: 7 },
    schedule: { enabled: true, everyMinutes: 1440, cron: null, windows: [] },
    versions: {
      originals: true,
      edited: true,
      liveVideos: true,
      rawPairs: true,
      renditions: true,
      recentlyDeleted: true,
    },
    filters: { albums: [], from: null, to: null, media: [], recent: null },
    firstRun: 'sync',
    ...extra,
  }
}

const failure = (promise: Promise<unknown>) => promise.catch((e: unknown) => e)

describe('the link mock', () => {
  it('tells a user when linking is off, and refuses the sign-in', async () => {
    mock.reset('user', 'users-may-not-link')
    await api.session.get()
    const context = await linkApi.context()
    expect(context.allowed).toBe(false)
    expect(context.reason?.code).toBe('link.not_allowed')
    expect(context.people).toEqual([])
    await expect(
      failure(
        linkApi.start({
          appleId: 'a@example.com',
          password: 'x',
          realm: 'global',
          keepPassword: true,
        }),
      ),
    ).resolves.toMatchObject({ status: 403, code: 'link.not_allowed' })
  })

  it('lists the folders under the roots, marking those in use', async () => {
    mock.reset('admin')
    await api.session.get()
    const context = await linkApi.context()
    expect(context.canChooseOwner).toBe(true)
    expect(context.people.map((p) => p.username)).toContain('hua')
    const photos = context.roots.find((r) => r.path === '/photos')
    expect(photos?.folders).toContainEqual({ path: '/photos/hua', name: 'hua', inUse: true })
    expect(photos?.folders).toContainEqual({
      path: '/photos/old-iphone',
      name: 'old-iphone',
      inUse: false,
    })
  })

  it('answers the way troublesome Apple IDs do', async () => {
    mock.reset('user')
    await api.session.get()
    const start = (appleId: string, password = mockPassword) =>
      failure(linkApi.start({ appleId, password, realm: 'global', keepPassword: true }))
    await expect(start('a@example.com', 'nope')).resolves.toMatchObject({
      status: 422,
      fields: { password: { code: 'apple.wrong_password' } },
    })
    await expect(start('sms@example.com')).resolves.toMatchObject({ code: 'apple.sms_only' })
    await expect(start('key@example.com')).resolves.toMatchObject({ code: 'apple.security_key' })
    await expect(start('locked@example.com')).resolves.toMatchObject({
      code: 'apple.account_locked',
    })
    await expect(start('busy@example.com')).resolves.toMatchObject({
      status: 429,
      code: 'apple.throttled',
      args: { minutes: 15 },
    })
    await expect(start('hua.wang@example.com')).resolves.toMatchObject({
      code: 'apple.already_linked',
      args: { account: "Hua's iCloud" },
    })
    // Five wrong passwords: Apple limits sign-ins.
    for (let i = 0; i < 4; i += 1) await start('b@example.com', 'nope')
    await expect(start('b@example.com', 'nope')).resolves.toMatchObject({ code: 'apple.throttled' })
    await expect(start('b@example.com')).resolves.toMatchObject({ code: 'apple.throttled' })
  })

  it('takes the code, refuses wrong ones, and ends the session after five', async () => {
    mock.reset('user')
    await api.session.get()
    const session = await linkApi.start({
      appleId: 'hua.family@example.com',
      password: mockPassword,
      realm: 'global',
      keepPassword: true,
    })
    expect(session).toMatchObject({ state: 'code_sent', codeLength: 6, library: null })
    await expect(failure(linkApi.verify(session.id, '000000'))).resolves.toMatchObject({
      status: 422,
      fields: { code: { code: 'apple.code_wrong' } },
    })
    for (let i = 0; i < 3; i += 1) await failure(linkApi.verify(session.id, '000000'))
    await expect(failure(linkApi.verify(session.id, '000000'))).resolves.toMatchObject({
      status: 409,
      code: 'apple.too_many_codes',
    })
    await expect(failure(linkApi.verify(session.id, mockAppleCode))).resolves.toMatchObject({
      status: 410,
      code: 'link.session_expired',
    })
  })

  it('sends another code only after a short wait, and drops sessions that ran out', async () => {
    vi.useFakeTimers({ toFake: ['Date'] })
    mock.reset('user')
    await api.session.get()
    const session = await linkApi.start({
      appleId: 'hua.family@example.com',
      password: mockPassword,
      realm: 'global',
      keepPassword: false,
    })
    await expect(failure(linkApi.resend(session.id))).resolves.toMatchObject({
      status: 429,
      code: 'apple.code_too_soon',
      args: { seconds: 30 },
    })
    vi.setSystemTime(Date.now() + 31_000)
    const again = await linkApi.resend(session.id)
    expect(Date.parse(again.codeSentAt ?? '')).toBeGreaterThan(Date.parse(session.codeSentAt ?? ''))
    vi.setSystemTime(Date.now() + 11 * 60_000)
    await expect(failure(linkApi.verify(session.id, mockAppleCode))).resolves.toMatchObject({
      status: 410,
    })
  })

  it('refuses Advanced Data Protection once the code is in', async () => {
    mock.reset('user')
    await api.session.get()
    const session = await linkApi.start({
      appleId: 'adp@example.com',
      password: mockPassword,
      realm: 'global',
      keepPassword: true,
    })
    await expect(failure(linkApi.verify(session.id, mockAppleCode))).resolves.toMatchObject({
      status: 409,
      code: 'apple.adp',
    })
  })

  it('creates the account from a verified session and starts its first sync', async () => {
    mock.reset('user')
    await api.session.get()
    const session = await verified()
    expect(session).toMatchObject({ state: 'verified', firstName: 'Hua' })
    expect(session.library?.itemCount).toBe(4_812)
    const detail = await linkApi.create(request(session.id))
    expect(detail).toMatchObject({
      name: 'Hua family',
      status: 'syncing',
      owner: { id: 'u_hua' },
      backupFolder: { path: '/photos/hua-family' },
      signIn: { passwordStored: true, state: 'valid' },
      canManage: true,
    })
    expect(detail.sync?.cause).toBe('manual')
    expect(mock.db.audit.at(-1)).toMatchObject({
      action: 'account.create',
      message: '{actor} added an iCloud account.',
      args: { actor: 'Hua Wang' },
    })
    // The session is used up.
    await expect(failure(linkApi.create(request(session.id)))).resolves.toMatchObject({
      status: 410,
    })
  })

  it('checks the folder, the template and the owner like the catalog', async () => {
    mock.reset('user')
    await api.session.get()
    const session = await verified()
    const fields = async (extra: Partial<NewAccountRequest>) =>
      ((await failure(linkApi.create(request(session.id, extra)))) as { fields?: unknown }).fields
    await expect(fields({ backupFolder: '/photos' })).resolves.toMatchObject({
      backupFolder: { code: 'folder.outside_roots' },
    })
    await expect(fields({ backupFolder: '/etc/hua' })).resolves.toMatchObject({
      backupFolder: { code: 'folder.outside_roots' },
    })
    await expect(fields({ backupFolder: '/photos/hua' })).resolves.toMatchObject({
      backupFolder: { code: 'folder.in_use' },
    })
    await expect(fields({ backupFolder: '/photos/hua/more' })).resolves.toMatchObject({
      backupFolder: { code: 'folder.in_use' },
    })
    await expect(fields({ backupFolder: '/photos/..' })).resolves.toMatchObject({
      backupFolder: { code: 'folder.name_invalid' },
    })
    await expect(fields({ template: '{yyyy}' })).resolves.toMatchObject({
      template: { code: 'template.invalid' },
    })
    await expect(fields({ name: ' ' })).resolves.toMatchObject({
      name: { code: 'account.name_required' },
    })
    await expect(
      failure(linkApi.create(request(session.id, { ownerId: 'u_ming' }))),
    ).resolves.toMatchObject({
      status: 403,
      code: 'auth.forbidden',
    })
  })

  it('lets administrators choose the owner and viewers; a dry run leaves the account new', async () => {
    vi.useFakeTimers({ toFake: ['Date'] })
    mock.reset('admin')
    await api.session.get()
    const session = await verified('qiang.work@example.com')
    const detail = await linkApi.create(
      request(session.id, {
        ownerId: 'u_qiang',
        viewerIds: ['u_meiling', 'u_hua'],
        backupFolder: '/photos-2/qiang',
        firstRun: 'dry_run',
      }),
    )
    expect(detail.owner.id).toBe('u_qiang')
    expect(detail.viewers.map((v) => v.id)).toEqual(['u_meiling', 'u_hua'])
    // The household's history comes first; then what this request did.
    expect(mock.db.audit.slice(-3).map((a) => a.action)).toEqual([
      'account.create',
      'access.self_grant',
      'access.grant',
    ])
    vi.setSystemTime(Date.now() + 60_000)
    const after = await failure(
      fetch(new URL(`/api/v1/accounts/${detail.id}`, window.location.href)).then((r) => r.json()),
    )
    expect(after).toMatchObject({ status: 'new', lastSuccessAt: null, itemCount: 0 })
  })

  it('signs an account in again: the owner and administrators, not viewers', async () => {
    mock.reset('user', 'hua-sees-ming')
    await as('hua')
    await expect(failure(linkApi.signInAgain('a_ming', {}))).resolves.toMatchObject({
      status: 403,
      code: 'auth.forbidden',
    })
    await expect(failure(linkApi.signInAgain('a_meiling', {}))).resolves.toMatchObject({
      status: 404,
    })
  })

  it('renews the sign-in with the stored password and resumes the schedule', async () => {
    mock.reset('admin')
    await api.session.get()
    const session = await linkApi.signInAgain('a_meiling', {})
    expect(session).toMatchObject({ purpose: 'sign_in_again', accountId: 'a_meiling' })
    await linkApi.verify(session.id, mockAppleCode)
    const account = mock.db.accounts.find((a) => a.id === 'a_meiling')
    expect(account?.status).toBe('ok')
    expect(account?.detail.statusDetail).toBeNull()
    expect(account?.nextRunAt).not.toBeNull()
    expect(account?.detail.trustExpiresAt).toBeGreaterThan(Date.now() + 29 * 86_400_000)
    expect(
      mock.db.notifications.filter((n) => n.accountId === 'a_meiling' && n.needsAction),
    ).toEqual([])
  })

  it('asks for the password when it is not stored or Apple refuses the stored one', async () => {
    mock.reset('admin', 'password-not-stored')
    await api.session.get()
    await expect(failure(linkApi.signInAgain('a_meiling', {}))).resolves.toMatchObject({
      fields: { password: { code: 'apple.password_required' } },
    })
    const session = await linkApi.signInAgain('a_meiling', {
      password: mockPassword,
      keepPassword: true,
    })
    await linkApi.verify(session.id, mockAppleCode)
    expect(mock.db.accounts.find((a) => a.id === 'a_meiling')?.detail.passwordStored).toBe(true)

    mock.reset('admin', 'stored-password-changed')
    await api.session.get()
    await expect(failure(linkApi.signInAgain('a_meiling', {}))).resolves.toMatchObject({
      fields: { password: { code: 'apple.stored_password_wrong' } },
    })
  })

  it('needs no code while Apple still trusts the host', async () => {
    mock.reset('super-admin', 'apple-trusted')
    await api.session.get()
    const session = await linkApi.signInAgain('a_ming', {})
    expect(session.state).toBe('verified')
  })
})
