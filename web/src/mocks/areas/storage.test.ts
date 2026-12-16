import { describe, expect, it } from 'vitest'

import { api, apiRequest } from '@/api/client'
import type { StorageSummary } from '@/api/types'
import { setupMockApi } from '@/test/server'

const mock = setupMockApi()

async function as(scenario: 'user' | 'admin' | 'super-admin', ...tweaks: string[]) {
  mock.reset(scenario, ...tweaks)
  await api.session.get()
}

const storage = () => apiRequest<StorageSummary>('GET', '/storage')

async function firstDisk(...tweaks: string[]) {
  await as('super-admin', ...tweaks)
  const disk = (await storage()).disks?.[0]
  if (!disk) throw new Error('no disk')
  return disk
}

describe('the disks', () => {
  it('groups the roots, the cache and the data folder by disk, with consistent figures', async () => {
    await as('super-admin')
    const { disks } = await storage()
    expect(disks?.map((d) => d.paths.map((p) => p.path))).toEqual([
      ['/icloud', '/cache', '/data'],
      ['/icloud-2'],
    ])
    for (const disk of disks ?? []) {
      expect(disk.usedBytes).toBe(disk.totalBytes - disk.freeBytes)
      const four = disk.photosBytes + disk.sharedAlbumsBytes + disk.filesBytes + disk.cacheBytes
      expect(disk.otherBytes).toBe(Math.max(0, disk.usedBytes - four))
      for (const account of disk.accounts) {
        expect(account.growth).toHaveLength(30)
        expect(account.growth.at(-1)).toBe(account.growthBytes)
        expect(account.usedBytes).toBe(
          account.photosBytes + account.sharedAlbumsBytes + account.filesBytes + account.cacheBytes,
        )
      }
    }
  })

  it('estimates the days left from the last 30 days, as the server does', async () => {
    const disk = await firstDisk()
    expect(disk.forecast.state).toBe('estimate')
    expect(disk.forecast.basisDays).toBe(30)
    const net = disk.accounts.reduce((sum, a) => sum + a.growthBytes, 0)
    expect(disk.forecast.dailyBytes).toBe(Math.round(net / 30))
    expect(disk.forecast.days).toBe(Math.floor(disk.freeBytes / (disk.forecast.dailyBytes ?? 1)))
    // About 7 months.
    expect(disk.forecast.days).toBeGreaterThanOrEqual(210)
    expect(disk.forecast.days).toBeLessThan(240)
    expect(disk.state).toBe('ok')
  })

  it('has no estimate with too few days recorded, or without growth', async () => {
    const recording = await firstDisk('storage-recording')
    expect(recording.forecast).toMatchObject({
      state: 'insufficient',
      days: null,
      daysUntilEstimate: 4,
      dailyBytes: null,
    })
    const flat = await firstDisk('storage-no-growth')
    expect(flat.forecast.state).toBe('no_growth')
    expect(flat.forecast.days).toBeNull()
    expect(flat.forecast.dailyBytes).toBeLessThanOrEqual(0)
  })

  it('is almost full under 30 days or 5% free, urgent under 7, full once a sync stopped', async () => {
    expect((await firstDisk('storage-low')).state).toBe('low')
    const percent = await firstDisk('storage-low-percent')
    expect(percent.state).toBe('low')
    expect(percent.forecast.days).toBeGreaterThanOrEqual(30)
    expect((await firstDisk('storage-low-percent-recording')).state).toBe('low')
    const urgent = await firstDisk('storage-urgent')
    expect(urgent.state).toBe('urgent')
    expect(urgent.forecast.days).toBeLessThan(7)
    const full = (await storage()).disks?.[1]
    expect(full?.state).toBe('full')
    expect(full?.fullAccounts.map((a) => a.id)).toEqual(['a_dad'])
  })

  it('leaves the disks out as a server from before the forecast', async () => {
    await as('super-admin', 'storage-older-server')
    expect((await storage()).disks).toBeUndefined()
    expect((await api.vault.summary()).space).toBeUndefined()
    expect((await api.attention.get()).storage).toBeUndefined()
  })
})

