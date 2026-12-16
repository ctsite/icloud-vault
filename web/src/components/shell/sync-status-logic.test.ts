import { describe, expect, it } from 'vitest'

import {
  canAct,
  nextBoundary,
  rowState,
  runWaitEnd,
  syncOverview,
  syncRing,
  waitEnd,
} from './sync-status-logic'

import type { AccountSummary, SyncProgress } from '@/api/types'

const now = Date.parse('2026-11-27T12:00:00Z')
const at = (minutes: number) => new Date(now + minutes * 60_000).toISOString()

function run(more: Partial<SyncProgress> = {}): SyncProgress {
  return {
    runId: 'r1',
    stage: 'downloading',
    state: 'running',
    cause: 'schedule',
    startedAt: at(-5),
    startedBy: null,
    done: 10,
    total: 40,
    bytesDownloaded: 0,
    bytesPerSecond: null,
    secondsLeft: null,
    currentFile: null,
    files: null,
    waitingUntil: null,
    ...more,
  }
}

function account(id: string, more: Partial<AccountSummary> = {}): AccountSummary {
  return {
    id,
    name: `${id}'s iCloud`,
    appleId: `${id}@example.com`,
    owner: { id: 'u_1', username: 'one', displayName: 'One', avatarColor: 0 },
    viewers: [],
    access: 'owner',
    status: 'ok',
    statusSince: at(-60),
    statusDetail: null,
    syncWait: null,
    itemCount: 1,
    lastSuccessAt: at(-60),
    nextRunAt: at(600),
    mode: 'vault',
    lastVerifiedAt: null,
    sync: null,
    heldCount: null,
    files: null,
    fileViewers: [],
    folderMove: null,
    backupHealth: {
      state: 'ok',
      recheckDays: 30,
      files: 1,
      fullyConfirmedAt: null,
      recentlyConfirmed: 1,
      notRecentlyConfirmed: 0,
      sizeOnly: 0,
      awaitingDownload: 0,
      unrecoverable: 0,
      lastFoundAt: null,
      coversDriveFiles: false,
    },
    ...more,
  }
}

describe('the ring', () => {
  it('is nothing when no account syncs', () => {
    expect(syncRing([account('a'), account('b', { status: 'error' })])).toEqual({ kind: 'none' })
  })

  it('adds up the current stages of the runs', () => {
    const ring = syncRing([
      account('a', { status: 'syncing', sync: run({ done: 10, total: 40 }) }),
      account('b', {
        status: 'syncing',
        sync: run({
          stage: 'files',
          done: 99,
          total: 99,
          files: { done: 30, total: 60, bytesDone: 0, bytesTotal: null },
        }),
      }),
    ])
    expect(ring).toEqual({ kind: 'progress', value: 40 / 100 })
  })

  it('is dashed while any run does not know its stage total', () => {
    expect(
      syncRing([
        account('a', { status: 'syncing', sync: run() }),
        account('b', { status: 'syncing', sync: run({ stage: 'listing', total: null }) }),
      ]),
    ).toEqual({ kind: 'count' })
    // The files' stage without its figures (someone who does not see them).
    expect(
      syncRing([account('a', { status: 'syncing', sync: run({ stage: 'files', files: null }) })]),
    ).toEqual({ kind: 'count' })
    // Started, before its first progress.
    expect(syncRing([account('a', { status: 'syncing' })])).toEqual({ kind: 'count' })
  })

  it('is full when the stage has nothing to download', () => {
    expect(
      syncRing([account('a', { status: 'syncing', sync: run({ done: 0, total: 0 }) })]),
    ).toEqual({ kind: 'progress', value: 1 })
  })
})

