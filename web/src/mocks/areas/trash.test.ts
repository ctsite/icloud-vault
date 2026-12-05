import { describe, expect, it, vi } from 'vitest'

import { api, apiRequest } from '@/api/client'
import { ApiError } from '@/api/errors'
import type {
  AccountDetail,
  AssetPage,
  BucketList,
  PurgeResult,
  RemoveResult,
  RestoreResult,
  VaultSummary,
} from '@/api/types'
import { setupMockApi } from '@/test/server'

const mock = setupMockApi()

async function as(scenario: 'user' | 'admin' | 'super-admin', ...tweaks: string[]) {
  mock.reset(scenario, ...tweaks)
  await api.session.get()
}

const get = <T>(path: string) => apiRequest<T>('GET', path)
const post = <T>(path: string, body: unknown) => apiRequest<T>('POST', path, body)

async function failure(promise: Promise<unknown>): Promise<ApiError> {
  try {
    await promise
  } catch (error) {
    if (error instanceof ApiError) return error
    throw error
  }
  throw new Error('expected a refusal')
}

/** The trash of some accounts, as the trash page lists it. */
async function trash(accounts?: string): Promise<AssetPage> {
  const filter = accounts ? `&accounts=${accounts}` : ''
  return get<AssetPage>(`/library/assets?area=trash&order=removed&limit=500${filter}`)
}

const events: { event: string; data: unknown }[] = []
vi.mock('../events', async (original) => {
  const actual = await original<typeof import('../events')>()
  return {
    ...actual,
    publish: (event: string, data: unknown, audience?: Parameters<typeof actual.publish>[2]) => {
      events.push({ event, data })
      actual.publish(event, data, audience)
    },
  }
})

describe('removing and restoring', () => {
  it('records who removed what, and restores it as it was', async () => {
    await as('user')
    const page = await get<AssetPage>('/library/assets?limit=4')
    const ids = page.items.map((i) => i.id)
    events.length = 0
    const removed = await post<RemoveResult>('/library/remove', { ids })
    expect(removed.removed).toBe(4)
    expect(events.at(-1)).toEqual({ event: 'library.changed', data: { reason: 'removed' } })
    expect(mock.db.audit.at(-1)).toMatchObject({
      action: 'assets.trash',
      message: '{actor} removed {count} items of {account} from the vault.',
      args: { actor: 'Hua Wang', count: 4, account: "Hua's iCloud" },
      accountId: 'a_hua',
    })
    const listed = await trash()
    expect(listed.items.map((i) => i.id).sort()).toEqual([...ids].sort())
    const first = listed.items[0]
    expect(first?.trashedBy?.displayName).toBe('Hua Wang')
    expect(Date.parse(first?.purgeAt ?? '') - Date.parse(first?.trashedAt ?? '')).toBe(
      30 * 86_400_000,
    )

    const restored = await post<RestoreResult>('/library/restore', { ids: ids.slice(0, 3) })
    expect(restored.restored).toBe(3)
    expect(events.at(-1)).toEqual({ event: 'library.changed', data: { reason: 'restored' } })
    expect(mock.db.audit.at(-1)).toMatchObject({
      action: 'assets.restore',
      args: { count: 3 },
    })
    expect((await trash()).items.map((i) => i.id)).toEqual(ids.slice(3))
    const back = await get<AssetPage>('/library/assets?limit=4')
    expect(back.items.slice(0, 3).map((i) => i.id)).toEqual(ids.slice(0, 3))
    // Restoring what is not in the trash changes nothing.
    expect((await post<RestoreResult>('/library/restore', { ids: ids.slice(0, 1) })).restored).toBe(
      0,
    )
  })

  it("refuses a viewer's restore or clear, and changes nothing", async () => {
    await as('admin', 'trash-filled')
    // Meiling views Ming's account; his five removed photos are in her trash list.
    const his = await trash('a_ming')
    expect(his.items).toHaveLength(5)
    const ids = his.items.map((i) => i.id)
    for (const path of ['/library/restore', '/library/purge']) {
      const error = await failure(post(path, { ids }))
      expect([path, error.status, error.code]).toEqual([path, 403, 'library.trash_forbidden'])
      expect(error.serverMessage).toBe(
        "Only the account's owner can restore or clear its photos in the trash.",
      )
    }
    const refused = await failure(post('/library/remove', { ids: ['a_ming~x~0'] }))
    expect(refused.status).toBe(404)
    expect((await trash('a_ming')).items).toHaveLength(5)
    // A mixed choice is refused as a whole.
    const mine = (await trash('a_meiling')).items.map((i) => i.id)
    const mixed = await failure(post('/library/purge', { ids: [...mine.slice(0, 1), ids[0]] }))
    expect(mixed.status).toBe(403)
    expect((await trash('a_meiling')).items).toHaveLength(9)
  })

  it("answers not found for items the user can't see, and refuses empty lists", async () => {
    await as('super-admin', 'trash-filled')
    const hers = (await trash('a_meiling')).items.map((i) => i.id)
    await as('user')
    for (const path of ['/library/restore', '/library/purge']) {
      expect((await failure(post(path, { ids: hers.slice(0, 1) }))).status).toBe(404)
      expect((await failure(post(path, { ids: [] }))).code).toBe('validation.failed')
    }
    const empty = await failure(post('/library/empty-trash', { accounts: ['a_meiling'] }))
    expect(empty.status).toBe(404)
  })
})

