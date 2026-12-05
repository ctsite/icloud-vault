import { describe, expect, it } from 'vitest'

import type {
  AccountDetail,
  AccountList,
  BucketList,
  RemovalPreview,
  SyncFailureList,
  SyncRunList,
  ViewerCandidates,
} from '@/api/types'
import { mockPassword } from '@/mocks/db'
import { setupMockApi } from '@/test/server'

const mock = setupMockApi()

interface Answer<T> {
  status: number
  body: T
}

/** A request to the mock API as the signed-in user of the current scenario. */
async function call<T = Record<string, unknown>>(
  method: string,
  path: string,
  body?: unknown,
): Promise<Answer<T>> {
  const response = await fetch(new URL(`/api/v1${path}`, window.location.href), {
    method,
    headers: {
      'X-CSRF-Token': mock.db.session.csrfToken,
      ...(body === undefined ? {} : { 'Content-Type': 'application/json' }),
    },
    body: body === undefined ? undefined : JSON.stringify(body),
  })
  const text = await response.text()
  return { status: response.status, body: (text ? JSON.parse(text) : null) as T }
}

function code(answer: Answer<unknown>): string | undefined {
  return (answer.body as { code?: string } | null)?.code
}

function lastAudit() {
  return mock.db.audit.at(-1)
}

describe('who may open and change an account', () => {
  it('shows a viewer the account read-only and refuses every change', async () => {
    mock.reset('user', 'hua-views-ming')
    const detail = await call<AccountDetail>('GET', '/accounts/a_ming')
    expect(detail.status).toBe(200)
    expect(detail.body.canManage).toBe(false)
    expect(detail.body.freeSpace.reason?.code).toBe('free_space.not_owner')
    for (const [method, path, body] of [
      ['PATCH', '/accounts/a_ming', { name: 'Mine now' }],
      ['POST', '/accounts/a_ming/sync', undefined],
      ['POST', '/accounts/a_ming/failures/retry', { ids: null }],
      ['POST', '/accounts/a_ming/held/keep', undefined],
      ['GET', '/accounts/a_ming/viewer-candidates', undefined],
      ['PUT', '/accounts/a_ming/viewers/u_qiang', undefined],
      ['DELETE', '/accounts/a_ming', undefined],
    ] as const) {
      const answer = await call(method, path, body)
      expect([method, path, answer.status, code(answer)]).toEqual([
        method,
        path,
        403,
        'auth.forbidden',
      ])
    }
    expect(mock.db.accounts.find((a) => a.id === 'a_ming')?.name).toBe("Ming's iCloud")
  })

  it('checks the fields the server added: template, concurrency, trash period, password', async () => {
    mock.reset('admin', 'password-not-stored')
    const answer = await call<{
      fields: Record<string, { code: string; message: string; args?: object }>
    }>('PATCH', '/accounts/a_meiling', {
      template: '{yyyy}',
      concurrency: 9,
      policy: { mode: 'vault', mirrorAfterDays: 7, trashDays: 0 },
      savePassword: true,
      schedule: { enabled: true, everyMinutes: null, cron: '61 * *', windows: [] },
    })
    expect(answer.status).toBe(422)
    expect(answer.body.fields).toMatchObject({
      template: { code: 'template.invalid' },
      concurrency: {
        code: 'range.invalid',
        message: 'Use a number from {min} to {max}.',
        args: { min: 1, max: 4 },
      },
      'policy.trashDays': { code: 'range.invalid', args: { min: 1, max: 365 } },
      savePassword: { code: 'value.invalid' },
      'schedule.cron': {
        code: 'schedule.cron_invalid',
        message: 'Use a cron expression of five fields, such as 30 2 * * *.',
      },
    })
    const saved = await call<AccountDetail>('PATCH', '/accounts/a_ming', {
      template: '{yyyy}/{mm}/{filename}',
      concurrency: 2,
      policy: { mode: 'vault', mirrorAfterDays: 7, trashDays: 60 },
      savePassword: false,
    })
    expect(saved.body).toMatchObject({
      backupFolder: { template: '{yyyy}/{mm}/{filename}' },
      policy: { trashDays: 60 },
      signIn: { passwordStored: false },
      concurrency: 2,
      enabled: true,
    })
    const back = await call<AccountDetail>('PATCH', '/accounts/a_ming', { concurrency: null })
    expect(back.body.concurrency).toBeNull()
  })

  it('hides accounts a user has nothing to do with', async () => {
    mock.reset('user')
    expect((await call('GET', '/accounts/a_ming')).status).toBe(404)
    expect((await call('PATCH', '/accounts/a_ming', { name: 'x' })).status).toBe(404)
    expect((await call('GET', '/accounts/a_ming/runs')).status).toBe(404)
  })

  it('lets the owner change settings, but not turn the account off or remove it', async () => {
    mock.reset('user')
    const changed = await call<AccountDetail>('PATCH', '/accounts/a_hua', {
      schedule: { enabled: true, everyMinutes: 360, cron: null, windows: [] },
    })
    expect(changed.status).toBe(200)
    expect(changed.body.schedule.everyMinutes).toBe(360)
    expect(changed.body.canManage).toBe(true)
    expect(lastAudit()).toMatchObject({
      action: 'account.update',
      message: '{actor} changed an iCloud account.',
      args: { actor: 'Hua Wang' },
      accountId: 'a_hua',
    })
    expect(code(await call('PATCH', '/accounts/a_hua', { enabled: false }))).toBe('auth.forbidden')
    expect(code(await call('DELETE', '/accounts/a_hua'))).toBe('auth.forbidden')
  })
})

