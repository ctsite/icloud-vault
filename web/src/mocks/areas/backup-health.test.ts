import { describe, expect, it } from 'vitest'

import { accountsApi } from '@/api/accounts'
import { api, apiRequest } from '@/api/client'
import { ApiError } from '@/api/errors'
import type { AccountBackupHealth, UnrecoverableList } from '@/api/types'
import { mockPassword } from '@/mocks/db'
import { setupMockApi } from '@/test/server'

const mock = setupMockApi()

async function as(scenario: 'user' | 'admin' | 'super-admin', ...tweaks: string[]) {
  mock.reset(scenario, ...tweaks)
  await api.session.get()
}

async function failure(promise: Promise<unknown>): Promise<ApiError> {
  try {
    await promise
  } catch (error) {
    if (error instanceof ApiError) return error
    throw error
  }
  throw new Error('expected a refusal')
}

async function vaultRows(): Promise<AccountBackupHealth[]> {
  return (await api.vault.summary()).backupHealth
}

/** A page of two, to see the cursor at work. */
const pageOfTwo = (cursor: string | null) =>
  apiRequest<UnrecoverableList>(
    'GET',
    `/accounts/a_ming/backup-health/unrecoverable?group=photos&limit=2${cursor ? `&cursor=${cursor}` : ''}`,
  )

describe('backup health figures', () => {
  it('sums up each account as the designs do', async () => {
    await as('super-admin')
    const ming = await accountsApi.detail('a_ming')
    expect(ming.backupHealth).toMatchObject({
      state: 'ok',
      files: 21_946,
      unrecoverable: 0,
      awaitingDownload: 0,
      notRecentlyConfirmed: 0,
      sizeOnly: 214,
      recheckDays: 30,
    })
    expect(ming.backupHealth.fullyConfirmedAt).not.toBeNull()
    expect(ming.sharedAlbums.health).toMatchObject({ state: 'ok', files: 612 })
    const hua = await accountsApi.detail('a_hua')
    expect(hua.backupHealth).toMatchObject({ state: 'first_sync', fullyConfirmedAt: null })
    const old = await accountsApi.detail('a_ming_old')
    expect(old.backupHealth.state).toBe('disabled')
  })

  it('puts files no longer in iCloud first, and leaves files awaiting download out of it', async () => {
    await as('super-admin', 'health-lost')
    const lost = (await accountsApi.detail('a_ming')).backupHealth
    expect(lost).toMatchObject({
      state: 'lost',
      files: 21_946,
      unrecoverable: 3,
      awaitingDownload: 2,
    })
    await as('super-admin', 'health-awaiting')
    expect((await accountsApi.detail('a_ming')).backupHealth.state).toBe('ok')
    await as('super-admin', 'health-checking')
    const checking = (await accountsApi.detail('a_ming')).backupHealth
    expect(checking).toMatchObject({ state: 'checking', notRecentlyConfirmed: 1_286 })
  })

  it('lists every account for administrators and only the ones a user sees otherwise', async () => {
    await as('super-admin')
    const all = await vaultRows()
    expect(all.map((row) => row.id)).toEqual([
      'a_ming',
      'a_hua',
      'a_meiling',
      'a_dad',
      'a_ming_old',
    ])
    await as('user')
    expect((await vaultRows()).map((row) => row.id)).toEqual(['a_hua'])
    await as('user', 'hua-views-ming')
    expect((await vaultRows()).map((row) => row.id)).toEqual(['a_ming', 'a_hua'])
  })
})