describe('hidden photos in the trash', () => {
  it('lists, shows and counts them only with the password confirmed', async () => {
    await as('user')
    const user = mock.db.users.find((u) => u.id === mock.db.session.userId)
    await apiRequest('POST', '/session/elevate', { password: user?.password })
    const hidden = (await get<AssetPage>('/library/assets?area=hidden&limit=1')).items[0]
    expect(hidden).toBeDefined()
    const id = hidden?.id ?? ''
    await post<RemoveResult>('/library/remove', { ids: [id] })
    expect((await trash()).items.map((i) => i.id)).toContain(id)
    expect((await get<VaultSummary>('/vault/summary')).trashCount).toBe(1)
    mock.db.session.elevatedUntil = 0
    expect((await trash()).items.map((i) => i.id)).not.toContain(id)
    expect((await get<VaultSummary>('/vault/summary')).trashCount).toBe(0)
    const thumb = await fetch(new URL(`${hidden?.thumb?.url ?? ''}?w=160`, window.location.href))
    expect(thumb.status).toBe(404)
    expect((await failure(post('/library/restore', { ids: [id] }))).status).toBe(404)
  })
})

describe('clearing', () => {
  it('clears chosen items for good', async () => {
    await as('super-admin', 'trash-filled')
    const before = await trash()
    const ids = before.items.slice(0, 2).map((i) => i.id)
    events.length = 0
    const result = await post<PurgeResult>('/library/purge', { ids })
    expect(result.purged).toBe(2)
    expect(events.at(-1)).toEqual({ event: 'library.changed', data: { reason: 'purged' } })
    expect(mock.db.audit.at(-1)).toMatchObject({
      action: 'assets.purge',
      args: { actor: 'Ming Wang', count: 2 },
      detail: { reason: 'now' },
    })
    expect((await trash()).items).toHaveLength(before.items.length - 2)
    // Gone for good: not restorable, not in any list.
    expect((await failure(post('/library/restore', { ids }))).status).toBe(404)
    expect((await failure(get(`/library/assets?around=${ids[0] ?? ''}`))).status).toBe(404)
  })

  it("empties only the trash of the accounts the user may clear, leaving others' alone", async () => {
    await as('admin', 'trash-filled')
    const result = await post<PurgeResult>('/library/empty-trash', {})
    expect(result.purged).toBe(9)
    expect((await trash('a_meiling')).items).toHaveLength(0)
    expect((await trash('a_ming')).items).toHaveLength(5)
    const named = await failure(post('/library/empty-trash', { accounts: ['a_ming'] }))
    expect([named.status, named.code]).toEqual([403, 'library.trash_forbidden'])
    expect((await trash('a_ming')).items).toHaveLength(5)
  })

  it('lets the super administrator clear only his own accounts, not one he views', async () => {
    await as('super-admin', 'trash-filled')
    const named = await failure(post('/library/empty-trash', { accounts: ['a_meiling'] }))
    expect([named.status, named.code]).toEqual([403, 'library.trash_forbidden'])
    const result = await post<PurgeResult>('/library/empty-trash', { accounts: ['a_ming'] })
    expect(result.purged).toBe(5)
    expect(mock.db.audit.at(-1)).toMatchObject({
      action: 'assets.purge',
      accountId: 'a_ming',
      detail: { reason: 'empty' },
    })
    expect((await trash('a_meiling')).items).toHaveLength(9)
  })

  it('deletes items from the NAS once their trash days have passed', async () => {
    vi.useFakeTimers({ toFake: ['Date'] })
    try {
      await as('super-admin', 'trash-filled')
      expect((await trash()).items).toHaveLength(14)
      // Meiling's nine were removed 13 days ago at 20:00; 18 days on they are past due.
      vi.setSystemTime(Date.now() + 18 * 86_400_000)
      events.length = 0
      expect((await trash()).items).toHaveLength(5)
      expect(mock.db.audit.at(-1)).toMatchObject({
        actorUserId: null,
        action: 'assets.purge',
        message:
          '{count} items of {account} were deleted from the NAS after {days} days in the trash.',
        args: { count: 9, account: "Meiling's iCloud", days: 30 },
      })
      expect(events).toContainEqual({ event: 'library.changed', data: { reason: 'purged' } })
    } finally {
      vi.useRealTimers()
    }
  })
})