describe('changing settings', () => {
  it('checks each field and says what is wrong', async () => {
    mock.reset('admin')
    const answer = await call<{ code: string; fields: Record<string, { code: string }> }>(
      'PATCH',
      '/accounts/a_ming',
      {
        name: '   ',
        schedule: {
          enabled: true,
          everyMinutes: 5,
          cron: null,
          windows: [{ start: '06:00', end: '06:00' }],
        },
        policy: { mode: 'vault', mirrorAfterDays: 900 },
        filters: { albums: [], from: '2025-05-01', to: '2024-01-01', media: ['gif'], recent: 0 },
      },
    )
    expect(answer.status).toBe(422)
    expect(answer.body.code).toBe('validation.failed')
    expect(
      Object.fromEntries(Object.entries(answer.body.fields).map(([k, v]) => [k, v.code])),
    ).toEqual({
      name: 'name.invalid',
      'schedule.everyMinutes': 'schedule.interval_invalid',
      'schedule.windows': 'schedule.window_invalid',
      'policy.mirrorAfterDays': 'policy.days_invalid',
      'filters.to': 'filters.range_invalid',
      'filters.recent': 'filters.recent_invalid',
      'filters.media': 'filters.media_invalid',
    })
    expect(mock.db.accounts.find((a) => a.id === 'a_ming')?.name).toBe("Ming's iCloud")
  })

  it('checks the fields the server added: template, concurrency, trash period, password', async () => {
    mock.reset('admin', 'password-not-stored')
    const answer = await call<{
      fields: Record<string, { code: string; message: string; args?: object }>
    }>('PATCH', '/accounts/a_meiling', {
      template: '{yyyy}',
      concurrency: 9,
      policy: { mode: 'vault', mirrorAfterDays: 7, trashDays: 0 },
      savePassword: true,
      schedule: { enabled: true, everyMinutes: null, cron: '61 * *', windows: [] },
    })
    expect(answer.status).toBe(422)
    expect(answer.body.fields).toMatchObject({
      template: { code: 'template.invalid' },
      concurrency: {
        code: 'range.invalid',
        message: 'Use a number from {min} to {max}.',
        args: { min: 1, max: 4 },
      },
      'policy.trashDays': { code: 'range.invalid', args: { min: 1, max: 365 } },
      savePassword: { code: 'value.invalid' },
      'schedule.cron': {
        code: 'schedule.cron_invalid',
        message: 'Use a cron expression of five fields, such as 30 2 * * *.',
      },
    })
    const saved = await call<AccountDetail>('PATCH', '/accounts/a_ming', {
      template: '{yyyy}/{mm}/{filename}',
      concurrency: 2,
      policy: { mode: 'vault', mirrorAfterDays: 7, trashDays: 60 },
      savePassword: false,
    })
    expect(saved.body).toMatchObject({
      backupFolder: { template: '{yyyy}/{mm}/{filename}' },
      policy: { trashDays: 60 },
      signIn: { passwordStored: false },
      concurrency: 2,
      enabled: true,
    })
    const back = await call<AccountDetail>('PATCH', '/accounts/a_ming', { concurrency: null })
    expect(back.body.concurrency).toBeNull()
  })

  it('renames, and keeps versions and filters', async () => {
    mock.reset('admin')
    const answer = await call<AccountDetail>('PATCH', '/accounts/a_ming', {
      name: '  Family photos ',
      versions: { rawPairs: false },
      filters: { albums: ['Trips'], from: '2020-01-01', to: null, media: ['photo'], recent: null },
    })
    expect(answer.status).toBe(200)
    expect(answer.body.name).toBe('Family photos')
    expect(answer.body.versions.rawPairs).toBe(false)
    expect(answer.body.versions.originals).toBe(true)
    expect(answer.body.filters).toEqual({
      albums: ['Trips'],
      from: '2020-01-01',
      to: null,
      media: ['photo'],
      recent: null,
    })
  })
})

