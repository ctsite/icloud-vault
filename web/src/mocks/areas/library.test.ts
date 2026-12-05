import { describe, expect, it } from 'vitest'

import { api, apiRequest } from '@/api/client'
import { ApiError } from '@/api/errors'
import type {
  AssetPage,
  BucketList,
  DownloadEstimate,
  DownloadTicket,
  RemoveResult,
} from '@/api/types'
import { orderDay } from '@/features/library/list-source'
import { setupMockApi } from '@/test/server'

const mock = setupMockApi()

async function as(scenario: 'user' | 'admin' | 'super-admin', ...tweaks: string[]) {
  mock.reset(scenario, ...tweaks)
  await api.session.get()
}

const get = <T>(path: string) => apiRequest<T>('GET', path)
const at = (cursor: string | null) => encodeURIComponent(cursor ?? '')

async function failure(promise: Promise<unknown>): Promise<ApiError> {
  try {
    await promise
  } catch (error) {
    if (error instanceof ApiError) return error
    throw error
  }
  throw new Error('expected a refusal')
}

describe('the library lists', () => {
  it('counts what the user can see, in months that add up', async () => {
    await as('super-admin')
    const months = await get<BucketList>('/library/buckets?granularity=month')
    const total = months.buckets.reduce((sum, b) => sum + b.count, 0)
    expect(months.total).toBe(total)
    // The items of the accounts he owns or views (the super administrator too), but the
    // hidden ones (about one in two hundred) and the trash.
    const all = mock.db.accounts
      .filter((a) => a.ownerId === 'u_ming' || a.viewerIds.includes('u_ming'))
      .reduce((sum, a) => sum + a.itemCount, 0)
    expect(total).toBeGreaterThan(all * 0.98)
    expect(total).toBeLessThan(all)
    const keys = months.buckets.map((b) => b.key)
    expect(keys[0]).toMatch(/^\d{4}-\d{2}$/)
    expect([...keys].sort().reverse()).toEqual(keys)
    const days = await get<BucketList>('/library/buckets?granularity=day')
    expect(days.total).toBe(total)
  })

  it('counts filters the same way it lists them', async () => {
    await as('user')
    const videos = await get<BucketList>('/library/buckets?kind=video&granularity=month')
    let listed = 0
    let cursor: string | null = null
    do {
      const page: AssetPage = await get<AssetPage>(
        `/library/assets?kind=video&limit=500${cursor ? `&after=${at(cursor)}` : ''}`,
      )
      expect(page.items.every((i) => i.kind === 'video')).toBe(true)
      listed += page.items.length
      cursor = page.next
    } while (cursor)
    expect(listed).toBe(videos.total)
  })

  it('pages newest first, and back again, without gaps or repeats', async () => {
    await as('user')
    const first = await get<AssetPage>('/library/assets?limit=50')
    expect(first.items).toHaveLength(50)
    expect(first.prev).toBeNull()
    const times = first.items.map((i) => i.localTime)
    expect([...times].sort().reverse()).toEqual(times)
    const second = await get<AssetPage>(`/library/assets?limit=50&after=${at(first.next)}`)
    expect(second.prev).not.toBeNull()
    expect(new Set([...first.items, ...second.items].map((i) => i.id)).size).toBe(100)
    const back = await get<AssetPage>(`/library/assets?limit=50&before=${at(second.prev)}`)
    expect(back.items.map((i) => i.id)).toEqual(first.items.map((i) => i.id))
    expect(back.prev).toBeNull()
  })

  it('jumps to a month from its bucket, with something newer to page back to', async () => {
    await as('user')
    const months = await get<BucketList>('/library/buckets')
    const bucket = months.buckets[5]
    if (!bucket) throw new Error('a sixth month')
    const page = await get<AssetPage>(`/library/assets?limit=10&after=${at(bucket.start)}`)
    expect(page.items[0]?.day.slice(0, 7)).toBe(bucket.key)
    expect(page.prev).not.toBeNull()
  })

  it('pages around an item for the viewer', async () => {
    await as('user')
    const list = await get<AssetPage>('/library/assets?limit=300')
    const target = list.items[200]
    if (!target) throw new Error('an item')
    const around = await get<AssetPage>(`/library/assets?around=${target.id}&limit=21`)
    expect(around.items.map((i) => i.id)).toEqual(list.items.slice(190, 211).map((i) => i.id))
    const top = await get<AssetPage>(`/library/assets?around=${list.items[0]?.id}&limit=21`)
    expect(top.prev).toBeNull()
    expect(top.items[0]?.id).toBe(list.items[0]?.id)
    // An item the list does not hold (another filter) is not found in it.
    const photo = list.items.find((i) => i.kind === 'photo')
    const error = await failure(get(`/library/assets?kind=video&around=${photo?.id}`))
    expect(error.status).toBe(404)
  })

  it("lists only accounts the user may see, and refuses others' thumbnails", async () => {
    await as('user')
    const page = await get<AssetPage>('/library/assets?limit=200')
    expect(new Set(page.items.map((i) => i.accountId))).toEqual(new Set(['a_hua']))
    mock.reset('super-admin')
    await api.session.get()
    const other = (await get<AssetPage>('/library/assets?accounts=a_ming&limit=1')).items[0]
    await as('user')
    const refused = await fetch(new URL(`${other?.thumb?.url}?w=320`, window.location.href))
    expect(refused.status).toBe(404)
    const own = page.items[0]
    const thumb = await fetch(new URL(`${own?.thumb?.url}?w=320`, window.location.href))
    expect(thumb.headers.get('content-type')).toBe('image/svg+xml')
  })

  it('keeps exactly the vault-only figure of each account', async () => {
    await as('super-admin')
    for (const account of mock.db.accounts) {
      const left = await get<BucketList>(`/library/buckets?accounts=${account.id}&inIcloud=false`)
      // Hidden items and the trash are not in the library list: allow for a few.
      expect(left.total).toBeLessThanOrEqual(account.detail.onlyInVaultCount)
      expect(left.total).toBeGreaterThanOrEqual(Math.floor(account.detail.onlyInVaultCount * 0.98))
    }
  })

  it('lists what left iCloud by the day it left, and the trash by the day it was removed', async () => {
    await as('super-admin')
    const left = await get<AssetPage>('/library/assets?order=left&inIcloud=false&limit=100')
    const when = left.items.map((i) => i.leftIcloudAt ?? '')
    expect(when.every(Boolean)).toBe(true)
    expect([...when].sort().reverse()).toEqual(when)
    const days = await get<BucketList>('/library/buckets?order=left&inIcloud=false&granularity=day')
    // Moments fall on the server's local day (the mock's is the browser's), as the grid groups them.
    const newest = left.items[0]
    if (!newest) throw new Error('an item that left iCloud')
    expect(days.buckets[0]?.key).toBe(orderDay(newest, 'left'))
    const trash = await get<AssetPage>('/library/assets?area=trash')
    expect(trash.items).toHaveLength(9)
    const removed = trash.items.map((i) => i.trashedAt ?? '')
    expect([...removed].sort().reverse()).toEqual(removed)
    const trashDays = await get<BucketList>('/library/buckets?area=trash&granularity=day')
    const byDay = new Map(trashDays.buckets.map((b) => [b.key, b.count]))
    for (const item of trash.items) expect(byDay.has(orderDay(item, 'removed'))).toBe(true)
  })

  it('says where an around page starts in the list', async () => {
    await as('user')
    const first = await get<AssetPage>('/library/assets?limit=500')
    const target = first.items[321]
    if (!target) throw new Error('a 322nd item')
    const around = await get<AssetPage>(`/library/assets?around=${at(target.id)}&limit=11`)
    expect(around.offset).toBe(316)
    expect(around.items[5]?.id).toBe(target.id)
    expect(around.items.map((i) => i.id)).toEqual(first.items.slice(316, 327).map((i) => i.id))
    await as('super-admin')
    const left = await get<AssetPage>('/library/assets?order=left&inIcloud=false&limit=40')
    const middle = Math.floor(left.items.length / 2)
    const gone = left.items[middle]
    if (!gone || middle < 2) throw new Error('a few items that left iCloud')
    const near = await get<AssetPage>(
      `/library/assets?order=left&inIcloud=false&around=${at(gone.id)}&limit=5`,
    )
    expect(near.offset).toBe(middle - 2)
  })

  it('says where each day was spent, on day buckets of the capture order', async () => {
    await as('user')
    const days = await get<BucketList>('/library/buckets?granularity=day')
    const places = days.buckets.slice(0, 50).map((b) => b.place)
    expect(places.every((p) => typeof p === 'string' && p.length > 0)).toBe(true)
    // In every language, the English one the same.
    expect(days.buckets.slice(0, 50).every((b) => b.placeName?.short.en === b.place)).toBe(true)
    expect(days.buckets.some((b) => b.placeName?.short.zhHant !== b.place)).toBe(true)
    const months = await get<BucketList>('/library/buckets?granularity=month')
    expect(months.buckets[0]?.place).toBeUndefined()
    expect(months.buckets[0]?.placeName).toBeUndefined()
  })

  it('shows the hidden photos only after the password', async () => {
    await as('user')
    const refused = await failure(get('/library/assets?area=hidden'))
    expect(refused.code).toBe('auth.reauth_required')
    const user = mock.db.users.find((u) => u.id === mock.db.session.userId)
    await apiRequest('POST', '/session/elevate', { password: user?.password })
    const hidden = await get<AssetPage>('/library/assets?area=hidden&limit=5')
    expect(hidden.items.length).toBeGreaterThan(0)
    expect(hidden.items.every((i) => i.area === 'hidden')).toBe(true)
  })

  it('makes 150,000 items for the performance work', async () => {
    await as('super-admin', 'library-150k')
    const months = await get<BucketList>('/library/buckets')
    expect(months.total).toBeGreaterThan(150_000 * 0.98)
    const trash = await get<AssetPage>('/library/assets?area=trash')
    expect(trash.items).toHaveLength(9)
  })
})