describe('the figures agree with the lists', () => {
  /** Vault-only photos of an account as the lists show them: the library and the hidden ones. */
  async function vaultOnlyListed(accountId: string): Promise<number> {
    const user = mock.db.users.find((u) => u.id === mock.db.session.userId)
    await apiRequest('POST', '/session/elevate', { password: user?.password })
    const library = await get<BucketList>(`/library/buckets?accounts=${accountId}&inIcloud=false`)
    const hidden = await get<BucketList>(
      `/library/buckets?accounts=${accountId}&inIcloud=false&area=hidden`,
    )
    return library.total + hidden.total
  }

  async function summary(): Promise<VaultSummary> {
    return get<VaultSummary>('/vault/summary')
  }

  it('counts the trash and the vault-only photos as listed, through every change', async () => {
    await as('admin')
    const start = await summary()
    expect(start.trashDays).toBe(30)
    expect(start.trashCount).toBe((await trash('a_meiling')).items.length)
    expect(start.onlyInVaultCount).toBe(await vaultOnlyListed('a_meiling'))
    const detail = await get<AccountDetail>('/accounts/a_meiling')
    expect(detail.vault.onlyInVaultCount).toBe(start.onlyInVaultCount)

    // Remove three photos kept only in the vault and two still in iCloud.
    const gone = await get<AssetPage>('/library/assets?accounts=a_meiling&inIcloud=false&limit=3')
    const kept = await get<AssetPage>('/library/assets?accounts=a_meiling&inIcloud=true&limit=2')
    const ids = [...gone.items, ...kept.items].map((i) => i.id)
    const result = await post<RemoveResult>('/library/remove', { ids })
    expect(result).toEqual({ removed: 5, vaultOnly: 3 })
    const after = await summary()
    expect(after.trashCount).toBe(start.trashCount + 5)
    expect(after.trashCount).toBe((await trash('a_meiling')).items.length)
    expect(after.onlyInVaultCount).toBe(start.onlyInVaultCount - 3)
    expect(after.onlyInVaultCount).toBe(await vaultOnlyListed('a_meiling'))
    const account = await get<AccountDetail>('/accounts/a_meiling')
    expect(account.itemCount).toBe(detail.itemCount - 5)
    expect(account.vault.onlyInVaultCount).toBe(after.onlyInVaultCount)

    await post('/library/restore', { ids: ids.slice(0, 1) })
    await post('/library/purge', { ids: ids.slice(1, 2) })
    const end = await summary()
    expect(end.trashCount).toBe((await trash('a_meiling')).items.length)
    expect(end.onlyInVaultCount).toBe(await vaultOnlyListed('a_meiling'))
    expect(end.onlyInVaultCount).toBe(start.onlyInVaultCount - 2)
  })

  it('puts the photos mirror mode held back in the trash, as real items', async () => {
    await as('super-admin', 'held-deletions')
    const start = await summary()
    const before = await vaultOnlyListed('a_ming')
    const confirmed = await post<AccountDetail>('/accounts/a_ming/held/confirm', {})
    expect(confirmed.held).toBeNull()
    const listed = await trash('a_ming')
    const all = await get<BucketList>('/library/buckets?area=trash&accounts=a_ming')
    expect(all.total).toBe(1_240)
    expect(listed.items.every((i) => !i.inIcloud && i.trashedBy === null)).toBe(true)
    const end = await summary()
    expect(end.trashCount).toBe(start.trashCount + 1_240)
    expect(end.onlyInVaultCount).toBe(start.onlyInVaultCount - 1_240)
    expect(await vaultOnlyListed('a_ming')).toBe(before - 1_240)
    expect(confirmed.vault.onlyInVaultCount).toBe(before - 1_240)
  })
})