describe('the sync mode', () => {
  it('turns mirror mode on only when confirmed, from then on', async () => {
    mock.reset('super-admin')
    const refused = await call('PATCH', '/accounts/a_ming', {
      policy: { mode: 'mirror', mirrorAfterDays: 7 },
    })
    expect([refused.status, code(refused)]).toEqual([409, 'account.mirror_unconfirmed'])
    const before = Date.now()
    const answer = await call<AccountDetail>('PATCH', '/accounts/a_ming', {
      policy: { mode: 'mirror', mirrorAfterDays: 7 },
      confirmMirror: true,
    })
    expect(answer.status).toBe(200)
    expect(answer.body.policy.mode).toBe('mirror')
    expect(Date.parse(answer.body.policy.mirrorSince ?? '')).toBeGreaterThanOrEqual(before - 1000)
    // Photos already only in the vault are not touched by turning it on.
    expect(answer.body.vault.onlyInVaultCount).toBe(3_120)
    expect(answer.body.freeSpace).toEqual({
      allowed: false,
      reason: expect.objectContaining({ code: 'free_space.mirror_mode' }) as unknown,
    })
    expect(lastAudit()?.action).toBe('account.vault_policy')
    // Changing the delay later keeps the date it was turned on.
    const later = await call<AccountDetail>('PATCH', '/accounts/a_ming', {
      policy: { mode: 'mirror', mirrorAfterDays: 0 },
    })
    expect(later.body.policy.mirrorSince).toBe(answer.body.policy.mirrorSince)
  })

  it('refuses mirror mode while iCloud storage is being freed', async () => {
    mock.reset('super-admin', 'ming-freeing')
    const answer = await call('PATCH', '/accounts/a_ming', {
      policy: { mode: 'mirror', mirrorAfterDays: 7 },
      confirmMirror: true,
    })
    expect([answer.status, code(answer)]).toEqual([409, 'account.freeing_space'])
  })

  it('ends a hold when going back to vault mode, keeping the photos', async () => {
    mock.reset('admin', 'held-deletions')
    const answer = await call<AccountDetail>('PATCH', '/accounts/a_ming', {
      policy: { mode: 'vault', mirrorAfterDays: 7 },
    })
    expect(answer.body.held).toBeNull()
    expect(answer.body.policy.mirrorSince).toBeNull()
    expect(answer.body.itemCount).toBe(18_432)
  })
})

describe('held deletions', () => {
  it('keeps the photos, or lets them go to the trash', async () => {
    mock.reset('admin', 'held-deletions')
    const kept = await call<AccountDetail>('POST', '/accounts/a_ming/held/keep')
    expect(kept.status).toBe(200)
    expect(kept.body.held).toBeNull()
    expect(kept.body.itemCount).toBe(18_432)
    expect(lastAudit()).toMatchObject({
      action: 'deletions.dismiss',
      message: '{actor}: {action}.',
      args: { actor: 'Meiling Chen', action: 'deletions.dismiss' },
    })
    const again = await call('POST', '/accounts/a_ming/held/keep')
    expect([again.status, code(again)]).toEqual([409, 'account.nothing_held'])

    mock.reset('admin', 'held-deletions')
    const confirmed = await call<AccountDetail>('POST', '/accounts/a_ming/held/confirm')
    expect(confirmed.body.held).toBeNull()
    expect(confirmed.body.itemCount).toBe(18_432 - 1_240)
    // Real items went to the trash: the account's trash lists them (hidden ones after the password).
    await call('POST', '/session/elevate', { password: mockPassword })
    const trash = await call<BucketList>('GET', '/library/buckets?area=trash&accounts=a_ming')
    expect(trash.body.total).toBe(1_240)
    expect(lastAudit()?.action).toBe('deletions.confirm')
  })
})

