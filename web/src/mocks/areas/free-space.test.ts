import { afterEach, describe, expect, it, vi } from 'vitest'

import { api } from '@/api/client'
import { freeSpaceApi } from '@/api/free-space'
import { defaultCriteria, type FreeSpaceCriteria } from '@/api/model/free-space'
import { mockPassword } from '@/mocks/db'
import { setupMockApi } from '@/test/server'

const mock = setupMockApi()

const second = 1000
/** How long the mock's iCloud takes per batch. */
const batchMs = 22_910

function criteria(change: Partial<FreeSpaceCriteria> = {}): FreeSpaceCriteria {
  return { ...defaultCriteria, ...change }
}

async function as(scenario: 'user' | 'admin' | 'super-admin', ...tweaks: string[]) {
  mock.reset(scenario, ...tweaks)
  await api.session.get()
}

/** Starts a run of Ming's default choice (2,150 items). */
async function startMing(count = 2_150, password = mockPassword) {
  return freeSpaceApi.start('a_ming', {
    selection: { criteria: criteria(), exclude: [] },
    count,
    password,
  })
}

afterEach(() => {
  vi.useRealTimers()
})

describe('choosing photos', () => {
  it("lists Ming's safely backed-up photos as the designs count them", async () => {
    await as('super-admin')
    const page = await freeSpaceApi.candidates('a_ming', criteria(), null)
    expect(page.matching.count).toBe(2_150)
    expect(page.matching.bytes).toBe(38_300_000_000)
    expect(page.leftOut).toEqual({ favorites: 412, shared: 1_030 })
    expect(page.blocked).toMatchObject({ notDownloaded: 12, verifyFailed: 3, notRechecked: 22 })
    expect(page.blocked.oldestCheckAt).not.toBeNull()
    expect(page.items).toHaveLength(24)
    expect(page.next).toBe('24')
    // Oldest first; the fourth-oldest item is a 312 MB video.
    const times = page.items.map((item) => Date.parse(item.takenAt ?? ''))
    expect(times).toEqual([...times].sort((a, b) => a - b))
    expect(page.items[2]).toMatchObject({ kind: 'video', bytes: 312_000_000 })
    expect(page.items[0]?.thumbnail).toBe('/api/v1/assets/a_ming.1040/thumbnail')
    const second = await freeSpaceApi.candidates('a_ming', criteria(), page.next)
    expect(second.items[0]?.id).not.toBe(page.items[0]?.id)
  })

  it('narrows by age, kind, size and favourites; counts the shared library and unsupported kinds', async () => {
    await as('super-admin')
    const twoYears = await freeSpaceApi.candidates('a_ming', criteria({ taken: 'two_years' }), null)
    expect(twoYears.matching.count).toBe(1_630)
    const videos = await freeSpaceApi.candidates('a_ming', criteria({ kind: 'videos' }), null)
    expect(videos.items.every((item) => item.kind === 'video')).toBe(true)
    const large = await freeSpaceApi.candidates('a_ming', criteria({ largeOnly: true }), null)
    expect(large.items.every((item) => item.bytes > 100_000_000)).toBe(true)
    expect(large.matching.count).toBeLessThan(videos.matching.count)
    const withFavourites = await freeSpaceApi.candidates(
      'a_ming',
      criteria({ includeFavorites: true, includeShared: true }),
      null,
    )
    // As the server: shared-library items are not offered yet, whatever the switch says.
    expect(withFavourites.matching.count).toBe(2_150 + 412)
    expect(withFavourites.leftOut.shared).toBe(1_030)
    // Live Photos, RAW pairs and bursts are counted, not offered.
    const plain = await freeSpaceApi.candidates('a_ming', criteria(), null)
    expect(plain.blocked.unsupported).toBe(186)
    expect(plain.blocked.notKept).toBe(0)
    expect(plain.matching.count).toBe(2_150)
    const none = await freeSpaceApi.candidates(
      'a_ming',
      criteria({ taken: 'range', from: '2001-01-01', to: '2001-12-31' }),
      null,
    )
    expect(none.matching.count).toBe(0)
    await expect(
      freeSpaceApi.candidates(
        'a_ming',
        criteria({ taken: 'range', from: '2020-01-01', to: '2019-01-01' }),
        null,
      ),
    ).rejects.toMatchObject({ status: 422, fields: { to: { code: 'free_space.range_invalid' } } })
  })

  it('works out a dry run without moving anything', async () => {
    await as('super-admin')
    const plan = await freeSpaceApi.dryRun('a_ming', {
      criteria: criteria(),
      exclude: ['a_ming.1049'],
    })
    expect(plan).toMatchObject({ count: 2_149, batches: 11 })
    expect(plan.byYear.reduce((sum, year) => sum + year.count, 0)).toBe(2_149)
    // A dry run writes nothing to the audit log (the household's history aside).
    expect(mock.db.audit.filter((e) => e.action.startsWith('free_space'))).toHaveLength(0)
    const again = await freeSpaceApi.candidates('a_ming', criteria(), null)
    expect(again.matching.count).toBe(2_150)
  })
})

