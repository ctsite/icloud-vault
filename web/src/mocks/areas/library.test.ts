import { describe, expect, it } from 'vitest'

import { api, apiRequest } from '@/api/client'
import type { AssetPage, BucketList } from '@/api/types'
import { setupMockApi } from '@/test/server'

const mock = setupMockApi()

async function as(scenario: 'user' | 'admin' | 'super-admin', ...tweaks: string[]) {
  mock.reset(scenario, ...tweaks)
  await api.session.get()
}

describe('the library mock', () => {
  it('counts what the user can see, in months that add up', async () => {
    await as('super-admin')
    const months = await apiRequest<BucketList>('GET', '/library/buckets?granularity=month')
    const total = months.buckets.reduce((sum, b) => sum + b.count, 0)
    expect(months.total).toBe(total)
    // Every account's items but the hidden ones (about one in two hundred).
    const all = mock.db.accounts.reduce((sum, a) => sum + a.itemCount, 0)
    expect(total).toBeGreaterThan(all * 0.98)
    expect(total).toBeLessThanOrEqual(all)
    expect(months.buckets[0]?.key).toMatch(/^\d{4}-\d{2}$/)
    const keys = months.buckets.map((b) => b.key)
    expect([...keys].sort().reverse()).toEqual(keys)
  })

  it('pages newest first, and back again, without gaps or repeats', async () => {
    await as('user')
    const first = await apiRequest<AssetPage>('GET', '/library/assets?limit=50')
    expect(first.items).toHaveLength(50)
    expect(first.prev).toBeNull()
    const times = first.items.map((i) => i.localTime)
    expect([...times].sort().reverse()).toEqual(times)
    const second = await apiRequest<AssetPage>(
      'GET',
      `/library/assets?limit=50&after=${encodeURIComponent(first.next ?? '')}`,
    )
    expect((second.items[0]?.localTime ?? '') <= (first.items.at(-1)?.localTime ?? '')).toBe(true)
    expect(new Set([...first.items, ...second.items].map((i) => i.id)).size).toBe(100)
    const back = await apiRequest<AssetPage>(
      'GET',
      `/library/assets?limit=50&before=${encodeURIComponent(second.prev ?? '')}`,
    )
    expect(back.items.map((i) => i.id)).toEqual(first.items.map((i) => i.id))
  })

  it('jumps to a month from its bucket', async () => {
    await as('user')
    const months = await apiRequest<BucketList>('GET', '/library/buckets')
    const bucket = months.buckets[5]
    if (!bucket) throw new Error('a sixth month')
    const page = await apiRequest<AssetPage>(
      'GET',
      `/library/assets?limit=10&after=${encodeURIComponent(bucket.start)}`,
    )
    expect(page.items[0]?.day.slice(0, 7)).toBe(bucket.key)
  })

  it("lists only accounts the user may see, and refuses others' thumbnails", async () => {
    await as('user')
    const page = await apiRequest<AssetPage>('GET', '/library/assets?limit=200')
    expect(new Set(page.items.map((i) => i.accountId))).toEqual(new Set(['a_hua']))
    const other = await fetch(
      new URL(`/api/v1/assets/${encodeURIComponent('a_ming~1~0')}/thumb`, window.location.href),
    )
    expect(other.status).toBe(404)
    const own = page.items[0]
    const thumb = await fetch(new URL(`${own?.thumb?.url ?? ''}?w=320`, window.location.href))
    expect(thumb.headers.get('content-type')).toBe('image/svg+xml')
  })

  it('makes 150,000 items for the performance work', async () => {
    await as('super-admin', 'library-150k')
    const months = await apiRequest<BucketList>('GET', '/library/buckets')
    expect(months.total).toBeGreaterThan(150_000 * 0.98)
  })
})