describe('turning an account off and on, and removing it', () => {
  it('stops a running sync when turned off, and comes back as it was', async () => {
    mock.reset('admin', 'ming-syncing')
    const off = await call<AccountDetail>('PATCH', '/accounts/a_ming', { enabled: false })
    expect(off.body.status).toBe('disabled')
    expect(off.body.sync).toBeNull()
    expect(off.body.nextRunAt).toBeNull()
    const runs = await call<SyncRunList>('GET', '/accounts/a_ming/runs')
    expect(runs.body.items[0]).toMatchObject({ id: 'r_m6', status: 'cancelled' })
    const sync = await call('POST', '/accounts/a_ming/sync')
    expect(code(sync)).toBe('account.disabled')
    const on = await call<AccountDetail>('PATCH', '/accounts/a_ming', { enabled: true })
    expect(on.body.status).toBe('ok')
    expect(on.body.nextRunAt).not.toBeNull()

    expect(mock.db.audit.slice(-2).map((a) => [a.action, a.message])).toEqual([
      ['account.disable', '{actor} turned off an iCloud account.'],
      ['account.enable', '{actor} turned on an iCloud account.'],
    ])

    await call('PATCH', '/accounts/a_meiling', { enabled: false })
    const back = await call<AccountDetail>('PATCH', '/accounts/a_meiling', { enabled: true })
    expect(back.body.status).toBe('needs_reauth')
  })

  it('removes the account for administrators, with an audit entry', async () => {
    mock.reset('admin')
    const answer = await call('DELETE', '/accounts/a_dad')
    expect(answer.status).toBe(204)
    expect(lastAudit()).toMatchObject({
      action: 'account.delete',
      message: '{actor} removed an iCloud account.',
      args: { actor: 'Meiling Chen' },
      accountId: 'a_dad',
    })
    expect((await call('GET', '/accounts/a_dad')).status).toBe(404)
    expect(mock.db.notifications.some((n) => n.accountId === 'a_dad')).toBe(false)
  })

  it('deletes the files too only with the name typed again, and says what it did', async () => {
    mock.reset('admin')
    const preview = await call<RemovalPreview>('GET', '/accounts/a_dad/removal')
    expect(preview.body).toMatchObject({
      name: "Dad's iCloud",
      backupFolder: '/icloud-2/dad/photos',
      accountFolder: '/icloud-2/dad',
    })
    const refused = await call<{ fields: object }>('DELETE', '/accounts/a_dad', {
      files: 'erase',
      confirmName: 'dad',
    })
    expect(refused.status).toBe(422)
    expect(refused.body.fields).toMatchObject({
      confirmName: {
        code: 'account.remove_confirmation',
        message: "Type the account's name to confirm.",
      },
    })
    const done = await call('DELETE', '/accounts/a_dad', {
      files: 'erase',
      confirmName: " Dad's iCloud ",
    })
    expect(done).toEqual({
      status: 200,
      body: { filesErased: preview.body.files, filesKept: 0 },
    })
    const kept = await call('DELETE', '/accounts/a_hua', { files: 'keep' })
    expect(kept.status).toBe(200)
    expect(kept.body).toMatchObject({ filesErased: 0 })
  })

  it('lets only administrators remove, before anything else is looked at', async () => {
    mock.reset('user')
    expect((await call('DELETE', '/accounts/a_dad')).status).toBe(403)
    expect((await call('GET', '/accounts/a_hua/removal')).status).toBe(403)
  })
})

describe('the owner', () => {
  it('moves to another user; the owner before becomes a viewer', async () => {
    mock.reset('admin')
    const answer = await call<AccountDetail>('PUT', '/accounts/a_hua/owner', { userId: 'u_qiang' })
    expect(answer.status).toBe(200)
    expect(answer.body.owner?.id).toBe('u_qiang')
    expect(answer.body.viewers.map((v) => v.id)).toContain('u_hua')
    expect(lastAudit()).toMatchObject({
      action: 'account.owner_change',
      message:
        '{actor} made {target} the owner of an iCloud account; {previous}, the owner before, can still see it as a viewer.',
      args: { actor: 'Meiling Chen', target: 'Qiang Wang', previous: 'Hua Wang' },
      detail: { role: 'owner' },
    })
    // The same owner again changes nothing.
    const count = mock.db.audit.length
    await call('PUT', '/accounts/a_hua/owner', { userId: 'u_qiang' })
    expect(mock.db.audit.length).toBe(count)
  })

  it('refuses users who cannot own, and everyone but administrators', async () => {
    mock.reset('admin', 'hua-disabled')
    const disabled = await call<{ fields: object }>('PUT', '/accounts/a_ming/owner', {
      userId: 'u_hua',
    })
    expect(disabled.status).toBe(422)
    expect(disabled.body.fields).toMatchObject({ userId: { code: 'owner.required' } })
    mock.reset('user')
    expect((await call('PUT', '/accounts/a_hua/owner', { userId: 'u_hua' })).status).toBe(403)
  })

  it('may be nobody: the account still lists, and an administrator gives it one', async () => {
    mock.reset('super-admin', 'ming-no-owner')
    const list = await call<AccountList>('GET', '/accounts?scope=manage')
    expect(list.body.items.find((a) => a.id === 'a_ming')?.owner).toBeNull()
    const detail = await call<AccountDetail>('GET', '/accounts/a_ming')
    expect(detail.body.freeSpace.reason).toMatchObject({
      code: 'free_space.not_owner',
      args: { owner: '?' },
    })
    // Not to themself: nobody gives themself access.
    const self = await call<{ code: string }>('PUT', '/accounts/a_ming/owner', { userId: 'u_ming' })
    expect(self).toMatchObject({ status: 403, body: { code: 'access.self_grant_forbidden' } })
    const given = await call<AccountDetail>('PUT', '/accounts/a_ming/owner', { userId: 'u_hua' })
    expect(given.body.owner?.id).toBe('u_hua')
    expect(lastAudit()?.action).toBe('account.owner_change')
  })
})