describe('removing from the vault', () => {
  it('lets the owner put items in the trash, and counts the vault-only ones', async () => {
    await as('user')
    const before = await get<BucketList>('/library/buckets')
    const page = await get<AssetPage>('/library/assets?limit=3')
    const ids = page.items.map((i) => i.id)
    const result = await apiRequest<RemoveResult>('POST', '/library/remove', { ids })
    expect(result.removed).toBe(3)
    const after = await get<BucketList>('/library/buckets')
    expect(after.total).toBe(before.total - 3)
    const trash = await get<AssetPage>('/library/assets?area=trash')
    expect(trash.items.map((i) => i.id).sort()).toEqual([...ids].sort())
  })

  it("refuses a viewer removing an account's photos", async () => {
    await as('admin')
    // Meiling (an administrator) views Ming's account but does not own it.
    const page = await get<AssetPage>('/library/assets?accounts=a_ming&limit=1')
    expect(page.items).toHaveLength(1)
    const error = await failure(
      apiRequest('POST', '/library/remove', { ids: page.items.map((i) => i.id) }),
    )
    expect(error.status).toBe(403)
    expect(error.code).toBe('library.remove_forbidden')
  })
})

describe('downloads', () => {
  it('zips the originals of a selection', async () => {
    await as('user')
    const page = await get<AssetPage>('/library/assets?limit=2')
    const ticket = await apiRequest<DownloadTicket>('POST', '/library/downloads', {
      ids: page.items.map((i) => i.id),
    })
    const response = await fetch(new URL(ticket.url, window.location.href))
    expect(response.headers.get('content-type')).toBe('application/zip')
    const bytes = new Uint8Array(await response.arrayBuffer())
    expect([...bytes.slice(0, 4)]).toEqual([0x50, 0x4b, 0x03, 0x04])
  })

  it('sizes each kind of archive, and holds the kind asked for', async () => {
    await as('user')
    const photos = (await get<AssetPage>('/library/assets?kind=photo&limit=40')).items
      .filter((i) => !i.flags.includes('raw'))
      .slice(0, 3)
    const ids = photos.map((i) => i.id)
    const estimate = await apiRequest<DownloadEstimate>('POST', '/library/downloads/estimate', {
      ids,
    })
    expect(estimate.count).toBe(3)
    expect(estimate.web).toBeGreaterThan(0)
    expect(estimate.original).toBeGreaterThan(estimate.web)
    const names = async (variant: string) => {
      const ticket = await apiRequest<DownloadTicket>('POST', '/library/downloads', {
        ids,
        variant,
        liveVideos: false,
      })
      const bytes = new Uint8Array(
        await (await fetch(new URL(ticket.url, window.location.href))).arrayBuffer(),
      )
      // The names after each local file header (stored entries, so they are readable).
      return [...new TextDecoder().decode(bytes).matchAll(/IMG_\d+\.(\w+)\.(svg|webm)/g)].map(
        (m) => m[1],
      )
    }
    const web = await names('web')
    expect(new Set(web)).toEqual(new Set(['jpg']))
    const originals = await names('original')
    expect(originals.every((ext) => ext !== 'jpg')).toBe(true)
    const refused = await apiRequest('POST', '/library/downloads', { ids, variant: 'raw' }).catch(
      (error: unknown) => error,
    )
    expect(refused).toMatchObject({ status: 422 })
  })
})