describe('the vault page space', () => {
  it('has only the accounts the user sees, without the disk size, use or other data', async () => {
    await as('user')
    const space = (await api.vault.summary()).space
    expect(space?.disks).toHaveLength(1)
    const disk = space?.disks[0]
    expect(disk?.paths).toEqual(['/icloud'])
    expect(Object.keys(disk ?? {}).sort()).toEqual([
      'accounts',
      'forecast',
      'freeBytes',
      'paths',
      'state',
    ])
    expect(disk?.accounts.map((a) => a.id)).toEqual(['a_hua'])
    expect(disk?.accounts[0]?.access).toBe('owner')
    expect(disk?.state).toBe('ok')
  })

  it('says a disk is almost full or full as the overview does', async () => {
    for (const [tweak, state] of [
      ['storage-low', 'low'],
      ['storage-low-percent', 'low'],
      ['storage-urgent', 'urgent'],
      ['storage-full', 'full'],
    ] as const) {
      await as('user', tweak)
      const disk = (await api.vault.summary()).space?.disks[0]
      expect(disk?.state, tweak).toBe(state)
      expect(JSON.stringify(disk), tweak).not.toMatch(/totalBytes|fullAccounts|percent/)
      await as('super-admin', tweak)
      expect((await storage()).disks?.[0]?.state, tweak).toBe(state)
    }
  })

  it('lists for an administrator only the accounts shared with them, files only where seen', async () => {
    await as('super-admin')
    const accounts = (await api.vault.summary()).space?.disks.flatMap((d) => d.accounts) ?? []
    expect(accounts.map((a) => a.id).sort()).toEqual(['a_hua', 'a_meiling', 'a_ming', 'a_ming_old'])
    expect(accounts.find((a) => a.id === 'a_hua')?.filesBytes).toBeNull()
    expect(accounts.find((a) => a.id === 'a_ming')?.filesBytes).toBeGreaterThan(0)
  })

  it('puts the disk that fills up first first, and hides a disk of its own from viewers', async () => {
    await as('super-admin', 'storage-two-disks')
    const two = (await api.vault.summary()).space?.disks ?? []
    expect(two.map((d) => d.paths)).toEqual([['/icloud'], ['/icloud-3']])
    expect((two[0]?.forecast.days ?? 0) <= (two[1]?.forecast.days ?? Infinity)).toBe(true)
    await as('super-admin', 'storage-own-disk')
    const own = (await api.vault.summary()).space?.disks ?? []
    expect(own.some((d) => d.paths.length === 0)).toBe(true)
  })
})

describe('the disks that need attention', () => {
  it('lists a disk full within 7 days for administrators only', async () => {
    await as('super-admin', 'storage-urgent')
    const storage = (await api.attention.get()).storage
    expect(storage).toHaveLength(1)
    expect(storage?.[0]).toMatchObject({ path: '/icloud', paths: ['/icloud', '/cache', '/data'] })
    expect(storage?.[0]?.days).toBeLessThan(7)
    await as('user', 'storage-urgent')
    expect((await api.attention.get()).storage).toEqual([])
    await as('super-admin', 'storage-low')
    expect((await api.attention.get()).storage).toEqual([])
  })

  it('tells administrators and owners, and asks for action only within 7 days', async () => {
    await as('super-admin', 'storage-urgent')
    const mine = await api.notifications.list('all')
    const disk = mine.items.filter((n) => n.code === 'storage.running_low')
    expect(disk.map((n) => [n.args.threshold, n.needsAction, n.readAt === null])).toEqual([
      ['week', true, true],
      ['month', false, false],
    ])
    expect(disk[0]?.link).toEqual({ kind: 'overview', section: 'storage' })
    expect(disk[0]?.args).toMatchObject({ audience: 'administrators', path: '/icloud' })
    await as('user', 'storage-low')
    const owner = (await api.notifications.list('all')).items.find(
      (n) => n.code === 'storage.running_low',
    )
    expect(owner?.link).toEqual({ kind: 'vault' })
    expect(owner?.args).toMatchObject({ audience: 'owner', account: "Hua's iCloud", count: 1 })
    expect(owner?.args).not.toHaveProperty('percent')
    expect(owner?.needsAction).toBe(false)
  })
})