describe('failures', () => {
  it('queues one failure again and starts a retry run', async () => {
    mock.reset('super-admin')
    const answer = await call<{ queued: number }>('POST', '/accounts/a_ming/failures/retry', {
      ids: ['f_1'],
    })
    expect(answer.body.queued).toBe(1)
    const failures = await call<SyncFailureList>('GET', '/accounts/a_ming/failures')
    expect(failures.body.items.map((f) => f.id)).toEqual(['f_2'])
    const detail = await call<AccountDetail>('GET', '/accounts/a_ming')
    expect(detail.body.status).toBe('syncing')
    expect(detail.body.sync?.cause).toBe('retry')
    const all = await call<{ queued: number }>('POST', '/accounts/a_ming/failures/retry', {
      ids: null,
    })
    expect(all.body.queued).toBe(1)
  })

  it('hides file names from an administrator who may not see the photos', async () => {
    mock.reset('admin')
    const seen = await call<SyncFailureList>('GET', '/accounts/a_ming/failures')
    expect(seen.body.items[0]?.fileName).not.toBe('')
    // Meiling stops being a viewer: she still manages the account, without its photos.
    await call('DELETE', '/accounts/a_ming/viewers/u_meiling')
    const failures = await call<SyncFailureList>('GET', '/accounts/a_ming/failures')
    expect(failures.body.items.length).toBeGreaterThan(0)
    expect(failures.body.items.every((f) => f.fileName === '')).toBe(true)
  })

  it('refuses while Apple needs signing in again', async () => {
    mock.reset('admin')
    const answer = await call('POST', '/accounts/a_meiling/failures/retry', { ids: null })
    expect([answer.status, code(answer)]).toEqual([409, 'account.needs_reauth'])
  })
})

describe('viewers', () => {
  it('offers everyone but the owner, the viewers and the super administrator', async () => {
    mock.reset('admin')
    const answer = await call<ViewerCandidates>('GET', '/accounts/a_ming/viewer-candidates')
    expect(answer.body.items.map((u) => u.id)).toEqual(['u_hua', 'u_qiang'])
  })

  it('never offers the caller', async () => {
    mock.reset('admin')
    const answer = await call<ViewerCandidates>('GET', '/accounts/a_hua/viewer-candidates')
    expect(answer.body.items.map((u) => u.id)).toEqual(['u_qiang'])
  })

  it('leaves disabled users out, and refuses to give them access', async () => {
    mock.reset('admin', 'hua-disabled')
    const answer = await call<ViewerCandidates>('GET', '/accounts/a_ming/viewer-candidates')
    expect(answer.body.items.map((u) => u.id)).toEqual(['u_qiang'])
    expect((await call('PUT', '/accounts/a_ming/viewers/u_hua')).status).toBe(404)
  })

  it('refuses an administrator giving themself access; removing themself still works', async () => {
    mock.reset('admin')
    const before = mock.db.audit.length
    const answer = await call<{ code: string; message: string }>(
      'PUT',
      '/accounts/a_hua/viewers/u_meiling',
    )
    expect(answer).toMatchObject({
      status: 403,
      body: {
        code: 'access.self_grant_forbidden',
        message:
          "You can't give yourself access to an iCloud account. Its owner can share it with you.",
      },
    })
    expect(mock.db.audit.length).toBe(before)
    // Meiling is a viewer of Ming's account: she may leave it.
    await call('DELETE', '/accounts/a_ming/viewers/u_meiling')
    expect(lastAudit()?.action).toBe('access.revoke')
  })
})
