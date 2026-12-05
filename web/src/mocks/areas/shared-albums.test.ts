import { describe, expect, it } from 'vitest'

import { accountsApi } from '@/api/accounts'
import { api, apiRequest } from '@/api/client'
import { ApiError } from '@/api/errors'
import { sharedAlbumsApi } from '@/api/shared-albums'
import type {
  AccountDetail,
  AssetDetail,
  AssetPage,
  BucketList,
  SharedAlbumDetail,
  SharedAlbumList,
} from '@/api/types'
import { setupMockApi } from '@/test/server'

const mock = setupMockApi()

async function as(scenario: 'user' | 'admin' | 'super-admin', ...tweaks: string[]) {
  mock.reset(scenario, ...tweaks)
  await api.session.get()
}

const get = <T>(path: string) => apiRequest<T>('GET', path)

async function failure(promise: Promise<unknown>): Promise<ApiError> {
  try {
    await promise
  } catch (error) {
    if (error instanceof ApiError) return error
    throw error
  }
  throw new Error('expected a refusal')
}

async function card(name: string) {
  const list = await sharedAlbumsApi.list()
  const found = list.items.find((a) => a.name === name)
  if (!found) throw new Error(`no shared album ${name}`)
  return found
}

describe('shared albums in the mock', () => {
  it('lists one card per album, the newest addition first', async () => {
    await as('super-admin')
    const list = await get<SharedAlbumList>('/shared-albums')
    expect(list.items.map((a) => a.name)).toEqual([
      'Camping club 2026',
      'University reunion',
      'Mid-Autumn barbecue',
      "Hua's graduation",
      "Grandma's 80th birthday",
      'Company year-end party',
    ])
    const grandma = list.items[4]
    expect(grandma?.copies.map((c) => c.accountId)).toEqual(['a_ming', 'a_meiling'])
    expect(grandma?.id).toBe('sa_ming_grandma')
    expect(grandma).toMatchObject({ count: 214, videos: 16, reduced: true, owned: false })
    expect(grandma?.ownerName).toBe('Shufen Zhang')
    expect(grandma?.covers).toHaveLength(5)
    const reunion = list.items[1]
    expect(reunion?.notSharedSince).not.toBeNull()
    expect(list.items[2]).toMatchObject({ owned: true, reduced: false, notSharedSince: null })
    // Narrowed to an account.
    const meiling = await get<SharedAlbumList>('/shared-albums?accounts=a_meiling')
    expect(meiling.items.map((a) => a.name)).toEqual([
      "Hua's graduation",
      "Grandma's 80th birthday",
      'Company year-end party',
    ])
    expect(meiling.items[1]?.copies).toEqual([{ id: 'sa_meiling_grandma', accountId: 'a_meiling' }])
  })

  it('shows each person the albums of the accounts they see', async () => {
    await as('user')
    expect((await sharedAlbumsApi.list()).items.map((a) => a.name)).toEqual(['Camping club 2026'])
    expect((await failure(sharedAlbumsApi.get('sa_ming_grandma'))).status).toBe(404)
    await as('admin')
    // Meiling manages Hua's account without seeing it: none of its albums.
    const names = (await sharedAlbumsApi.list()).items.map((a) => a.name)
    expect(names).not.toContain('Camping club 2026')
    expect(names).toContain("Grandma's 80th birthday")
  })

  it('opens the copy still shared when the other is not', async () => {
    await as('super-admin', 'shared-two-copies')
    const grandma = await card("Grandma's 80th birthday")
    expect(grandma.id).toBe('sa_meiling_grandma')
    expect(grandma.notSharedSince).toBeNull()
    expect(grandma.copies.map((c) => c.id)).toEqual(['sa_meiling_grandma', 'sa_ming_grandma'])
  })

  it('reads an album: people, batches that open their page, folder', async () => {
    await as('super-admin')
    const d = await sharedAlbumsApi.get('sa_ming_grandma')
    expect(d.folder).toBe("shared-albums/Grandma's 80th birthday")
    expect(d.members[0]).toEqual({
      name: 'Shufen Zhang',
      owner: true,
      accepted: true,
      isAccount: false,
    })
    expect(d.members.find((m) => m.isAccount)?.name).toBe('Ming Wang')
    expect(d.batches.map((b) => b.count)).toEqual([6, 48, 72, 40, 48])
    expect(d.batches.reduce((sum, b) => sum + b.count, 0)).toBe(d.count)
    expect(d.batches[1]).toMatchObject({ byAccount: true, addedBy: 'Ming Wang' })
    expect(d.copies.map((c) => c.id)).toEqual(['sa_ming_grandma', 'sa_meiling_grandma'])
    // The other copy shows its own account's additions as someone else's.
    const other = await sharedAlbumsApi.get('sa_meiling_grandma')
    expect(other.copies[0]?.id).toBe('sa_meiling_grandma')
    expect(other.batches[1]).toMatchObject({ byAccount: false, addedBy: 'Ming Wang' })
    // `after` opens the page that begins with the batch.
    const batch = d.batches[2]
    if (!batch) throw new Error('no batch')
    const page = await get<AssetPage>(
      `/library/assets?sharedAlbum=sa_ming_grandma&after=${encodeURIComponent(batch.after)}&limit=${batch.count}`,
    )
    expect(page.items).toHaveLength(batch.count)
    const first = await get<AssetDetail>(`/assets/${encodeURIComponent(page.items[0]?.id ?? '')}`)
    expect(first.sharedAlbum).toMatchObject({
      id: 'sa_ming_grandma',
      addedBy: 'Shufen Zhang',
      addedAt: batch.addedAt,
      batchCount: 72,
      index: 55,
      total: 214,
      reduced: true,
      otherAccountIds: ['a_meiling'],
    })
    expect(first.sharedAlbum?.path).toMatch(/^shared-albums\/Grandma's 80th birthday\/IMG_\d{4}\./)
    expect(first.files).toHaveLength(1)
    expect(first.files[0]?.destination).toBe('shared_albums')
  })

  it('keeps shared albums out of the library and lists them on their own', async () => {
    await as('super-admin')
    const timeline = await get<AssetPage>('/library/assets?limit=500')
    expect(timeline.items.some((i) => i.id.includes('~sa~'))).toBe(false)
    const total = (q: string) =>
      get<BucketList>(`/library/buckets?granularity=none&${q}`).then((b) => b.total)
    expect(await total('sharedAlbum=sa_ming_barbecue')).toBe(86)
    expect(await total('sharedAlbum=sa_ming_barbecue&kind=video')).toBe(7)
    // The search's part: one copy of each album, the words in the album's name, the file name or who added it.
    expect(await total('sharedAlbums=true')).toBe(341 + 312 + 86 + 132 + 214 + 97)
    expect(await total('sharedAlbums=true&q=grandma')).toBe(214)
    expect(await total('sharedAlbums=true&q=shufen')).toBe(120)
    expect(await total('sharedAlbums=true&camera=iPhone')).toBe(0)
    const refused = await failure(get('/library/assets?sharedAlbum=sa_ming_barbecue&album=1'))
    expect([refused.status, Object.keys(refused.fields)]).toEqual([422, ['sharedAlbum']])
    const both = await failure(
      get('/library/assets?sharedAlbum=sa_ming_barbecue&sharedAlbums=true'),
    )
    expect(Object.keys(both.fields)).toEqual(['sharedAlbums'])
    expect((await failure(get('/library/assets?sharedAlbum=nope'))).status).toBe(404)
  })

  it('removes an album only for the owner of every copy, to the trash', async () => {
    await as('super-admin')
    const refused = await failure(sharedAlbumsApi.remove('sa_ming_grandma'))
    expect([refused.status, refused.code]).toEqual([403, 'library.remove_forbidden'])
    expect(await sharedAlbumsApi.remove('sa_ming_barbecue')).toEqual({ removed: 86, copies: 1 })
    expect((await card('Mid-Autumn barbecue')).count).toBe(0)
    const trash = await get<AssetPage>('/library/assets?area=trash&limit=500')
    expect(trash.items.filter((i) => i.id.includes('~sa~'))).toHaveLength(86)
    const detail = await get<AccountDetail>('/accounts/a_ming')
    expect(detail.sharedAlbums.items).toBe(312 + 214)
  })

  it('waits for a decision, with names only for those who see the account', async () => {
    await as('super-admin', 'shared-held', 'shared-held-hua')
    const ming = await get<AccountDetail>('/accounts/a_ming')
    expect(ming.sharedAlbums).toMatchObject({ follow: true, albums: 3, owned: 1, subscribed: 2 })
    expect(ming.sharedAlbums.held).toEqual([
      expect.objectContaining({ id: 'sa_ming_reunion', name: 'University reunion', whole: true }),
    ])
    await as('admin', 'shared-held', 'shared-held-hua')
    const hua = await get<AccountDetail>('/accounts/a_hua')
    expect(hua.sharedAlbums.held).toEqual([
      expect.objectContaining({ id: 'sa_hua_camping', name: null, count: 341 }),
    ])
    // Meiling manages Hua's account: she decides without seeing it.
    expect(await sharedAlbumsApi.decideHeld('sa_hua_camping', 'keep')).toEqual({
      removed: 0,
      kept: 341,
    })
    const again = await failure(sharedAlbumsApi.decideHeld('sa_hua_camping', 'keep'))
    expect([again.status, again.code]).toEqual([409, 'account.nothing_held'])
    expect(await sharedAlbumsApi.decideHeld('sa_ming_reunion', 'confirm')).toEqual({
      removed: 312,
      kept: 0,
    })
    mock.reset('user', 'shared-held', 'hua-views-ming')
    await api.session.get()
    const viewer = await failure(sharedAlbumsApi.decideHeld('sa_ming_reunion', 'keep'))
    expect([viewer.status, viewer.code]).toEqual([403, 'auth.forbidden'])
    const stranger = await failure(sharedAlbumsApi.decideHeld('sa_meiling_year_end', 'keep'))
    expect(stranger.status).toBe(404)
  })

  it('switches an account’s shared albums and follows deletions from now on', async () => {
    await as('super-admin', 'shared-held')
    const on = await accountsApi.update('a_ming', { sharedAlbums: false })
    expect(on.sharedAlbums.enabled).toBe(false)
    const off = await apiRequest<AccountDetail>('PATCH', '/accounts/a_ming', {
      sharedAlbumsFollow: false,
    })
    expect(off.sharedAlbums).toMatchObject({ follow: false, followSince: null, held: [] })
    const again = await apiRequest<AccountDetail>('PATCH', '/accounts/a_ming', {
      sharedAlbumsFollow: true,
    })
    expect(again.sharedAlbums.followSince).not.toBeNull()
    const bad = await failure(apiRequest('PATCH', '/accounts/a_ming', { sharedAlbums: 'yes' }))
    expect(bad.status).toBe(422)
  })

  it('says the album is blocked on the older layout, and reads it unshared', async () => {
    await as('super-admin', 'folders-older', 'shared-error')
    const detail = await get<AccountDetail>('/accounts/a_ming')
    expect(detail.sharedAlbums.blocked?.code).toBe('shared_albums.needs_account_folder')
    expect(detail.sharedAlbums.failing).toBe(1)
    const d: SharedAlbumDetail = await sharedAlbumsApi.get('sa_ming_grandma')
    expect(d.error?.code).toBe('shared_album.sync_failed')
  })

  it('gives no names when iCloud gave none, but knows the account itself', async () => {
    await as('super-admin', 'shared-no-names')
    const d = await sharedAlbumsApi.get('sa_ming_grandma')
    expect(d.ownerName).toBeNull()
    expect(d.members.filter((m) => m.name !== null).map((m) => m.name)).toEqual(['Ming Wang'])
    expect(d.batches[0]).toMatchObject({ addedBy: null, byAccount: false })
    expect(d.batches[1]).toMatchObject({ byAccount: true })
  })
})
