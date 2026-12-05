import { afterEach, describe, expect, it, vi } from 'vitest'

import { api } from '@/api/client'
import type { ApiError } from '@/api/errors'
import { linkApi } from '@/api/link'
import { linkMessages } from '@/api/model/link'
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
    accountFolder: '/icloud/hua-family',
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
    const photos = context.roots.find((r) => r.path === '/icloud')
    expect(photos?.folders).toContainEqual({ path: '/icloud/hua', name: 'hua', inUse: true })
    expect(photos?.folders).toContainEqual({
      path: '/icloud/old-iphone',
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
    // Two wrong passwords within a day: the server itself pauses for a day, and says so.
    await start('b@example.com', 'nope')
    await start('b@example.com', 'nope')
    const pausedAnswer = await start('b@example.com')
    expect(pausedAnswer).toMatchObject({
      status: 429,
      code: 'link.paused',
      serverMessage: linkMessages.pausedRefusedHours,
      args: { reason: 'refused_sign_ins', count: 2, minutes: 1440, hours: 24 },
    })
    expect(Date.parse((pausedAnswer as ApiError).args.retryAt as string)).toBeGreaterThan(
      Date.now(),
    )
    // A refusal with a code the server does not know says so, and counts as
    // a wrong password does: after two, the server pauses.
    for (let i = 0; i < 2; i += 1) {
      await expect(start('odd@example.com')).resolves.toMatchObject({
        status: 409,
        code: 'apple.refused',
        args: { appleCode: '-20999' },
      })
    }
    await expect(start('odd@example.com')).resolves.toMatchObject({
      status: 429,
      code: 'link.paused',
      args: { reason: 'refused_sign_ins', count: 2 },
    })
    // Apple said it is locked: the server answers that itself for a day, without asking.
    await expect(start('locked@example.com')).resolves.toMatchObject({
      status: 409,
      code: 'apple.account_locked',
      args: { minutes: 1440 },
    })
  })

  it('checks one field at a time, as the server does', async () => {
    mock.reset('user')
    await api.session.get()
    const start = (body: Partial<Parameters<typeof linkApi.start>[0]>) =>
      failure(
        linkApi.start({
          appleId: 'c@example.com',
          password: mockPassword,
          realm: 'global',
          keepPassword: true,
          ...body,
        }),
      )
    await expect(start({ appleId: '', password: '' })).resolves.toMatchObject({
      fields: { appleId: { code: 'apple_id.required' } },
    })
    expect(
      ((await start({ appleId: '', password: '' })) as { fields: object }).fields,
    ).not.toHaveProperty('password')
    await expect(start({ appleId: 'not an id' })).resolves.toMatchObject({
      fields: { appleId: { code: 'apple_id.invalid' } },
    })
    await expect(start({ realm: 'moon' as 'global' })).resolves.toMatchObject({
      fields: { realm: { code: 'value.invalid', message: 'This value is not valid.' } },
    })
    await expect(start({ password: 'x'.repeat(1025) })).resolves.toMatchObject({
      fields: { password: { code: 'value.invalid' } },
    })
  })

  it('allows one sign-in per Apple ID and two per person at a time', async () => {
    mock.reset('user')
    await api.session.get()
    const start = (appleId: string) =>
      linkApi.start({ appleId, password: mockPassword, realm: 'global', keepPassword: true })
    const first = await start('d@example.com')
    await expect(failure(start('d@example.com'))).resolves.toMatchObject({
      status: 409,
      code: 'link.in_progress',
    })
    await start('e@example.com')
    await expect(failure(start('f@example.com'))).resolves.toMatchObject({
      status: 429,
      code: 'link.too_many',
      args: { minutes: 1 },
    })
    // Dropping one makes room again.
    await linkApi.cancel(first.id)
    await expect(start('d@example.com')).resolves.toMatchObject({ state: 'code_sent' })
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
    expect(session).toMatchObject({
      state: 'code_sent',
      codeLength: 6,
      library: null,
      attemptsLeft: 5,
      resendsLeft: 5,
    })
    await expect(failure(linkApi.verify(session.id, '000000'))).resolves.toMatchObject({
      status: 422,
      fields: { code: { code: 'apple.code_wrong' } },
    })
    await expect(linkApi.session(session.id)).resolves.toMatchObject({ attemptsLeft: 4 })
    // Not digits: refused without counting.
    await failure(linkApi.verify(session.id, 'abc'))
    await expect(linkApi.session(session.id)).resolves.toMatchObject({ attemptsLeft: 4 })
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
    expect(again.resendsLeft).toBe(4)
    for (let i = 0; i < 4; i += 1) {
      vi.setSystemTime(Date.now() + 31_000)
      await linkApi.resend(session.id)
    }
    vi.setSystemTime(Date.now() + 31_000)
    await expect(failure(linkApi.resend(session.id))).resolves.toMatchObject({
      status: 429,
      code: 'link.resend_limit',
    })
    // A code older than five minutes is refused without asking Apple.
    vi.setSystemTime(Date.now() + 5 * 60_000)
    await expect(failure(linkApi.verify(session.id, mockAppleCode))).resolves.toMatchObject({
      status: 422,
      fields: { code: { code: 'apple.code_wrong' } },
    })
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
    expect(session).toMatchObject({ state: 'verified', firstName: 'Hua', library: null })
    // Another code for a verified session does not fit.
    await expect(failure(linkApi.resend(session.id))).resolves.toMatchObject({
      status: 409,
      code: 'link.wrong_step',
    })
    const detail = await linkApi.create(request(session.id))
    expect(detail).toMatchObject({
      name: 'Hua family',
      status: 'syncing',
      owner: { id: 'u_hua' },
      backupFolder: { path: '/icloud/hua-family/photos' },
      folder: { path: '/icloud/hua-family', custom: true },
      signIn: { passwordStored: true, state: 'valid' },
      canManage: true,
    })
    expect(detail.sync?.cause).toBe('manual')
    expect(mock.db.audit.at(-2)).toMatchObject({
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
    await expect(fields({ accountFolder: '/icloud' })).resolves.toMatchObject({
      accountFolder: { code: 'folder.outside_roots' },
    })
    await expect(fields({ accountFolder: '/etc/hua' })).resolves.toMatchObject({
      accountFolder: { code: 'folder.outside_roots' },
    })
    // Around another account's folder, or inside it.
    await expect(fields({ accountFolder: '/icloud/hua' })).resolves.toMatchObject({
      accountFolder: { code: 'folder.in_use' },
    })
    await expect(
      fields({ accountFolder: '/icloud/hua/hua.wang@example.com/more' }),
    ).resolves.toMatchObject({
      accountFolder: { code: 'folder.in_use' },
    })
    await expect(fields({ accountFolder: '/icloud/..' })).resolves.toMatchObject({
      accountFolder: { code: 'folder.name_invalid' },
    })
    // The field of earlier versions is refused.
    await expect(
      fields({ backupFolder: '/icloud/hua-family' } as Partial<NewAccountRequest>),
    ).resolves.toMatchObject({
      backupFolder: { code: 'folder.field_replaced' },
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
        viewerIds: ['u_hua'],
        accountFolder: '/icloud-2/qiang',
        firstRun: 'dry_run',
      }),
    )
    expect(detail.owner?.id).toBe('u_qiang')
    expect(detail.viewers.map((v) => v.id)).toEqual(['u_hua'])
    expect(detail.folder).toMatchObject({
      path: '/icloud-2/qiang',
      layout: 'account',
      custom: true,
      photos: '/icloud-2/qiang/photos',
    })
    // The household's history comes first; then what this request did.
    expect(detail.policy.trashDays).toBe(30)
    expect(mock.db.audit.slice(-3).map((a) => a.action)).toEqual([
      'account.create',
      'account.vault_policy',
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

  it('renews the sign-in with the stored password and syncs at once', async () => {
    mock.reset('admin')
    await api.session.get()
    const session = await linkApi.signInAgain('a_meiling', {})
    expect(session).toMatchObject({ purpose: 'sign_in_again', accountId: 'a_meiling' })
    await linkApi.verify(session.id, mockAppleCode)
    const account = mock.db.accounts.find((a) => a.id === 'a_meiling')
    expect(account?.status).toBe('syncing')
    expect(account?.detail.run).toMatchObject({ cause: 'manual', startedById: null })
    expect(account?.detail.statusDetail).toBeNull()
    // Verified with a code just now.
    expect(account?.detail.lastVerifiedAt).toBeGreaterThan(Date.now() - 60_000)
    expect(mock.db.audit.at(-1)).toMatchObject({
      action: 'account.sign_in',
      message: '{actor} signed in to Apple for an iCloud account.',
      args: { actor: 'Meiling Chen' },
    })
    // The session is over.
    await expect(failure(linkApi.session(session.id))).resolves.toMatchObject({ status: 410 })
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
    const before = mock.db.accounts.find((a) => a.id === 'a_ming')?.detail.lastVerifiedAt
    const session = await linkApi.signInAgain('a_ming', {})
    expect(session.state).toBe('verified')
    expect(session.id).not.toBe('')
    // No code, so the last verification stays as it was; the session ended as it answered.
    expect(mock.db.accounts.find((a) => a.id === 'a_ming')?.detail.lastVerifiedAt).toBe(before)
    await expect(failure(linkApi.session(session.id))).resolves.toMatchObject({ status: 410 })
  })

  it('needs nothing while the stored web session still works', async () => {
    mock.reset('admin', 'apple-session-valid')
    await api.session.get()
    const session = await linkApi.signInAgain('a_meiling', {})
    expect(session).toMatchObject({ id: '', state: 'verified', accountId: 'a_meiling' })
    expect(mock.db.accounts.find((a) => a.id === 'a_meiling')?.status).toBe('syncing')
    // Only without a typed password, and only for an account that needs it.
    mock.reset('admin', 'apple-session-valid')
    await api.session.get()
    const typed = await linkApi.signInAgain('a_meiling', {
      password: mockPassword,
      keepPassword: true,
    })
    expect(typed).toMatchObject({ state: 'code_sent' })
    expect(typed.id).not.toBe('')
  })

  it('takes the defaults for what a new account leaves out, and may start nothing', async () => {
    mock.reset('user')
    await api.session.get()
    const session = await verified()
    const detail = await linkApi.create({
      session: session.id,
      name: 'Hua family',
      ownerId: 'u_hua',
      viewerIds: [],
      firstRun: 'none',
    })
    expect(detail).toMatchObject({
      status: 'new',
      sync: null,
      policy: { mode: 'vault', mirrorAfterDays: 7, trashDays: 30 },
      backupFolder: { template: '{yyyy}/{mm}/{dd}/{filename}' },
      // The owner's default account folder.
      folder: { path: '/icloud/hua/hua.family@example.com', custom: false },
    })
    expect(detail.nextRunAt).not.toBeNull()
  })

  it("tells the owner's default account folder and checks another", async () => {
    mock.reset('admin')
    await api.session.get()
    const session = await verified('Qiang.Work@example.com')
    const fallback = await linkApi.folder({ session: session.id, ownerId: 'u_qiang' })
    expect(fallback).toMatchObject({
      default: '/icloud/qiang/qiang.work@example.com',
      path: '/icloud/qiang/qiang.work@example.com',
      custom: false,
      new: true,
      photos: '/icloud/qiang/qiang.work@example.com/photos',
      files: '/icloud/qiang/qiang.work@example.com/files',
      sharedAlbums: '/icloud/qiang/qiang.work@example.com/shared-albums',
      error: null,
    })
    // Another owner, another default.
    await expect(linkApi.folder({ session: session.id, ownerId: 'u_hua' })).resolves.toMatchObject({
      default: '/icloud/hua/qiang.work@example.com',
    })
    await expect(
      linkApi.folder({ session: session.id, ownerId: 'u_qiang', folder: '/icloud-2/home' }),
    ).resolves.toMatchObject({ path: '/icloud-2/home', custom: true, new: true, error: null })
    await expect(
      linkApi.folder({ session: session.id, ownerId: 'u_qiang', folder: '/icloud/ming' }),
    ).resolves.toMatchObject({ photos: null, error: { code: 'folder.in_use' } })
    await expect(
      linkApi.folder({ session: session.id, ownerId: 'u_qiang', folder: '/srv/home' }),
    ).resolves.toMatchObject({ error: { code: 'folder.outside_roots' } })
  })

  it("previews a layout with the server's example files", async () => {
    mock.reset('user')
    await api.session.get()
    const preview = await linkApi.layoutPreview({
      template: '{yyyy}/{album}/{media}-{id}-{filename}',
      accountFolder: '/icloud/hua-family/',
    })
    expect(preview.examples).toEqual([
      '/icloud/hua-family/photos/2026/Unsorted/photo-d25315c9-IMG_5012.HEIC',
      '/icloud/hua-family/photos/2025/Summer/photo-bb7d0cf1-IMG_3301.JPG',
      '/icloud/hua-family/photos/2025/Unsorted/video-6c9b19cb-IMG_0420.MOV',
    ])
    await expect(failure(linkApi.layoutPreview({ template: '{yyyy}' }))).resolves.toMatchObject({
      fields: { template: { code: 'template.invalid' } },
    })
  })

  it('refuses unknown values and people who cannot own or view', async () => {
    mock.reset('admin', 'hua-disabled')
    await api.session.get()
    const context = await linkApi.context()
    expect(context.people.map((p) => p.id)).not.toContain('u_hua')
    const session = await verified('qiang.work@example.com')
    const fields = async (extra: Partial<NewAccountRequest>) =>
      ((await failure(linkApi.create(request(session.id, extra)))) as { fields?: unknown }).fields
    await expect(fields({ ownerId: 'u_hua' })).resolves.toMatchObject({
      ownerId: { code: 'owner.required' },
    })
    await expect(
      fields({ ownerId: 'u_qiang', accountFolder: '/icloud-2/q', viewerIds: ['u_hua'] }),
    ).resolves.toMatchObject({ viewerIds: { code: 'value.invalid' } })
    await expect(
      fields({
        ownerId: 'u_qiang',
        accountFolder: '/icloud-2/q',
        firstRun: 'later' as 'sync',
        policy: { mode: 'copy' as 'vault', mirrorAfterDays: 400 },
      }),
    ).resolves.toMatchObject({
      firstRun: { code: 'value.invalid' },
      'policy.mode': { code: 'value.invalid' },
      'policy.mirrorAfterDays': { code: 'policy.days_invalid' },
    })
  })
})