describe('the overview', () => {
  const list = [
    account('ming'),
    account('mei', { status: 'needs_reauth', access: 'viewer' }),
    account('hua', { status: 'syncing', sync: run(), access: 'none' }),
    account('dad', { status: 'error', access: 'none' }),
    account('old', { status: 'disabled' }),
    account('new', { status: 'new', lastSuccessAt: null }),
  ]

  it('counts what syncs and what needs someone (not what is turned off)', () => {
    const o = syncOverview(list, 'super_admin')
    expect(o.syncing).toBe(1)
    expect(o.attention).toBe(2)
    expect(o.alert).toBe(true)
  })

  it('starts all only those that are fine or wait for their first sync', () => {
    const o = syncOverview(list, 'super_admin')
    expect(o.toStart.map((a) => a.id)).toEqual(['ming', 'new'])
    expect(o.showSyncAll).toBe(true)
  })

  it('lets a user act on what they own, a viewer on nothing', () => {
    const o = syncOverview(list, 'user')
    expect(o.manageable).toBe(3)
    expect(o.toStart.map((a) => a.id)).toEqual(['ming', 'new'])
    const viewer = syncOverview(list.slice(1, 2), 'user')
    expect(viewer.manageable).toBe(0)
    expect(viewer.showSyncAll).toBe(false)
    expect(canAct(account('x', { access: 'none' }), 'admin')).toBe(true)
  })

  it('leaves out accounts whose folders move or are stuck', () => {
    const moving = (state: 'waiting' | 'moving' | 'stuck' | 'failed', cause = 'upgrade') =>
      account(`${state}-${cause}`, {
        folderMove: { state, cause, reason: null } as AccountSummary['folderMove'],
      })
    const o = syncOverview(
      [
        moving('moving'),
        moving('stuck'),
        moving('waiting', 'owner'),
        moving('waiting'),
        moving('failed'),
      ],
      'super_admin',
    )
    // An upgrade's wait syncs as before; a failed move syncs in the old place.
    expect(o.toStart.map((a) => a.id)).toEqual(['waiting-upgrade', 'failed-upgrade'])
  })

  it('shows "Sync all" only for two accounts or more to act on', () => {
    expect(syncOverview([account('a')], 'user').showSyncAll).toBe(false)
    expect(syncOverview([account('a'), account('b')], 'user').showSyncAll).toBe(true)
  })
})

describe('the waits', () => {
  it('follows the list, or a time a refusal gave', () => {
    const waiting = account('a', {
      status: 'error',
      syncWait: { until: at(10), fromApple: true },
    })
    expect(waitEnd(waiting, now)).toBe(now + 10 * 60_000)
    expect(waitEnd(waiting, now + 11 * 60_000)).toBeNull()
    expect(waitEnd(account('b'), now, now + 60_000)).toBe(now + 60_000)
  })

  it('ends a run’s wait for Apple by the clock', () => {
    const sync = run({ waitingUntil: at(1) })
    expect(runWaitEnd(sync, now)).toBe(now + 60_000)
    expect(runWaitEnd(sync, now + 120_000)).toBeNull()
  })

  it('knows when to draw the list again', () => {
    const list = [
      account('a', { status: 'error', syncWait: { until: at(10), fromApple: false } }),
      account('b', { status: 'syncing', sync: run({ waitingUntil: at(2) }) }),
    ]
    expect(nextBoundary(list, now)).toBe(now + 2 * 60_000)
    expect(nextBoundary(list, now + 3 * 60_000)).toBe(now + 10 * 60_000)
    expect(nextBoundary([account('c')], now)).toBeNull()
  })
})

describe('a row', () => {
  it('reads the run, a pause and a turned-off account', () => {
    expect(rowState(account('a', { status: 'syncing', sync: run() }))).toBe('syncing')
    expect(rowState(account('a', { status: 'syncing', sync: run({ state: 'paused' }) }))).toBe(
      'paused',
    )
    expect(rowState(account('a', { status: 'disabled', sync: run() }))).toBe('disabled')
    expect(rowState(account('a', { status: 'error' }))).toBe('error')
  })
})