describe('who may free iCloud storage', () => {
  it('is only the owner: administrators and the super administrator are refused', async () => {
    await as('admin')
    await expect(freeSpaceApi.candidates('a_ming', criteria(), null)).rejects.toMatchObject({
      status: 403,
      code: 'free_space.not_owner',
      args: { owner: 'Ming Wang' },
    })
    await expect(startMing()).rejects.toMatchObject({ status: 403, code: 'free_space.not_owner' })
    await as('super-admin')
    await expect(freeSpaceApi.candidates('a_meiling', criteria(), null)).rejects.toMatchObject({
      status: 403,
      code: 'free_space.not_owner',
    })
    await expect(
      freeSpaceApi.start('a_dad', {
        selection: { criteria: criteria(), exclude: [] },
        count: 1,
        password: mockPassword,
      }),
    ).rejects.toMatchObject({ status: 403, code: 'free_space.not_owner' })
  })

  it("hides accounts the user cannot see, and other people's runs", async () => {
    await as('super-admin')
    const run = await startMing()
    await as('user')
    await expect(freeSpaceApi.candidates('a_ming', criteria(), null)).rejects.toMatchObject({
      status: 404,
    })
    await expect(freeSpaceApi.run(run.id)).rejects.toMatchObject({ status: 404 })
  })

  it('never in mirror mode, for a disabled account or one that needs sign-in', async () => {
    await as('super-admin', 'free-mirror')
    await expect(freeSpaceApi.candidates('a_ming', criteria(), null)).rejects.toMatchObject({
      status: 409,
      code: 'free_space.mirror_mode',
    })
    await expect(startMing()).rejects.toMatchObject({ code: 'free_space.mirror_mode' })
    await expect(freeSpaceApi.candidates('a_ming_old', criteria(), null)).rejects.toMatchObject({
      status: 409,
      code: 'free_space.account_disabled',
    })
    await as('admin')
    await expect(freeSpaceApi.candidates('a_meiling', criteria(), null)).rejects.toMatchObject({
      status: 409,
      code: 'free_space.needs_reauth',
    })
  })
})

describe('starting a run', () => {
  it('needs the password every time, and counts a wrong one towards the lock', async () => {
    await as('super-admin')
    const wrong = await startMing(2_150, 'not my password').catch((e: unknown) => e)
    expect(wrong).toMatchObject({
      status: 422,
      fields: {
        password: { code: 'auth.password_incorrect', message: 'That password is not right.' },
      },
    })
    const ming = mock.db.users.find((u) => u.id === 'u_ming')
    expect(ming?.failedSignIns).toBe(1)
    expect(mock.db.audit.at(-1)).toMatchObject({
      action: 'auth.password_confirm_failed',
      args: { target: 'Ming Wang' },
    })
    await expect(
      freeSpaceApi.start('a_ming', {
        selection: { criteria: criteria(), exclude: [] },
        count: 2_150,
      } as never),
    ).rejects.toMatchObject({ status: 422 })
    for (let i = 0; i < 2; i += 1) await startMing(2_150, 'nope').catch(() => undefined)
    const locked = await startMing(2_150, 'nope').catch((e: unknown) => e)
    expect(locked).toMatchObject({ status: 429, code: 'auth.locked', args: { minutes: 15 } })
    // Locked: even the right password waits.
    await expect(startMing()).rejects.toMatchObject({ status: 429, code: 'auth.locked' })
  })

  it('starts only with the number of items the choice really has', async () => {
    await as('super-admin')
    await expect(startMing(2_148)).rejects.toMatchObject({
      status: 409,
      code: 'free_space.count_mismatch',
      args: { count: 2_150 },
    })
    const run = await startMing()
    expect(run).toMatchObject({
      state: 'countdown',
      total: 2_150,
      bytes: 38_300_000_000,
      moved: 0,
      startedBy: { id: 'u_ming' },
    })
    expect(run.batches).toHaveLength(11)
    await expect(startMing()).rejects.toMatchObject({
      status: 409,
      code: 'free_space.run_active',
    })
  })

  it('can be cancelled during the countdown, and nothing moves', async () => {
    vi.useFakeTimers({ toFake: ['Date'] })
    await as('super-admin')
    const run = await startMing()
    const cancelled = await freeSpaceApi.cancel(run.id)
    expect(cancelled).toMatchObject({ state: 'cancelled', moved: 0 })
    expect(mock.db.audit.at(-1)).toMatchObject({ action: 'free_space.cancel' })
    const next = await startMing()
    vi.advanceTimersByTime(11 * second)
    await expect(freeSpaceApi.cancel(next.id)).rejects.toMatchObject({
      code: 'free_space.started',
    })
  })
})

