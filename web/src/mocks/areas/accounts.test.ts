import { describe, expect, it } from 'vitest'

import type {
  AccountDetail,
  BucketList,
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

  it('records an administrator giving themself access', async () => {
    mock.reset('admin')
    const answer = await call<AccountDetail>('PUT', '/accounts/a_hua/viewers/u_meiling')
    expect(answer.body.viewers.map((v) => v.id)).toEqual(['u_meiling'])
    expect(answer.body.access).toBe('viewer')
    expect(lastAudit()).toMatchObject({
      action: 'access.self_grant',
      message: '{actor} gave themself access to an iCloud account.',
    })
    await call('DELETE', '/accounts/a_hua/viewers/u_meiling')
    expect(lastAudit()?.action).toBe('access.revoke')
  })
})