describe('files that can no longer be retrieved', () => {
  it('lists them newest first, a page at a time, under the account folder', async () => {
    await as('super-admin', 'health-lost')
    const first = await pageOfTwo(null)
    expect(first.contentHidden).toBe(false)
    expect(first.folder).toBe('/icloud/ming/ming.wang@example.com')
    expect(first.kinds).toEqual([
      expect.objectContaining({ kind: 'missing', count: 1, photos: 1, videos: 0 }),
      expect.objectContaining({ kind: 'size', count: 1 }),
      expect.objectContaining({ kind: 'hash', count: 1, videos: 1 }),
    ])
    expect(first.items.map((i) => i.fileName)).toEqual(['IMG_2204.HEIC', 'IMG_2231.MOV'])
    expect(first.items[0]).toMatchObject({
      kind: 'missing',
      path: 'photos/2023/08/12/IMG_2204.HEIC',
      hidden: false,
    })
    expect(first.items[0]?.thumbnail).toMatch(/^\/api\/v1\/assets\/.+\/thumbnail$/)
    expect(first.next).toBe('2')
    const second = await pageOfTwo(first.next)
    expect(second.items.map((i) => i.fileName)).toEqual(['IMG_3310.JPG'])
    expect(second.next).toBeNull()
  })

  it('keeps hidden files closed until the password is entered again', async () => {
    await as('super-admin', 'health-lost-hidden')
    const closed = await accountsApi.unrecoverable('a_ming', 'photos', null)
    const hidden = closed.items.find((i) => i.hidden)
    expect(hidden).toMatchObject({
      assetId: null,
      fileName: null,
      takenAt: null,
      path: null,
      thumbnail: null,
    })
    expect(closed.kinds.find((k) => k.kind === 'missing')?.count).toBe(2)
    await apiRequest('POST', '/session/elevate', { password: mockPassword })
    const open = await accountsApi.unrecoverable('a_ming', 'photos', null)
    expect(open.items.some((i) => i.hidden)).toBe(false)
    expect(open.items.map((i) => i.fileName)).toContain('IMG_0912.HEIC')
  })

  it('shows those who manage an account without seeing it only the counts by kind', async () => {
    await as('admin', 'health-lost-managed')
    const list = await accountsApi.unrecoverable('a_dad', 'photos', null)
    expect(list.contentHidden).toBe(true)
    expect(list.items).toEqual([])
    expect(list.next).toBeNull()
    expect(list.kinds.map((k) => [k.kind, k.count, k.photos, k.videos])).toEqual([
      ['missing', 2, 1, 1],
      ['size', 0, 0, 0],
      ['hash', 1, 1, 0],
    ])
  })

  it('keeps the shared albums apart', async () => {
    await as('super-admin', 'health-lost', 'health-shared-lost')
    const shared = await accountsApi.unrecoverable('a_ming', 'shared_albums', null)
    expect(shared.items.map((i) => i.path)).toEqual([
      'shared-albums/Grandma 80th birthday/IMG_5133.JPG',
      'shared-albums/Grandma 80th birthday/IMG_5120.JPG',
    ])
    const detail = await accountsApi.detail('a_ming')
    expect(detail.backupHealth.unrecoverable).toBe(3)
    expect(detail.sharedAlbums.health).toMatchObject({ state: 'lost', unrecoverable: 2 })
  })

  it('is not found for those who neither see nor manage the account', async () => {
    await as('user', 'health-lost')
    const refused = await failure(accountsApi.unrecoverable('a_ming', 'photos', null))
    expect(refused.status).toBe(404)
  })
})

describe('checking them again', () => {
  it('confirms the files put back and queues the ones iCloud has again', async () => {
    await as('super-admin', 'health-lost', 'health-put-back')
    const result = await accountsApi.recheck('a_ming')
    expect(result).toEqual({
      checked: 3,
      confirmed: 2,
      stillUnrecoverable: 0,
      requeued: 1,
      unreadable: 0,
      changed: 0,
      remaining: 0,
    })
    const health = (await accountsApi.detail('a_ming')).backupHealth
    expect(health).toMatchObject({ state: 'ok', unrecoverable: 0, awaitingDownload: 3 })
  })

  it('says what is left when there are more than one check takes', async () => {
    await as('super-admin', 'health-many-lost')
    const first = await accountsApi.recheck('a_ming')
    expect(first).toMatchObject({ checked: 200, confirmed: 200, remaining: 60 })
    const second = await accountsApi.recheck('a_ming')
    expect(second).toMatchObject({ checked: 60, remaining: 0 })
    expect((await accountsApi.detail('a_ming')).backupHealth.state).toBe('ok')
  })

  it('leaves the files that are still gone', async () => {
    await as('super-admin', 'health-lost')
    const result = await accountsApi.recheck('a_ming')
    expect(result).toMatchObject({ checked: 3, stillUnrecoverable: 3, remaining: 0 })
    expect((await accountsApi.detail('a_ming')).backupHealth.unrecoverable).toBe(3)
  })

  it('is for the owner and administrators, not viewers', async () => {
    await as('user', 'health-lost', 'hua-views-ming')
    const refused = await failure(accountsApi.recheck('a_ming'))
    expect(refused).toMatchObject({ status: 403, code: 'auth.forbidden' })
  })

  it('waits for a running sync', async () => {
    await as('super-admin', 'health-lost')
    await accountsApi.startSync('a_ming')
    const refused = await failure(accountsApi.recheck('a_ming'))
    expect(refused).toMatchObject({ status: 409, code: 'sync.already_running' })
  })
})