describe('a run in progress', () => {
  it('moves batch by batch with the clock and updates the vault figures at the end', async () => {
    vi.useFakeTimers({ toFake: ['Date'] })
    await as('super-admin')
    const before = await api.vault.summary()
    const run = await startMing()
    vi.advanceTimersByTime(10 * second + 6 * batchMs + 5 * second)
    const running = await freeSpaceApi.run(run.id)
    expect(running).toMatchObject({ state: 'running', moved: 1_200 })
    expect(running.batches[6]?.state).toBe('sending')
    vi.advanceTimersByTime(5 * batchMs)
    const done = await freeSpaceApi.run(run.id)
    expect(done).toMatchObject({ state: 'finished', outcome: 'done', moved: 2_150, notMoved: [] })
    expect(done.clearsAt).not.toBeNull()
    const after = await api.vault.summary()
    expect(after.onlyInVaultCount).toBe(before.onlyInVaultCount + 2_150)
    expect(after.freedBytes).toBe(before.freedBytes + 38_300_000_000)
    const entry = mock.db.audit.find((e) => e.action === 'free_space.run')
    expect(entry).toMatchObject({
      message: '{actor} freed iCloud storage: {count} photos from {account}.',
      args: { actor: 'Ming Wang', count: 2_150, account: "Ming's iCloud" },
      accountId: 'a_ming',
    })
    // Moved photos are no longer candidates.
    const left = await freeSpaceApi.candidates('a_ming', criteria(), null)
    expect(left.matching.count).toBe(0)
  })

  it('stops after the batch in flight, and the rest can be tried again', async () => {
    vi.useFakeTimers({ toFake: ['Date'] })
    await as('super-admin')
    const run = await startMing()
    await expect(freeSpaceApi.stop(run.id)).rejects.toMatchObject({
      code: 'free_space.counting_down',
    })
    vi.advanceTimersByTime(10 * second + 2 * batchMs + second)
    const stopping = await freeSpaceApi.stop(run.id)
    expect(stopping).toMatchObject({ state: 'stopping', stopRequested: true })
    vi.advanceTimersByTime(batchMs)
    const stopped = await freeSpaceApi.run(run.id)
    expect(stopped).toMatchObject({ state: 'finished', outcome: 'partial', moved: 600 })
    expect(stopped.notMoved).toEqual([
      expect.objectContaining({ reason: 'stopped', count: 1_550, retryable: true, batch: 3 }),
    ])
    await expect(freeSpaceApi.stop(run.id)).rejects.toMatchObject({
      code: 'free_space.not_running',
    })
    const plan = await freeSpaceApi.dryRun('a_ming', { retryOf: run.id })
    expect(plan.count).toBe(1_550)
    const retry = await freeSpaceApi.start('a_ming', {
      selection: { retryOf: run.id },
      count: 1_550,
      password: mockPassword,
    })
    expect(retry.total).toBe(1_550)
  })

  it('ends when iCloud keeps answering busy, and skips what iCloud no longer has', async () => {
    vi.useFakeTimers({ toFake: ['Date'] })
    await as('super-admin', 'free-busy')
    const run = await freeSpaceApi.start('a_ming', {
      selection: { criteria: criteria(), exclude: ['a_ming.1049', 'a_ming.1056'] },
      count: 2_148,
      password: mockPassword,
    })
    vi.advanceTimersByTime(10 * second + 8 * batchMs + 4 * second)
    const retrying = await freeSpaceApi.run(run.id)
    expect(retrying.batches[8]).toMatchObject({ state: 'retrying', attempts: 1 })
    vi.advanceTimersByTime(60 * second)
    const ended = await freeSpaceApi.run(run.id)
    expect(ended).toMatchObject({ state: 'finished', outcome: 'partial', moved: 1_592 })
    expect(ended.notMoved).toEqual([
      expect.objectContaining({ reason: 'busy', count: 548, retryable: true, batch: 9 }),
      expect.objectContaining({ reason: 'gone', count: 8, retryable: false }),
    ])
    expect(ended.batches[8]).toMatchObject({ state: 'busy', attempts: 3 })
  })

  it('lists the owner’s runs and forgets a dismissed result', async () => {
    await as('super-admin', 'free-done')
    const list = await freeSpaceApi.runs()
    expect(list.items).toHaveLength(1)
    const [done] = list.items
    expect(done).toMatchObject({ state: 'finished', outcome: 'done', moved: 2_148 })
    await freeSpaceApi.dismiss(done?.id ?? '')
    expect((await freeSpaceApi.run(done?.id ?? '')).dismissed).toBe(true)
  })
})
